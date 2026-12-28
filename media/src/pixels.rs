//! The local file picker supplies a stream. Decoding, orientation and
//! metadata removal happen before any transfer can be proposed.
use antigem_contract::*;
use antigem_engine::budget::{Budget, Images, Kind, Lease, MIB};
use antigem_store::SqlStore;
use serde::{Deserialize, Serialize};
use std::io::{self, Cursor, Read, Write};

pub const COMPRESSED_LIMIT: u64 = 8 * MIB;
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    pub max_side: Option<u32>,
    pub crop: Option<[u32; 4]>,
    pub cover: Option<[u32; 4]>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Image {
    pub artifact: ArtifactRef,
    pub width: u32,
    pub height: u32,
    pub source_width: u32,
    pub source_height: u32,
    pub mask: bool,
}
pub trait Picker {
    type Reader: Read;
    fn selected(self) -> Result<Self::Reader>;
}
fn dimensions(width: u32, height: u32, policy: Images) -> Result<u64> {
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0
        || pixels > policy.max_input_pixels
        || u64::from(width.max(height)) > policy.max_side_px
    {
        return Err(Error::TooLarge);
    }
    Ok(pixels)
}
fn rectangle([x, y, w, h]: [u32; 4], width: u32, height: u32) -> Result<()> {
    if w == 0
        || h == 0
        || x.checked_add(w).is_none_or(|n| n > width)
        || y.checked_add(h).is_none_or(|n| n > height)
    {
        return Err(Error::InvalidMessage);
    }
    Ok(())
}
fn orientation(exif: Option<&[u8]>) -> Result<u8> {
    let Some(exif) = exif else { return Ok(1) };
    let bytes = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
    let little = match bytes.get(..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return Err(Error::InvalidMessage),
    };
    let number = |i: usize| -> Result<u16> {
        let v = bytes
            .get(i..i + 2)
            .ok_or(Error::InvalidMessage)?
            .try_into()
            .map_err(|_| Error::InvalidMessage)?;
        Ok(if little {
            u16::from_le_bytes(v)
        } else {
            u16::from_be_bytes(v)
        })
    };
    let long = |i: usize| -> Result<u32> {
        let v = bytes
            .get(i..i + 4)
            .ok_or(Error::InvalidMessage)?
            .try_into()
            .map_err(|_| Error::InvalidMessage)?;
        Ok(if little {
            u32::from_le_bytes(v)
        } else {
            u32::from_be_bytes(v)
        })
    };
    if number(2)? != 42 {
        return Err(Error::InvalidMessage);
    }
    let i = long(4)? as usize;
    if i >= bytes.len() {
        return Err(Error::InvalidMessage);
    }
    let count = number(i)? as usize;
    if count > 4096 {
        return Err(Error::TooLarge);
    }
    for offset in 0..count {
        let start = i + 2 + offset * 12;
        if number(start)? == 274 {
            if number(start + 2)? != 3 || long(start + 4)? != 1 {
                return Err(Error::InvalidMessage);
            }
            let tag = number(start + 8)?;
            if !(1..=8).contains(&tag) {
                return Err(Error::InvalidMessage);
            }
            return Ok(tag as u8);
        }
    }
    Ok(1)
}

struct Canvas {
    raw: Vec<u8>,
    w: u32,
    h: u32,
    source: [u32; 2],
    tag: u8,
    crop: [u32; 4],
    cover: Option<[u32; 4]>,
    out_w: u32,
    out_h: u32,
    _lease: Lease,
}
fn scaled(w: u32, h: u32, max: Option<u32>) -> Result<(u32, u32)> {
    let side = w.max(h);
    let n = max.unwrap_or(side).min(side);
    if n == 0 {
        return Err(Error::InvalidMessage);
    }
    let resize = |v| ((u64::from(v) * u64::from(n) / u64::from(side)) as u32).max(1);
    Ok((resize(w), resize(h)))
}
impl Canvas {
    fn new(
        source: [u32; 2],
        sample: [u32; 2],
        tag: u8,
        t: Transform,
        pool: &Budget,
        id: &SessionId,
    ) -> Result<Self> {
        let [w, h] = sample;
        let policy = pool.policy().images;
        dimensions(source[0], source[1], policy)?;
        let (width, height) = if tag >= 5 { (h, w) } else { (w, h) };
        let crop = t.crop.unwrap_or([0, 0, width, height]);
        rectangle(crop, width, height)?;
        let (out_w, out_h) = scaled(crop[2], crop[3], t.max_side)?;
        if let Some(rect) = t.cover {
            rectangle(rect, out_w, out_h)?;
        }
        let size = dimensions(out_w, out_h, policy)?
            .checked_mul(4)
            .ok_or(Error::TooLarge)?;
        if size > policy.preview_mib * MIB || size > 32 * MIB {
            return Err(Error::TooLarge);
        }
        let lease = pool.reserve(Kind::Media, Some(id), size + 512)?;
        let mut raw = Vec::new();
        raw.try_reserve_exact(size as usize)
            .map_err(|_| Error::Budget)?;
        raw.resize(size as usize, 0);
        Ok(Self {
            raw,
            w,
            h,
            source,
            tag,
            crop,
            cover: t.cover,
            out_w,
            out_h,
            _lease: lease,
        })
    }
    fn row(&mut self, y: u32, bytes: &[u8], channels: usize) -> Result<()> {
        if bytes.len() != self.w as usize * channels || y >= self.h {
            return Err(Error::InvalidMessage);
        }
        for (x, pixel) in bytes.chunks_exact(channels).enumerate() {
            let x = x as u32;
            let mx = self.w - 1 - x;
            let my = self.h - 1 - y;
            let (x, y) = match self.tag {
                1 => (x, y),
                2 => (mx, y),
                3 => (mx, my),
                4 => (x, my),
                5 => (y, x),
                6 => (my, x),
                7 => (my, mx),
                8 => (y, mx),
                _ => return Err(Error::InvalidMessage),
            };
            let [left, top, width, height] = self.crop;
            if x < left || x >= left + width || y < top || y >= top + height {
                continue;
            }
            let select = |value: u32, range: u32, n: u32| -> Option<u32> {
                let target = (u64::from(value) * u64::from(n)).div_ceil(u64::from(range));
                (target < u64::from(n)
                    && target * u64::from(range) / u64::from(n) == u64::from(value))
                .then_some(target as u32)
            };
            let Some(dx) = select(x - left, width, self.out_w) else {
                continue;
            };
            let Some(dy) = select(y - top, height, self.out_h) else {
                continue;
            };
            let index = (dy as usize * self.out_w as usize + dx as usize) * 4;
            let rgba = if self
                .cover
                .is_some_and(|[cx, cy, w, h]| dx >= cx && dy >= cy && dx < cx + w && dy < cy + h)
            {
                [0, 0, 0, 255]
            } else {
                match pixel {
                    [v] => [*v, *v, *v, 255],
                    [v, a] => [*v, *v, *v, *a],
                    [r, g, b] => [*r, *g, *b, 255],
                    [r, g, b, a] => [*r, *g, *b, *a],
                    _ => return Err(Error::Unsupported),
                }
            };
            self.raw[index..index + 4].copy_from_slice(&rgba);
        }
        Ok(())
    }
    fn png(&self, limit: usize) -> Result<Vec<u8>> {
        let mut sink = Sink(Vec::new(), limit);
        {
            let mut writer = png::Encoder::new(&mut sink, self.out_w, self.out_h);
            writer.set_color(png::ColorType::Rgba);
            writer.set_depth(png::BitDepth::Eight);
            writer.set_compression(png::Compression::Fast);
            let mut png = writer.write_header().map_err(|_| Error::Storage)?;
            png.write_image_data(&self.raw)
                .map_err(|_| Error::TooLarge)?;
            png.finish().map_err(|_| Error::Storage)?;
        }
        Ok(sink.0)
    }
}
struct Sink(Vec<u8>, usize);
impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > self.1 - self.0.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.0
            .try_reserve_exact(buf.len())
            .map_err(|_| io::ErrorKind::OutOfMemory)?;
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn decode(bytes: &[u8], t: Transform, pool: &Budget, id: &SessionId) -> Result<Canvas> {
    let policy = pool.policy().images;
    let _slot = pool.begin_decode()?;
    let _scratch = pool.reserve(Kind::Media, Some(id), policy.scratch_mib * MIB)?;
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_ignore_text_chunk(true);
        decoder.set_ignore_iccp_chunk(true);
        decoder.set_limits(png::Limits {
            bytes: (policy.scratch_mib * MIB) as usize,
        });
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut png = decoder.read_info().map_err(|_| Error::InvalidMessage)?;
        let info = png.info();
        if info.interlaced || info.animation_control.is_some() {
            return Err(Error::Unsupported);
        }
        let tag = orientation(info.exif_metadata.as_deref())?;
        let source = [info.width, info.height];
        let mut canvas = Canvas::new(source, source, tag, t, pool, id)?;
        let channels = png.output_color_type().0.samples();
        for y in 0..source[1] {
            let row = png
                .next_row()
                .map_err(|_| Error::InvalidMessage)?
                .ok_or(Error::Interrupted)?;
            canvas.row(y, row.data(), channels)?;
        }
        png.finish().map_err(|_| Error::Interrupted)?;
        Ok(canvas)
    } else if bytes.starts_with(&[255, 216]) {
        let mut jpeg = jpeg_decoder::Decoder::new(Cursor::new(bytes));
        jpeg.set_max_decoding_buffer_size((policy.preview_mib * MIB) as usize);
        jpeg.read_info().map_err(|_| Error::InvalidMessage)?;
        let info = jpeg.info().ok_or(Error::InvalidMessage)?;
        if !matches!(
            info.pixel_format,
            jpeg_decoder::PixelFormat::RGB24 | jpeg_decoder::PixelFormat::L8
        ) || info.coding_process != jpeg_decoder::CodingProcess::DctSequential
        {
            return Err(Error::Unsupported);
        }
        let src = [u32::from(info.width), u32::from(info.height)];
        dimensions(src[0], src[1], policy)?;
        let (w, h) = if t.crop.is_none() {
            let (w, h) = scaled(src[0], src[1], t.max_side)?;
            jpeg.scale(w as u16, h as u16)
                .map_err(|_| Error::InvalidMessage)?
        } else {
            (info.width, info.height)
        };
        let _jpeg = pool.reserve(Kind::Media, Some(id), u64::from(w) * u64::from(h) * 6)?;
        let data = jpeg.decode().map_err(|_| Error::InvalidMessage)?;
        let tag = orientation(jpeg.exif_data())?;
        let mut canvas = Canvas::new(src, [u32::from(w), u32::from(h)], tag, t, pool, id)?;
        let channels = info.pixel_format.pixel_bytes();
        if data.len() != usize::from(w) * usize::from(h) * channels {
            return Err(Error::InvalidMessage);
        }
        for (i, row) in data.chunks_exact(usize::from(w) * channels).enumerate() {
            canvas.row(i as u32, row, channels)?;
        }
        Ok(canvas)
    } else {
        Err(Error::Unsupported)
    }
}

pub fn ingest(store: &SqlStore, mut source: impl Read, t: Transform, mask: bool) -> Result<Image> {
    let pool = store.db().budget();
    let id = &store.binding().session_id;
    let _input = pool.reserve(Kind::Artifact, Some(id), COMPRESSED_LIMIT + 1)?;
    let mut data = Vec::new();
    let mut block = [0u8; 32768];
    loop {
        let n = source.read(&mut block).map_err(|_| Error::Storage)?;
        if n == 0 {
            break;
        }
        if data.len() + n > COMPRESSED_LIMIT as usize {
            return Err(Error::TooLarge);
        }
        if data.capacity() - data.len() < n {
            let next = (data.len() + n)
                .max(data.capacity() * 2)
                .min(COMPRESSED_LIMIT as usize);
            data.try_reserve_exact(next - data.len())
                .map_err(|_| Error::Budget)?;
        }
        data.extend_from_slice(&block[..n]);
    }
    let image = decode(&data, t, &pool, id)?;
    drop(data);
    drop(_input);
    publish_canvas(store, image, mask)
}
/// The service receiver already charges for the decoded compressed bytes.
pub(crate) fn from_response(store: &SqlStore, data: Vec<u8>) -> Result<Image> {
    if data.len() > COMPRESSED_LIMIT as usize {
        return Err(Error::TooLarge);
    }
    let image = decode(
        &data,
        Transform::default(),
        &store.db().budget(),
        &store.binding().session_id,
    )?;
    drop(data);
    publish_canvas(store, image, false)
}
fn publish_canvas(store: &SqlStore, image: Canvas, mask: bool) -> Result<Image> {
    let pool = store.db().budget();
    let id = &store.binding().session_id;
    if mask && !image.raw.chunks_exact(4).any(|p| p[3] == 0) {
        return Err(Error::InvalidMessage);
    }
    let limit = COMPRESSED_LIMIT.min(image.raw.len() as u64 * 5 / 4 + 65536);
    let _encode = pool.reserve(Kind::Artifact, Some(id), limit + 2 * MIB)?;
    let bytes = image.png(limit as usize)?;
    let artifact = store.publish("image/png", bytes.as_slice(), COMPRESSED_LIMIT)?;
    Ok(Image {
        artifact,
        width: image.out_w,
        height: image.out_h,
        source_width: image.source[0],
        source_height: image.source[1],
        mask,
    })
}
pub fn select(store: &SqlStore, picker: impl Picker, t: Transform, mask: bool) -> Result<Image> {
    ingest(store, picker.selected()?, t, mask)
}
pub struct Input {
    pub(crate) bytes: Vec<u8>,
    _lease: Lease,
}
impl Input {
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}
pub fn load(store: &SqlStore, artifact: &ArtifactRef) -> Result<Input> {
    if artifact.mime != "image/png"
        || artifact.bytes > COMPRESSED_LIMIT
        || artifact.session_id != store.binding().session_id
    {
        return Err(Error::Denied);
    }
    let pool = store.db().budget();
    let lease = pool.reserve(
        Kind::Artifact,
        Some(&artifact.session_id),
        artifact.bytes + 512,
    )?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(artifact.bytes as usize)
        .map_err(|_| Error::Budget)?;
    while bytes.len() < artifact.bytes as usize {
        let offset = bytes.len() as u64;
        let n = (artifact.bytes - offset)
            .min(pool.policy().sqlite.chunk_kib * 1024)
            .min(pool.policy().queues.detail_kib * 1024);
        bytes.extend_from_slice(&store.read_range(&ArtifactRange {
            artifact: artifact.clone(),
            offset,
            length: n as u32,
        })?);
    }
    use sha2::{Digest, Sha256};
    if format!("{:x}", Sha256::digest(&bytes)) != store.artifact_hash(&artifact.id)? {
        return Err(Error::RevisionConflict);
    }
    Ok(Input {
        bytes,
        _lease: lease,
    })
}
pub fn inspect(store: &SqlStore, artifact: &ArtifactRef, mask: bool) -> Result<Image> {
    let data = load(store, artifact)?;
    let image = decode(
        &data.bytes,
        Transform::default(),
        &store.db().budget(),
        &artifact.session_id,
    )?;
    if mask && !image.raw.chunks_exact(4).any(|p| p[3] == 0) {
        return Err(Error::InvalidMessage);
    }
    Ok(Image {
        artifact: artifact.clone(),
        width: image.out_w,
        height: image.out_h,
        source_width: image.source[0],
        source_height: image.source[1],
        mask,
    })
}
pub fn thumbnail(store: &SqlStore, artifact: &ArtifactRef, side: u32) -> Result<Image> {
    if !(1..=512).contains(&side) {
        return Err(Error::InvalidMessage);
    }
    let input = load(store, artifact)?;
    ingest(
        store,
        &input.bytes[..],
        Transform {
            max_side: Some(side),
            ..Default::default()
        },
        false,
    )
}
pub fn local_preview(store: &SqlStore, artifact: &ArtifactRef) -> Result<String> {
    let input = load(store, artifact)?;
    let canvas = decode(
        &input.bytes,
        Transform {
            max_side: Some(64),
            ..Default::default()
        },
        &store.db().budget(),
        &artifact.session_id,
    )?;
    let mut text = String::new();
    let shades = b" .:-=+*#%@";
    for row in canvas
        .raw
        .chunks_exact(canvas.out_w as usize * 4)
        .step_by(2)
    {
        for px in row.chunks_exact(4) {
            let lum = (u32::from(px[0]) * 3 + u32::from(px[1]) * 6 + u32::from(px[2]))
                * u32::from(px[3])
                / 2550;
            text.push(shades[(lum as usize * 9) / 255] as char);
        }
        text.push('\n');
    }
    Ok(text)
}

pub fn partial_preview(store: &SqlStore, bytes: &[u8]) -> Result<(u32, u32, String)> {
    let view = decode(
        bytes,
        Transform {
            max_side: Some(48),
            ..Default::default()
        },
        &store.db().budget(),
        &store.binding().session_id,
    )?;
    let mut preview = String::new();
    for row in view.raw.chunks_exact(view.out_w as usize * 4).step_by(2) {
        for pixel in row.chunks_exact(4) {
            let v = (usize::from(pixel[0]) + usize::from(pixel[1]) + usize::from(pixel[2]))
                * usize::from(pixel[3])
                / 765;
            preview.push(b" .:-=+*#%@"[v * 9 / 255] as char);
        }
        preview.push('\n');
    }
    Ok((view.out_w, view.out_h, preview))
}
