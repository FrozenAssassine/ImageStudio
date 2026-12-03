//! Export: the frontend renders the final image with the same GPU pipeline used for
//! the preview and hands us RGBA8 pixels; we resize, encode and attach EXIF.

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use image::{DynamicImage, RgbaImage};
use serde::Deserialize;

use crate::catalog::PhotoRow;

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExportOptions {
    pub folder: String,
    /// "jpeg" | "png" | "tiff"
    pub format: String,
    pub quality: u8,
    /// 0 = original size
    pub long_edge: u32,
    /// file name without extension
    pub name: String,
    pub overwrite: bool,
}

pub fn unique_path(folder: &Path, name: &str, ext: &str, overwrite: bool) -> PathBuf {
    let p = folder.join(format!("{name}.{ext}"));
    if overwrite || !p.exists() {
        return p;
    }
    for i in 2..10_000 {
        let p = folder.join(format!("{name}-{i}.{ext}"));
        if !p.exists() {
            return p;
        }
    }
    p
}

pub fn write(opts: &ExportOptions, photo: &PhotoRow, w: u32, h: u32, rgba: Vec<u8>) -> Result<PathBuf> {
    let Some(img) = RgbaImage::from_raw(w, h, rgba) else { bail!("Ungültige Pixeldaten") };
    let mut img = DynamicImage::ImageRgba8(img);
    if opts.long_edge > 0 && w.max(h) > opts.long_edge {
        img = img.resize(opts.long_edge, opts.long_edge, image::imageops::FilterType::Lanczos3);
    }
    let folder = PathBuf::from(&opts.folder);
    std::fs::create_dir_all(&folder)?;
    let (ext, fmt) = match opts.format.as_str() {
        "png" => ("png", image::ImageFormat::Png),
        "tiff" => ("tif", image::ImageFormat::Tiff),
        _ => ("jpg", image::ImageFormat::Jpeg),
    };
    let path = unique_path(&folder, &opts.name, ext, opts.overwrite);
    if fmt == image::ImageFormat::Jpeg {
        let rgb = img.to_rgb8();
        let mut buf = Vec::with_capacity((rgb.width() * rgb.height()) as usize / 3);
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, opts.quality.clamp(10, 100));
        enc.encode_image(&rgb)?;
        let exif = build_exif(photo, rgb.width(), rgb.height());
        let out = insert_app1(&buf, &exif);
        std::fs::write(&path, out)?;
    } else {
        img.to_rgb8().save_with_format(&path, fmt)?;
    }
    Ok(path)
}

fn insert_app1(jpeg: &[u8], tiff: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(jpeg.len() + tiff.len() + 16);
    out.extend_from_slice(&jpeg[..2]); // SOI
    let len = (tiff.len() + 8) as u16;
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(b"Exif\0\0");
    out.extend_from_slice(tiff);
    out.extend_from_slice(&jpeg[2..]);
    out
}

// --- minimal little-endian TIFF/EXIF writer --------------------------------

enum Val {
    Ascii(String),
    Short(u16),
    Long(u32),
    Rational(u32, u32),
}

fn parse_shutter(s: &str) -> Option<(u32, u32)> {
    let s = s.trim_end_matches('s');
    if let Some(d) = s.strip_prefix("1/") {
        return d.parse::<f64>().ok().map(|d| (1, d.round() as u32));
    }
    s.parse::<f64>().ok().map(|v| ((v * 10.0).round() as u32, 10))
}

fn build_exif(p: &PhotoRow, w: u32, h: u32) -> Vec<u8> {
    let mut ifd0: Vec<(u16, Val)> = Vec::new();
    if let Some(m) = &p.make {
        ifd0.push((0x010F, Val::Ascii(m.clone())));
    }
    if let Some(m) = &p.model {
        ifd0.push((0x0110, Val::Ascii(m.clone())));
    }
    ifd0.push((0x0112, Val::Short(1)));
    ifd0.push((0x0131, Val::Ascii("ImageStudio".into())));
    let dt = p.capture_time.as_ref().map(|t| t.replace('-', ":").replace('T', " "));
    if let Some(d) = &dt {
        ifd0.push((0x0132, Val::Ascii(d.clone())));
    }
    let mut exif: Vec<(u16, Val)> = Vec::new();
    if let Some((n, d)) = p.shutter.as_deref().and_then(parse_shutter) {
        exif.push((0x829A, Val::Rational(n, d)));
    }
    if let Some(f) = p.aperture {
        exif.push((0x829D, Val::Rational((f * 10.0).round() as u32, 10)));
    }
    if let Some(i) = p.iso {
        exif.push((0x8827, Val::Short(i.min(65535) as u16)));
    }
    if let Some(d) = &dt {
        exif.push((0x9003, Val::Ascii(d.clone())));
    }
    if let Some(f) = p.focal {
        exif.push((0x920A, Val::Rational((f * 10.0).round() as u32, 10)));
    }
    exif.push((0xA002, Val::Long(w)));
    exif.push((0xA003, Val::Long(h)));
    if let Some(l) = &p.lens {
        exif.push((0xA434, Val::Ascii(l.clone())));
    }
    ifd0.push((0x8769, Val::Long(0))); // patched below
    ifd0.sort_by_key(|e| e.0);
    exif.sort_by_key(|e| e.0);

    let mut out: Vec<u8> = vec![b'I', b'I', 42, 0, 8, 0, 0, 0];
    let ifd0_size = 2 + ifd0.len() * 12 + 4;
    let exif_off = 8 + ifd0_size + data_size(&ifd0);
    for e in ifd0.iter_mut() {
        if e.0 == 0x8769 {
            e.1 = Val::Long(exif_off as u32);
        }
    }
    write_ifd(&mut out, &ifd0, 8);
    write_ifd(&mut out, &exif, exif_off);
    out
}

fn val_bytes(v: &Val) -> (u16, u32, Vec<u8>) {
    match v {
        Val::Ascii(s) => {
            let mut b: Vec<u8> = s.bytes().filter(|c| c.is_ascii()).collect();
            b.push(0);
            (2, b.len() as u32, b)
        }
        Val::Short(x) => (3, 1, x.to_le_bytes().to_vec()),
        Val::Long(x) => (4, 1, x.to_le_bytes().to_vec()),
        Val::Rational(n, d) => {
            let mut b = n.to_le_bytes().to_vec();
            b.extend_from_slice(&d.to_le_bytes());
            (5, 1, b)
        }
    }
}

fn data_size(entries: &[(u16, Val)]) -> usize {
    entries
        .iter()
        .map(|(_, v)| {
            let n = val_bytes(v).2.len();
            if n > 4 { n + (n & 1) } else { 0 }
        })
        .sum()
}

fn write_ifd(out: &mut Vec<u8>, entries: &[(u16, Val)], start: usize) {
    debug_assert_eq!(out.len(), start);
    let mut data_off = start + 2 + entries.len() * 12 + 4;
    let mut data: Vec<u8> = Vec::new();
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (tag, v) in entries {
        let (ty, count, bytes) = val_bytes(v);
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&ty.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        if bytes.len() <= 4 {
            let mut b = bytes.clone();
            b.resize(4, 0);
            out.extend_from_slice(&b);
        } else {
            out.extend_from_slice(&(data_off as u32).to_le_bytes());
            data.extend_from_slice(&bytes);
            if bytes.len() & 1 == 1 {
                data.push(0);
            }
            data_off += bytes.len() + (bytes.len() & 1);
        }
    }
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&data);
}
