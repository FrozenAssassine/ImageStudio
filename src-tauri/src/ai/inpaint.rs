//! Retouch: remove objects (LaMa) or generate content (Stable Diffusion) inside a painted mask.
//! The result is stored as a feathered patch in camera space and applied before the GPU pipeline.

use anyhow::{bail, Result};
use half::f16;
use image::{imageops::FilterType, GrayImage, RgbImage};
use ort::value::Tensor;

use super::{require, sd, session};
use crate::develop::{DevelopInfo, DisplayXform};

const S: u32 = 512;

pub struct PatchOut {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u16>,
    pub alpha: Vec<u8>,
}

fn lama(img: &RgbImage, mask: &GrayImage) -> Result<RgbImage> {
    require("lama")?;
    let s = session("lama/lama_fp32.onnx", false)?;
    let n = (S * S) as usize;
    let mut im = vec![0f32; 3 * n];
    for (i, p) in img.pixels().enumerate() {
        for c in 0..3 {
            im[c * n + i] = p[c] as f32 / 255.0;
        }
    }
    let mk: Vec<f32> = mask.as_raw().iter().map(|v| if *v >= 128 { 1.0 } else { 0.0 }).collect();
    let mut sess = s.lock();
    let out = sess.run(ort::inputs![
        "image" => Tensor::from_array(([1usize, 3, S as usize, S as usize], im))?,
        "mask" => Tensor::from_array(([1usize, 1, S as usize, S as usize], mk))?,
    ])?;
    let (_, o) = out["output"].try_extract_tensor::<f32>()?;
    let scale = if o.iter().take(4096).any(|v| *v > 2.0) { 1.0 } else { 255.0 };
    let mut rgb = vec![0u8; n * 3];
    for i in 0..n {
        for c in 0..3 {
            rgb[i * 3 + c] = (o[c * n + i] * scale).clamp(0.0, 255.0) as u8;
        }
    }
    Ok(RgbImage::from_raw(S, S, rgb).unwrap())
}

/// Grow (dilate) a binary-ish mask by `r` pixels using a separable max filter.
fn dilate(m: &mut [f32], w: usize, h: usize, r: usize) {
    if r == 0 {
        return;
    }
    let mut tmp = m.to_vec();
    for y in 0..h {
        for x in 0..w {
            let (lo, hi) = (x.saturating_sub(r), (x + r).min(w - 1));
            tmp[y * w + x] = (lo..=hi).map(|k| m[y * w + k]).fold(0.0, f32::max);
        }
    }
    for x in 0..w {
        for y in 0..h {
            let (lo, hi) = (y.saturating_sub(r), (y + r).min(h - 1));
            m[y * w + x] = (lo..=hi).map(|k| tmp[k * w + x]).fold(0.0, f32::max);
        }
    }
}

/// Fill the mask with the surface's own colour (no AI), e.g. to blank a sign: per column the mean of the
/// lightest (or darkest) pixels, so the lighting stays. `white` 0..1 pulls the colour towards neutral.
#[allow(clippy::too_many_arguments)]
pub fn fill(info: &DevelopInfo, data: &[u16], mask: &[u8], mw: usize, mh: usize, dark: bool, white: f32, gain: f32) -> Result<PatchOut> {
    let (fw, fh) = (info.full_width, info.full_height);
    if (mw, mh) != (fw, fh) || mask.len() != fw * fh {
        bail!("Ungültige Maske");
    }
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for (i, _) in mask.iter().enumerate().filter(|(_, v)| **v > 0) {
        let (x, y) = (i % fw, i / fw);
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    if x0 == usize::MAX {
        bail!("Keine Fläche markiert");
    }
    let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
    let wb = DisplayXform::new(info, data).wb;
    const N: usize = 10;
    let mut bins: Vec<Vec<[f32; 3]>> = vec![Vec::new(); N];
    for y in y0..=y1 {
        for x in x0..=x1 {
            if mask[y * fw + x] >= 250 {
                let i = (y * fw + x) * 3;
                bins[(x - x0) * N / w].push([data[i], data[i + 1], data[i + 2]].map(|v| f16::from_bits(v).to_f32()));
            }
        }
    }
    let need = bins.iter().map(|b| b.len()).max().unwrap_or(0) / 5;
    let mut knots: Vec<(f32, [f32; 3])> = Vec::new();
    for (k, b) in bins.iter_mut().enumerate() {
        if b.is_empty() || b.len() < need {
            continue;
        }
        b.sort_by(|p, q| p[1].total_cmp(&q[1]));
        let n = b.len();
        // skip the very extremes (reflections, noise)
        let (lo, hi) = if dark { (n / 10, n * 4 / 10) } else { (n * 7 / 10, n * 95 / 100) };
        let s = &b[lo..hi.max(lo + 1).min(n)];
        let mut c = [0f32; 3];
        for p in s {
            for i in 0..3 {
                c[i] += p[i] / s.len() as f32;
            }
        }
        if !dark {
            let lum = (c[0] * wb[0] + c[1] * wb[1] + c[2] * wb[2]) / 3.0;
            for i in 0..3 {
                c[i] = (c[i] + (lum / wb[i] - c[i]) * white) * gain;
            }
        }
        knots.push((((k as f32 + 0.5) / N as f32) * w as f32, c));
    }
    if knots.is_empty() {
        bail!("Fläche zu klein");
    }
    // smooth the columns so no letter shines through
    let raw: Vec<[f32; 3]> = knots.iter().map(|k| k.1).collect();
    for i in 0..raw.len() {
        let (a, b) = (i.saturating_sub(1), (i + 1).min(raw.len() - 1));
        for c in 0..3 {
            knots[i].1[c] = (raw[a][c] + raw[i][c] + raw[b][c]) / 3.0;
        }
    }
    let mut rgb = vec![0u16; w * h * 3];
    let mut alpha = vec![0u8; w * h];
    for x in 0..w {
        let j = knots.iter().position(|k| k.0 > x as f32).unwrap_or(knots.len());
        let (p, q) = (knots[j.saturating_sub(1)], knots[j.min(knots.len() - 1)]);
        let t = if q.0 > p.0 { ((x as f32 - p.0) / (q.0 - p.0)).clamp(0.0, 1.0) } else { 0.0 };
        for y in 0..h {
            alpha[y * w + x] = mask[(y0 + y) * fw + x0 + x];
            for c in 0..3 {
                rgb[(y * w + x) * 3 + c] = f16::from_f32(p.1[c] + (q.1[c] - p.1[c]) * t).to_bits();
            }
        }
    }
    Ok(PatchOut { x: x0, y: y0, w, h, rgb, alpha })
}

/// `mask`: user mask covering the whole (oriented) image at mw x mh.
#[allow(clippy::too_many_arguments)]
pub fn run(
    info: &DevelopInfo,
    data: &[u16],
    mask: &[u8],
    mw: usize,
    mh: usize,
    prompt: &str,
    seed: u64,
    strength: f32,
    progress: &dyn Fn(usize, usize),
) -> Result<PatchOut> {
    let prompt = prompt.trim();
    // SDXL (1024 px) when installed, else SD 1.5 / LaMa at 512 px
    // SDXL is opt-in (IMAGESTUDIO_USE_XL=1): several minutes per fill on 8 GB VRAM
    let use_xl = !prompt.is_empty() && std::env::var("IMAGESTUDIO_USE_XL").is_ok() && super::installed(sd::XL);
    let ms: u32 = if use_xl { sd::xl_size() } else { S };
    let (fw, fh) = (info.full_width, info.full_height);
    if mask.len() != mw * mh || mw == 0 || mh == 0 {
        bail!("Ungültige Maske");
    }
    // bounding box in mask coordinates
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for y in 0..mh {
        for x in 0..mw {
            if mask[y * mw + x] > 20 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if x0 == usize::MAX {
        bail!("Keine Fläche markiert");
    }
    let sx = fw as f32 / mw as f32;
    let sy = fh as f32 / mh as f32;
    let (bx0, by0) = ((x0 as f32 * sx) as usize, (y0 as f32 * sy) as usize);
    let (bx1, by1) = (((x1 + 1) as f32 * sx).ceil() as usize, ((y1 + 1) as f32 * sy).ceil() as usize);
    let (bw, bh) = (bx1 - bx0, by1 - by0);

    // context crop (square where possible, at least 512 px so small objects keep full detail)
    let side = ((bw.max(bh) as f32 * 1.8) as usize + 64).max(ms as usize);
    let cw = side.min(fw).max(bw.min(fw));
    let ch = side.min(fh).max(bh.min(fh));
    let cx = ((bx0 + bx1) / 2).saturating_sub(cw / 2).min(fw - cw);
    let cy = ((by0 + by1) / 2).saturating_sub(ch / 2).min(fh - ch);

    let xf = DisplayXform::new(info, data);
    // removing: keep highlight detail (light trails, glow), otherwise white comes back as grey
    let log = prompt.is_empty() && info.is_raw;
    // crop to display space
    let mut crop = vec![0u8; cw * ch * 3];
    for y in 0..ch {
        for x in 0..cw {
            let i = ((cy + y) * fw + cx + x) * 3;
            let c = [data[i], data[i + 1], data[i + 2]].map(|v| f16::from_bits(v).to_f32());
            let s = if log { xf.forward_log(c) } else { xf.forward(c) };
            for c in 0..3 {
                crop[(y * cw + x) * 3 + c] = (s[c] * 255.0 + 0.5) as u8;
            }
        }
    }
    let crop = RgbImage::from_raw(cw as u32, ch as u32, crop).unwrap();
    // user mask for the crop (nearest sampling at full res)
    let mut cm = vec![0f32; cw * ch];
    for y in 0..ch {
        let my = (((cy + y) as f32 / sy) as usize).min(mh - 1);
        for x in 0..cw {
            let mx = (((cx + x) as f32 / sx) as usize).min(mw - 1);
            cm[y * cw + x] = mask[my * mw + mx] as f32 / 255.0;
        }
    }
    let px_per_model = cw.max(ch) as f32 / ms as f32;
    let grow = ((6.0 * px_per_model) as usize).max(3);
    let mut grown = cm.iter().map(|v| if *v > 0.08 { 1.0 } else { 0.0 }).collect::<Vec<f32>>();
    dilate(&mut grown, cw, ch, grow);

    let img512 = image::imageops::resize(&crop, ms, ms, FilterType::CatmullRom);
    let m_img = GrayImage::from_raw(cw as u32, ch as u32, grown.iter().map(|v| (v * 255.0) as u8).collect()).unwrap();
    let m512 = image::imageops::resize(&m_img, ms, ms, FilterType::Triangle);
    let m512 = GrayImage::from_raw(ms, ms, m512.as_raw().iter().map(|v| if *v > 20 { 255 } else { 0 }).collect()).unwrap();

    let result = if use_xl {
        let neg = "blurry, low quality, deformed, watermark, text, signature, frame, border";
        let steps = std::env::var("IMAGESTUDIO_XL_STEPS").ok().and_then(|v| v.parse().ok()).unwrap_or(20);
        sd::inpaint_xl(&img512, &m512, prompt, neg, seed, steps, 6.0, strength, progress)?
    } else if prompt.is_empty() {
        progress(0, 1);
        let r = lama(&img512, &m512)?;
        progress(1, 1);
        r
    } else {
        // LaMa pre-fill as init, then SD refines it (like the old LightroomAlternative pipeline)
        // strength >= 95 %: paint new content from scratch (adding objects); below: refine a LaMa pre-fill
        let init = if strength < 0.95 && super::installed("lama") { lama(&img512, &m512).ok() } else { None };
        let strength = if init.is_some() { strength } else if strength < 0.95 { strength } else { 1.0 };
        sd::inpaint(&img512, &m512, init.as_ref(), prompt, seed, 20, 5.0, strength, progress)?
    };
    let up = image::imageops::resize(&result, cw as u32, ch as u32, FilterType::CatmullRom);
    let up = detail_transfer(&crop, &up, &grown, cw, ch, px_per_model, seed);

    // feathered alpha: grown mask, softened
    let feather = ((cw.max(ch) as f32 / 160.0) as usize).max(2);
    let mut alpha_f = grown.clone();
    dilate(&mut alpha_f, cw, ch, feather / 2);
    let alpha_f = crate::ai::segment::box_blur(&alpha_f, cw, ch, feather);
    // tight bbox of the alpha to keep patch files small
    let (mut ax0, mut ay0, mut ax1, mut ay1) = (cw, ch, 0, 0);
    for y in 0..ch {
        for x in 0..cw {
            if alpha_f[y * cw + x] > 0.004 {
                ax0 = ax0.min(x);
                ay0 = ay0.min(y);
                ax1 = ax1.max(x);
                ay1 = ay1.max(y);
            }
        }
    }
    if ax0 > ax1 {
        bail!("Leere Maske");
    }
    let (pw, ph) = (ax1 - ax0 + 1, ay1 - ay0 + 1);
    let mut rgb = vec![0u16; pw * ph * 3];
    let mut alpha = vec![0u8; pw * ph];
    for y in 0..ph {
        for x in 0..pw {
            let (lx, ly) = (ax0 + x, ay0 + y);
            let a = alpha_f[ly * cw + lx];
            alpha[y * pw + x] = (a * 255.0).round() as u8;
            let p = up.get_pixel(lx as u32, ly as u32);
            let s = [p[0], p[1], p[2]].map(|v| v as f32 / 255.0);
            let cam = if log { xf.inverse_log(s) } else { xf.inverse(s) };
            for c in 0..3 {
                rgb[(y * pw + x) * 3 + c] = f16::from_f32(cam[c]).to_bits();
            }
        }
    }
    Ok(PatchOut { x: cx + ax0, y: cy + ay0, w: pw, h: ph, rgb, alpha })
}

/// Restore fine texture inside the hole. The model output is upscaled from 512 px, so it lacks
/// exactly the frequency band above 512 px resolution. That band (grain, blades of grass, ...)
/// is copied in blocks from nearby, similarly coloured areas outside the hole and added on top.
fn detail_transfer(orig: &RgbImage, up: &RgbImage, hole: &[f32], w: usize, h: usize, scale: f32, seed: u64) -> RgbImage {
    use rand::{rngs::StdRng, Rng, SeedableRng};
    if scale < 1.3 {
        return up.clone();
    }
    let rs = ((scale * 0.75) as usize).max(1);
    let n = w * h;
    let plane = |img: &RgbImage, c: usize| -> Vec<f32> { img.pixels().map(|p| p[c] as f32).collect() };
    let mut hp = Vec::with_capacity(3);
    let mut coarse = Vec::with_capacity(3);
    for c in 0..3 {
        let o = plane(orig, c);
        let bo = crate::ai::segment::box_blur(&o, w, h, rs * 2);
        hp.push(o.iter().zip(&bo).map(|(a, b)| a - b).collect::<Vec<f32>>());
        coarse.push(crate::ai::segment::box_blur(&o, w, h, rs * 6));
    }
    let integral = |v: &dyn Fn(usize) -> f64| -> Vec<f64> {
        let mut s = vec![0f64; (w + 1) * (h + 1)];
        for y in 0..h {
            let mut row = 0f64;
            for x in 0..w {
                row += v(y * w + x);
                s[(y + 1) * (w + 1) + x + 1] = s[y * (w + 1) + x + 1] + row;
            }
        }
        s
    };
    let inv = integral(&|i| if hole[i] > 0.0 { 1.0 } else { 0.0 });
    let col: Vec<Vec<f64>> = (0..3).map(|c| integral(&|i| coarse[c][i] as f64)).collect();
    let rect = |s: &Vec<f64>, x: usize, y: usize, b: usize| {
        s[(y + b) * (w + 1) + x + b] - s[y * (w + 1) + x + b] - s[(y + b) * (w + 1) + x] + s[y * (w + 1) + x]
    };

    let b = ((scale * 8.0) as usize).clamp(16, 64).min(w / 4).min(h / 4).max(8);
    let step = b / 2;
    let win: Vec<f32> = (0..b).map(|i| (std::f32::consts::PI * (i as f32 + 0.5) / b as f32).sin().powi(2)).collect();
    let mut acc = vec![[0f32; 3]; n];
    let mut wsum = vec![0f32; n];
    let mut rng = StdRng::seed_from_u64(seed ^ 0x5eed);
    let radius = (w.max(h) / 3).max(b * 4) as i64;
    let mut ty = 0;
    while ty + b <= h {
        let mut tx = 0;
        while tx + b <= w {
            if rect(&inv, tx, ty, b) > 0.0 {
                // target colour: model output averaged over the block
                let mut t = [0f32; 3];
                let mut k = 0f32;
                for y in (ty..ty + b).step_by(2) {
                    for x in (tx..tx + b).step_by(2) {
                        let p = up.get_pixel(x as u32, y as u32);
                        for c in 0..3 {
                            t[c] += p[c] as f32;
                        }
                        k += 1.0;
                    }
                }
                let t = t.map(|v| v / k);
                let mut best: Option<(f32, usize, usize)> = None;
                for _ in 0..60 {
                    let sx = (tx as i64 + rng.random_range(-radius..=radius)).clamp(0, (w - b) as i64) as usize;
                    let sy = (ty as i64 + rng.random_range(-radius..=radius)).clamp(0, (h - b) as i64) as usize;
                    if rect(&inv, sx, sy, b) > 0.0 {
                        continue;
                    }
                    let area = (b * b) as f64;
                    let mut d = 0f32;
                    for c in 0..3 {
                        d += ((rect(&col[c], sx, sy, b) / area) as f32 - t[c]).abs();
                    }
                    let dist = (((sx as f32 - tx as f32).powi(2) + (sy as f32 - ty as f32).powi(2)).sqrt()) / radius as f32;
                    let score = d + dist * 12.0;
                    if best.map_or(true, |bb| score < bb.0) {
                        best = Some((score, sx, sy));
                    }
                }
                if let Some((_, sx, sy)) = best {
                    for y in 0..b {
                        for x in 0..b {
                            let wt = win[x] * win[y];
                            let si = (sy + y) * w + sx + x;
                            let di = (ty + y) * w + tx + x;
                            for c in 0..3 {
                                acc[di][c] += hp[c][si] * wt;
                            }
                            wsum[di] += wt;
                        }
                    }
                }
            }
            tx += step;
        }
        ty += step;
    }
    let mut out = up.clone();
    for (i, p) in out.pixels_mut().enumerate() {
        if hole[i] <= 0.0 || wsum[i] < 1e-3 {
            continue;
        }
        let k = (wsum[i] / 0.5).min(1.0);
        for c in 0..3 {
            let v = up.as_raw()[i * 3 + c] as f32 + acc[i][c] / wsum[i] * k;
            p[c] = v.clamp(0.0, 255.0) as u8;
        }
    }
    out
}
