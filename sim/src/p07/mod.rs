use super::*;
use antigem_contract::*;
use antigem_engine::{
    SessionStore,
    budget::{Budget, Kind, MIB},
};
use antigem_media::{
    pixels::{self, Image, Transform},
    request::{self, Action, Format, Grant, ImageProfile, Model, Prepared, Request},
};
use antigem_native::http::{Client, Control, EphemeralVault};
use antigem_providers::{editor::Auth, privacy::Privacy, recovery::Policy};
use antigem_store::{Database, MediaState, SqlStore};
use base64::{Engine, engine::general_purpose::STANDARD};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::{io::Cursor, path::Path, sync::Arc};
use tokio::net::TcpListener;
mod peer;

const PRIVATE: &str = "SYNTHETIC_MEDIA_METADATA";
pub(super) fn image(w: u32, h: u32, alpha: u8) -> Vec<u8> {
    let mut bytes = vec![];
    let mut e = png::Encoder::new(&mut bytes, w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.add_text_chunk("fixture".into(), PRIVATE.into()).unwrap();
    let mut writer = e.write_header().unwrap();
    writer
        .write_image_data(&[8, 127, 255, alpha].repeat((w * h) as usize))
        .unwrap();
    writer.finish().unwrap();
    bytes
}
fn fixture(root: &Path) -> SqlStore {
    let dir = root.join("vault");
    #[cfg(unix)]
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let db = Database::open(&dir, Budget::new(Default::default()).unwrap()).unwrap();
    let mut b:Binding=serde_json::from_value(serde_json::from_str::<Value>(include_str!("../../../examples/replay.json")).unwrap()["binding"].clone()).unwrap();
    b.owner_generation = 1;
    db.create(&ActorId::new("operator").unwrap(), b).unwrap()
}
pub(super) fn profile(format: Format, endpoint: String) -> ImageProfile {
    ImageProfile {
        id: ProfileId::new("media").unwrap(),
        revision: 3,
        provider: ProviderId::new("fake").unwrap(),
        account: AccountId::new("media-account").unwrap(),
        format,
        endpoint,
        models: vec![
            Model {
                id: "text-only".into(),
                actions: vec![],
                quote_micros: 0,
            },
            Model {
                id: "art".into(),
                actions: vec![Action::Generate, Action::Edit, Action::Vision],
                quote_micros: 20,
            },
        ],
        status_endpoint: None,
        hosted_parent: (format == Format::Hosted).then(|| "host".into()),
        credential: None,
        auth: Auth::Bearer,
        currency: "USD".into(),
        max_micros: 25,
        size: None,
        quality: None,
        transparent: None,
        partial_images: None,
        recovery: Policy::default(),
    }
}
fn req(id: &str, action: Action, source: Option<&Image>, mask: Option<&Image>) -> Request {
    Request {
        id: RequestId::new(id).unwrap(),
        action,
        model: "art".into(),
        prompt: "one small sample".into(),
        source: source.map(|i| i.artifact.id.clone()),
        mask: mask.map(|i| i.artifact.id.clone()),
        count: 1,
    }
}
fn grant(p: &Prepared) -> Grant {
    let preview = p.preview();
    Grant {
        approval: preview.approval.clone(),
        actor: preview.actor.clone(),
        request: preview.id.clone(),
        destination: preview.destination.clone(),
        model: preview.model.clone(),
        allow_pixels: true,
        allow_hosted: true,
        max_micros: 25,
    }
}
fn ingest(s: &SqlStore, o: &mut Observed) -> Check {
    let original = image(128, 64, 255);
    let small = pixels::ingest(
        s,
        &original[..],
        Transform {
            max_side: Some(8),
            ..Default::default()
        },
        false,
    )
    .unwrap();
    let bytes = pixels::load(s, &small.artifact).unwrap();
    o.check(
        small.width == 8
            && small.height == 4
            && !bytes
                .as_bytes()
                .windows(PRIVATE.len())
                .any(|b| b == PRIVATE.as_bytes()),
        "correct thumbnail, metadata stripped",
    )?;
    let preview = pixels::local_preview(s, &small.artifact).unwrap();
    o.check(!preview.trim().is_empty(), "local preview present")?;
    let covered = pixels::ingest(
        s,
        &original[..],
        Transform {
            max_side: None,
            crop: Some([1, 1, 16, 16]),
            cover: Some([0, 0, 16, 16]),
        },
        false,
    )
    .unwrap();
    o.check(
        covered.width == 16
            && pixels::local_preview(s, &covered.artifact)
                .unwrap()
                .trim()
                .is_empty(),
        "crop and pixel cover",
    )?;
    for bytes in [
        b"bad".to_vec(),
        original[..original.len() / 2].to_vec(),
        image(16385, 1, 255),
    ] {
        o.check(
            pixels::ingest(s, &bytes[..], Default::default(), false).is_err(),
            "corrupt or huge rejected",
        )?;
    }
    o.check(
        pixels::ingest(
            s,
            &original[..],
            Transform {
                crop: Some([u32::MAX, 0, 12, 5]),
                ..Default::default()
            },
            false,
        )
        .is_err(),
        "geometry overflow",
    )?;
    let fork = s
        .fork(
            SessionId::new("other").unwrap(),
            ThreadId::new("thread-other").unwrap(),
        )
        .unwrap();
    o.check(
        pixels::load(&fork, &small.artifact).is_err(),
        "owner-scoped handle",
    )?;
    s.release(&small.artifact.id).unwrap();
    o.check(
        pixels::load(s, &small.artifact).is_err(),
        "released handle unusable",
    )
}
fn grants(s: &SqlStore, o: &mut Observed) -> Check {
    let a = pixels::ingest(s, &image(4, 4, 255)[..], Default::default(), false).unwrap();
    let b = pixels::ingest(s, &image(2, 4, 0)[..], Default::default(), true).unwrap();
    let gate = Privacy::default();
    let p = profile(Format::Images, "https://synthetic.invalid/edit".into());
    for mask in [&a, &b] {
        o.check(
            request::prepare(
                s,
                &p,
                req("id", Action::Edit, Some(&a), Some(mask)),
                &gate,
                0,
            )
            .is_err(),
            "mask alpha and geometry",
        )?;
    }
    let mut r = req("id", Action::Edit, Some(&a), None);
    for case in 0..6 {
        let plan = request::prepare(s, &p, r.clone(), &gate, 0).unwrap();
        let mut decision = grant(&plan);
        match case {
            0 => decision.actor = ActorId::new("model").unwrap(),
            1 => decision.destination.push_str("/other"),
            2 => decision.allow_pixels = false,
            3 => decision.max_micros = 1,
            4 => decision.model = "unapproved".into(),
            _ => {}
        }
        o.check(
            plan.approve(s, decision, if case == 5 { 400000 } else { 1 })
                .is_err()
                && s.media_job(&r.id).unwrap().is_none(),
            "no unauthorized receipt or transfer",
        )?;
    }
    let old = request::prepare(s, &p, r.clone(), &gate, 0).unwrap();
    let stale = grant(&old);
    let mut modified = r.clone();
    modified.prompt = "different".into();
    let changed = request::prepare(s, &p, modified, &gate, 1).unwrap();
    o.check(
        changed.approve(s, stale, 2).is_err(),
        "same ID cannot transfer consent to another body",
    )?;
    let allowed = grant(&old);
    s.release(&a.artifact.id).unwrap();
    o.check(
        old.approve(s, allowed, 2).is_err(),
        "released artifact invalidates pending consent",
    )?;
    r.model = "text-only".into();
    o.check(
        request::prepare(s, &p, r, &gate, 0).is_err(),
        "text-only model refused",
    )?;
    let p = profile(Format::Hosted, "https://synthetic.invalid/responses".into());
    let plan =
        request::prepare(s, &p, req("hosted", Action::Generate, None, None), &gate, 0).unwrap();
    let mut decision = grant(&plan);
    decision.allow_hosted = false;
    o.check(
        plan.approve(s, decision, 0).is_err(),
        "hosted billing not authorized",
    )?;
    let mut p = p;
    p.max_micros = 19;
    o.check(
        request::prepare(
            s,
            &p,
            req("expensive", Action::Generate, None, None),
            &gate,
            0,
        )
        .is_err(),
        "cap refusal",
    )
}
fn pressure(store: &SqlStore, o: &mut Observed) -> Check {
    let pool = store.budget();
    let fixture = image(128, 128, 255);
    let mut total = 0;
    for _ in 0..96 {
        let result = pixels::ingest(
            store,
            Cursor::new(&fixture),
            Transform {
                max_side: Some(32),
                ..Default::default()
            },
            false,
        )
        .unwrap();
        total += result.artifact.bytes;
        store.release(&result.artifact.id).unwrap();
    }
    let mut bytes = vec![];
    {
        use std::io::Write;
        let mut encoder = png::Encoder::new(&mut bytes, 4096, 4096);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut png = encoder.write_header().unwrap();
        let mut output = png.stream_writer().unwrap();
        let row = [5, 6, 7, 255].repeat(4096);
        for _ in 0..4096 {
            output.write_all(&row).unwrap();
        }
        output.finish().unwrap();
    }
    o.check(
        matches!(
            pixels::ingest(store, &bytes[..], Transform::default(), false),
            Err(Error::TooLarge)
        ),
        "full frame rejected before allocation",
    )?;
    let preview = pixels::ingest(
        store,
        &bytes[..],
        Transform {
            max_side: Some(64),
            ..Default::default()
        },
        false,
    )
    .unwrap();
    o.check(
        preview.width == 64 && preview.source_width == 4096,
        "streamed a 4096-square image into a 64-square preview",
    )?;
    total += preview.artifact.bytes;
    store.release(&preview.artifact.id).unwrap();
    let policy = pool.policy();
    let baseline = pool.stats().current;
    let lease = pool.reserve(Kind::Tool, None, 60 * MIB - baseline).unwrap();
    o.check(
        matches!(
            pixels::ingest(store, &fixture[..], Default::default(), false),
            Err(Error::Budget)
        ),
        "pressure refuses decode before allocation",
    )?;
    drop(lease);
    let mut off = policy;
    off.images.concurrent_decodes = 0;
    pool.reload(off).unwrap();
    o.check(
        matches!(
            pixels::ingest(store, &fixture[..], Default::default(), false),
            Err(Error::Busy)
        ),
        "disabled codec does not allocate",
    )?;
    pool.reload(policy).unwrap();
    let n = store
        .db()
        .collect(std::time::SystemTime::now() + std::time::Duration::from_secs(4000))
        .unwrap();
    o.check(
        n == total && pool.stats().current == baseline,
        "orphan collection and all media leases released",
    )?;
    o.metrics = json!({"images":96,"cleanedBytes":n,"budget":pool.stats()});
    Ok(())
}
pub(super) fn run(case: &Case, root: &Path, o: &mut Observed) -> Check {
    let s = fixture(root);
    match case.id.as_str() {
        "image-ingest" => ingest(&s, o),
        "media-grants" => grants(&s, o),
        "media-pressure" => measure(root, o),
        "image-routes" => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(peer::routes(&s, o)),
        "image-job" | "image-disconnect" => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(peer::jobs(s, root, o, case.id == "image-job")),
        _ => Err("unknown media fixture".into()),
    }
}

pub(super) fn helper() -> Check {
    if !Path::new("synthetic-images").is_file() {
        return Err("missing image sandbox".into());
    }
    let mut o = Observed::default();
    let s = fixture(Path::new("."));
    pressure(&s, &mut o)?;
    #[cfg(target_os = "linux")]
    {
        let peak = fs::read_to_string("/proc/self/status")
            .unwrap()
            .lines()
            .find_map(|s| {
                s.strip_prefix("VmHWM:")?
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()
            })
            .unwrap();
        o.metrics["peakKiB"] = json!(peak);
        o.check(
            peak < 64 * 1024,
            "resident peak below one full decoded canvas",
        )?;
    }
    println!("{}", json!(o));
    Ok(())
}
fn measure(root: &Path, o: &mut Observed) -> Check {
    let path = root.join("images");
    fs::create_dir_all(path.join("vault")).unwrap();
    fs::write(path.join("synthetic-images"), b"").unwrap();
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .env_clear()
        .env("HOME", &path)
        .current_dir(&path)
        .arg("--image-pressure")
        .output()
        .map_err(|_| "image pressure helper")?;
    if !result.status.success() {
        return Err("image pressure failed".into());
    }
    *o = serde_json::from_slice(&result.stdout).map_err(|_| "image metrics")?;
    Ok(())
}
