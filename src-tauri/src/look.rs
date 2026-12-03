//! "Camera JPEG colours": learn a 3D LUT that maps our neutral RAW rendering to the camera's
//! JPEG (film simulation, tone curve, colour settings). Both images are compared heavily
//! downscaled in linear light, so grain / sharpening / noise in the JPEG average out.
//!
//! LUT domain: scene-linear Rec.2020 (after WB + exposure, as in the shader's tone-map step),
//! per-channel log shaper  s = (log2(x / 0.18) + 10) / 14.
//! LUT range: display-linear Rec.2020 (replaces the default tone mapping).

use anyhow::{bail, Result};
use half::f16;
use image::{imageops::FilterType, DynamicImage};

use crate::develop::{DevelopInfo, SRGB_TO_REC2020};

pub const N: usize = 33;
const SAMPLE_LONG: usize = 480;

fn aces(x: f32) -> f32 {
    ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
}
fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Same as the shader's default tone mapping (RAW).
pub fn default_map(c: [f32; 3]) -> [f32; 3] {
    let n = c[0].max(c[1]).max(c[2]).max(1e-6);
    let t = aces(n * 0.8);
    let mut r = c.map(|v| v * t / n);
    let hd = smoothstep(1.5, 12.0, n * 0.8) * 0.7;
    let m = r[0].max(r[1]).max(r[2]);
    r = r.map(|v| v + (m - v) * hd);
    r
}

fn shaper(x: f32) -> f32 {
    ((x.max(1e-6) / 0.18).log2() + 10.0) / 14.0
}
fn unshaper(s: f32) -> f32 {
    0.18 * (s * 14.0 - 10.0).exp2()
}

fn mat(m: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn srgb_lin(v: f32) -> f32 {
    if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// Fit the LUT. Returns N^3 RGB values, red fastest (texture layout).
pub fn fit(info: &DevelopInfo, data: &[u16], jpeg: &DynamicImage) -> Result<Vec<f32>> {
    if !info.is_raw {
        bail!("Nur für RAW-Dateien");
    }
    let (fw, fh) = (info.full_width, info.full_height);
    let k = (fw.max(fh) / SAMPLE_LONG).max(1);
    let (w, h) = (fw / k, fh / k);

    // --- source: scene-linear Rec.2020 exactly like the shader's prep pass (default edits)
    let c = &info.cam_to_rgb;
    let cam = [[c[0], c[1], c[2]], [c[3], c[4], c[5]], [c[6], c[7], c[8]]];
    let mn = info.as_shot_wb.iter().cloned().fold(f32::INFINITY, f32::min).max(1e-6);
    let wb = info.as_shot_wb.map(|v| v / mn);
    let gain = 0.35f32.exp2();
    let mut src = vec![[0f32; 3]; w * h];
    let mut clipped = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0f32; 3];
            let mut clip = false;
            for dy in 0..k {
                for dx in 0..k {
                    let i = ((y * k + dy) * fw + x * k + dx) * 3;
                    for ch in 0..3 {
                        let v = f16::from_bits(data[i + ch]).to_f32() * wb[ch];
                        if v >= 0.99 {
                            clip = true;
                        }
                        acc[ch] += v.min(1.0);
                    }
                }
            }
            let inv = 1.0 / (k * k) as f32;
            let v = mat(&cam, acc.map(|a| a * inv)).map(|v| v.max(0.0) * gain);
            src[y * w + x] = v;
            clipped[y * w + x] = clip;
        }
    }

    // --- target: JPEG in linear light, same size, converted to Rec.2020
    let jl = jpeg.to_rgb32f();
    let mut lin = jl.clone();
    for p in lin.pixels_mut() {
        for ch in 0..3 {
            p[ch] = srgb_lin(p[ch]);
        }
    }
    let small = image::imageops::resize(&lin, w as u32, h as u32, FilterType::Triangle);
    let tgt: Vec<[f32; 3]> = small.pixels().map(|p| mat(&SRGB_TO_REC2020, [p[0], p[1], p[2]])).collect();
    let gamma_l: Vec<f32> = small
        .pixels()
        .map(|p| (0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]).max(0.0).powf(1.0 / 2.2))
        .collect();

    // --- residual (target - default) splatted into the LUT grid
    let nn = N * N * N;
    let mut res = vec![[0f32; 3]; nn];
    let mut wsum = vec![0f32; nn];
    let mut used = 0usize;
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            if clipped[i] {
                continue;
            }
            // skip edges: small misalignments (lens corrections in the JPEG) matter only there
            let gx = (gamma_l[i + 1] - gamma_l[i - 1]).abs();
            let gy = (gamma_l[i + w] - gamma_l[i - w]).abs();
            if gx + gy > 0.06 {
                continue;
            }
            let t = tgt[i];
            if t.iter().any(|v| *v >= 0.995) || t.iter().all(|v| *v <= 0.0005) {
                continue;
            }
            let s = src[i];
            let d = default_map(s);
            let r = [t[0] - d[0], t[1] - d[1], t[2] - d[2]];
            let pos = s.map(|v| shaper(v).clamp(0.0, 1.0) * (N - 1) as f32);
            let base = pos.map(|p| (p.floor() as usize).min(N - 2));
            let f = [pos[0] - base[0] as f32, pos[1] - base[1] as f32, pos[2] - base[2] as f32];
            for corner in 0..8 {
                let (a, b, cc) = (corner & 1, (corner >> 1) & 1, (corner >> 2) & 1);
                let wgt = (if a == 1 { f[0] } else { 1.0 - f[0] })
                    * (if b == 1 { f[1] } else { 1.0 - f[1] })
                    * (if cc == 1 { f[2] } else { 1.0 - f[2] });
                let idx = ((base[2] + cc) * N + base[1] + b) * N + base[0] + a;
                for ch in 0..3 {
                    res[idx][ch] += r[ch] * wgt;
                }
                wsum[idx] += wgt;
            }
            used += 1;
        }
    }
    if used < 500 {
        bail!("Zu wenig vergleichbare Bildbereiche (passt das JPEG zum RAW?)");
    }
    // normalized convolution: smooth only between populated cells (weights = sample counts)
    let raw_avg: Vec<[f32; 3]> = (0..nn).map(|i| if wsum[i] > 0.0 { res[i].map(|v| v / wsum[i]) } else { [0.0; 3] }).collect();
    let nb = |i: usize| -> Vec<usize> {
        let (r, g, b) = (i % N, (i / N) % N, i / (N * N));
        let mut v = Vec::with_capacity(6);
        if r > 0 { v.push(i - 1) }
        if r + 1 < N { v.push(i + 1) }
        if g > 0 { v.push(i - N) }
        if g + 1 < N { v.push(i + N) }
        if b > 0 { v.push(i - N * N) }
        if b + 1 < N { v.push(i + N * N) }
        v
    };
    let known: Vec<bool> = wsum.iter().map(|w| *w > 0.3).collect();
    for i in 0..nn {
        if !known[i] {
            res[i] = [0.0; 3];
            continue;
        }
        let mut a = raw_avg[i].map(|v| v * wsum[i] * 2.0);
        let mut ws = wsum[i] * 2.0;
        for j in nb(i) {
            if wsum[j] > 0.0 {
                for ch in 0..3 {
                    a[ch] += raw_avg[j][ch] * wsum[j];
                }
                ws += wsum[j];
            }
        }
        // shrink cells with very few samples towards the default
        let conf = ws / (ws + 2.0);
        res[i] = a.map(|v| v / ws * conf);
    }
    // fill empty cells by diffusion, decaying towards the default mapping far from the data
    for _ in 0..60 {
        let prev = res.clone();
        for i in 0..nn {
            if known[i] {
                continue;
            }
            let ns = nb(i);
            let mut a = [0f32; 3];
            for &j in &ns {
                for ch in 0..3 {
                    a[ch] += prev[j][ch];
                }
            }
            res[i] = a.map(|v| v / ns.len() as f32 * 0.92);
        }
    }
    // --- final LUT = default mapping at cell centre + residual
    let mut lut = vec![0f32; nn * 3];
    for b in 0..N {
        for g in 0..N {
            for r in 0..N {
                let i = (b * N + g) * N + r;
                let inp = [r, g, b].map(|v| unshaper(v as f32 / (N - 1) as f32));
                let d = default_map(inp);
                for ch in 0..3 {
                    lut[i * 3 + ch] = (d[ch] + res[i][ch]).max(0.0);
                }
            }
        }
    }
    Ok(lut)
}

pub fn to_bytes(lut: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(lut.len() * 2);
    for v in lut {
        out.extend_from_slice(&f16::from_f32(*v).to_le_bytes());
    }
    out
}

/// The camera JPEG belonging to a RAW: paired sidecar, a JPEG with the same name, or the RAW's
/// embedded preview (upright).
pub fn camera_jpeg(raw_path: &std::path::Path, sidecar: Option<&str>) -> Result<DynamicImage> {
    let candidates: Vec<std::path::PathBuf> = {
        let mut v = Vec::new();
        if let Some(s) = sidecar {
            v.push(std::path::PathBuf::from(s));
        }
        for ext in ["JPG", "jpg", "jpeg", "JPEG", "HIF", "hif", "HEIC", "heic"] {
            v.push(raw_path.with_extension(ext));
        }
        v
    };
    for c in candidates {
        if c.exists() {
            let (img, _) = crate::preview::load_display_image(&c, false)?;
            return Ok(img);
        }
    }
    let (img, _) = crate::preview::load_display_image(raw_path, true)?;
    Ok(img)
}
