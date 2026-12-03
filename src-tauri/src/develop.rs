//! Full-quality decode for the Develop module.
//!
//! RAW files are decoded to *camera-space linear RGB* (black/white scaled, demosaiced,
//! not white balanced). The GPU shader applies white balance + the camera matrix, which
//! keeps temperature/tint changes physically correct and instant.
//! Other images are decoded to linear sRGB with an sRGB->Rec.2020 matrix.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use anyhow::{anyhow, bail, Result};
use half::f16;
use parking_lot::Mutex;
use rawler::decoders::RawDecodeParams;
use rawler::imgop::matrix::{multiply, normalize, pseudo_inverse};
use rawler::imgop::sensor::bayer::ppg::PPGDemosaic;
use rawler::imgop::sensor::xtrans::markesteijn::XTransMarkesteijnDemosaic;
use rawler::imgop::sensor::{Demosaic, SensorType};
use rawler::imgop::xyz::Illuminant;
use rawler::pixarray::{Color2D, PixF32};
use rawler::rawimage::RawPhotometricInterpretation;
use rawler::rawsource::RawSource;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

pub const REC2020_TO_XYZ: [[f32; 3]; 3] = [
    [0.636_958, 0.144_616_9, 0.168_881],
    [0.262_700_2, 0.677_998_1, 0.059_301_7],
    [0.0, 0.028_072_7, 1.060_985_1],
];
pub const SRGB_TO_REC2020: [[f32; 3]; 3] = [
    [0.627_404, 0.329_282, 0.043_313_6],
    [0.069_097, 0.919_540, 0.011_361_2],
    [0.016_391_6, 0.088_013_2, 0.895_595],
];
const XYZ_TO_SRGB: [[f32; 3]; 3] = [
    [3.240_454_2, -1.537_138_5, -0.498_531_4],
    [-0.969_266, 1.876_010_8, 0.041_556],
    [0.055_643_4, -0.204_025_9, 1.057_225_2],
];

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DevelopInfo {
    pub width: usize,
    pub height: usize,
    pub full_width: usize,
    pub full_height: usize,
    pub is_raw: bool,
    /// camera RGB (white balanced) -> linear Rec.2020, row-major
    pub cam_to_rgb: [f32; 9],
    /// XYZ (D65) -> camera RGB, row-major (for Kelvin/tint computations)
    pub xyz_to_cam: [f32; 9],
    /// As-shot white balance multipliers (G = 1)
    pub as_shot_wb: [f32; 3],
    pub decode_ms: u64,
}

pub struct Decoded {
    pub info: DevelopInfo,
    /// full resolution RGB f16 bits (camera space, oriented)
    pub full: Arc<Vec<u16>>,
    pub proxy: Mutex<Option<(String, Arc<(usize, usize, Vec<u16>)>)>>,
    /// full-res buffer with the recipe (AI denoise + retouch patches) applied
    pub composed: Mutex<Option<(String, Arc<Vec<u16>>)>>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
pub struct DenoiseRef {
    pub key: String,
    pub amount: f32,
}

/// Pixel operations applied on the CPU before the GPU pipeline.
#[derive(Deserialize, Serialize, Clone, Debug, Default)]
pub struct Recipe {
    pub denoise: Option<DenoiseRef>,
    pub patches: Vec<String>,
}

impl Recipe {
    pub fn key(&self) -> String {
        if self.denoise.is_none() && self.patches.is_empty() {
            return String::new();
        }
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// Folder with AI artefacts (masks, denoise buffers, patches) of a photo.
pub fn ai_dir(lib_root: &Path, photo: i64) -> std::path::PathBuf {
    lib_root.join("ai").join(format!("{photo:07}"))
}

/// Apply denoise + patches to the full image (cached per recipe).
pub fn composed(d: &Decoded, lib_root: &Path, photo: i64, r: &Recipe) -> Result<Arc<Vec<u16>>> {
    let key = r.key();
    if key.is_empty() {
        return Ok(d.full.clone());
    }
    if let Some((k, v)) = d.composed.lock().as_ref() {
        if *k == key {
            return Ok(v.clone());
        }
    }
    let dir = ai_dir(lib_root, photo);
    let mut out: Vec<u16> = (*d.full).clone();
    if let Some(dn) = &r.denoise {
        let bytes = std::fs::read(dir.join(format!("{}.f16", dn.key)))?;
        if bytes.len() == out.len() * 2 {
            let a = dn.amount.clamp(0.0, 1.0);
            out.par_iter_mut().enumerate().for_each(|(i, v)| {
                let den = f16::from_bits(u16::from_le_bytes([bytes[i * 2], bytes[i * 2 + 1]])).to_f32();
                let o = f16::from_bits(*v).to_f32();
                *v = f16::from_f32(o + (den - o) * a).to_bits();
            });
        }
    }
    for pk in &r.patches {
        match std::fs::read(dir.join(format!("{pk}.patch"))) {
            Ok(b) => apply_patch(&mut out, d.info.full_width, d.info.full_height, &b),
            Err(e) => eprintln!("patch {pk}: {e}"),
        }
    }
    let arc = Arc::new(out);
    *d.composed.lock() = Some((key, arc.clone()));
    Ok(arc)
}

/// Patch file: "ISPT" x y w h (u32 LE), then w*h*3 f16 RGB, then w*h u8 alpha.
pub fn write_patch(path: &Path, x: usize, y: usize, w: usize, h: usize, rgb: &[u16], alpha: &[u8]) -> Result<()> {
    let mut b = Vec::with_capacity(20 + rgb.len() * 2 + alpha.len());
    b.extend_from_slice(b"ISPT");
    for v in [x, y, w, h] {
        b.extend_from_slice(&(v as u32).to_le_bytes());
    }
    for v in rgb {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(alpha);
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(path, b)?;
    Ok(())
}

pub fn apply_patch_pub(out: &mut [u16], fw: usize, fh: usize, b: &[u8]) {
    apply_patch(out, fw, fh, b)
}

fn apply_patch(out: &mut [u16], fw: usize, fh: usize, b: &[u8]) {
    if b.len() < 20 || &b[0..4] != b"ISPT" {
        return;
    }
    let rd = |i: usize| u32::from_le_bytes(b[4 + i * 4..8 + i * 4].try_into().unwrap()) as usize;
    let (x, y, w, h) = (rd(0), rd(1), rd(2), rd(3));
    if b.len() != 20 + w * h * 7 || x + w > fw || y + h > fh {
        return;
    }
    let rgb = &b[20..20 + w * h * 6];
    let alpha = &b[20 + w * h * 6..];
    for row in 0..h {
        for col in 0..w {
            let a = alpha[row * w + col] as f32 / 255.0;
            if a <= 0.0 {
                continue;
            }
            let di = ((y + row) * fw + x + col) * 3;
            let si = (row * w + col) * 3;
            for c in 0..3 {
                let pv = f16::from_bits(u16::from_le_bytes([rgb[(si + c) * 2], rgb[(si + c) * 2 + 1]])).to_f32();
                let ov = f16::from_bits(out[di + c]).to_f32();
                out[di + c] = f16::from_f32(ov + (pv - ov) * a).to_bits();
            }
        }
    }
}

type Slot = Arc<OnceLock<Result<Arc<Decoded>, String>>>;

#[derive(Default)]
pub struct DevCache {
    slots: Mutex<Vec<(i64, Slot)>>,
}

const CACHE_SIZE: usize = 3;

impl DevCache {
    pub fn get(&self, id: i64, path: &Path, is_raw: bool, orientation: Option<u16>) -> Result<Arc<Decoded>> {
        let slot = {
            let mut s = self.slots.lock();
            if let Some(pos) = s.iter().position(|(i, _)| *i == id) {
                let e = s.remove(pos);
                s.push(e.clone());
                e.1
            } else {
                let slot: Slot = Arc::new(OnceLock::new());
                s.push((id, slot.clone()));
                while s.len() > CACHE_SIZE {
                    s.remove(0);
                }
                slot
            }
        };
        let r = slot.get_or_init(|| decode(path, is_raw, orientation).map(Arc::new).map_err(|e| format!("{e:#}")));
        match r {
            Ok(d) => Ok(d.clone()),
            Err(e) => {
                let e = e.clone();
                self.slots.lock().retain(|(i, _)| *i != id);
                Err(anyhow!(e))
            }
        }
    }

    pub fn invalidate(&self) {
        self.slots.lock().clear();
    }

    pub fn invalidate_photo(&self, id: i64) {
        self.slots.lock().retain(|(i, _)| *i != id);
    }
}

fn mat9(m: &[[f32; 3]; 3]) -> [f32; 9] {
    [m[0][0], m[0][1], m[0][2], m[1][0], m[1][1], m[1][2], m[2][0], m[2][1], m[2][2]]
}

pub fn decode(path: &Path, is_raw: bool, orientation_override: Option<u16>) -> Result<Decoded> {
    let t0 = std::time::Instant::now();
    let (mut info, w, h, data, orig_orient) = if is_raw { decode_raw(path)? } else { decode_image(path)? };
    let final_orient = orientation_override.unwrap_or(orig_orient);
    let (data, w, h) = orient(data, w, h, final_orient);
    info.full_width = w;
    info.full_height = h;
    info.width = w;
    info.height = h;
    info.decode_ms = t0.elapsed().as_millis() as u64;
    Ok(Decoded { info, full: Arc::new(data), proxy: Mutex::new(None), composed: Mutex::new(None) })
}

type DecodeOut = (DevelopInfo, usize, usize, Vec<u16>, u16);

fn decode_raw(path: &Path) -> Result<DecodeOut> {
    if let Some(l) = crate::headerless::detect(path) {
        return decode_headerless(path, l);
    }
    let src = RawSource::new(path)?;
    let decoder = rawler::get_decoder(&src)?;
    let params = RawDecodeParams::default();
    let mut raw = decoder.raw_image(&src, &params, false)?;
    let orientation = decoder
        .raw_metadata(&src, &params)
        .ok()
        .and_then(|m| m.exif.orientation)
        .unwrap_or_else(|| raw.orientation.to_u16());
    raw.apply_scaling()?;
    let (rw, rh) = (raw.width, raw.height);

    let mut rgb: Color2D<f32, 3> = match (&raw.photometric, raw.cpp) {
        (RawPhotometricInterpretation::Cfa(cfg), 1) => {
            let pixels = PixF32::new_with(raw.data.as_f32().into_owned(), rw, rh);
            let roi = raw.active_area.unwrap_or(pixels.rect());
            if !cfg.cfa.is_rgb() {
                bail!("Sensor-Layout nicht unterstützt (kein RGB-CFA)");
            }
            match cfg.sensor {
                SensorType::Xtrans => XTransMarkesteijnDemosaic::new_pass_1().demosaic(&pixels, &cfg.cfa, &cfg.colors, roi),
                _ => PPGDemosaic::new().demosaic(&pixels, &cfg.cfa, &cfg.colors, roi),
            }
        }
        (_, 3) => {
            let d = raw.data.as_f32();
            Color2D::new_with(d.chunks_exact(3).map(|x| [x[0], x[1], x[2]]).collect(), rw, rh)
        }
        _ => bail!("Nicht unterstütztes RAW-Format"),
    };

    // default crop (relative to the active area we already cropped to)
    if let Some(crop) = raw.crop_area {
        let (ox, oy) = raw.active_area.map(|a| (a.p.x, a.p.y)).unwrap_or((0, 0));
        if crop.p.x >= ox && crop.p.y >= oy {
            let mut c = crop;
            c.p.x -= ox;
            c.p.y -= oy;
            if c.p.x + c.d.w <= rgb.width && c.p.y + c.d.h <= rgb.height && (c.d.w != rgb.width || c.d.h != rgb.height) {
                rgb = rgb.crop(c);
            }
        }
    }

    // colour matrix (prefer D65)
    let (illu, m) = raw
        .color_matrix_find_first([
            Illuminant::D65,
            Illuminant::D55,
            Illuminant::Daylight,
            Illuminant::D50,
            Illuminant::D75,
            Illuminant::Flash,
            Illuminant::A,
        ])
        .ok_or_else(|| anyhow!("Keine Farbmatrix für diese Kamera"))?;
    if m.len() < 9 {
        bail!("Ungültige Farbmatrix");
    }
    let mut xyz2cam = [[m[0], m[1], m[2]], [m[3], m[4], m[5]], [m[6], m[7], m[8]]];
    if illu != Illuminant::D65 {
        xyz2cam = rawler::imgop::chromatic_adaption::adapt_bradford(&illu, &Illuminant::D65, &xyz2cam);
    }
    let mut wb = raw.wb_coeffs;
    if wb[0].is_nan() || wb[1] <= 0.0 {
        wb = raw.neutralwb();
    }
    let as_shot = [wb[0] / wb[1], 1.0, wb[2] / wb[1]];
    Ok(finish_raw(rgb, xyz2cam, as_shot, orientation))
}

/// Headerless sensor dumps (see `headerless.rs`): no metadata, so WB is estimated (grey world).
fn decode_headerless(path: &Path, l: &crate::headerless::Layout) -> Result<DecodeOut> {
    let data = crate::headerless::load(path, l)?;
    let (w, h) = (l.width, l.height);
    // grey-world estimate per CFA site, ignoring near-black and clipped samples
    let cfa = rawler::cfa::CFA::new(l.cfa);
    let mut sum = [0f64; 3];
    let mut n = [0u64; 3];
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            let q: [f32; 4] = [data[y * w + x], data[y * w + x + 1], data[(y + 1) * w + x], data[(y + 1) * w + x + 1]];
            if q.iter().any(|v| *v > 0.95) || q.iter().all(|v| *v < 0.01) {
                continue;
            }
            for (i, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                let c = cfa.color_at(y + dy, x + dx).min(2);
                sum[c] += q[i] as f64;
                n[c] += 1;
            }
        }
    }
    let mean = |c: usize| if n[c] > 0 { sum[c] / n[c] as f64 } else { 0.0 };
    let (r, g, b) = (mean(0), mean(1), mean(2));
    let as_shot = if r > 0.0 && b > 0.0 && g > 0.0 { [(g / r) as f32, 1.0, (g / b) as f32] } else { [2.0, 1.0, 1.5] };

    let pixels = PixF32::new_with(data, w, h);
    let roi = pixels.rect();
    let rgb = PPGDemosaic::new().demosaic(&pixels, &cfa, &rawler::cfa::PlaneColor::default(), roi);
    let m = &l.xyz_to_cam;
    let xyz2cam = [[m[0], m[1], m[2]], [m[3], m[4], m[5]], [m[6], m[7], m[8]]];
    Ok(finish_raw(rgb, xyz2cam, as_shot, 1))
}

fn finish_raw(rgb: Color2D<f32, 3>, xyz2cam: [[f32; 3]; 3], as_shot: [f32; 3], orientation: u16) -> DecodeOut {
    let rgb2cam = normalize(multiply(&xyz2cam, &REC2020_TO_XYZ));
    let cam2rgb: [[f32; 3]; 3] = pseudo_inverse(rgb2cam);
    let (w, h) = (rgb.width, rgb.height);
    let data: Vec<u16> =
        rgb.data.par_iter().flat_map_iter(|p| p.iter().map(|v| f16::from_f32(*v).to_bits()).collect::<Vec<_>>()).collect();

    let info = DevelopInfo {
        width: w,
        height: h,
        full_width: w,
        full_height: h,
        is_raw: true,
        cam_to_rgb: mat9(&cam2rgb),
        xyz_to_cam: mat9(&xyz2cam),
        as_shot_wb: as_shot,
        decode_ms: 0,
    };
    (info, w, h, data, orientation)
}

fn decode_image(path: &Path) -> Result<DecodeOut> {
    let bytes = std::fs::read(path)?;
    let orientation = crate::preview::exif_from_container(&bytes).map(|m| m.orientation).unwrap_or(1);
    let img = crate::preview::load_image_bytes(&bytes)?;
    let (w, h) = (img.width() as usize, img.height() as usize);
    let lut: Vec<u16> = (0..=255u32)
        .map(|i| {
            let c = i as f32 / 255.0;
            let l = if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
            f16::from_f32(l).to_bits()
        })
        .collect();
    let data: Vec<u16> = match img {
        image::DynamicImage::ImageRgb16(_) | image::DynamicImage::ImageRgba16(_) | image::DynamicImage::ImageLuma16(_) => {
            img.to_rgb32f()
                .into_raw()
                .par_iter()
                .map(|c| {
                    let l = if *c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
                    f16::from_f32(l).to_bits()
                })
                .collect()
        }
        _ => img.to_rgb8().into_raw().par_iter().map(|b| lut[*b as usize]).collect(),
    };
    let info = DevelopInfo {
        width: w,
        height: h,
        full_width: w,
        full_height: h,
        is_raw: false,
        cam_to_rgb: mat9(&SRGB_TO_REC2020),
        xyz_to_cam: mat9(&XYZ_TO_SRGB),
        as_shot_wb: [1.0, 1.0, 1.0],
        decode_ms: 0,
    };
    Ok((info, w, h, data, orientation))
}

/// Apply EXIF orientation to an interleaved RGB buffer.
fn orient(data: Vec<u16>, w: usize, h: usize, o: u16) -> (Vec<u16>, usize, usize) {
    if o <= 1 || o > 8 {
        return (data, w, h);
    }
    let swap = o >= 5;
    let (nw, nh) = if swap { (h, w) } else { (w, h) };
    let mut out = vec![0u16; data.len()];
    out.par_chunks_mut(nw * 3).enumerate().for_each(|(y, row)| {
        for x in 0..nw {
            // destination (x,y) -> source (sx,sy)
            let (sx, sy) = match o {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                8 => (w - 1 - y, x),
                _ => (x, y),
            };
            let s = (sy * w + sx) * 3;
            row[x * 3..x * 3 + 3].copy_from_slice(&data[s..s + 3]);
        }
    });
    (out, nw, nh)
}

/// Box-downscale the (composed) full image so that the long edge is <= max.
pub fn proxy(d: &Decoded, max: usize, src: &Arc<Vec<u16>>, recipe_key: &str) -> Arc<(usize, usize, Vec<u16>)> {
    let ck = format!("{max}|{recipe_key}");
    {
        let p = d.proxy.lock();
        if let Some((m, img)) = p.as_ref() {
            if *m == ck {
                return img.clone();
            }
        }
    }
    let full = src.as_slice();
    let (w, h) = (d.info.full_width, d.info.full_height);
    let k = w.max(h).div_ceil(max).max(1);
    let result = if k == 1 {
        Arc::new((w, h, full.to_vec()))
    } else {
        let (nw, nh) = (w / k, h / k);
        let mut out = vec![0u16; nw * nh * 3];
        let inv = 1.0 / (k * k) as f32;
        out.par_chunks_mut(nw * 3).enumerate().for_each(|(y, row)| {
            for x in 0..nw {
                let mut acc = [0f32; 3];
                for dy in 0..k {
                    let base = ((y * k + dy) * w + x * k) * 3;
                    for dx in 0..k {
                        let i = base + dx * 3;
                        acc[0] += f16::from_bits(full[i]).to_f32();
                        acc[1] += f16::from_bits(full[i + 1]).to_f32();
                        acc[2] += f16::from_bits(full[i + 2]).to_f32();
                    }
                }
                for c in 0..3 {
                    row[x * 3 + c] = f16::from_f32(acc[c] * inv).to_bits();
                }
            }
        });
        Arc::new((nw, nh, out))
    };
    *d.proxy.lock() = Some((ck, result.clone()));
    result
}

pub fn to_bytes(v: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 2);
    for x in v {
        out.extend_from_slice(&x.to_le_bytes());
    }
    out
}

// ---------------------------------------------------------------------------
// Camera space <-> display sRGB (invertible), used by the AI models
// ---------------------------------------------------------------------------

const REC2020_TO_SRGB: [[f32; 3]; 3] = [
    [1.660_491, -0.587_641_1, -0.072_849_9],
    [-0.124_550_5, 1.132_899_9, -0.008_349_4],
    [-0.018_150_8, -0.100_578_9, 1.118_729_7],
];

fn mul3(a: &[[f32; 3]; 3], b: &[[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let mut r = [[0f32; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

fn inv3(m: &[[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let d = if det.abs() < 1e-12 { 1.0 } else { 1.0 / det };
    [
        [(m[1][1] * m[2][2] - m[1][2] * m[2][1]) * d, (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * d, (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * d],
        [(m[1][2] * m[2][0] - m[1][0] * m[2][2]) * d, (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * d, (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * d],
        [(m[1][0] * m[2][1] - m[1][1] * m[2][0]) * d, (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * d, (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * d],
    ]
}

fn enc(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x <= 0.003_130_8 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }
}
fn dec(x: f32) -> f32 {
    if x <= 0.040_45 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}

/// Invertible mapping between camera RGB and display sRGB (0..1) with an exposure gain.
const LOG_A: f32 = 30.0;

#[derive(Clone)]
pub struct DisplayXform {
    pub wb: [f32; 3],
    pub m: [[f32; 3]; 3],
    pub minv: [[f32; 3]; 3],
    pub gain: f32,
}

impl DisplayXform {
    pub fn new(info: &DevelopInfo, data: &[u16]) -> Self {
        let c = &info.cam_to_rgb;
        let cam = [[c[0], c[1], c[2]], [c[3], c[4], c[5]], [c[6], c[7], c[8]]];
        let m = mul3(&REC2020_TO_SRGB, &cam);
        let mn = info.as_shot_wb.iter().cloned().fold(f32::INFINITY, f32::min).max(1e-6);
        let wb = if info.is_raw { info.as_shot_wb.map(|v| v / mn) } else { [1.0; 3] };
        let mut x = Self { wb, m, minv: inv3(&m), gain: 1.0 };
        if info.is_raw {
            // bring the median luminance near mid grey
            let n = data.len() / 3;
            let step = (n / 20_000).max(1);
            let mut ys: Vec<f32> = (0..n)
                .step_by(step)
                .map(|i| {
                    let l = x.to_linear([data[i * 3], data[i * 3 + 1], data[i * 3 + 2]].map(|v| f16::from_bits(v).to_f32()));
                    0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]
                })
                .collect();
            ys.sort_by(|a, b| a.total_cmp(b));
            let med = ys.get(ys.len() / 2).cloned().unwrap_or(0.18).max(1e-4);
            x.gain = (0.16 / med).clamp(1.0, 16.0);
        }
        x
    }

    /// camera -> linear sRGB (before gain)
    fn to_linear(&self, c: [f32; 3]) -> [f32; 3] {
        let v = [(c[0] * self.wb[0]).min(1.0), (c[1] * self.wb[1]).min(1.0), (c[2] * self.wb[2]).min(1.0)];
        let m = &self.m;
        [
            m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
            m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
            m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
        ]
    }

    pub fn forward(&self, c: [f32; 3]) -> [f32; 3] {
        self.to_linear(c).map(|v| enc(v * self.gain))
    }

    pub fn inverse(&self, s: [f32; 3]) -> [f32; 3] {
        self.from_linear(s.map(|v| dec(v.clamp(0.0, 1.0)) / self.gain))
    }

    /// Like `forward`, but with a log curve that does not clip highlights in dark, strongly lifted RAWs.
    pub fn forward_log(&self, c: [f32; 3]) -> [f32; 3] {
        let k = LOG_A * self.gain;
        self.to_linear(c).map(|v| ((k * v.clamp(0.0, 1.0)).ln_1p() / k.ln_1p()).clamp(0.0, 1.0))
    }

    pub fn inverse_log(&self, s: [f32; 3]) -> [f32; 3] {
        let k = LOG_A * self.gain;
        self.from_linear(s.map(|v| (v.clamp(0.0, 1.0) * k.ln_1p()).exp_m1() / k))
    }

    /// linear sRGB (before gain) -> camera
    fn from_linear(&self, l: [f32; 3]) -> [f32; 3] {
        let m = &self.minv;
        let v = [
            m[0][0] * l[0] + m[0][1] * l[1] + m[0][2] * l[2],
            m[1][0] * l[0] + m[1][1] * l[1] + m[1][2] * l[2],
            m[2][0] * l[0] + m[2][1] * l[1] + m[2][2] * l[2],
        ];
        [(v[0] / self.wb[0]).max(0.0), (v[1] / self.wb[1]).max(0.0), (v[2] / self.wb[2]).max(0.0)]
    }

    /// Display image (RGB8) of a camera buffer, box-downscaled so the long edge <= max.
    pub fn render(&self, data: &[u16], w: usize, h: usize, max: usize) -> image::RgbImage {
        let k = w.max(h).div_ceil(max).max(1);
        let (nw, nh) = (w / k, h / k);
        let mut out = vec![0u8; nw * nh * 3];
        out.par_chunks_mut(nw * 3).enumerate().for_each(|(y, row)| {
            for x in 0..nw {
                let mut acc = [0f32; 3];
                for dy in 0..k {
                    for dx in 0..k {
                        let i = ((y * k + dy) * w + x * k + dx) * 3;
                        for c in 0..3 {
                            acc[c] += f16::from_bits(data[i + c]).to_f32();
                        }
                    }
                }
                let inv = 1.0 / (k * k) as f32;
                let s = self.forward(acc.map(|v| v * inv));
                for c in 0..3 {
                    row[x * 3 + c] = (s[c] * 255.0 + 0.5) as u8;
                }
            }
        });
        image::RgbImage::from_raw(nw as u32, nh as u32, out).expect("size")
    }
}

/// One clone-stamp stroke: normalized polyline, radius normalized to the image width, feather 0..1.
#[derive(Deserialize, Clone, Debug)]
pub struct CloneStroke {
    pub size: f32,
    pub feather: f32,
    pub pts: Vec<f32>,
}

/// Clone stamp: copy pixels from `src` shifted by (dx, dy) (normalized, source = dest + offset)
/// under the painted strokes. Returns (x, y, w, h, rgb f16, alpha u8) for a patch file.
pub fn clone_stamp(
    src: &[u16],
    fw: usize,
    fh: usize,
    strokes: &[CloneStroke],
    dx: f32,
    dy: f32,
) -> Option<(usize, usize, usize, usize, Vec<u16>, Vec<u8>)> {
    let (fwf, fhf) = (fw as f32, fh as f32);
    // bbox
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for s in strokes {
        let r = s.size * fwf + 1.0;
        for p in s.pts.chunks_exact(2) {
            let (x, y) = (p[0] * fwf, p[1] * fhf);
            x0 = x0.min(x - r);
            y0 = y0.min(y - r);
            x1 = x1.max(x + r);
            y1 = y1.max(y + r);
        }
    }
    let bx = x0.floor().max(0.0) as usize;
    let by = y0.floor().max(0.0) as usize;
    let ex = (x1.ceil().max(0.0) as usize).min(fw);
    let ey = (y1.ceil().max(0.0) as usize).min(fh);
    if ex <= bx || ey <= by {
        return None;
    }
    let (w, h) = (ex - bx, ey - by);
    let mut alpha = vec![0u8; w * h];
    for s in strokes {
        let r = (s.size * fwf).max(0.5);
        let inner = r * (1.0 - s.feather.clamp(0.0, 1.0));
        let pts: Vec<(f32, f32)> = s.pts.chunks_exact(2).map(|p| (p[0] * fwf, p[1] * fhf)).collect();
        let segs: Vec<((f32, f32), (f32, f32))> = if pts.len() == 1 {
            vec![(pts[0], pts[0])]
        } else {
            pts.windows(2).map(|w| (w[0], w[1])).collect()
        };
        for (a, b) in segs {
            let sx0 = ((a.0.min(b.0) - r).floor().max(bx as f32)) as usize;
            let sy0 = ((a.1.min(b.1) - r).floor().max(by as f32)) as usize;
            let sx1 = ((a.0.max(b.0) + r).ceil() as usize).min(ex);
            let sy1 = ((a.1.max(b.1) + r).ceil() as usize).min(ey);
            let (vx, vy) = (b.0 - a.0, b.1 - a.1);
            let len2 = vx * vx + vy * vy;
            for y in sy0..sy1 {
                for x in sx0..sx1 {
                    let (px, py) = (x as f32 + 0.5 - a.0, y as f32 + 0.5 - a.1);
                    let t = if len2 > 0.0 { ((px * vx + py * vy) / len2).clamp(0.0, 1.0) } else { 0.0 };
                    let d = ((px - vx * t).powi(2) + (py - vy * t).powi(2)).sqrt();
                    if d >= r {
                        continue;
                    }
                    let v = if d <= inner {
                        1.0
                    } else {
                        let t = 1.0 - (d - inner) / (r - inner).max(1e-3);
                        t * t * (3.0 - 2.0 * t)
                    };
                    let ai = (y - by) * w + (x - bx);
                    let nv = (v * 255.0).round() as u8;
                    if nv > alpha[ai] {
                        alpha[ai] = nv;
                    }
                }
            }
        }
    }
    let (ox, oy) = ((dx * fwf).round() as isize, (dy * fhf).round() as isize);
    let mut rgb = vec![0u16; w * h * 3];
    for row in 0..h {
        for col in 0..w {
            let i = row * w + col;
            if alpha[i] == 0 {
                continue;
            }
            let sx = ((bx + col) as isize + ox).clamp(0, fw as isize - 1) as usize;
            let sy = ((by + row) as isize + oy).clamp(0, fh as isize - 1) as usize;
            let si = (sy * fw + sx) * 3;
            rgb[i * 3..i * 3 + 3].copy_from_slice(&src[si..si + 3]);
        }
    }
    Some((bx, by, w, h, rgb, alpha))
}
