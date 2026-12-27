use antigem_contract::*;
use antigem_engine::budget::Budget;
use antigem_media::pixels::*;
use antigem_store::{Database, SqlStore};
use std::{fs, io::Cursor};

fn setup() -> (tempfile::TempDir, SqlStore) {
    let root = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    }
    let db = Database::open(root.path(), Budget::new(Default::default()).unwrap()).unwrap();
    let mut b: Binding = serde_json::from_value(
        serde_json::from_str::<serde_json::Value>(include_str!("../../examples/replay.json"))
            .unwrap()["binding"]
            .clone(),
    )
    .unwrap();
    b.owner_generation = 1;
    let s = db.create(&ActorId::new("user").unwrap(), b).unwrap();
    (root, s)
}
#[test]
fn jpeg_rotation_and_stale_artifact() {
    let (dir, s) = setup();
    let mut bytes = vec![];
    let mut encoder = jpeg_encoder::Encoder::new(&mut bytes, 80);
    let mut exif =
        b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec();
    exif.extend_from_slice(b"sensitive-location");
    encoder.add_app_segment(1, &exif).unwrap();
    encoder
        .encode(&[255u8; 8 * 4 * 3], 8, 4, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    let image = ingest(&s, Cursor::new(bytes), Default::default(), false).unwrap();
    assert_eq!((image.width, image.height), (4, 8));
    let data = load(&s, &image.artifact).unwrap();
    assert!(
        !data
            .as_bytes()
            .windows(18)
            .any(|b| b == b"sensitive-location")
    );
    let mut altered = data.as_bytes().to_vec();
    altered[0] ^= 1;
    fs::write(dir.path().join(image.artifact.id.as_str()), altered).unwrap();
    assert!(matches!(
        load(&s, &image.artifact),
        Err(Error::RevisionConflict)
    ));
}
#[test]
fn unsupported_format_and_byte_ceiling() {
    let (_dir, s) = setup();
    let baseline = s.db().budget().stats().current;
    for invalid in [b"GIF89a".as_slice(), b"", b"\x89PNG\r\n\x1a\n"] {
        assert!(ingest(&s, invalid, Default::default(), false).is_err());
    }
    assert!(matches!(
        ingest(&s, std::io::repeat(0), Default::default(), false),
        Err(Error::TooLarge)
    ));
    assert_eq!(s.db().budget().stats().current, baseline);
    assert_eq!(s.message_count().unwrap(), 0);
}
#[test]
fn thumbnail_cannot_read_another_session() {
    let (_dir, s) = setup();
    let mut raw = vec![];
    let mut encoder = png::Encoder::new(&mut raw, 2, 1);
    encoder.set_color(png::ColorType::Rgba);
    let mut w = encoder.write_header().unwrap();
    w.write_image_data(&[255, 0, 0, 255, 0, 255, 0, 0]).unwrap();
    w.finish().unwrap();
    let managed = ingest(&s, &raw[..], Default::default(), true).unwrap();
    let mut other = managed.artifact.clone();
    other.session_id = SessionId::new("gone").unwrap();
    assert_eq!(thumbnail(&s, &other, 32).unwrap_err(), Error::Denied);
    assert_eq!(
        thumbnail(&s, &managed.artifact, 0).unwrap_err(),
        Error::InvalidMessage
    );
}
#[test]
fn decode_limit_is_scoped_to_shared_host_pool() {
    let a = Budget::new(Default::default()).unwrap();
    let b = Budget::new(Default::default()).unwrap();
    let active = a.begin_decode().unwrap();
    assert!(matches!(a.clone().begin_decode(), Err(Error::Busy)));
    assert!(b.begin_decode().is_ok());
    drop(active);
    assert_eq!(a.stats().decoders, 0);
    assert!(a.begin_decode().is_ok());
}
