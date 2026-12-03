//! Stable Diffusion 1.5 inpainting (fp16 ONNX) with a DDIM sampler and classifier-free guidance.

use std::collections::HashMap;
use std::sync::OnceLock;

use parking_lot::Mutex;

use anyhow::{anyhow, Result};
use half::f16;
use image::{GrayImage, RgbImage};
use ort::value::Tensor;
use rand::{rngs::StdRng, Rng, SeedableRng};

use super::{evict, model_path, require, session};

// ---------------------------------------------------------------------------
// CLIP BPE tokenizer
// ---------------------------------------------------------------------------

struct Tokenizer {
    vocab: HashMap<String, i32>,
    ranks: HashMap<(String, String), usize>,
    byte_enc: [char; 256],
}

/// Tokenizer from `<dir>/vocab.json` + `<dir>/merges.txt` (relative to the models dir), cached.
fn tokenizer(dir: &str) -> Result<&'static Tokenizer> {
    static T: OnceLock<Mutex<HashMap<String, &'static Tokenizer>>> = OnceLock::new();
    let map = T.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(t) = map.lock().get(dir) {
        return Ok(t);
    }
    let vocab: HashMap<String, i32> =
        serde_json::from_str(&std::fs::read_to_string(model_path(&format!("{dir}/vocab.json")))?)?;
    let merges = std::fs::read_to_string(model_path(&format!("{dir}/merges.txt")))?;
    let mut ranks = HashMap::new();
    for (i, line) in merges.lines().skip(1).enumerate() {
        let mut it = line.split(' ');
        if let (Some(a), Some(b)) = (it.next(), it.next()) {
            ranks.insert((a.to_string(), b.to_string()), i);
        }
    }
    // GPT-2 byte -> unicode table
    let mut bs: Vec<u32> = (b'!' as u32..=b'~' as u32).chain(0xA1..=0xAC).chain(0xAE..=0xFF).collect();
    let mut cs: Vec<u32> = bs.clone();
    let mut n = 0;
    for b in 0..256u32 {
        if !bs.contains(&b) {
            bs.push(b);
            cs.push(256 + n);
            n += 1;
        }
    }
    let mut byte_enc = [' '; 256];
    for (b, c) in bs.iter().zip(cs.iter()) {
        byte_enc[*b as usize] = char::from_u32(*c).unwrap_or(' ');
    }
    let t: &'static Tokenizer = Box::leak(Box::new(Tokenizer { vocab, ranks, byte_enc }));
    map.lock().insert(dir.to_string(), t);
    Ok(t)
}

fn pre_tokenize(text: &str) -> Vec<String> {
    let text = text.to_lowercase();
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '\'' {
            let rest: String = chars[i..chars.len().min(i + 3)].iter().collect();
            if let Some(m) = ["'re", "'ve", "'ll", "'s", "'t", "'m", "'d"].iter().find(|m| rest.starts_with(**m)) {
                out.push(m.to_string());
                i += m.chars().count();
                continue;
            }
        }
        if c.is_alphabetic() {
            let s = i;
            while i < chars.len() && chars[i].is_alphabetic() {
                i += 1;
            }
            out.push(chars[s..i].iter().collect());
        } else if c.is_numeric() {
            out.push(c.to_string());
            i += 1;
        } else {
            let s = i;
            while i < chars.len() && !chars[i].is_whitespace() && !chars[i].is_alphanumeric() {
                i += 1;
            }
            out.push(chars[s..i].iter().collect());
        }
    }
    out
}

impl Tokenizer {
    fn bpe(&self, word: &str) -> Vec<String> {
        let mut syms: Vec<String> = word.bytes().map(|b| self.byte_enc[b as usize].to_string()).collect();
        if let Some(last) = syms.last_mut() {
            last.push_str("</w>");
        }
        loop {
            let mut best: Option<(usize, usize)> = None;
            for i in 0..syms.len().saturating_sub(1) {
                if let Some(r) = self.ranks.get(&(syms[i].clone(), syms[i + 1].clone())) {
                    if best.map_or(true, |b| *r < b.0) {
                        best = Some((*r, i));
                    }
                }
            }
            let Some((_, i)) = best else { break };
            let merged = format!("{}{}", syms[i], syms[i + 1]);
            syms[i] = merged;
            syms.remove(i + 1);
        }
        syms
    }

    /// 77 token ids: BOS, text, EOS, then `pad` (EOS for SD 1.5 / SDXL encoder 1, "!"=0 for SDXL encoder 2).
    fn encode(&self, text: &str, pad: i32) -> Vec<i32> {
        const BOS: i32 = 49406;
        const EOS: i32 = 49407;
        let mut ids = vec![BOS];
        for w in pre_tokenize(text) {
            for t in self.bpe(&w) {
                if let Some(id) = self.vocab.get(&t) {
                    ids.push(*id);
                }
            }
        }
        ids.truncate(76);
        ids.push(EOS);
        ids.resize(77, pad);
        ids
    }
}

// ---------------------------------------------------------------------------
// Pipeline
// ---------------------------------------------------------------------------

fn encode_text(text: &str) -> Result<Vec<f16>> {
    let tok = tokenizer("sd15-inpaint/tokenizer")?;
    let ids = tok.encode(text, 49407);
    let s = session("sd15-inpaint/text_encoder/model.onnx", true)?;
    let mut sess = s.lock();
    let out = sess.run(ort::inputs!["input_ids" => Tensor::from_array(([1usize, 77], ids))?])?;
    let (_, d) = out["last_hidden_state"].try_extract_tensor::<f16>()?;
    Ok(d.to_vec())
}

fn randn(rng: &mut StdRng) -> f32 {
    let u1: f32 = rng.random::<f32>().max(1e-7);
    let u2: f32 = rng.random::<f32>();
    (-2.0 * u1.ln()).sqrt() * (2.0 * std::f32::consts::PI * u2).cos()
}

/// Inpaint a 512x512 image. `mask` white = area to generate.
#[allow(clippy::too_many_arguments)]
pub fn inpaint(
    img: &RgbImage,
    mask: &GrayImage,
    init: Option<&RgbImage>,
    prompt: &str,
    seed: u64,
    steps: usize,
    guidance: f32,
    strength: f32,
    progress: &dyn Fn(usize, usize),
) -> Result<RgbImage> {
    require("sd15-inpaint")?;
    const S: usize = 512;
    const L: usize = 64;
    if img.dimensions() != (S as u32, S as u32) {
        return Err(anyhow!("SD erwartet 512x512"));
    }
    let negative = "blurry, low quality, deformed, watermark, text, signature, frame, border";
    let cond = encode_text(prompt)?;
    let uncond = encode_text(negative)?;
    let mut ehs = uncond;
    ehs.extend_from_slice(&cond);

    // masked image -> latents
    let mut masked = vec![f16::ZERO; 3 * S * S];
    for (i, p) in img.pixels().enumerate() {
        let keep = mask.as_raw()[i] < 128;
        for c in 0..3 {
            let v = if keep { p[c] as f32 / 127.5 - 1.0 } else { 0.0 };
            masked[c * S * S + i] = f16::from_f32(v);
        }
    }
    let masked_lat: Vec<f32> = {
        let s = session("sd15-inpaint/vae_encoder/model.onnx", true)?;
        let mut sess = s.lock();
        let out = sess.run(ort::inputs!["sample" => Tensor::from_array(([1usize, 3, S, S], masked))?])?;
        let (_, d) = out["latent_sample"].try_extract_tensor::<f16>()?;
        d.iter().map(|v| v.to_f32() * 0.18215).collect()
    };
    // mask at latent resolution (any covered pixel in the 8x8 block)
    let mut mask_lat = vec![0f32; L * L];
    for y in 0..L {
        for x in 0..L {
            let mut m = 0u8;
            for dy in 0..8 {
                for dx in 0..8 {
                    m = m.max(mask.as_raw()[(y * 8 + dy) * S + x * 8 + dx]);
                }
            }
            mask_lat[y * L + x] = if m >= 128 { 1.0 } else { 0.0 };
        }
    }

    // DDIM schedule (scaled linear betas, "leading" spacing, offset 1)
    let (b0, b1) = (0.00085f64.sqrt(), 0.012f64.sqrt());
    let mut acp = Vec::with_capacity(1000);
    let mut prod = 1f64;
    for i in 0..1000 {
        let b = b0 + (b1 - b0) * i as f64 / 999.0;
        prod *= 1.0 - b * b;
        acp.push(prod);
    }
    let ratio = 1000 / steps;
    let all: Vec<usize> = (0..steps).map(|i| i * ratio + 1).rev().collect();
    // strength < 1: start from the noised init image (LaMa pre-fill or original) instead of pure noise
    let strength = strength.clamp(0.05, 1.0);
    let run_n = ((steps as f32 * strength).round() as usize).clamp(1, steps);
    let ts = &all[steps - run_n..];

    let mut rng = StdRng::seed_from_u64(seed);
    let noise: Vec<f32> = (0..4 * L * L).map(|_| randn(&mut rng)).collect();
    let mut lat: Vec<f32> = if strength < 0.999 {
        let src = init.unwrap_or(img);
        let mut px = vec![f16::ZERO; 3 * S * S];
        for (i, p) in src.pixels().enumerate() {
            for c in 0..3 {
                px[c * S * S + i] = f16::from_f32(p[c] as f32 / 127.5 - 1.0);
            }
        }
        let s = session("sd15-inpaint/vae_encoder/model.onnx", true)?;
        let mut sess = s.lock();
        let out = sess.run(ort::inputs!["sample" => Tensor::from_array(([1usize, 3, S, S], px))?])?;
        let (_, d) = out["latent_sample"].try_extract_tensor::<f16>()?;
        let a = acp[ts[0]] as f32;
        d.iter().zip(&noise).map(|(x, n)| a.sqrt() * x.to_f32() * 0.18215 + (1.0 - a).sqrt() * n).collect()
    } else {
        noise
    };

    let unet = session("sd15-inpaint/unet/model.onnx", true)?;
    for (k, &t) in ts.iter().enumerate() {
        let mut sample = vec![f16::ZERO; 2 * 9 * L * L];
        for b in 0..2 {
            let base = b * 9 * L * L;
            for i in 0..4 * L * L {
                sample[base + i] = f16::from_f32(lat[i]);
            }
            for i in 0..L * L {
                sample[base + 4 * L * L + i] = f16::from_f32(mask_lat[i]);
            }
            for i in 0..4 * L * L {
                sample[base + 5 * L * L + i] = f16::from_f32(masked_lat[i]);
            }
        }
        let eps: Vec<f32> = {
            let mut sess = unet.lock();
            let out = sess.run(ort::inputs![
                "sample" => Tensor::from_array(([2usize, 9, L, L], sample))?,
                "timestep" => Tensor::from_array(([2usize], vec![f16::from_f32(t as f32); 2]))?,
                "encoder_hidden_states" => Tensor::from_array(([2usize, 77, 768], ehs.clone()))?,
            ])?;
            let (_, d) = out["out_sample"].try_extract_tensor::<f16>()?;
            let n = 4 * L * L;
            (0..n).map(|i| {
                let u = d[i].to_f32();
                let c = d[n + i].to_f32();
                u + guidance * (c - u)
            }).collect()
        };
        let a_t = acp[t.min(999)] as f32;
        let prev = t as isize - ratio as isize;
        let a_prev = if prev >= 0 { acp[prev as usize] as f32 } else { acp[0] as f32 };
        for i in 0..lat.len() {
            let x0 = (lat[i] - (1.0 - a_t).sqrt() * eps[i]) / a_t.sqrt();
            lat[i] = a_prev.sqrt() * x0 + (1.0 - a_prev).sqrt() * eps[i];
        }
        progress(k + 1, ts.len() + 1);
    }

    // decode
    let dec: Vec<f16> = lat.iter().map(|v| f16::from_f32(v / 0.18215)).collect();
    let s = session("sd15-inpaint/vae_decoder/model.onnx", true)?;
    let mut sess = s.lock();
    let out = sess.run(ort::inputs!["latent_sample" => Tensor::from_array(([1usize, 4, L, L], dec))?])?;
    let (_, d) = out["sample"].try_extract_tensor::<f16>()?;
    let mut rgb = vec![0u8; S * S * 3];
    for i in 0..S * S {
        for c in 0..3 {
            let v = (d[c * S * S + i].to_f32() / 2.0 + 0.5).clamp(0.0, 1.0);
            rgb[i * 3 + c] = (v * 255.0 + 0.5) as u8;
        }
    }
    progress(ts.len() + 1, ts.len() + 1);
    Ok(RgbImage::from_raw(S as u32, S as u32, rgb).unwrap())
}

// ---------------------------------------------------------------------------
// SDXL inpainting (1024x1024, fp16 UNet/VAE on GPU, fp32 text encoders on CPU)
// ---------------------------------------------------------------------------

pub const XL: &str = "sdxl-inpaint";
/// Working resolution. 1024 is native; lower sizes (768) run faster but give a dark haze in the hole.
pub fn xl_size() -> u32 {
    std::env::var("IMAGESTUDIO_XL_SIZE").ok().and_then(|v| v.parse().ok()).map(|v: u32| v / 64 * 64).unwrap_or(1024)
}
const XL_SCALE: f32 = 0.13025;

/// Penultimate hidden states of both CLIP encoders (concatenated to 2048) and the pooled embedding.
fn encode_text_xl(text: &str) -> Result<(Vec<f16>, Vec<f16>)> {
    let ids1 = tokenizer("sdxl-inpaint/tokenizer")?.encode(text, 49407);
    let ids2 = tokenizer("sdxl-inpaint/tokenizer_2")?.encode(text, 0);
    let h1: Vec<f32> = {
        let s = session("sdxl-inpaint/text_encoder/model.onnx", false)?;
        let mut sess = s.lock();
        let out = sess.run(ort::inputs!["input_ids" => Tensor::from_array(([1usize, 77], ids1))?])?;
        out["hidden"].try_extract_tensor::<f32>()?.1.to_vec()
    };
    let (h2, pooled): (Vec<f32>, Vec<f32>) = {
        let s = session("sdxl-inpaint/text_encoder_2/model.onnx", false)?;
        let mut sess = s.lock();
        let out = sess.run(ort::inputs!["input_ids" => Tensor::from_array(([1usize, 77], ids2))?])?;
        (out["hidden"].try_extract_tensor::<f32>()?.1.to_vec(), out["pooled"].try_extract_tensor::<f32>()?.1.to_vec())
    };
    let mut ehs = Vec::with_capacity(77 * 2048);
    for t in 0..77 {
        ehs.extend(h1[t * 768..(t + 1) * 768].iter().map(|v| f16::from_f32(*v)));
        ehs.extend(h2[t * 1280..(t + 1) * 1280].iter().map(|v| f16::from_f32(*v)));
    }
    Ok((ehs, pooled.iter().map(|v| f16::from_f32(*v)).collect()))
}

fn vae_encode_xl(img: &[f16], s: usize) -> Result<Vec<f32>> {
    let sess = session("sdxl-inpaint/vae_encoder/model.onnx", true)?;
    let mut sess = sess.lock();
    let out = sess.run(ort::inputs!["sample" => Tensor::from_array(([1usize, 3, s, s], img.to_vec()))?])?;
    let (_, d) = out["latent"].try_extract_tensor::<f16>()?;
    Ok(d.iter().map(|v| v.to_f32() * XL_SCALE).collect())
}

/// Inpaint a square image (side = xl_size()) with SDXL. `mask` white = area to generate.
/// `strength` < 1 keeps the original structure under the mask (img2img-style partial denoise).
#[allow(clippy::too_many_arguments)]
pub fn inpaint_xl(
    img: &RgbImage,
    mask: &GrayImage,
    prompt: &str,
    negative: &str,
    seed: u64,
    steps: usize,
    guidance: f32,
    strength: f32,
    progress: &dyn Fn(usize, usize),
) -> Result<RgbImage> {
    require(XL)?;
    let s = img.width() as usize;
    let l = s / 8;
    if img.height() as usize != s || s % 64 != 0 {
        return Err(anyhow!("SDXL erwartet ein quadratisches Bild (Vielfaches von 64)"));
    }
    // keep VRAM for SDXL: drop every other GPU model
    evict(|k| !k.starts_with("sdxl-inpaint/") && k.ends_with("|true"));

    let (cond, cond_pool) = encode_text_xl(prompt)?;
    let (unc, unc_pool) = encode_text_xl(negative)?;

    // full image and masked image -> latents
    let mut full = vec![f16::ZERO; 3 * s * s];
    let mut masked = vec![f16::ZERO; 3 * s * s];
    for (i, p) in img.pixels().enumerate() {
        let keep = mask.as_raw()[i] < 128;
        for c in 0..3 {
            let v = p[c] as f32 / 127.5 - 1.0;
            full[c * s * s + i] = f16::from_f32(v);
            masked[c * s * s + i] = f16::from_f32(if keep { v } else { 0.0 });
        }
    }
    let masked_lat = vae_encode_xl(&masked, s)?;
    // SDXL-Inpainting 0.1 shows a colour haze at exactly 1.0 (pure noise); 0.99 is the recommended maximum
    let strength = strength.clamp(0.05, 0.99);
    let image_lat = if strength < 0.999 { Some(vae_encode_xl(&full, s)?) } else { None };
    let mut mask_lat = vec![0f32; l * l];
    for y in 0..l {
        for x in 0..l {
            let mut m = 0u8;
            for dy in 0..8 {
                for dx in 0..8 {
                    m = m.max(mask.as_raw()[(y * 8 + dy) * s + x * 8 + dx]);
                }
            }
            mask_lat[y * l + x] = if m >= 128 { 1.0 } else { 0.0 };
        }
    }

    // DDIM schedule (scaled linear betas, "leading" spacing, offset 1), truncated by strength
    let (b0, b1) = (0.00085f64.sqrt(), 0.012f64.sqrt());
    let mut acp = Vec::with_capacity(1000);
    let mut prod = 1f64;
    for i in 0..1000 {
        let b = b0 + (b1 - b0) * i as f64 / 999.0;
        prod *= 1.0 - b * b;
        acp.push(prod);
    }
    let ratio = 1000 / steps;
    let all: Vec<usize> = (0..steps).map(|i| i * ratio + 1).rev().collect();
    let run_n = ((steps as f32 * strength).round() as usize).clamp(1, steps);
    let ts = &all[steps - run_n..];

    let mut rng = StdRng::seed_from_u64(seed);
    let noise: Vec<f32> = (0..4 * l * l).map(|_| randn(&mut rng)).collect();
    let mut lat: Vec<f32> = match &image_lat {
        Some(il) => {
            let a = acp[ts[0]] as f32;
            il.iter().zip(&noise).map(|(x, n)| a.sqrt() * x + (1.0 - a).sqrt() * n).collect()
        }
        None => noise,
    };

    let time_ids: Vec<f16> = [s, s, 0, 0, s, s].iter().map(|v| f16::from_f32(*v as f32)).collect();
    let unet = session("sdxl-inpaint/unet/model.onnx", true)?;
    let total = ts.len() + 1;
    for (k, &t) in ts.iter().enumerate() {
        let mut sample = vec![f16::ZERO; 9 * l * l];
        for i in 0..4 * l * l {
            sample[i] = f16::from_f32(lat[i]);
            sample[5 * l * l + i] = f16::from_f32(masked_lat[i]);
        }
        for i in 0..l * l {
            sample[4 * l * l + i] = f16::from_f32(mask_lat[i]);
        }
        // CFG as two batch-1 passes (lower peak VRAM than batch 2)
        let eval = |ehs: &Vec<f16>, pool: &Vec<f16>| -> Result<Vec<f32>> {
            let mut sess = unet.lock();
            let out = sess.run(ort::inputs![
                "sample" => Tensor::from_array(([1usize, 9, l, l], sample.clone()))?,
                "timestep" => Tensor::from_array(([1usize], vec![f16::from_f32(t as f32)]))?,
                "ehs" => Tensor::from_array(([1usize, 77, 2048], ehs.clone()))?,
                "text_embeds" => Tensor::from_array(([1usize, 1280], pool.clone()))?,
                "time_ids" => Tensor::from_array(([1usize, 6], time_ids.clone()))?,
            ])?;
            let (_, d) = out["out_sample"].try_extract_tensor::<f16>()?;
            Ok(d.iter().map(|v| v.to_f32()).collect())
        };
        let u = eval(&unc, &unc_pool)?;
        let c = eval(&cond, &cond_pool)?;
        let a_t = acp[t.min(999)] as f32;
        let prev = t as isize - ratio as isize;
        let a_prev = if prev >= 0 { acp[prev as usize] as f32 } else { acp[0] as f32 };
        for i in 0..lat.len() {
            let eps = u[i] + guidance * (c[i] - u[i]);
            let x0 = (lat[i] - (1.0 - a_t).sqrt() * eps) / a_t.sqrt();
            lat[i] = a_prev.sqrt() * x0 + (1.0 - a_prev).sqrt() * eps;
        }
        progress(k + 1, total);
    }

    let dec: Vec<f16> = lat.iter().map(|v| f16::from_f32(v / XL_SCALE)).collect();
    let sess = session("sdxl-inpaint/vae_decoder/model.onnx", true)?;
    let mut sess = sess.lock();
    let out = sess.run(ort::inputs!["latent" => Tensor::from_array(([1usize, 4, l, l], dec))?])?;
    let (_, d) = out["sample"].try_extract_tensor::<f16>()?;
    let mut rgb = vec![0u8; s * s * 3];
    for i in 0..s * s {
        for c in 0..3 {
            let v = (d[c * s * s + i].to_f32() / 2.0 + 0.5).clamp(0.0, 1.0);
            rgb[i * 3 + c] = (v * 255.0 + 0.5) as u8;
        }
    }
    progress(total, total);
    Ok(RgbImage::from_raw(s as u32, s as u32, rgb).unwrap())
}
