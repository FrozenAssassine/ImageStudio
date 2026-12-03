//! Local AI: model registry/download, ONNX Runtime sessions (DirectML GPU, CPU fallback).

pub mod denoise;
pub mod inpaint;
pub mod segment;
pub mod sd;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use anyhow::{anyhow, bail, Context, Result};
use ort::environment::Environment;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use parking_lot::Mutex;
use serde::Serialize;

pub struct ModelDef {
    pub id: &'static str,
    pub name: &'static str,
    pub purpose: &'static str,
    pub license: &'static str,
    /// (relative path, repo, file in repo, size in bytes). Empty repo = converted locally
    /// (tools/export_sdxl_inpaint.py), size 0 = any size.
    pub files: &'static [(&'static str, &'static str, &'static str, u64)],
}

const SD_REPO: &str = "RanaLLC/stable-diffusion-v1-5-inpainting-onnx-fp16";

pub const MODELS: &[ModelDef] = &[
    ModelDef {
        id: "drunet",
        name: "DRUNet (Farbe)",
        purpose: "KI-Rauschentfernung",
        license: "MIT",
        files: &[("drunet/drunet_color.onnx", "synthscript/drunet-color-onnx", "drunet_color.onnx", 130_589_232)],
    },
    ModelDef {
        id: "birefnet",
        name: "BiRefNet lite",
        purpose: "Motiv auswählen",
        license: "MIT",
        files: &[("birefnet/model.onnx", "onnx-community/BiRefNet_lite-ONNX", "onnx/model.onnx", 224_005_088)],
    },
    ModelDef {
        id: "segformer",
        name: "SegFormer-B3 ADE20K",
        purpose: "Himmel & Objekte auswählen",
        license: "NVIDIA (nicht-kommerziell)",
        files: &[
            ("segformer/model.onnx", "onnx-community/segformer-b3-finetuned-ade-512-512-ONNX", "onnx/model.onnx", 190_133_539),
            ("segformer/config.json", "onnx-community/segformer-b3-finetuned-ade-512-512-ONNX", "config.json", 6_912),
        ],
    },
    ModelDef {
        id: "lama",
        name: "Big-LaMa",
        purpose: "Entfernen (Retusche)",
        license: "Apache-2.0",
        files: &[("lama/lama_fp32.onnx", "Carve/LaMa-ONNX", "lama_fp32.onnx", 208_044_816)],
    },
    ModelDef {
        id: "sd15-inpaint",
        name: "Stable Diffusion 1.5 Inpainting (fp16)",
        purpose: "Generatives Füllen",
        license: "CreativeML OpenRAIL-M",
        files: &[
            ("sd15-inpaint/tokenizer/vocab.json", SD_REPO, "tokenizer/vocab.json", 1_059_962),
            ("sd15-inpaint/tokenizer/merges.txt", SD_REPO, "tokenizer/merges.txt", 524_619),
            ("sd15-inpaint/text_encoder/model.onnx", SD_REPO, "text_encoder/model.onnx", 246_368_629),
            ("sd15-inpaint/vae_encoder/model.onnx", SD_REPO, "vae_encoder/model.onnx", 68_430_178),
            ("sd15-inpaint/vae_decoder/model.onnx", SD_REPO, "vae_decoder/model.onnx", 99_093_889),
            ("sd15-inpaint/unet/model.onnx", SD_REPO, "unet/model.onnx", 1_720_173_976),
        ],
    },
    ModelDef {
        id: "sdxl-inpaint",
        name: "SDXL Inpainting 0.1 (fp16)",
        purpose: "Generatives Füllen (hohe Qualität)",
        license: "CreativeML OpenRAIL++-M",
        files: XL_FILES,
    },
];

const XL_FILES: &[(&str, &str, &str, u64)] = &[
    ("sdxl-inpaint/tokenizer/vocab.json", "", "", 0),
    ("sdxl-inpaint/tokenizer/merges.txt", "", "", 0),
    ("sdxl-inpaint/tokenizer_2/vocab.json", "", "", 0),
    ("sdxl-inpaint/tokenizer_2/merges.txt", "", "", 0),
    ("sdxl-inpaint/text_encoder/model.onnx", "", "", 0),
    ("sdxl-inpaint/text_encoder_2/model.onnx", "", "", 0),
    ("sdxl-inpaint/text_encoder_2/model.onnx.data", "", "", 0),
    ("sdxl-inpaint/vae_encoder/model.onnx", "", "", 0),
    ("sdxl-inpaint/vae_decoder/model.onnx", "", "", 0),
    ("sdxl-inpaint/unet/model.onnx", "", "", 0),
    ("sdxl-inpaint/unet/model.onnx.data", "", "", 0),
];

pub fn models_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(".")).join("ImageStudio").join("models")
}

pub fn model_path(rel: &str) -> PathBuf {
    models_dir().join(rel)
}

fn def(id: &str) -> Result<&'static ModelDef> {
    MODELS.iter().find(|m| m.id == id).ok_or_else(|| anyhow!("Unbekanntes Modell {id}"))
}

pub fn installed(id: &str) -> bool {
    def(id).map(|d| d.files.iter().all(|(rel, _, _, size)| {
        std::fs::metadata(model_path(rel)).map(|m| *size == 0 || m.len() == *size).unwrap_or(false)
    }))
    .unwrap_or(false)
}

pub fn require(id: &str) -> Result<()> {
    if installed(id) {
        Ok(())
    } else {
        let d = def(id)?;
        bail!("MODEL_MISSING:{}:{}", d.id, d.name)
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    id: String,
    name: String,
    purpose: String,
    size_mb: u64,
    installed: bool,
    license: String,
}

pub fn list() -> Vec<ModelInfo> {
    MODELS
        .iter()
        .map(|m| ModelInfo {
            id: m.id.into(),
            name: m.name.into(),
            purpose: m.purpose.into(),
            size_mb: m.files.iter().map(|f| f.3).sum::<u64>() / 1_000_000,
            installed: installed(m.id),
            license: m.license.into(),
        })
        .collect()
}

/// Download a model's files. `progress(done_bytes, total_bytes)`.
pub fn download(id: &str, progress: &dyn Fn(u64, u64)) -> Result<()> {
    let d = def(id)?;
    if d.files.iter().any(|f| f.1.is_empty()) {
        bail!("{} wird lokal konvertiert (tools/export_sdxl_inpaint.py), kein Download", d.name);
    }
    let total: u64 = d.files.iter().map(|f| f.3).sum();
    let mut done = 0u64;
    for (rel, repo, file, size) in d.files {
        let path = model_path(rel);
        if std::fs::metadata(&path).map(|m| m.len() == *size).unwrap_or(false) {
            done += size;
            continue;
        }
        std::fs::create_dir_all(path.parent().unwrap())?;
        let url = format!("https://huggingface.co/{repo}/resolve/main/{file}");
        let resp = ureq::get(&url).call().with_context(|| format!("Download {url}"))?;
        let mut reader = resp.into_body().into_reader();
        let tmp = path.with_extension("part");
        let mut out = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        let mut buf = vec![0u8; 1 << 20];
        let mut last = std::time::Instant::now();
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            done += n as u64;
            if last.elapsed().as_millis() > 200 {
                last = std::time::Instant::now();
                progress(done, total);
            }
        }
        out.flush()?;
        drop(out);
        std::fs::rename(&tmp, &path)?;
    }
    progress(total, total);
    Ok(())
}

// ---------------------------------------------------------------------------
// Sessions
// ---------------------------------------------------------------------------

fn env() -> &'static Environment {
    static ENV: OnceLock<Environment> = OnceLock::new();
    ENV.get_or_init(|| ort::init().with_name("imagestudio").build().expect("ONNX Runtime"))
}

pub type Shared = Arc<Mutex<Session>>;

fn sessions() -> &'static Mutex<HashMap<String, Shared>> {
    static S: OnceLock<Mutex<HashMap<String, Shared>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashMap::new()))
}

static PROVIDER: Mutex<String> = Mutex::new(String::new());

/// Load (or reuse) a session. `gpu=false` forces CPU (used for tiny models / fallbacks).
pub fn session(rel: &str, gpu: bool) -> Result<Shared> {
    let gpu = gpu && std::env::var("IMAGESTUDIO_CPU").is_err();
    let key = format!("{rel}|{gpu}");
    if let Some(s) = sessions().lock().get(&key) {
        return Ok(s.clone());
    }
    let path = model_path(rel);
    let mut b = Session::builder(env()).map_err(|e| anyhow!("{e}"))?;
    let level = match std::env::var("IMAGESTUDIO_OPT").ok().as_deref() {
        Some("0") => GraphOptimizationLevel::Disable,
        Some("1") => GraphOptimizationLevel::Level1,
        Some("2") => GraphOptimizationLevel::Level2,
        _ => GraphOptimizationLevel::Level3,
    };
    b = b.with_optimization_level(level).map_err(|e| anyhow!("{e}"))?;
    if gpu {
        // DirectML requires these settings
        b = b
            .with_memory_pattern(false)
            .map_err(|e| anyhow!("{e}"))?
            .with_parallel_execution(false)
            .map_err(|e| anyhow!("{e}"))?
            .with_execution_providers([ort::ep::DirectML::default().build()])
            .map_err(|e| anyhow!("{e}"))?;
    }
    let s = b.commit_from_file(&path).map_err(|e| anyhow!("Modell laden {}: {e}", path.display()))?;
    *PROVIDER.lock() = if gpu { "DirectML (GPU)".into() } else { "CPU".into() };
    let s = Arc::new(Mutex::new(s));
    sessions().lock().insert(key, s.clone());
    Ok(s)
}

/// Drop cached sessions whose key ("<rel>|<gpu>") matches, freeing their (V)RAM.
pub fn evict(pred: impl Fn(&str) -> bool) {
    sessions().lock().retain(|k, _| !pred(k));
}

pub fn provider() -> String {
    let p = PROVIDER.lock().clone();
    if p.is_empty() {
        "DirectML (GPU), noch nicht initialisiert".into()
    } else {
        p
    }
}

/// Print model inputs/outputs (developer aid: `--models`).
pub fn describe_all() {
    for m in MODELS {
        for (rel, ..) in m.files.iter().filter(|f| f.0.ends_with(".onnx")) {
            if !model_path(rel).exists() {
                println!("{rel}: nicht installiert");
                continue;
            }
            match session(rel, false) {
                Ok(s) => {
                    let s = s.lock();
                    println!("{rel}");
                    for i in s.inputs() {
                        println!("  in  {} : {}", i.name(), i.dtype());
                    }
                    for o in s.outputs() {
                        println!("  out {} : {}", o.name(), o.dtype());
                    }
                }
                Err(e) => println!("{rel}: {e}"),
            }
        }
    }
}
