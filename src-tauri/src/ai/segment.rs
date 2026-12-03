//! AI selections: subject (BiRefNet) and semantic classes incl. sky (SegFormer ADE20K).
//! Low-resolution model outputs are upsampled and refined with a guided filter so edges
//! follow the actual image (hair, branches against the sky, ...).

use std::collections::HashMap;
use std::sync::OnceLock;

use anyhow::{anyhow, Result};
use image::{imageops::FilterType, GrayImage, RgbImage};
use ort::value::Tensor;
use parking_lot::Mutex;
use rayon::prelude::*;

use super::{require, session};

pub const MASK_LONG: u32 = 2048;

/// Box filter (mean over (2r+1)^2) with clamped borders, via running sums.
fn box_filter(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut tmp = vec![0f32; w * h];
    tmp.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let line = &src[y * w..(y + 1) * w];
        let mut acc = 0f32;
        for x in 0..=r.min(w - 1) {
            acc += line[x];
        }
        for x in 0..w {
            let lo = x.saturating_sub(r);
            let hi = (x + r).min(w - 1);
            row[x] = acc / (hi - lo + 1) as f32;
            if x + r + 1 < w {
                acc += line[x + r + 1];
            }
            if x >= r {
                acc -= line[x - r];
            }
        }
    });
    let mut out = vec![0f32; w * h];
    // vertical pass column-wise (process in column blocks for cache friendliness)
    let cols: Vec<Vec<f32>> = (0..w)
        .into_par_iter()
        .map(|x| {
            let mut col = vec![0f32; h];
            let mut acc = 0f32;
            for y in 0..=r.min(h - 1) {
                acc += tmp[y * w + x];
            }
            for y in 0..h {
                let lo = y.saturating_sub(r);
                let hi = (y + r).min(h - 1);
                col[y] = acc / (hi - lo + 1) as f32;
                if y + r + 1 < h {
                    acc += tmp[(y + r + 1) * w + x];
                }
                if y >= r {
                    acc -= tmp[(y - r) * w + x];
                }
            }
            col
        })
        .collect();
    for (x, col) in cols.iter().enumerate() {
        for y in 0..h {
            out[y * w + x] = col[y];
        }
    }
    out
}

/// Smooth blur (two box passes ≈ triangle filter).
pub fn box_blur(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let r = (r / 2).max(1);
    let a = box_filter(src, w, h, r);
    box_filter(&a, w, h, r)
}

/// Guided filter (He et al.) with a grayscale guide.
pub fn guided_filter(guide: &[f32], p: &[f32], w: usize, h: usize, r: usize, eps: f32) -> Vec<f32> {
    let mean_i = box_filter(guide, w, h, r);
    let mean_p = box_filter(p, w, h, r);
    let ip: Vec<f32> = guide.iter().zip(p).map(|(a, b)| a * b).collect();
    let ii: Vec<f32> = guide.iter().map(|a| a * a).collect();
    let corr_ip = box_filter(&ip, w, h, r);
    let corr_ii = box_filter(&ii, w, h, r);
    let n = w * h;
    let mut a = vec![0f32; n];
    let mut b = vec![0f32; n];
    for i in 0..n {
        let var = corr_ii[i] - mean_i[i] * mean_i[i];
        let cov = corr_ip[i] - mean_i[i] * mean_p[i];
        a[i] = cov / (var + eps);
        b[i] = mean_p[i] - a[i] * mean_i[i];
    }
    let ma = box_filter(&a, w, h, r);
    let mb = box_filter(&b, w, h, r);
    (0..n).map(|i| (ma[i] * guide[i] + mb[i]).clamp(0.0, 1.0)).collect()
}

fn mask_size(img: &RgbImage) -> (u32, u32) {
    let (w, h) = img.dimensions();
    let s = MASK_LONG as f32 / w.max(h) as f32;
    (((w as f32 * s).round() as u32).max(1), ((h as f32 * s).round() as u32).max(1))
}

/// Upsample a low-res probability map to mask size and refine edges against the image.
fn refine(prob: &[f32], pw: usize, ph: usize, img: &RgbImage, radius: usize, eps: f32) -> GrayImage {
    let (mw, mh) = mask_size(img);
    let low = image::ImageBuffer::<image::Luma<f32>, Vec<f32>>::from_raw(pw as u32, ph as u32, prob.to_vec()).expect("size");
    let up = image::imageops::resize(&low, mw, mh, FilterType::Triangle).into_raw();
    let guide_img = image::imageops::resize(img, mw, mh, FilterType::Triangle);
    let guide: Vec<f32> = guide_img
        .pixels()
        .map(|p| (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) / 255.0)
        .collect();
    let out = guided_filter(&guide, &up, mw as usize, mh as usize, radius, eps);
    GrayImage::from_raw(mw, mh, out.iter().map(|v| (v * 255.0 + 0.5) as u8).collect()).expect("size")
}

fn to_nchw(img: &RgbImage, mean: [f32; 3], std: [f32; 3]) -> Vec<f32> {
    let (w, h) = img.dimensions();
    let n = (w * h) as usize;
    let mut v = vec![0f32; n * 3];
    for (i, p) in img.pixels().enumerate() {
        for c in 0..3 {
            v[c * n + i] = (p[c] as f32 / 255.0 - mean[c]) / std[c];
        }
    }
    v
}

const IMAGENET_MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const IMAGENET_STD: [f32; 3] = [0.229, 0.224, 0.225];

/// Subject / salient object mask.
pub fn subject(img: &RgbImage) -> Result<GrayImage> {
    require("birefnet")?;
    let s = session("birefnet/model.onnx", true)?;
    let inp = image::imageops::resize(img, 1024, 1024, FilterType::Triangle);
    let t = Tensor::from_array(([1usize, 3, 1024, 1024], to_nchw(&inp, IMAGENET_MEAN, IMAGENET_STD)))?;
    let mut sess = s.lock();
    let out = sess.run(ort::inputs!["input_image" => t])?;
    let (_, data) = out["output_image"].try_extract_tensor::<f32>()?;
    let prob: Vec<f32> = data.iter().map(|x| 1.0 / (1.0 + (-x).exp())).collect();
    drop(out);
    drop(sess);
    Ok(refine(&prob, 1024, 1024, img, 6, 1e-4))
}

struct SegCache {
    w: usize,
    h: usize,
    /// softmax probabilities, class-major [150][h*w]
    probs: Vec<f32>,
}

fn seg_cache() -> &'static Mutex<HashMap<String, std::sync::Arc<SegCache>>> {
    static C: OnceLock<Mutex<HashMap<String, std::sync::Arc<SegCache>>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn segformer(cache_key: &str, img: &RgbImage) -> Result<std::sync::Arc<SegCache>> {
    if let Some(c) = seg_cache().lock().get(cache_key) {
        return Ok(c.clone());
    }
    require("segformer")?;
    let s = session("segformer/model.onnx", false)?;
    // keep aspect, long edge 640, multiples of 32
    let (w, h) = img.dimensions();
    let sc = 640.0 / w.max(h) as f32;
    let iw = (((w as f32 * sc) / 32.0).round() as u32 * 32).max(32);
    let ih = (((h as f32 * sc) / 32.0).round() as u32 * 32).max(32);
    let inp = image::imageops::resize(img, iw, ih, FilterType::Triangle);
    let t = Tensor::from_array(([1usize, 3, ih as usize, iw as usize], to_nchw(&inp, IMAGENET_MEAN, IMAGENET_STD)))?;
    let mut sess = s.lock();
    let out = sess.run(ort::inputs!["pixel_values" => t])?;
    let (shape, data) = out["logits"].try_extract_tensor::<f32>()?;
    let (nc, oh, ow) = (shape[1] as usize, shape[2] as usize, shape[3] as usize);
    if nc != 150 {
        return Err(anyhow!("unerwartete Segformer-Ausgabe"));
    }
    let n = oh * ow;
    let mut probs = data.to_vec();
    drop(out);
    drop(sess);
    // softmax over classes per pixel
    for i in 0..n {
        let mut mx = f32::NEG_INFINITY;
        for c in 0..nc {
            mx = mx.max(probs[c * n + i]);
        }
        let mut sum = 0f32;
        for c in 0..nc {
            let e = (probs[c * n + i] - mx).exp();
            probs[c * n + i] = e;
            sum += e;
        }
        for c in 0..nc {
            probs[c * n + i] /= sum;
        }
    }
    let c = std::sync::Arc::new(SegCache { w: ow, h: oh, probs });
    let mut cache = seg_cache().lock();
    if cache.len() > 4 {
        cache.clear();
    }
    cache.insert(cache_key.to_string(), c.clone());
    Ok(c)
}

/// Mask for a set of ADE20K classes (sky = [2]).
pub fn semantic(cache_key: &str, img: &RgbImage, classes: &[u32]) -> Result<GrayImage> {
    let seg = segformer(cache_key, img)?;
    let n = seg.w * seg.h;
    let mut prob = vec![0f32; n];
    for &c in classes {
        let c = c as usize;
        if c < 150 {
            for i in 0..n {
                prob[i] += seg.probs[c * n + i];
            }
        }
    }
    // sharpen the soft probabilities a little before refinement
    for p in prob.iter_mut() {
        *p = ((*p - 0.5) * 1.6 + 0.5).clamp(0.0, 1.0);
    }
    let sky = classes == [2];
    Ok(refine(&prob, seg.w, seg.h, img, if sky { 12 } else { 8 }, if sky { 4e-4 } else { 1e-3 }))
}
