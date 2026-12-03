mod ai;
mod catalog;
mod develop;
mod export;
mod headerless;
mod import;
mod look;
mod mcp;
mod preview;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, OnceLock};

use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use tauri::http::{Response as HttpResponse, StatusCode};
use tauri::ipc::{InvokeBody, Request, Response};
use tauri::{AppHandle, Emitter, Manager, State};

use catalog::{HistoryRow, ImportRow, Library, PhotoRow, PresetRow};
use develop::{DevCache, DevelopInfo, Recipe};
use export::ExportOptions;
use import::{ImportOptions, ScanResult, ThumbJob};

type CmdResult<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    format!("{e:#}")
}

// ---------------------------------------------------------------------------
// App config (current + recent libraries)
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Default, Clone)]
struct Config {
    current: Option<String>,
    recent: Vec<String>,
}

/// Settings folder; IMAGESTUDIO_CONFIG_DIR overrides it (tests with a separate library).
fn config_dir() -> PathBuf {
    std::env::var_os("IMAGESTUDIO_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("ImageStudio"))
}

fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

fn load_config() -> Config {
    std::fs::read_to_string(config_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save_config(c: &Config) {
    let p = config_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, serde_json::to_string_pretty(c).unwrap_or_default());
}

fn default_library_path() -> PathBuf {
    dirs::picture_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("ImageStudio")
        .join("Library")
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

struct AppState {
    lib: RwLock<Arc<Library>>,
    config: Mutex<Config>,
    dev: DevCache,
    thumbs: Mutex<Option<Sender<ThumbJob>>>,
    exports: Mutex<HashMap<String, ExportOptions>>,
}

impl AppState {
    fn lib(&self) -> Arc<Library> {
        self.lib.read().clone()
    }
    fn enqueue_thumbs(&self, lib: Arc<Library>, ids: Vec<i64>) {
        if let Some(tx) = self.thumbs.lock().as_ref() {
            let _ = tx.send(ThumbJob { lib, ids });
        }
    }
    fn switch_library(&self, path: &Path) -> anyhow::Result<()> {
        let lib = Arc::new(Library::open(path)?);
        let pending = lib.pending_thumbs().unwrap_or_default();
        *self.lib.write() = lib.clone();
        self.dev.invalidate();
        let mut c = self.config.lock();
        let p = path.to_string_lossy().to_string();
        c.current = Some(p.clone());
        c.recent.retain(|r| r != &p);
        c.recent.insert(0, p);
        c.recent.truncate(10);
        save_config(&c);
        drop(c);
        if !pending.is_empty() {
            self.enqueue_thumbs(lib, pending);
        }
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LibraryInfo {
    path: String,
    name: String,
    recent: Vec<String>,
}

fn library_info(s: &AppState) -> LibraryInfo {
    let lib = s.lib();
    LibraryInfo {
        path: lib.root.to_string_lossy().to_string(),
        name: lib.name(),
        recent: s.config.lock().recent.clone(),
    }
}

// ---------------------------------------------------------------------------
// Commands: library
// ---------------------------------------------------------------------------

#[tauri::command]
fn app_init(state: State<AppState>) -> LibraryInfo {
    library_info(&state)
}

#[tauri::command]
async fn library_open(state: State<'_, AppState>, path: String) -> CmdResult<LibraryInfo> {
    state.switch_library(Path::new(&path)).map_err(err)?;
    Ok(library_info(&state))
}

#[tauri::command]
fn library_is_library(path: String) -> bool {
    Path::new(&path).join(catalog::DB_FILE).exists()
}

#[tauri::command]
async fn get_photos(state: State<'_, AppState>, ids: Option<Vec<i64>>) -> CmdResult<Vec<PhotoRow>> {
    state.lib().photos(ids.as_deref()).map_err(err)
}

#[tauri::command]
fn get_imports(state: State<AppState>) -> CmdResult<Vec<ImportRow>> {
    state.lib().imports().map_err(err)
}

#[tauri::command]
fn set_flag(state: State<AppState>, ids: Vec<i64>, value: i64) -> CmdResult<()> {
    state.lib().set_field(&ids, "flag", value.into()).map_err(err)
}

#[tauri::command]
fn set_rating(state: State<AppState>, ids: Vec<i64>, value: i64) -> CmdResult<()> {
    state.lib().set_field(&ids, "rating", value.into()).map_err(err)
}

#[tauri::command]
fn set_label(state: State<AppState>, ids: Vec<i64>, value: String) -> CmdResult<()> {
    state.lib().set_field(&ids, "label", value.into()).map_err(err)
}

#[tauri::command]
async fn swap_source(state: State<'_, AppState>, id: i64) -> CmdResult<PhotoRow> {
    let lib = state.lib();
    lib.swap_source(id).map_err(err)?;
    state.dev.invalidate();
    let _ = std::fs::remove_file(lib.cache_path("p", id));
    let (path, is_raw, _) = lib.photo_path(id).map_err(err)?;
    let t = lib.cache_path("t", id);
    if let Ok(m) = preview::generate(Path::new(&path), is_raw, &t, &lib.cache_path("p", id)) {
        let _ = lib.update_meta(id, &m);
    }
    lib.photos(Some(&[id])).map_err(err)?.into_iter().next().ok_or_else(|| "Foto nicht gefunden".into())
}

#[tauri::command]
async fn remove_photos(state: State<'_, AppState>, ids: Vec<i64>) -> CmdResult<()> {
    state.lib().remove_photos(&ids).map_err(err)
}

#[tauri::command]
async fn rotate_photos(state: State<'_, AppState>, ids: Vec<i64>, cw: bool) -> CmdResult<()> {
    state.lib().rotate_photos(&ids, cw).map_err(err)?;
    for &id in &ids {
        state.dev.invalidate_photo(id);
    }
    Ok(())
}

#[tauri::command]
async fn merge_imports(state: State<'_, AppState>, source_id: i64, target_id: i64) -> CmdResult<()> {
    state.lib().merge_imports(source_id, target_id).map_err(err)
}

#[tauri::command]
fn reveal_in_explorer(path: String) -> CmdResult<()> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer").arg(format!("/select,{path}")).spawn().map_err(err)?;
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Commands: import
// ---------------------------------------------------------------------------

#[tauri::command]
async fn import_scan(state: State<'_, AppState>, source: String, recursive: bool, pair: bool) -> CmdResult<ScanResult> {
    let lib = state.lib();
    tauri::async_runtime::spawn_blocking(move || import::scan(&lib, &source, recursive, pair))
        .await
        .map_err(err)?
        .map_err(err)
}

#[tauri::command]
fn import_start(app: AppHandle, state: State<AppState>, opts: ImportOptions) -> CmdResult<i64> {
    let tx = state.thumbs.lock().clone().ok_or("Worker nicht bereit")?;
    import::run_import(app, state.lib(), opts, tx).map_err(err)
}

// ---------------------------------------------------------------------------
// Commands: edits, history, presets
// ---------------------------------------------------------------------------

#[tauri::command]
fn get_edits(state: State<AppState>, id: i64) -> CmdResult<Option<String>> {
    state.lib().get_edits(id).map_err(err)
}

#[tauri::command]
fn save_edits(state: State<AppState>, id: i64, edits: Option<String>, label: String) -> CmdResult<HistoryRow> {
    state.lib().save_edits(id, edits.as_deref(), &label).map_err(err)
}

#[tauri::command]
async fn save_edits_many(state: State<'_, AppState>, ids: Vec<i64>, edits: Vec<Option<String>>, label: String) -> CmdResult<()> {
    let lib = state.lib();
    for (id, e) in ids.iter().zip(edits.iter()) {
        lib.save_edits(*id, e.as_deref(), &label).map_err(err)?;
    }
    Ok(())
}

#[tauri::command]
fn set_edits_silent(state: State<AppState>, id: i64, edits: Option<String>) -> CmdResult<()> {
    state.lib().set_edits_silent(id, edits.as_deref()).map_err(err)
}

#[tauri::command]
async fn get_history(state: State<'_, AppState>, id: i64) -> CmdResult<Vec<HistoryRow>> {
    state.lib().history(id).map_err(err)
}

#[tauri::command]
fn clear_history(state: State<AppState>, id: i64) -> CmdResult<()> {
    state.lib().clear_history(id).map_err(err)
}

#[tauri::command]
async fn presets_list(state: State<'_, AppState>) -> CmdResult<Vec<PresetRow>> {
    state.lib().presets().map_err(err)
}

#[tauri::command]
fn preset_save(state: State<AppState>, name: String, group: String, edits: String) -> CmdResult<i64> {
    state.lib().save_preset(&name, &group, &edits).map_err(err)
}

#[tauri::command]
fn preset_delete(state: State<AppState>, id: i64) -> CmdResult<()> {
    state.lib().delete_preset(id).map_err(err)
}

/// Replace a photo's grid thumbnail with a rendering of the current edit (raw JPEG body).
#[tauri::command]
async fn save_thumb(state: State<'_, AppState>, request: Request<'_>) -> CmdResult<i64> {
    let id: i64 = header(&request, "x-id")?.parse().map_err(err)?;
    let InvokeBody::Raw(bytes) = request.body() else { return Err("expected raw body".into()) };
    let lib = state.lib();
    preview::save_thumb_bytes(&lib.cache_path("t", id), bytes).map_err(err)?;
    lib.bump_thumb(id).map_err(err)
}

fn header(req: &Request<'_>, name: &str) -> CmdResult<String> {
    req.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .ok_or_else(|| format!("missing header {name}"))
}

// ---------------------------------------------------------------------------
// Commands: develop
// ---------------------------------------------------------------------------

#[tauri::command]
async fn develop_load(app: AppHandle, id: i64, max: usize, recipe: Option<Recipe>) -> CmdResult<DevelopInfo> {
    let (path, is_raw, orientation) = app.state::<AppState>().lib().photo_path(id).map_err(err)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let lib = state.lib();
        let d = state.dev.get(id, Path::new(&path), is_raw, Some(orientation))?;
        let _ = lib.set_dims(id, d.info.full_width, d.info.full_height);
        let mut info = d.info.clone();
        if max > 0 {
            let r = recipe.unwrap_or_default();
            let src = develop::composed(&d, &lib.root, id, &r)?;
            let p = develop::proxy(&d, max, &src, &r.key());
            info.width = p.0;
            info.height = p.1;
        }
        Ok::<_, anyhow::Error>(info)
    })
    .await
    .map_err(err)?
    .map_err(err)
}

#[tauri::command]
async fn develop_pixels(app: AppHandle, id: i64, max: usize, full: bool, recipe: Option<Recipe>) -> CmdResult<Response> {
    let (path, is_raw, orientation) = app.state::<AppState>().lib().photo_path(id).map_err(err)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let lib = state.lib();
        let d = state.dev.get(id, Path::new(&path), is_raw, Some(orientation))?;
        let r = recipe.unwrap_or_default();
        let src = develop::composed(&d, &lib.root, id, &r)?;
        let bytes = if full || max == 0 {
            develop::to_bytes(&src)
        } else {
            develop::to_bytes(&develop::proxy(&d, max, &src, &r.key()).2)
        };
        Ok::<_, anyhow::Error>(Response::new(bytes))
    })
    .await
    .map_err(err)?
    .map_err(err)
}

#[tauri::command]
fn develop_prefetch(app: AppHandle, id: i64) -> CmdResult<()> {
    let (path, is_raw, orientation) = app.state::<AppState>().lib().photo_path(id).map_err(err)?;
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let _ = state.dev.get(id, Path::new(&path), is_raw, Some(orientation));
    });
    Ok(())
}

#[tauri::command]
async fn read_file(path: String) -> CmdResult<Response> {
    tauri::async_runtime::spawn_blocking(move || std::fs::read(&path).map(Response::new))
        .await
        .map_err(err)?
        .map_err(err)
}

// ---------------------------------------------------------------------------
// Commands: AI
// ---------------------------------------------------------------------------

fn new_key(prefix: &str) -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
    format!("{prefix}{t:x}{:04x}", rand::random::<u16>())
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct AiProgress {
    task: String,
    done: usize,
    total: usize,
}

fn emit_progress(app: &AppHandle, task: &str, done: usize, total: usize) {
    let _ = app.emit("ai-progress", AiProgress { task: task.into(), done, total });
}

#[tauri::command]
fn ai_models() -> Vec<ai::ModelInfo> {
    ai::list()
}

#[tauri::command]
fn ai_device() -> serde_json::Value {
    serde_json::json!({ "provider": ai::provider(), "detail": ai::models_dir().to_string_lossy() })
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct DownloadProgress {
    id: String,
    done: u64,
    total: u64,
    finished: bool,
    error: Option<String>,
}

#[tauri::command]
fn ai_download(app: AppHandle, ids: Vec<String>) {
    std::thread::spawn(move || {
        for id in ids {
            let a = app.clone();
            let idc = id.clone();
            let r = ai::download(&id, &move |done, total| {
                let _ = a.emit("ai-download", DownloadProgress { id: idc.clone(), done, total, finished: false, error: None });
            });
            let _ = app.emit(
                "ai-download",
                DownloadProgress { id, done: 0, total: 0, finished: true, error: r.err().map(|e| format!("{e:#}")) },
            );
        }
    });
}

/// Load the photo and its composed pixels (blocking helper for AI commands).
fn load_composed(app: &AppHandle, id: i64, recipe: &Recipe) -> anyhow::Result<(Arc<develop::Decoded>, Arc<Vec<u16>>, PathBuf)> {
    let state = app.state::<AppState>();
    let lib = state.lib();
    let (path, is_raw, orientation) = lib.photo_path(id)?;
    let d = state.dev.get(id, Path::new(&path), is_raw, Some(orientation))?;
    let src = develop::composed(&d, &lib.root, id, recipe)?;
    Ok((d, src, lib.root.clone()))
}

/// AI mask (subject / sky / semantic classes). Returns the mask key (PNG in the photo's AI folder).
#[tauri::command]
async fn ai_mask(app: AppHandle, id: i64, kind: String, classes: Vec<u32>, recipe: Option<Recipe>) -> CmdResult<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let r = recipe.unwrap_or_default();
        let (d, src, root) = load_composed(&app, id, &r)?;
        emit_progress(&app, "mask", 0, 1);
        let xf = develop::DisplayXform::new(&d.info, &src);
        let img = xf.render(&src, d.info.full_width, d.info.full_height, 1600);
        let mask = match kind.as_str() {
            "subject" => ai::segment::subject(&img)?,
            "sky" => ai::segment::semantic(&format!("{id}|{}", r.key()), &img, &[2])?,
            _ => ai::segment::semantic(&format!("{id}|{}", r.key()), &img, &classes)?,
        };
        let key = new_key("m");
        let dir = develop::ai_dir(&root, id);
        std::fs::create_dir_all(&dir)?;
        mask.save(dir.join(format!("{key}.png")))?;
        emit_progress(&app, "mask", 1, 1);
        Ok::<_, anyhow::Error>(key)
    })
    .await
    .map_err(err)?
    .map_err(err)
}

#[tauri::command]
async fn ai_denoise(app: AppHandle, id: i64, strength: Option<f32>) -> CmdResult<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (d, _, root) = load_composed(&app, id, &Recipe::default())?;
        let a = app.clone();
        let t0 = std::time::Instant::now();
        let (out, sigma) = ai::denoise::run(&d.info, &d.full, strength.unwrap_or(1.0), &move |done, total| {
            emit_progress(&a, "denoise", done, total)
        })?;
        eprintln!("denoise {}x{} sigma {sigma:.1} in {} ms", d.info.full_width, d.info.full_height, t0.elapsed().as_millis());
        let key = new_key("d");
        let dir = develop::ai_dir(&root, id);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(format!("{key}.f16")), develop::to_bytes(&out))?;
        Ok::<_, anyhow::Error>(key)
    })
    .await
    .map_err(err)?
    .map_err(err)
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Clone stamp (Kopierstempel): copy pixels from source = dest + (dx, dy) under the strokes.
#[tauri::command]
async fn clone_stamp(app: AppHandle, id: i64, recipe: Recipe, strokes: Vec<develop::CloneStroke>, dx: f32, dy: f32) -> CmdResult<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (d, src, root) = load_composed(&app, id, &recipe)?;
        let (fw, fh) = (d.info.full_width, d.info.full_height);
        let (x, y, w, h, rgb, alpha) =
            develop::clone_stamp(&src, fw, fh, &strokes, dx, dy).ok_or_else(|| anyhow::anyhow!("Leerer Stempelbereich"))?;
        let key = new_key("c");
        develop::write_patch(&develop::ai_dir(&root, id).join(format!("{key}.patch")), x, y, w, h, &rgb, &alpha)?;
        Ok::<_, anyhow::Error>(key)
    })
    .await
    .map_err(err)?
    .map_err(err)
}

/// Remove (empty prompt, LaMa) or generate (prompt, Stable Diffusion) inside a mask.
#[tauri::command]
async fn ai_inpaint(app: AppHandle, request: Request<'_>) -> CmdResult<String> {
    let id: i64 = header(&request, "x-id")?.parse().map_err(err)?;
    let mw: usize = header(&request, "x-w")?.parse().map_err(err)?;
    let mh: usize = header(&request, "x-h")?.parse().map_err(err)?;
    let seed: u64 = header(&request, "x-seed")?.parse().map_err(err)?;
    let prompt = pct_decode(&header(&request, "x-prompt").unwrap_or_default());
    let strength: f32 = header(&request, "x-strength").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
    let recipe: Recipe = serde_json::from_str(&pct_decode(&header(&request, "x-recipe")?)).map_err(err)?;
    // plain surface fill instead of AI: (dark, white, gain)
    let fill: Option<(bool, f32, f32)> = header(&request, "x-fill").ok().and_then(|v| serde_json::from_str(&v).ok());
    let InvokeBody::Raw(mask) = request.body() else { return Err("expected raw body".into()) };
    let mask = mask.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (d, src, root) = load_composed(&app, id, &recipe)?;
        let a = app.clone();
        let task = if prompt.trim().is_empty() { "remove" } else { "generate" };
        emit_progress(&app, task, 0, 1);
        let p = match &fill {
            Some((dark, white, gain)) => ai::inpaint::fill(&d.info, &src, &mask, mw, mh, *dark, *white, *gain)?,
            None => ai::inpaint::run(&d.info, &src, &mask, mw, mh, &prompt, seed, strength, &move |done, total| {
                emit_progress(&a, task, done, total)
            })?,
        };
        emit_progress(&app, task, 1, 1);
        let key = new_key("p");
        develop::write_patch(&develop::ai_dir(&root, id).join(format!("{key}.patch")), p.x, p.y, p.w, p.h, &p.rgb, &p.alpha)?;
        Ok::<_, anyhow::Error>(key)
    })
    .await
    .map_err(err)?
    .map_err(err)
}

/// Learn the camera JPEG look of a RAW photo. Returns the look key (`<library>/looks/<key>.lut`).
#[tauri::command]
async fn look_fit(app: AppHandle, id: i64) -> CmdResult<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let lib = state.lib();
        let row = lib.photos(Some(&[id]))?.into_iter().next().ok_or_else(|| anyhow::anyhow!("Foto nicht gefunden"))?;
        let d = state.dev.get(id, Path::new(&row.path), row.is_raw, Some(row.orientation))?;
        let jpeg = look::camera_jpeg(Path::new(&row.path), row.sidecar.as_deref())?;
        let lut = look::fit(&d.info, &d.full, &jpeg)?;
        let key = new_key("l");
        let dir = lib.root.join("looks");
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(format!("{key}.lut")), look::to_bytes(&lut))?;
        Ok::<_, anyhow::Error>(key)
    })
    .await
    .map_err(err)?
    .map_err(err)
}

#[tauri::command]
async fn look_get(state: State<'_, AppState>, key: String) -> CmdResult<Response> {
    if !key.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("ungültiger Schlüssel".into());
    }
    std::fs::read(state.lib().root.join("looks").join(format!("{key}.lut"))).map(Response::new).map_err(err)
}

/// Mean scene luminance (as-shot WB, linear Rec.2020) of the area covered by a mask.
#[tauri::command]
async fn sky_stats(app: AppHandle, id: i64, mask_key: String, recipe: Option<Recipe>) -> CmdResult<f32> {
    tauri::async_runtime::spawn_blocking(move || {
        let r = recipe.unwrap_or_default();
        let (d, src, root) = load_composed(&app, id, &r)?;
        let mask = image::open(develop::ai_dir(&root, id).join(format!("{mask_key}.png")))?.to_luma8();
        let (w, h) = (d.info.full_width, d.info.full_height);
        let (mw, mh) = mask.dimensions();
        let c = &d.info.cam_to_rgb;
        let mn = d.info.as_shot_wb.iter().cloned().fold(f32::INFINITY, f32::min).max(1e-6);
        let wb = if d.info.is_raw { d.info.as_shot_wb.map(|v| v / mn) } else { [1.0; 3] };
        let (mut sum, mut n) = (0f64, 0f64);
        for my in (0..mh).step_by(2) {
            for mx in (0..mw).step_by(2) {
                if mask.get_pixel(mx, my)[0] < 160 {
                    continue;
                }
                let x = (mx as usize * w / mw as usize).min(w - 1);
                let y = (my as usize * h / mh as usize).min(h - 1);
                let i = (y * w + x) * 3;
                let v = [src[i], src[i + 1], src[i + 2]].map(|b| half::f16::from_bits(b).to_f32());
                let v = [(v[0] * wb[0]).min(1.0), (v[1] * wb[1]).min(1.0), (v[2] * wb[2]).min(1.0)];
                let r = c[0] * v[0] + c[1] * v[1] + c[2] * v[2];
                let g = c[3] * v[0] + c[4] * v[1] + c[5] * v[2];
                let b = c[6] * v[0] + c[7] * v[1] + c[8] * v[2];
                sum += (0.2627 * r + 0.678 * g + 0.0593 * b) as f64;
                n += 1.0;
            }
        }
        Ok::<_, anyhow::Error>(if n > 0.0 { (sum / n) as f32 } else { 0.18 })
    })
    .await
    .map_err(err)?
    .map_err(err)
}

// ---------------------------------------------------------------------------
// Commands: export
// ---------------------------------------------------------------------------

#[tauri::command]
fn export_begin(state: State<AppState>, opts: ExportOptions) -> String {
    let token = format!("{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos());
    state.exports.lock().insert(token.clone(), opts);
    token
}

#[tauri::command]
async fn export_write(state: State<'_, AppState>, request: Request<'_>) -> CmdResult<String> {
    let token = header(&request, "x-token")?;
    let id: i64 = header(&request, "x-id")?.parse().map_err(err)?;
    let w: u32 = header(&request, "x-w")?.parse().map_err(err)?;
    let h: u32 = header(&request, "x-h")?.parse().map_err(err)?;
    let name = header(&request, "x-name").ok();
    let mut opts = state.exports.lock().get(&token).cloned().ok_or("Export-Token unbekannt")?;
    if let Some(n) = name {
        opts.name = n;
    }
    let InvokeBody::Raw(bytes) = request.body() else { return Err("expected raw body".into()) };
    let bytes = bytes.clone();
    let photo = state.lib().photos(Some(&[id])).map_err(err)?.into_iter().next().ok_or("Foto nicht gefunden")?;
    tauri::async_runtime::spawn_blocking(move || export::write(&opts, &photo, w, h, bytes))
        .await
        .map_err(err)?
        .map(|p| p.to_string_lossy().to_string())
        .map_err(err)
}

#[tauri::command]
fn export_end(state: State<AppState>, token: String) {
    state.exports.lock().remove(&token);
}

// ---------------------------------------------------------------------------
// Image protocol: http://thumb.localhost/{t|p}/{id}
// ---------------------------------------------------------------------------

fn serve_pool() -> &'static rayon::ThreadPool {
    static POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();
    POOL.get_or_init(|| rayon::ThreadPoolBuilder::new().num_threads(4).build().expect("pool"))
}

fn not_found() -> HttpResponse<Vec<u8>> {
    HttpResponse::builder().status(StatusCode::NOT_FOUND).body(Vec::new()).unwrap()
}

fn serve_image(app: &AppHandle, uri_path: &str) -> HttpResponse<Vec<u8>> {
    let state = app.state::<AppState>();
    let mut parts = uri_path.trim_start_matches('/').split('/');
    let (Some(kind), Some(id)) = (parts.next(), parts.next()) else { return not_found() };
    let Ok(id) = id.parse::<i64>() else { return not_found() };
    let lib = state.lib();
    if kind == "m" {
        // AI masks: /m/{photo}/{key}
        let Some(key) = parts.next() else { return not_found() };
        if !key.chars().all(|c| c.is_ascii_alphanumeric()) {
            return not_found();
        }
        return match std::fs::read(develop::ai_dir(&lib.root, id).join(format!("{key}.png"))) {
            Ok(bytes) => HttpResponse::builder()
                .header("Content-Type", "image/png")
                .header("Cache-Control", "max-age=31536000, immutable")
                .header("Access-Control-Allow-Origin", "*")
                .body(bytes)
                .unwrap(),
            Err(_) => not_found(),
        };
    }
    if kind != "t" && kind != "p" {
        return not_found();
    }
    let file = lib.cache_path(kind, id);
    if !file.exists() {
        let Ok((path, is_raw, _)) = lib.photo_path(id) else { return not_found() };
        let ok = if kind == "p" {
            preview::generate_preview(Path::new(&path), is_raw, &file).is_ok()
        } else {
            preview::generate(Path::new(&path), is_raw, &file, &lib.cache_path("p", id))
                .map(|m| lib.update_meta(id, &m))
                .is_ok()
        };
        if !ok {
            return not_found();
        }
    }
    match std::fs::read(&file) {
        Ok(bytes) => HttpResponse::builder()
            .header("Content-Type", "image/jpeg")
            .header("Cache-Control", "max-age=31536000, immutable")
            .header("Access-Control-Allow-Origin", "*")
            .body(bytes)
            .unwrap(),
        Err(_) => not_found(),
    }
}

// ---------------------------------------------------------------------------

/// `image-studio --selftest <files...>`: decode files and print timings (developer aid).
pub fn describe_models() {
    ai::describe_all();
}

/// `--aitest <raw>`: run every AI model once and write results to %TEMP%/imagestudio-aitest.
pub fn aitest(file: &str, what: &str) {
    let p = Path::new(file);
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let d = develop::decode(p, preview::is_raw_ext(&ext), None).expect("decode");
    let out = std::env::temp_dir().join("imagestudio-aitest");
    std::fs::create_dir_all(&out).unwrap();
    let xf = develop::DisplayXform::new(&d.info, &d.full);
    let img = xf.render(&d.full, d.info.full_width, d.info.full_height, 1600);
    img.save(out.join("display.jpg")).unwrap();
    let t = std::time::Instant::now();
    if what.contains('m') {
        match ai::segment::subject(&img) {
            Ok(m) => { m.save(out.join("subject.png")).unwrap(); println!("subject ok {} ms ({})", t.elapsed().as_millis(), ai::provider()); }
            Err(e) => println!("subject: {e:#}"),
        }
        let t = std::time::Instant::now();
        match ai::segment::semantic("t", &img, &[2]) {
            Ok(m) => { m.save(out.join("sky.png")).unwrap(); println!("sky ok {} ms", t.elapsed().as_millis()); }
            Err(e) => println!("sky: {e:#}"),
        }
        match ai::segment::semantic("t", &img, &[4, 9, 17]) {
            Ok(m) => { m.save(out.join("vegetation.png")).unwrap(); println!("vegetation ok"); }
            Err(e) => println!("veg: {e:#}"),
        }
    }
    let (w, h) = (d.info.full_width, d.info.full_height);
    // a blob in the image centre as test mask (256x?)
    let (mw, mh) = (256usize, 256 * h / w);
    let mut mask = vec![0u8; mw * mh];
    for y in 0..mh { for x in 0..mw {
        let dx = x as f32 - mw as f32 * 0.5; let dy = y as f32 - mh as f32 * 0.55;
        let rr: f32 = std::env::var("IMAGESTUDIO_R").ok().and_then(|v| v.parse().ok()).unwrap_or(14.0); if dx * dx + dy * dy < rr * rr { mask[y * mw + x] = 255; }
    }}
    let sd_prompt = std::env::var("IMAGESTUDIO_PROMPT").unwrap_or_else(|_| "a small red flower pot".into());
    for (name, prompt) in [("lama", ""), ("sd", sd_prompt.as_str())] {
        if !what.contains(if name == "lama" { 'l' } else { 's' }) { continue; }
        let t = std::time::Instant::now();
        match ai::inpaint::run(&d.info, &d.full, &mask, mw, mh, prompt, 42, std::env::var("IMAGESTUDIO_STRENGTH").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0), &|a, b| if b > 1 && a % 5 == 0 { println!("  {name} {a}/{b}") }) {
            Ok(pt) => {
                let mut comp = (*d.full).clone();
                let path = out.join(format!("{name}.patch"));
                develop::write_patch(&path, pt.x, pt.y, pt.w, pt.h, &pt.rgb, &pt.alpha).unwrap();
                let r = develop::Recipe { denoise: None, patches: vec![] };
                let _ = r;
                // apply directly for the preview
                let bytes = std::fs::read(&path).unwrap();
                develop::apply_patch_pub(&mut comp, w, h, &bytes);
                let crop_x = pt.x.saturating_sub(pt.w / 2); let crop_y = pt.y.saturating_sub(pt.h / 2);
                let cw = (pt.w * 2).min(w - crop_x); let ch = (pt.h * 2).min(h - crop_y);
                let mut sub = vec![0u16; cw * ch * 3];
                for y in 0..ch { let s = ((crop_y + y) * w + crop_x) * 3; sub[y * cw * 3..(y + 1) * cw * 3].copy_from_slice(&comp[s..s + cw * 3]); }
                xf.render(&sub, cw, ch, 1024).save(out.join(format!("{name}.jpg"))).unwrap();
                println!("{name} ok {} ms, patch {}x{}", t.elapsed().as_millis(), pt.w, pt.h);
            }
            Err(e) => println!("{name}: {e:#}"),
        }
    }
    if what.contains('j') {
        let t = std::time::Instant::now();
        match look::camera_jpeg(p, None).and_then(|j| look::fit(&d.info, &d.full, &j).map(|l| (j, l))) {
            Ok((j, lut)) => {
                println!("look fitted in {} ms", t.elapsed().as_millis());
                // render default vs look at small size and compare with the JPEG
                let (fw, fh) = (d.info.full_width, d.info.full_height);
                let k = fw.max(fh) / 900;
                let (w, h) = (fw / k, fh / k);
                let c = &d.info.cam_to_rgb;
                let mn = d.info.as_shot_wb.iter().cloned().fold(f32::INFINITY, f32::min);
                let wb = d.info.as_shot_wb.map(|v| v / mn);
                let to_srgb = |v: [f32; 3]| {
                    let m = [[1.660_491f32, -0.587_641_1, -0.072_849_9], [-0.124_550_5, 1.132_899_9, -0.008_349_4], [-0.018_150_8, -0.100_578_9, 1.118_729_7]];
                    let s = [0, 1, 2].map(|r| m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2]);
                    s.map(|x| { let x = x.clamp(0.0, 1.0); ((if x <= 0.003_130_8 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }) * 255.0) as u8 })
                };
                let sample = |s: [f32; 3]| -> [f32; 3] {
                    let n = look::N;
                    let pos = s.map(|v| ((((v.max(1e-6) / 0.18).log2() + 10.0) / 14.0).clamp(0.0, 1.0)) * (n - 1) as f32);
                    let b = pos.map(|p| (p.floor() as usize).min(n - 2));
                    let f = [pos[0] - b[0] as f32, pos[1] - b[1] as f32, pos[2] - b[2] as f32];
                    let mut o = [0f32; 3];
                    for c8 in 0..8usize {
                        let (x, y, z) = (c8 & 1, (c8 >> 1) & 1, (c8 >> 2) & 1);
                        let wgt = (if x == 1 { f[0] } else { 1.0 - f[0] }) * (if y == 1 { f[1] } else { 1.0 - f[1] }) * (if z == 1 { f[2] } else { 1.0 - f[2] });
                        let i = ((b[2] + z) * n + b[1] + y) * n + b[0] + x;
                        for ch in 0..3 { o[ch] += lut[i * 3 + ch] * wgt; }
                    }
                    o
                };
                let mut a = image::RgbImage::new(w as u32, h as u32);
                let mut b = image::RgbImage::new(w as u32, h as u32);
                for y in 0..h { for x in 0..w {
                    let i = ((y * k) * fw + x * k) * 3;
                    let v = [0, 1, 2].map(|ch| (half::f16::from_bits(d.full[i + ch]).to_f32() * wb[ch]).min(1.0));
                    let s = [0, 1, 2].map(|r| (c[r * 3] * v[0] + c[r * 3 + 1] * v[1] + c[r * 3 + 2] * v[2]).max(0.0) * 0.35f32.exp2());
                    a.put_pixel(x as u32, y as u32, image::Rgb(to_srgb(look::default_map(s))));
                    b.put_pixel(x as u32, y as u32, image::Rgb(to_srgb(sample(s))));
                }}
                a.save(out.join("look_default.jpg")).unwrap();
                b.save(out.join("look_lut.jpg")).unwrap();
                j.resize(w as u32, h as u32, image::imageops::FilterType::Triangle).to_rgb8().save(out.join("look_jpeg.jpg")).unwrap();
            }
            Err(e) => println!("look: {e:#}"),
        }
    }
    if what.contains('d') {
        let t = std::time::Instant::now();
        match ai::denoise::run(&d.info, &d.full, 1.0, &|a, b| if a % 20 == 0 { println!("  denoise {a}/{b}") }) {
            Ok((dn, sigma)) => {
                println!("  sigma {sigma:.1}");
                let (cx, cy, cw, ch) = (w / 2 - 400, h / 2 - 300, 800, 600);
                for (name, buf) in [("noisy", &*d.full), ("denoised", &dn)] {
                    let mut sub = vec![0u16; cw * ch * 3];
                    for y in 0..ch { let s = ((cy + y) * w + cx) * 3; sub[y * cw * 3..(y + 1) * cw * 3].copy_from_slice(&buf[s..s + cw * 3]); }
                    xf.render(&sub, cw, ch, 800).save(out.join(format!("{name}.png"))).unwrap();
                }
                println!("denoise ok {} ms", t.elapsed().as_millis());
            }
            Err(e) => println!("denoise: {e:#}"),
        }
    }
    println!("output: {}", out.display());
}

pub fn selftest(files: &[String]) {
    for f in files {
        let p = Path::new(f);
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let is_raw = preview::is_raw_ext(&ext);
        let t = std::time::Instant::now();
        let out = std::env::temp_dir().join("imagestudio-selftest");
        let r = preview::generate(p, is_raw, &out.join("t.jpg"), &out.join(format!("{}-p.jpg", p.file_stem().unwrap().to_string_lossy())));
        println!("{f}
  preview: {:?} in {} ms", r.as_ref().map(|m| (&m.model, &m.film_sim, m.orientation, &m.capture_time, &m.lens)), t.elapsed().as_millis());
        println!("  recipe: {:?}", preview::read_recipe(p, is_raw, None));
        if std::env::var("IMAGESTUDIO_RECIPE_ONLY").is_ok() {
            continue;
        }
        let t = std::time::Instant::now();
        match develop::decode(p, is_raw, None) {
            Ok(d) => {
                let mut mx = 0f32;
                let mut sum = [0f64; 3];
                for px in d.full.chunks_exact(3) {
                    for c in 0..3 {
                        let v = half::f16::from_bits(px[c]).to_f32();
                        sum[c] += v as f64;
                        mx = mx.max(v);
                    }
                }
                let n = (d.full.len() / 3) as f64;
                println!(
                    "  decode: {}x{} in {} ms, wb {:?}, mean {:.4} {:.4} {:.4}, max {mx}",
                    d.info.full_width, d.info.full_height, t.elapsed().as_millis(), d.info.as_shot_wb,
                    sum[0] / n, sum[1] / n, sum[2] / n
                );
                println!("  cam2rgb {:?}", d.info.cam_to_rgb);
                let t = std::time::Instant::now();
                let full = d.full.clone();
                let p = develop::proxy(&d, 2560, &full, "");
                println!("  proxy {}x{} in {} ms", p.0, p.1, t.elapsed().as_millis());
            }
            Err(e) => println!("  decode error: {e:#}"),
        }
    }
}

/// Read Fujifilm recipes for photos imported before recipes were stored (background).
fn backfill_recipes(app: AppHandle) {
    std::thread::spawn(move || {
        let lib = app.state::<AppState>().lib();
        let Ok(todo) = lib.missing_recipes() else { return };
        for chunk in todo.chunks(50) {
            let mut ids = Vec::new();
            for (id, path, is_raw, sidecar) in chunk {
                let r = preview::read_recipe(Path::new(path), *is_raw, sidecar.as_deref()).unwrap_or_default();
                let _ = lib.set_recipe(*id, &r);
                if !r.is_empty() {
                    ids.push(*id);
                }
            }
            if !ids.is_empty() {
                let _ = app.emit(
                    "thumbs-ready",
                    serde_json::json!({ "library": lib.root.to_string_lossy(), "ids": ids, "remaining": 0 }),
                );
            }
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut config = load_config();
    let lib_path = config.current.clone().map(PathBuf::from).unwrap_or_else(default_library_path);
    let lib = Library::open(&lib_path)
        .or_else(|_| Library::open(&default_library_path()))
        .expect("Library konnte nicht geöffnet werden");
    let p = lib.root.to_string_lossy().to_string();
    config.current = Some(p.clone());
    if !config.recent.contains(&p) {
        config.recent.insert(0, p);
    }
    save_config(&config);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            lib: RwLock::new(Arc::new(lib)),
            config: Mutex::new(config),
            dev: DevCache::default(),
            thumbs: Mutex::new(None),
            exports: Mutex::new(HashMap::new()),
        })
        .manage(mcp::Bridge::default())
        .register_asynchronous_uri_scheme_protocol("thumb", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let path = request.uri().path().to_string();
            serve_pool().spawn(move || responder.respond(serve_image(&app, &path)));
        })
        .setup(|app| {
            let tx = import::start_thumb_worker(app.handle().clone());
            let state = app.state::<AppState>();
            *state.thumbs.lock() = Some(tx);
            let lib = state.lib();
            let pending = lib.pending_thumbs().unwrap_or_default();
            if !pending.is_empty() {
                state.enqueue_thumbs(lib, pending);
            }
            backfill_recipes(app.handle().clone());
            if let Err(e) = mcp::start(app.handle().clone(), config_dir().join("mcp.json")) {
                eprintln!("mcp: {e}");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_init,
            library_open,
            library_is_library,
            get_photos,
            get_imports,
            set_flag,
            set_rating,
            set_label,
            remove_photos,
            rotate_photos,
            merge_imports,
            swap_source,
            reveal_in_explorer,
            import_scan,
            import_start,
            get_edits,
            save_edits,
            save_edits_many,
            set_edits_silent,
            get_history,
            clear_history,
            presets_list,
            preset_save,
            preset_delete,
            save_thumb,
            develop_load,
            develop_pixels,
            develop_prefetch,
            export_begin,
            export_write,
            export_end,
            read_file,
            ai_models,
            ai_device,
            ai_download,
            ai_mask,
            ai_denoise,
            ai_inpaint,
            clone_stamp,
            sky_stats,
            look_fit,
            look_get,
            mcp::mcp_ready,
            mcp::mcp_reply,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
