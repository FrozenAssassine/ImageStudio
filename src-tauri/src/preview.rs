//! Fast previews: embedded JPEG extraction from RAW files, metadata, thumbnails.

use std::io::Cursor;
use std::path::Path;

use anyhow::{anyhow, Result};
use image::{DynamicImage, GenericImageView};
use rawler::decoders::RawDecodeParams;
use rawler::rawsource::RawSource;

use crate::catalog::PhotoMeta;

pub const RAW_EXTS: &[&str] = &[
    "raf", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "dng", "orf", "rw2", "pef", "srw", "iiq", "3fr", "erf",
    "mef", "mos", "kdc", "dcr", "raw",
];
pub const IMG_EXTS: &[&str] = &["jpg", "jpeg", "png", "tif", "tiff", "hif", "heic"];

pub const THUMB_SIZE: u32 = 440;
pub const PREVIEW_SIZE: u32 = 2560;

pub fn is_raw_ext(ext: &str) -> bool {
    RAW_EXTS.contains(&ext)
}

pub fn is_supported_ext(ext: &str) -> bool {
    is_raw_ext(ext) || IMG_EXTS.contains(&ext)
}

// ---------------------------------------------------------------------------
// Embedded JPEG scanning
// ---------------------------------------------------------------------------

fn be16(d: &[u8], p: usize) -> Option<usize> {
    Some(((*d.get(p)? as usize) << 8) | *d.get(p + 1)? as usize)
}

/// Parse a JPEG stream starting at `s` (FFD8). Returns (end, width, height) for
/// baseline/extended/progressive JPEGs. Lossless JPEG (raw data) is rejected.
fn parse_jpeg(d: &[u8], s: usize) -> Option<(usize, usize, usize)> {
    let mut p = s + 2;
    let mut dims: Option<(usize, usize)> = None;
    let mut ok_type = false;
    let mut guard = 0;
    loop {
        guard += 1;
        if guard > 10_000 {
            return None;
        }
        if *d.get(p)? != 0xFF {
            return None;
        }
        let mut m = *d.get(p + 1)?;
        while m == 0xFF {
            p += 1;
            m = *d.get(p + 1)?;
        }
        match m {
            0xD8 | 0x01 | 0xD0..=0xD7 => {
                p += 2;
                continue;
            }
            0xD9 => return dims.filter(|_| ok_type).map(|(w, h)| (p + 2, w, h)),
            _ => {}
        }
        let len = be16(d, p + 2)?;
        if len < 2 {
            return None;
        }
        if (0xC0..=0xCF).contains(&m) && m != 0xC4 && m != 0xC8 && m != 0xCC {
            let h = be16(d, p + 5)?;
            let w = be16(d, p + 7)?;
            ok_type = matches!(m, 0xC0 | 0xC1 | 0xC2);
            if !ok_type {
                return None;
            }
            dims = Some((w, h));
        }
        p += 2 + len;
        if m == 0xDA {
            // entropy-coded data: find next real marker
            loop {
                let off = memchr::memchr(0xFF, d.get(p..)?)?;
                let q = p + off;
                let n = *d.get(q + 1)?;
                if n == 0x00 || (0xD0..=0xD7).contains(&n) || n == 0xFF {
                    p = q + 1;
                    continue;
                }
                p = q;
                break;
            }
        }
    }
}

/// Find the largest decodable JPEG inside a byte buffer.
pub fn find_largest_jpeg(d: &[u8]) -> Option<(usize, usize, usize, usize)> {
    let finder = memchr::memmem::Finder::new(&[0xFF, 0xD8, 0xFF]);
    let mut pos = 0;
    let mut best: Option<(usize, usize, usize, usize)> = None;
    while pos < d.len() {
        let Some(i) = finder.find(&d[pos..]) else { break };
        let s = pos + i;
        if let Some((end, w, h)) = parse_jpeg(d, s) {
            if w > 0 && h > 0 && best.map_or(true, |b| w * h > b.2 * b.3) {
                best = Some((s, end, w, h));
            }
            pos = end;
        } else {
            pos = s + 3;
        }
    }
    best
}

/// Extract the embedded preview of a RAW file as decoded image.
pub fn raw_embedded_preview(src: &RawSource) -> Option<(DynamicImage, Vec<u8>)> {
    let buf = src.buf();
    // Fuji RAF: header points directly at the JPEG.
    if buf.len() > 100 && &buf[0..16] == b"FUJIFILMCCD-RAW " {
        let off = u32::from_be_bytes(buf[84..88].try_into().ok()?) as usize;
        let len = u32::from_be_bytes(buf[88..92].try_into().ok()?) as usize;
        if let Some(j) = buf.get(off..off + len) {
            if let Ok(img) = image::load_from_memory_with_format(j, image::ImageFormat::Jpeg) {
                return Some((img, j.to_vec()));
            }
        }
    }
    // Previews are almost always near the start; avoid paging in the whole file.
    let prefix = &buf[..buf.len().min(24 << 20)];
    let found = find_largest_jpeg(prefix).filter(|b| b.2 * b.3 >= 1_000_000).or_else(|| find_largest_jpeg(buf));
    if let Some((s, e, _, _)) = found {
        if let Ok(img) = image::load_from_memory_with_format(&buf[s..e], image::ImageFormat::Jpeg) {
            return Some((img, buf[s..e].to_vec()));
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Metadata
// ---------------------------------------------------------------------------

fn fuji_film_mode(v: u16) -> Option<&'static str> {
    Some(match v {
        0x000 => "Provia",
        0x100 => "Studio Portrait",
        0x110 => "Studio Portrait Enh. Sat.",
        0x120 => "Astia",
        0x130 => "Studio Portrait Sharp",
        0x200 | 0x400 => "Velvia",
        0x300 => "Studio Portrait Ex",
        0x500 => "Pro Neg. Std",
        0x501 => "Pro Neg. Hi",
        0x600 => "Classic Chrome",
        0x700 => "Eterna",
        0x800 => "Classic Neg.",
        0x900 => "Eterna Bleach Bypass",
        0xa00 => "Nostalgic Neg.",
        0xb00 => "Reala Ace",
        _ => return None,
    })
}

fn fuji_mono_mode(v: u16) -> Option<&'static str> {
    Some(match v {
        0x300 => "Monochrom",
        0x301 => "Monochrom + R",
        0x302 => "Monochrom + Ye",
        0x303 => "Monochrom + G",
        0x310 => "Sepia",
        0x500 => "Acros",
        0x501 => "Acros + R",
        0x502 => "Acros + Ye",
        0x503 => "Acros + G",
        _ => return None,
    })
}

/// Read numeric values of a Fujifilm MakerNote IFD (offsets relative to the MakerNote start).
fn fuji_tags(mn: &[u8]) -> Option<std::collections::HashMap<u16, Vec<i64>>> {
    if mn.len() < 14 || &mn[0..8] != b"FUJIFILM" {
        return None;
    }
    let le16 = |p: usize| -> Option<u16> { Some(u16::from_le_bytes(mn.get(p..p + 2)?.try_into().ok()?)) };
    let le32 = |p: usize| -> Option<u32> { Some(u32::from_le_bytes(mn.get(p..p + 4)?.try_into().ok()?)) };
    let ifd = le32(8)? as usize;
    let n = le16(ifd)? as usize;
    let mut out = std::collections::HashMap::new();
    for i in 0..n.min(500) {
        let e = ifd + 2 + i * 12;
        let (Some(tag), Some(ty), Some(count)) = (le16(e), le16(e + 2), le32(e + 4)) else { break };
        let size = match ty {
            1 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 => 4,
            _ => continue,
        };
        let count = (count as usize).min(16);
        let total = size * count;
        let base = if total <= 4 { e + 8 } else { le32(e + 8)? as usize };
        let mut vals = Vec::with_capacity(count);
        for k in 0..count {
            let p = base + k * size;
            let v = match ty {
                1 | 7 => *mn.get(p)? as i64,
                6 => *mn.get(p)? as i8 as i64,
                3 => le16(p)? as i64,
                8 => le16(p)? as i16 as i64,
                4 => le32(p)? as i64,
                9 => le32(p)? as i32 as i64,
                _ => 0,
            };
            vals.push(v);
        }
        out.insert(tag, vals);
    }
    Some(out)
}

fn signed(v: f64) -> String {
    if v == 0.0 {
        "0".into()
    } else if v.fract() == 0.0 {
        format!("{:+}", v as i64)
    } else {
        format!("{v:+.1}")
    }
}

/// Film simulation + full "recipe" (JSON) from a Fujifilm MakerNote.
fn parse_fuji_makernote(mn: &[u8]) -> Option<(Option<String>, String)> {
    let t = fuji_tags(mn)?;
    let g = |tag: u16| t.get(&tag).and_then(|v| v.first().copied());
    let mut r: Vec<(&str, String)> = Vec::new();

    let mono = g(0x1003).and_then(|v| fuji_mono_mode(v as u16));
    let film = mono.or_else(|| g(0x1401).and_then(|v| fuji_film_mode(v as u16))).map(|s| s.to_string());
    if let Some(f) = &film {
        r.push(("Filmsimulation", f.clone()));
    }
    let level = |v: i64| match v {
        0 => "Aus",
        32 => "Schwach",
        64 => "Stark",
        _ => "?",
    };
    let grain = g(0x1047).unwrap_or(0);
    let grain_size = g(0x104c).unwrap_or(0);
    if t.contains_key(&0x1047) {
        let size = match grain_size {
            16 => ", Klein",
            32 => ", Groß",
            _ => "",
        };
        r.push(("Körnung", format!("{}{}", level(grain), if grain > 0 { size } else { "" })));
    }
    if let Some(v) = g(0x1048) {
        r.push(("Color Chrome", level(v).into()));
    }
    if let Some(v) = g(0x104e) {
        r.push(("Color Chrome FX Blau", level(v).into()));
    }
    if let Some(v) = g(0x1002) {
        let wb = match v {
            0x0 => "Auto".to_string(),
            0x1 => "Auto (Weißpriorität)".into(),
            0x2 => "Auto (Ambiente)".into(),
            0x100 => "Tageslicht".into(),
            0x200 => "Bewölkt".into(),
            0x300..=0x304 => "Leuchtstoff".into(),
            0x400 => "Glühlampe".into(),
            0x500 => "Blitz".into(),
            0x600 => "Unterwasser".into(),
            0xf00..=0xf0f => "Benutzerdefiniert".into(),
            0xff0 => g(0x1005).map(|k| format!("{k} K")).unwrap_or_else(|| "Kelvin".into()),
            _ => format!("0x{v:x}"),
        };
        r.push(("Weißabgleich", wb));
    }
    if let Some(v) = t.get(&0x100a) {
        if v.len() >= 2 && (v[0] != 0 || v[1] != 0) {
            r.push(("WA-Verschiebung", format!("R{} B{}", signed(v[0] as f64 / 20.0), signed(v[1] as f64 / 20.0))));
        }
    }
    if mono.is_none() {
        if let Some(v) = g(0x1003) {
            let c = match v {
                0x0 => Some(0.0),
                0x80 => Some(1.0),
                0x100 => Some(2.0),
                0xc0 => Some(3.0),
                0xe0 => Some(4.0),
                0x180 => Some(-1.0),
                0x400 => Some(-2.0),
                0x4c0 => Some(-3.0),
                0x4e0 => Some(-4.0),
                _ => None,
            };
            if let Some(c) = c {
                r.push(("Farbe", signed(c)));
            }
        }
    } else {
        if let Some(v) = g(0x1049) {
            r.push(("Mono warm/kalt", signed(v as f64)));
        }
        if let Some(v) = g(0x104b) {
            r.push(("Mono Magenta/Grün", signed(v as f64)));
        }
    }
    if let Some(v) = g(0x1041) {
        r.push(("Lichter", signed(-(v as f64) / 16.0)));
    }
    if let Some(v) = g(0x1040) {
        r.push(("Tiefen", signed(-(v as f64) / 16.0)));
    }
    if let Some(v) = g(0x1001) {
        let s = match v {
            0x0 => Some(-4.0),
            0x1 => Some(-3.0),
            0x2 => Some(-2.0),
            0x82 => Some(-1.0),
            0x3 => Some(0.0),
            0x84 => Some(1.0),
            0x4 => Some(2.0),
            0x5 => Some(3.0),
            0x6 => Some(4.0),
            _ => None,
        };
        if let Some(s) = s {
            r.push(("Schärfe", signed(s)));
        }
    }
    if let Some(v) = g(0x100e) {
        let s = match v {
            0x0 => Some(0.0),
            0x180 => Some(1.0),
            0x100 => Some(2.0),
            0x1c0 => Some(3.0),
            0x1e0 => Some(4.0),
            0x280 => Some(-1.0),
            0x200 => Some(-2.0),
            0x2c0 => Some(-3.0),
            0x2e0 => Some(-4.0),
            _ => None,
        };
        if let Some(s) = s {
            r.push(("Rauschreduzierung", signed(s)));
        }
    }
    if let Some(v) = g(0x100f) {
        r.push(("Klarheit", signed(v as f64 / 1000.0)));
    }
    if let Some(v) = g(0x1403) {
        if v > 0 {
            r.push(("Dynamikbereich", format!("DR{v}")));
        }
    }
    if g(0x1443) == Some(1) {
        if let Some(v) = g(0x1445) {
            r.push(("D-Bereich-Priorität", if v == 2 { "Stark".into() } else { "Schwach".into() }));
        }
    }
    let mut obj = serde_json::Map::new();
    for (k, v) in &r {
        obj.insert((*k).to_string(), serde_json::Value::String(v.clone()));
    }
    obj.insert("_grain".into(), serde_json::Value::Bool(grain > 0));
    Some((film, serde_json::Value::Object(obj).to_string()))
}

/// Recipe of a photo: from a JPEG (the file or the RAW's sidecar) or the RAF's embedded JPEG.
pub fn read_recipe(path: &Path, is_raw: bool, sidecar: Option<&str>) -> Option<String> {
    let jpeg_bytes: Vec<u8> = if !is_raw {
        std::fs::read(path).ok()?
    } else if let Some(s) = sidecar.filter(|s| Path::new(s).exists()) {
        std::fs::read(s).ok()?
    } else {
        let src = RawSource::new(path).ok()?;
        let buf = src.buf();
        if buf.len() > 100 && &buf[0..16] == b"FUJIFILMCCD-RAW " {
            let off = u32::from_be_bytes(buf[84..88].try_into().ok()?) as usize;
            let len = u32::from_be_bytes(buf[88..92].try_into().ok()?) as usize;
            buf.get(off..off + len)?.to_vec()
        } else {
            return None;
        }
    };
    exif_from_container(&jpeg_bytes).and_then(|m| m.recipe)
}

fn exif_date(s: &str) -> Option<String> {
    // "YYYY:MM:DD HH:MM:SS" -> "YYYY-MM-DDTHH:MM:SS"
    let s = s.trim().trim_matches('\0');
    if s.len() < 19 {
        return None;
    }
    let b = s.as_bytes();
    if !b[0].is_ascii_digit() || s.starts_with("0000") {
        return None;
    }
    Some(format!("{}-{}-{}T{}", &s[0..4], &s[5..7], &s[8..10], &s[11..19]))
}

fn fmt_shutter(n: f64, d: f64) -> Option<String> {
    if d == 0.0 || n == 0.0 {
        return None;
    }
    let v = n / d;
    if v >= 0.3 {
        Some(format!("{}s", (v * 10.0).round() / 10.0))
    } else {
        Some(format!("1/{}", (1.0 / v).round()))
    }
}

/// Read EXIF from a JPEG/TIFF container via kamadak-exif (also used on RAF's embedded JPEG).
pub fn exif_from_container(bytes: &[u8]) -> Option<PhotoMeta> {
    use exif::{In, Tag, Value};
    let ex = exif::Reader::new().read_from_container(&mut Cursor::new(bytes)).ok()?;
    let mut m = PhotoMeta { orientation: 1, ..Default::default() };
    let s = |t: Tag| ex.get_field(t, In::PRIMARY).map(|f| f.display_value().to_string().trim_matches('"').trim().to_string());
    m.make = s(Tag::Make);
    m.model = s(Tag::Model);
    m.lens = s(Tag::LensModel);
    if let Some(f) = ex.get_field(Tag::DateTimeOriginal, In::PRIMARY) {
        if let Value::Ascii(ref v) = f.value {
            if let Some(first) = v.first() {
                m.capture_time = exif_date(&String::from_utf8_lossy(first));
            }
        }
    }
    if let Some(f) = ex.get_field(Tag::Orientation, In::PRIMARY) {
        m.orientation = f.value.get_uint(0).unwrap_or(1) as u16;
    }
    if let Some(f) = ex.get_field(Tag::PhotographicSensitivity, In::PRIMARY) {
        m.iso = f.value.get_uint(0).map(|v| v as i64);
    }
    if let Some(f) = ex.get_field(Tag::ExposureTime, In::PRIMARY) {
        if let Value::Rational(ref v) = f.value {
            if let Some(r) = v.first() {
                m.shutter = fmt_shutter(r.num as f64, r.denom as f64);
            }
        }
    }
    if let Some(f) = ex.get_field(Tag::FNumber, In::PRIMARY) {
        if let Value::Rational(ref v) = f.value {
            m.aperture = v.first().map(|r| r.to_f64());
        }
    }
    if let Some(f) = ex.get_field(Tag::FocalLength, In::PRIMARY) {
        if let Value::Rational(ref v) = f.value {
            m.focal = v.first().map(|r| r.to_f64());
        }
    }
    if let Some(f) = ex.get_field(Tag::MakerNote, In::PRIMARY) {
        if let Value::Undefined(ref v, _) = f.value {
            if let Some((film, recipe)) = parse_fuji_makernote(v) {
                m.film_sim = film;
                m.recipe = Some(recipe);
            }
        }
    }
    Some(m)
}

pub fn raw_meta(src: &RawSource) -> Option<PhotoMeta> {
    if let Some(l) = crate::headerless::detect_bytes(src.buf()) {
        return Some(headerless_meta(l));
    }
    let decoder = rawler::get_decoder(src).ok()?;
    let md = decoder.raw_metadata(src, &RawDecodeParams::default()).ok()?;
    let e = &md.exif;
    let mut m = PhotoMeta { orientation: e.orientation.unwrap_or(1), ..Default::default() };
    m.make = Some(md.make.clone()).filter(|s| !s.is_empty());
    m.model = Some(md.model.clone()).filter(|s| !s.is_empty());
    m.lens = md
        .lens
        .as_ref()
        .map(|l| format!("{} {}", l.lens_make, l.lens_model).trim().to_string())
        .or_else(|| e.lens_model.clone())
        .filter(|s| !s.is_empty());
    m.capture_time = e.date_time_original.as_deref().or(e.create_date.as_deref()).and_then(exif_date);
    m.iso = e.iso_speed_ratings.map(|v| v as i64).or(e.iso_speed.map(|v| v as i64));
    m.shutter = e.exposure_time.and_then(|r| fmt_shutter(r.n as f64, r.d as f64));
    m.aperture = e.fnumber.filter(|r| r.d != 0).map(|r| r.n as f64 / r.d as f64);
    m.focal = e.focal_length.filter(|r| r.d != 0).map(|r| r.n as f64 / r.d as f64);
    Some(m)
}

// ---------------------------------------------------------------------------
// Orientation + scaling
// ---------------------------------------------------------------------------

pub fn apply_orientation(img: DynamicImage, o: u16) -> DynamicImage {
    match o {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

fn downscale(img: &DynamicImage, max: u32) -> DynamicImage {
    let (w, h) = img.dimensions();
    if w.max(h) <= max {
        return img.clone();
    }
    // two-step: fast box reduce, then a good filter for the last step
    let mut cur = img.clone();
    while cur.width().max(cur.height()) > max * 3 {
        cur = cur.thumbnail(cur.width() / 2, cur.height() / 2);
    }
    cur.resize(max, max, image::imageops::FilterType::CatmullRom)
}

pub fn save_jpeg(img: &DynamicImage, path: &Path, quality: u8) -> Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let rgb = img.to_rgb8();
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    let tmp = path.with_extension(format!("{nanos}.tmp"));
    {
        let f = std::fs::File::create(&tmp)?;
        let mut w = std::io::BufWriter::new(f);
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut w, quality);
        enc.encode_image(&rgb)?;
    }
    if std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(())
}

/// Decode any supported non-RAW image from memory (JPEG, PNG, TIFF, and HEIF/HIF).
pub fn load_image_bytes(bytes: &[u8]) -> Result<DynamicImage> {
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        if let Ok(img) = heif::decode(bytes) {
            return Ok(img);
        }
    }
    match image::load_from_memory(bytes) {
        Ok(img) => Ok(img),
        Err(e) => heif::decode(bytes).map_err(|he| anyhow!("Bild konnte nicht dekodiert werden: {e}; HEIF: {he}")),
    }
}

fn headerless_meta(l: &crate::headerless::Layout) -> PhotoMeta {
    PhotoMeta {
        orientation: 1,
        make: Some(l.make.to_string()),
        model: Some(l.model.to_string()),
        width: Some(l.width as i64),
        height: Some(l.height as i64),
        ..Default::default()
    }
}

/// Load a "display" image for a file: embedded preview for RAWs, the image itself otherwise.
/// Returned image is already upright.
pub fn load_display_image(path: &Path, is_raw: bool) -> Result<(DynamicImage, PhotoMeta)> {
    if let Some(l) = crate::headerless::detect(path) {
        // no embedded preview: develop the sensor data with default settings
        let d = crate::develop::decode(path, true, Some(1))?;
        let xf = crate::develop::DisplayXform::new(&d.info, &d.full);
        let img = xf.render(&d.full, d.info.full_width, d.info.full_height, PREVIEW_SIZE as usize);
        return Ok((DynamicImage::ImageRgb8(img), headerless_meta(l)));
    }
    if is_raw {
        let src = RawSource::new(path)?;
        let mut meta = raw_meta(&src).unwrap_or(PhotoMeta { orientation: 1, ..Default::default() });
        let (img, jpeg) = match raw_embedded_preview(&src) {
            Some(x) => x,
            None => {
                let decoder = rawler::get_decoder(&src)?;
                let img = decoder
                    .preview_image(&src, &RawDecodeParams::default())?
                    .or(decoder.thumbnail_image(&src, &RawDecodeParams::default())?)
                    .ok_or_else(|| anyhow!("Kein Vorschaubild gefunden"))?;
                (img, Vec::new())
            }
        };
        // Fuji film simulation + missing fields from the embedded JPEG's EXIF
        if !jpeg.is_empty() {
            if let Some(je) = exif_from_container(&jpeg) {
                if meta.film_sim.is_none() {
                    meta.film_sim = je.film_sim;
                }
                if meta.recipe.is_none() {
                    meta.recipe = je.recipe;
                }
                if meta.capture_time.is_none() {
                    meta.capture_time = je.capture_time;
                }
                if meta.lens.is_none() {
                    meta.lens = je.lens;
                }
            }
        }
        let img = apply_orientation(img, meta.orientation);
        Ok((img, meta))
    } else {
        let bytes = std::fs::read(path)?;
        let meta = exif_from_container(&bytes).unwrap_or(PhotoMeta { orientation: 1, ..Default::default() });
        let img = load_image_bytes(&bytes)?;
        let img = apply_orientation(img, meta.orientation);
        Ok((img, meta))
    }
}

/// Generate thumbnail + preview cache files. Returns metadata.
pub fn generate(path: &Path, is_raw: bool, thumb: &Path, preview: &Path) -> Result<PhotoMeta> {
    let (img, mut meta) = load_display_image(path, is_raw)?;
    let (w, h) = img.dimensions();
    if meta.width.is_none() {
        meta.width = Some(w as i64);
        meta.height = Some(h as i64);
    }
    let p = downscale(&img, PREVIEW_SIZE);
    save_jpeg(&p, preview, 85)?;
    let t = downscale(&p, THUMB_SIZE);
    save_jpeg(&t, thumb, 82)?;
    Ok(meta)
}

/// Generate only the loupe preview (used when the cache was cleared).
pub fn generate_preview(path: &Path, is_raw: bool, preview: &Path) -> Result<()> {
    let (img, _) = load_display_image(path, is_raw)?;
    let p = downscale(&img, PREVIEW_SIZE);
    save_jpeg(&p, preview, 85)
}

pub fn save_thumb_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(path, bytes)?;
    Ok(())
}
