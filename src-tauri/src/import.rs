//! Folder scanning, import (add in place or copy) and background thumbnail generation.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::catalog::{Library, NewPhoto};
use crate::preview;

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    pub total: usize,
    pub raw: usize,
    pub images: usize,
    pub pairs: usize,
    pub already: usize,
    pub bytes: u64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ImportOptions {
    pub source: String,
    /// "add" (in place) or "copy"
    pub mode: String,
    pub dest: Option<String>,
    /// group RAW+JPEG with the same name into one photo (RAW is primary)
    pub pair_raw_jpg: bool,
    pub recursive: bool,
    pub target_import_id: Option<i64>,
}

struct Found {
    path: PathBuf,
    sidecar: Option<PathBuf>,
    ext: String,
    is_raw: bool,
    size: u64,
    mtime: i64,
}

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn collect(source: &Path, recursive: bool, pair: bool) -> Vec<Found> {
    let walker = walkdir::WalkDir::new(source).max_depth(if recursive { 64 } else { 1 }).follow_links(false);
    let mut groups: HashMap<(PathBuf, String), Vec<PathBuf>> = HashMap::new();
    for e in walker.into_iter().filter_map(|e| e.ok()) {
        if !e.file_type().is_file() {
            continue;
        }
        let p = e.path().to_path_buf();
        let ext = ext_of(&p);
        if !preview::is_supported_ext(&ext) {
            continue;
        }
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if name.starts_with("._") {
            continue; // macOS resource forks on SD cards
        }
        let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let dir = p.parent().map(|d| d.to_path_buf()).unwrap_or_default();
        groups.entry((dir, stem)).or_default().push(p);
    }
    let mut out = Vec::new();
    for (_, files) in groups {
        let raw = files.iter().find(|p| preview::is_raw_ext(&ext_of(p))).cloned();
        let jpg = files.iter().find(|p| matches!(ext_of(p).as_str(), "jpg" | "jpeg" | "hif" | "heic")).cloned();
        let mut push = |path: PathBuf, sidecar: Option<PathBuf>| {
            let md = std::fs::metadata(&path).ok();
            let ext = ext_of(&path);
            out.push(Found {
                is_raw: preview::is_raw_ext(&ext),
                ext,
                size: md.as_ref().map(|m| m.len()).unwrap_or(0),
                mtime: md
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0),
                path,
                sidecar,
            });
        };
        if pair && raw.is_some() && jpg.is_some() {
            push(raw.clone().unwrap(), jpg.clone());
            for f in files {
                if Some(&f) != raw.as_ref() && Some(&f) != jpg.as_ref() {
                    push(f, None);
                }
            }
        } else {
            for f in files {
                push(f, None);
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

pub fn scan(lib: &Library, source: &str, recursive: bool, pair: bool) -> Result<ScanResult> {
    let files = collect(Path::new(source), recursive, pair);
    let mut r = ScanResult { total: files.len(), ..Default::default() };
    for f in &files {
        if f.is_raw {
            r.raw += 1;
        } else {
            r.images += 1;
        }
        if f.sidecar.is_some() {
            r.pairs += 1;
        }
        r.bytes += f.size;
        if lib.has_path(&f.path.to_string_lossy())? {
            r.already += 1;
        }
    }
    Ok(r)
}

fn mtime_iso(secs: i64) -> Option<String> {
    chrono::DateTime::from_timestamp(secs, 0)
        .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%dT%H:%M:%S").to_string())
}

/// Capture date for sorting copies into dated folders.
fn quick_date(f: &Found) -> String {
    let meta = if f.is_raw {
        rawler::rawsource::RawSource::new(&f.path).ok().and_then(|s| preview::raw_meta(&s))
    } else {
        std::fs::read(&f.path).ok().and_then(|b| preview::exif_from_container(&b))
    };
    meta.and_then(|m| m.capture_time)
        .or_else(|| mtime_iso(f.mtime))
        .map(|s| s[..10].to_string())
        .unwrap_or_else(|| "unbekannt".into())
}

fn copy_into(src: &Path, dest_dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dest_dir)?;
    let target = dest_dir.join(src.file_name().unwrap_or_default());
    if let (Ok(a), Ok(b)) = (std::fs::metadata(src), std::fs::metadata(&target)) {
        if a.len() == b.len() {
            return Ok(target); // already copied
        }
    }
    std::fs::copy(src, &target)?;
    Ok(target)
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ImportProgress {
    import_id: i64,
    done: usize,
    total: usize,
    added: usize,
    finished: bool,
    error: Option<String>,
}

pub fn run_import(app: AppHandle, lib: Arc<Library>, opts: ImportOptions, thumbs: Sender<ThumbJob>) -> Result<i64> {
    let source = PathBuf::from(&opts.source);
    let files = collect(&source, opts.recursive, opts.pair_raw_jpg);
    let import_id = match opts.target_import_id {
        Some(id) => id,
        None => lib.create_import(&opts.source, &opts.mode)?,
    };
    let total = files.len();
    std::thread::spawn(move || {
        let mut added = 0usize;
        let mut done = 0usize;
        let mut last_emit = Instant::now();
        let mut error = None;
        for chunk in files.chunks(64) {
            let mut items = Vec::with_capacity(chunk.len());
            for f in chunk {
                let (path, sidecar) = if opts.mode == "copy" {
                    let dest_root = PathBuf::from(opts.dest.clone().unwrap_or_default());
                    let date = quick_date(f);
                    let dir = dest_root.join(&date[..4.min(date.len())]).join(&date);
                    match copy_into(&f.path, &dir) {
                        Ok(p) => {
                            let sc = f.sidecar.as_ref().and_then(|s| copy_into(s, &dir).ok());
                            (p, sc)
                        }
                        Err(e) => {
                            error = Some(format!("{}: {e}", f.path.display()));
                            continue;
                        }
                    }
                } else {
                    (f.path.clone(), f.sidecar.clone())
                };
                items.push(NewPhoto {
                    folder: path.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
                    filename: path.file_name().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
                    path: path.to_string_lossy().to_string(),
                    sidecar: sidecar.map(|s| s.to_string_lossy().to_string()),
                    ext: f.ext.clone(),
                    is_raw: f.is_raw,
                    file_size: f.size as i64,
                    mtime: f.mtime,
                    capture_time: mtime_iso(f.mtime),
                });
            }
            done += chunk.len();
            match lib.insert_photos(import_id, &items) {
                Ok(ids) => {
                    added += ids.len();
                    if !ids.is_empty() {
                        let _ = thumbs.send(ThumbJob { lib: lib.clone(), ids });
                    }
                }
                Err(e) => error = Some(e.to_string()),
            }
            if last_emit.elapsed() > Duration::from_millis(150) {
                last_emit = Instant::now();
                let _ = app.emit(
                    "import-progress",
                    ImportProgress { import_id, done, total, added, finished: false, error: error.clone() },
                );
            }
        }
        let _ = lib.finish_import(import_id);
        let _ = app.emit("import-progress", ImportProgress { import_id, done, total, added, finished: true, error });
    });
    Ok(import_id)
}

// ---------------------------------------------------------------------------
// Thumbnail worker
// ---------------------------------------------------------------------------

pub struct ThumbJob {
    pub lib: Arc<Library>,
    pub ids: Vec<i64>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ThumbsReady {
    library: String,
    ids: Vec<i64>,
    remaining: usize,
}

pub fn start_thumb_worker(app: AppHandle) -> Sender<ThumbJob> {
    let (tx, rx): (Sender<ThumbJob>, Receiver<ThumbJob>) = channel();
    std::thread::Builder::new()
        .name("thumbs".into())
        .spawn(move || {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(std::thread::available_parallelism().map(|n| n.get().saturating_sub(2).max(2)).unwrap_or(4))
                .build()
                .expect("thread pool");
            let mut queue: Vec<(Arc<Library>, i64)> = Vec::new();
            loop {
                if queue.is_empty() {
                    match rx.recv() {
                        Ok(job) => queue.extend(job.ids.into_iter().map(|i| (job.lib.clone(), i))),
                        Err(_) => return,
                    }
                }
                while let Ok(job) = rx.try_recv() {
                    queue.extend(job.ids.into_iter().map(|i| (job.lib.clone(), i)));
                }
                let n = queue.len().min(pool.current_num_threads() * 2);
                let batch: Vec<(Arc<Library>, i64)> = queue.drain(..n).collect();
                let lib = batch[0].0.clone();
                let done: Vec<i64> = pool.install(|| {
                    batch
                        .par_iter()
                        .filter_map(|(lib, id)| {
                            let (path, is_raw, _) = lib.photo_path(*id).ok()?;
                            let r = preview::generate(
                                Path::new(&path),
                                is_raw,
                                &lib.cache_path("t", *id),
                                &lib.cache_path("p", *id),
                            );
                            match r {
                                Ok(meta) => {
                                    let _ = lib.update_meta(*id, &meta);
                                }
                                Err(e) => {
                                    eprintln!("thumb {path}: {e:#}");
                                    let _ = lib.mark_thumb_failed(*id);
                                }
                            }
                            Some(*id)
                        })
                        .collect()
                });
                let _ = app.emit(
                    "thumbs-ready",
                    ThumbsReady { library: lib.root.to_string_lossy().to_string(), ids: done, remaining: queue.len() },
                );
            }
        })
        .expect("spawn thumb worker");
    tx
}
