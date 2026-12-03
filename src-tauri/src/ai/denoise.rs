//! AI denoise with DRUNet (plain CNN, runs well on DirectML), tiled over the full image.
//! Works in an invertible display space so the result can be stored in camera space and
//! stays fully editable (white balance, exposure, ... apply afterwards).

use anyhow::Result;
use half::f16;
use ort::value::Tensor;

use super::{require, session};
use crate::develop::{DevelopInfo, DisplayXform};

const TILE: usize = 768;
const OVERLAP: usize = 32;

/// Estimate the noise level (sigma in 0..255 units) from the green channel of a display image.
fn estimate_sigma(disp: &[f32], w: usize, h: usize) -> f32 {
    let n = w * h;
    let g = &disp[n..2 * n];
    let mut res: Vec<f32> = Vec::new();
    let step = ((w * h) / 200_000).max(1);
    let mut i = w + 1;
    while i < n - w - 1 {
        let x = i % w;
        if x > 0 && x < w - 1 {
            // Laplacian residual: noise-dominated in flat areas
            let l = 4.0 * g[i] - g[i - 1] - g[i + 1] - g[i - w] - g[i + w];
            let grad = (g[i + 1] - g[i - 1]).abs() + (g[i + w] - g[i - w]).abs();
            if grad < 0.08 && g[i] > 0.05 && g[i] < 0.95 {
                res.push(l.abs());
            }
        }
        i += step;
    }
    if res.is_empty() {
        return 10.0;
    }
    res.sort_by(|a, b| a.total_cmp(b));
    let mad = res[res.len() / 2];
    // Laplacian of i.i.d. noise has std sqrt(20)*sigma; median(|x|) ≈ 0.6745 std
    let sigma = mad / 0.6745 / 20f32.sqrt() * 255.0;
    sigma.clamp(2.0, 45.0)
}

/// Returns the denoised camera-space buffer (f16 bits) and the sigma used.
pub fn run(info: &DevelopInfo, data: &[u16], strength: f32, progress: &dyn Fn(usize, usize)) -> Result<(Vec<u16>, f32)> {
    require("drunet")?;
    let s = session("drunet/drunet_color.onnx", true)?;
    let (w, h) = (info.full_width, info.full_height);
    let xf = DisplayXform::new(info, data);

    let n = w * h;
    let mut disp = vec![0f32; n * 3];
    for i in 0..n {
        let c = [data[i * 3], data[i * 3 + 1], data[i * 3 + 2]].map(|v| f16::from_bits(v).to_f32());
        let s = xf.forward(c);
        for k in 0..3 {
            disp[k * n + i] = s[k];
        }
    }
    let sigma = (estimate_sigma(&disp, w, h).max(12.0) * strength).clamp(2.0, 50.0);

    let step = TILE - OVERLAP;
    let xs = tile_starts(w, step);
    let ys = tile_starts(h, step);
    let total = xs.len() * ys.len();
    let mut acc = vec![0f32; n * 3];
    let mut wsum = vec![0f32; n];
    let mut done = 0;
    let mut sess = s.lock();
    for &ty in &ys {
        for &tx in &xs {
            let tw = TILE.min(w - tx);
            let th = TILE.min(h - ty);
            let pw = tw.div_ceil(8) * 8;
            let ph = th.div_ceil(8) * 8;
            let plane = pw * ph;
            let mut inp = vec![0f32; 4 * plane];
            for c in 0..3 {
                for y in 0..ph {
                    let sy = ty + y.min(th - 1);
                    for x in 0..pw {
                        let sx = tx + x.min(tw - 1);
                        inp[c * plane + y * pw + x] = disp[c * n + sy * w + sx];
                    }
                }
            }
            inp[3 * plane..].fill(sigma / 255.0);
            let t = Tensor::from_array(([1usize, 4, ph, pw], inp))?;
            let out = sess.run(ort::inputs!["input" => t])?;
            let (_, o) = out["output"].try_extract_tensor::<f32>()?;
            for y in 0..th {
                let wy = ramp(y, th, ty == 0, ty + th >= h);
                for x in 0..tw {
                    let wx = ramp(x, tw, tx == 0, tx + tw >= w);
                    let wt = wx * wy;
                    let di = (ty + y) * w + tx + x;
                    for c in 0..3 {
                        acc[c * n + di] += o[c * plane + y * pw + x] * wt;
                    }
                    wsum[di] += wt;
                }
            }
            done += 1;
            progress(done, total);
        }
    }
    drop(sess);

    let mut result = vec![0u16; n * 3];
    for i in 0..n {
        let ws = wsum[i].max(1e-6);
        let s = [acc[i] / ws, acc[n + i] / ws, acc[2 * n + i] / ws];
        let o = [disp[i], disp[n + i], disp[2 * n + i]];
        if o.iter().any(|v| *v >= 0.995) {
            result[i * 3..i * 3 + 3].copy_from_slice(&data[i * 3..i * 3 + 3]);
        } else {
            let c = xf.inverse(s);
            for k in 0..3 {
                result[i * 3 + k] = f16::from_f32(c[k]).to_bits();
            }
        }
    }
    Ok((result, sigma))
}

fn tile_starts(len: usize, step: usize) -> Vec<usize> {
    if len <= TILE {
        return vec![0];
    }
    let mut v: Vec<usize> = (0..).map(|i| i * step).take_while(|s| s + TILE < len).collect();
    v.push(len - TILE);
    v.dedup();
    v
}

/// Linear blending weight inside the overlap zone.
fn ramp(i: usize, len: usize, first: bool, last: bool) -> f32 {
    let a = if first { 1.0 } else { ((i as f32 + 0.5) / OVERLAP as f32).min(1.0) };
    let b = if last { 1.0 } else { ((len - i) as f32 - 0.5) / OVERLAP as f32 };
    a.min(b.min(1.0)).max(1e-3)
}
