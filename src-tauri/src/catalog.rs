//! Library catalog: a folder containing `library.db` (SQLite) plus a preview cache.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub const DB_FILE: &str = "library.db";

pub struct Library {
    pub root: PathBuf,
    pub db: Mutex<Connection>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PhotoRow {
    pub id: i64,
    pub path: String,
    pub sidecar: Option<String>,
    pub folder: String,
    pub filename: String,
    pub ext: String,
    pub is_raw: bool,
    pub import_id: i64,
    pub file_size: i64,
    pub capture_time: Option<String>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub lens: Option<String>,
    pub iso: Option<i64>,
    pub shutter: Option<String>,
    pub aperture: Option<f64>,
    pub focal: Option<f64>,
    pub film_sim: Option<String>,
    pub recipe: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub orientation: u16,
    pub flag: i64,
    pub rating: i64,
    pub label: String,
    pub edited: bool,
    pub thumb_v: i64,
    pub thumb_ready: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ImportRow {
    pub id: i64,
    pub started_at: String,
    pub source: String,
    pub mode: String,
    pub count: i64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct HistoryRow {
    pub id: i64,
    pub at: String,
    pub label: String,
    pub edits: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PresetRow {
    pub id: i64,
    pub name: String,
    pub group: String,
    pub edits: String,
}

/// Metadata extracted from a file during thumbnail generation.
#[derive(Default, Debug, Clone)]
pub struct PhotoMeta {
    pub capture_time: Option<String>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub lens: Option<String>,
    pub iso: Option<i64>,
    pub shutter: Option<String>,
    pub aperture: Option<f64>,
    pub focal: Option<f64>,
    pub film_sim: Option<String>,
    pub recipe: Option<String>,
    pub orientation: u16,
    pub width: Option<i64>,
    pub height: Option<i64>,
}

const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT);
CREATE TABLE IF NOT EXISTS imports (
  id INTEGER PRIMARY KEY,
  started_at TEXT NOT NULL,
  source TEXT NOT NULL,
  mode TEXT NOT NULL,
  count INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS photos (
  id INTEGER PRIMARY KEY,
  path TEXT NOT NULL UNIQUE,
  sidecar TEXT,
  folder TEXT NOT NULL,
  filename TEXT NOT NULL,
  ext TEXT NOT NULL,
  is_raw INTEGER NOT NULL,
  import_id INTEGER NOT NULL REFERENCES imports(id),
  file_size INTEGER NOT NULL DEFAULT 0,
  mtime INTEGER NOT NULL DEFAULT 0,
  capture_time TEXT,
  make TEXT, model TEXT, lens TEXT,
  iso INTEGER, shutter TEXT, aperture REAL, focal REAL,
  film_sim TEXT,
  orientation INTEGER NOT NULL DEFAULT 1,
  width INTEGER, height INTEGER,
  flag INTEGER NOT NULL DEFAULT 0,
  rating INTEGER NOT NULL DEFAULT 0,
  label TEXT NOT NULL DEFAULT '',
  edits TEXT,
  edited_at TEXT,
  thumb_state INTEGER NOT NULL DEFAULT 0,
  thumb_v INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_photos_import ON photos(import_id);
CREATE INDEX IF NOT EXISTS idx_photos_capture ON photos(capture_time);
CREATE TABLE IF NOT EXISTS history (
  id INTEGER PRIMARY KEY,
  photo_id INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
  at TEXT NOT NULL,
  label TEXT NOT NULL,
  edits TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_history_photo ON history(photo_id);
CREATE TABLE IF NOT EXISTS presets (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  grp TEXT NOT NULL DEFAULT 'Benutzer',
  edits TEXT NOT NULL,
  created_at TEXT NOT NULL
);
"#;

fn now() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

fn rotate_exif(o: u16, cw: bool) -> u16 {
    if cw {
        match o {
            1 => 6,
            6 => 3,
            3 => 8,
            8 => 1,
            2 => 7,
            7 => 4,
            4 => 5,
            5 => 2,
            _ => 6,
        }
    } else {
        match o {
            1 => 8,
            8 => 3,
            3 => 6,
            6 => 1,
            2 => 5,
            5 => 4,
            4 => 7,
            7 => 2,
            _ => 8,
        }
    }
}

impl Library {
    pub fn open(root: &Path) -> Result<Self> {
        std::fs::create_dir_all(root).with_context(|| format!("Library-Ordner {root:?}"))?;
        std::fs::create_dir_all(root.join("previews"))?;
        let conn = Connection::open(root.join(DB_FILE))?;
        conn.execute_batch(SCHEMA)?;
        // v2: edits of the other half of a RAW+JPEG pair
        let _ = conn.execute("ALTER TABLE photos ADD COLUMN alt_edits TEXT", []);
        // v3: Fujifilm recipe (JSON); '' = read, nothing found
        let _ = conn.execute("ALTER TABLE photos ADD COLUMN recipe TEXT", []);
        Ok(Self { root: root.to_path_buf(), db: Mutex::new(conn) })
    }

    pub fn name(&self) -> String {
        self.root.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
    }

    /// Cache path for thumbnails (`t`) and loupe previews (`p`).
    pub fn cache_path(&self, kind: &str, id: i64) -> PathBuf {
        self.root.join("previews").join(kind).join(format!("{:03}", id % 1000)).join(format!("{id}.jpg"))
    }

    pub fn create_import(&self, source: &str, mode: &str) -> Result<i64> {
        let db = self.db.lock();
        db.execute("INSERT INTO imports(started_at, source, mode) VALUES (?1, ?2, ?3)", params![now(), source, mode])?;
        Ok(db.last_insert_rowid())
    }

    pub fn finish_import(&self, import_id: i64) -> Result<()> {
        let db = self.db.lock();
        db.execute(
            "UPDATE imports SET count = (SELECT COUNT(*) FROM photos WHERE import_id = ?1) WHERE id = ?1",
            params![import_id],
        )?;
        db.execute("DELETE FROM imports WHERE id = ?1 AND count = 0", params![import_id])?;
        Ok(())
    }

    pub fn merge_imports(&self, source_id: i64, target_id: i64) -> Result<()> {
        if source_id == target_id {
            return Ok(());
        }
        let db = self.db.lock();
        db.execute(
            "UPDATE photos SET import_id = ?1 WHERE import_id = ?2",
            params![target_id, source_id],
        )?;
        db.execute(
            "UPDATE imports SET count = (SELECT COUNT(*) FROM photos WHERE import_id = ?1) WHERE id = ?1",
            params![target_id],
        )?;
        db.execute("DELETE FROM imports WHERE id = ?1", params![source_id])?;
        Ok(())
    }

    pub fn rotate_photos(&self, ids: &[i64], cw: bool) -> Result<()> {
        let mut db = self.db.lock();
        let tx = db.transaction()?;
        for &id in ids {
            let (orient, w, h, _tv): (u16, Option<i64>, Option<i64>, i64) = tx.query_row(
                "SELECT orientation, width, height, thumb_v FROM photos WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
            let new_o = rotate_exif(orient, cw);
            // Swapping width & height since 90° rotation transposes dimensions
            let (nw, nh) = (h, w);
            tx.execute(
                "UPDATE photos SET orientation = ?1, width = ?2, height = ?3, thumb_v = thumb_v + 1 WHERE id = ?4",
                params![new_o as i64, nw, nh, id],
            )?;
        }
        tx.commit()?;
        drop(db);

        // Rotate cached thumbnail and preview images on disk
        for &id in ids {
            for kind in &["t", "p"] {
                let p = self.cache_path(kind, id);
                if p.exists() {
                    if let Ok(img) = image::open(&p) {
                        let rot = if cw { img.rotate90() } else { img.rotate270() };
                        let _ = crate::preview::save_jpeg(&rot, &p, 88);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn has_path(&self, path: &str) -> Result<bool> {
        let db = self.db.lock();
        Ok(db.query_row("SELECT 1 FROM photos WHERE path = ?1", params![path], |_| Ok(())).optional()?.is_some())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn insert_photos(&self, import_id: i64, items: &[NewPhoto]) -> Result<Vec<i64>> {
        let mut db = self.db.lock();
        let tx = db.transaction()?;
        let mut ids = Vec::with_capacity(items.len());
        {
            let mut stmt = tx.prepare(
                "INSERT OR IGNORE INTO photos(path, sidecar, folder, filename, ext, is_raw, import_id, file_size, mtime, capture_time)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for p in items {
                let n = stmt.execute(params![
                    p.path, p.sidecar, p.folder, p.filename, p.ext, p.is_raw as i64, import_id, p.file_size, p.mtime, p.capture_time
                ])?;
                if n > 0 {
                    ids.push(tx.last_insert_rowid());
                }
            }
        }
        tx.commit()?;
        Ok(ids)
    }

    pub fn update_meta(&self, id: i64, m: &PhotoMeta) -> Result<()> {
        let db = self.db.lock();
        db.execute(
            "UPDATE photos SET capture_time = COALESCE(?2, capture_time), make=?3, model=?4, lens=?5, iso=?6, shutter=?7,
             aperture=?8, focal=?9, film_sim=?10, orientation=?11, width=?12, height=?13, thumb_state=1, thumb_v = thumb_v + 1,
             recipe = COALESCE(?14, recipe)
             WHERE id = ?1",
            params![
                id, m.capture_time, m.make, m.model, m.lens, m.iso, m.shutter, m.aperture, m.focal, m.film_sim,
                m.orientation as i64, m.width, m.height, m.recipe
            ],
        )?;
        Ok(())
    }

    pub fn set_dims(&self, id: i64, w: usize, h: usize) -> Result<()> {
        self.db.lock().execute("UPDATE photos SET width = ?2, height = ?3 WHERE id = ?1", params![id, w as i64, h as i64])?;
        Ok(())
    }

    /// Swap primary file and sidecar of a RAW+JPEG pair (each keeps its own edits).
    pub fn swap_source(&self, id: i64) -> Result<()> {
        let db = self.db.lock();
        let (path, sidecar, edits, alt): (String, Option<String>, Option<String>, Option<String>) = db.query_row(
            "SELECT path, sidecar, edits, alt_edits FROM photos WHERE id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        let Some(sc) = sidecar else { anyhow::bail!("Kein zweites Format vorhanden") };
        let p = Path::new(&sc);
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let is_raw = crate::preview::is_raw_ext(&ext);
        let filename = p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        db.execute(
            "UPDATE photos SET path = ?2, sidecar = ?3, ext = ?4, is_raw = ?5, filename = ?6, edits = ?7, alt_edits = ?8,
             thumb_state = 0, width = NULL, height = NULL WHERE id = ?1",
            params![id, sc, path, ext, is_raw as i64, filename, alt, edits],
        )?;
        Ok(())
    }

    /// Photos whose recipe has never been read: (id, path, is_raw, sidecar).
    pub fn missing_recipes(&self) -> Result<Vec<(i64, String, bool, Option<String>)>> {
        let db = self.db.lock();
        let mut stmt = db.prepare("SELECT id, path, is_raw, sidecar FROM photos WHERE recipe IS NULL")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0, r.get(3)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn set_recipe(&self, id: i64, recipe: &str) -> Result<()> {
        self.db.lock().execute("UPDATE photos SET recipe = ?2 WHERE id = ?1", params![id, recipe])?;
        Ok(())
    }

    pub fn mark_thumb_failed(&self, id: i64) -> Result<()> {
        self.db.lock().execute("UPDATE photos SET thumb_state = 2 WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn bump_thumb(&self, id: i64) -> Result<i64> {
        let db = self.db.lock();
        db.execute("UPDATE photos SET thumb_v = thumb_v + 1, thumb_state = 1 WHERE id = ?1", params![id])?;
        Ok(db.query_row("SELECT thumb_v FROM photos WHERE id = ?1", params![id], |r| r.get(0))?)
    }

    pub fn pending_thumbs(&self) -> Result<Vec<i64>> {
        let db = self.db.lock();
        let mut stmt = db.prepare("SELECT id FROM photos WHERE thumb_state = 0 ORDER BY id")?;
        let rows = stmt.query_map([], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?;
        Ok(rows)
    }

    pub fn photo_path(&self, id: i64) -> Result<(String, bool, u16)> {
        let db = self.db.lock();
        Ok(db.query_row("SELECT path, is_raw, orientation FROM photos WHERE id = ?1", params![id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0, r.get::<_, i64>(2)? as u16))
        })?)
    }

    pub fn photos(&self, ids: Option<&[i64]>) -> Result<Vec<PhotoRow>> {
        let filter = match ids {
            Some(ids) => format!(
                "WHERE id IN ({})",
                ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",")
            ),
            None => String::new(),
        };
        let db = self.db.lock();
        let mut stmt = db.prepare(&format!(
            "SELECT id, path, sidecar, folder, filename, ext, is_raw, import_id, file_size, capture_time, make, model, lens,
                    iso, shutter, aperture, focal, film_sim, width, height, flag, rating, label, edits IS NOT NULL, thumb_v, thumb_state,
                    recipe, orientation
             FROM photos {filter} ORDER BY COALESCE(capture_time, ''), filename"
        ))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(PhotoRow {
                    id: r.get(0)?,
                    path: r.get(1)?,
                    sidecar: r.get(2)?,
                    folder: r.get(3)?,
                    filename: r.get(4)?,
                    ext: r.get(5)?,
                    is_raw: r.get::<_, i64>(6)? != 0,
                    import_id: r.get(7)?,
                    file_size: r.get(8)?,
                    capture_time: r.get(9)?,
                    make: r.get(10)?,
                    model: r.get(11)?,
                    lens: r.get(12)?,
                    iso: r.get(13)?,
                    shutter: r.get(14)?,
                    aperture: r.get(15)?,
                    focal: r.get(16)?,
                    film_sim: r.get(17)?,
                    width: r.get(18)?,
                    height: r.get(19)?,
                    orientation: r.get::<_, i64>(27)? as u16,
                    flag: r.get(20)?,
                    rating: r.get(21)?,
                    label: r.get(22)?,
                    edited: r.get::<_, i64>(23)? != 0,
                    thumb_v: r.get(24)?,
                    thumb_ready: r.get::<_, i64>(25)? != 0,
                    recipe: r.get::<_, Option<String>>(26)?.filter(|s| !s.is_empty()),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn imports(&self) -> Result<Vec<ImportRow>> {
        let db = self.db.lock();
        let mut stmt = db.prepare(
            "SELECT i.id, i.started_at, i.source, i.mode, (SELECT COUNT(*) FROM photos p WHERE p.import_id = i.id)
             FROM imports i ORDER BY i.id DESC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ImportRow { id: r.get(0)?, started_at: r.get(1)?, source: r.get(2)?, mode: r.get(3)?, count: r.get(4)? })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn set_field(&self, ids: &[i64], field: &str, value: rusqlite::types::Value) -> Result<()> {
        let col = match field {
            "flag" => "flag",
            "rating" => "rating",
            "label" => "label",
            _ => anyhow::bail!("unknown field"),
        };
        let mut db = self.db.lock();
        let tx = db.transaction()?;
        {
            let mut stmt = tx.prepare(&format!("UPDATE photos SET {col} = ?1 WHERE id = ?2"))?;
            for id in ids {
                stmt.execute(params![value, id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn get_edits(&self, id: i64) -> Result<Option<String>> {
        let db = self.db.lock();
        Ok(db.query_row("SELECT edits FROM photos WHERE id = ?1", params![id], |r| r.get(0))?)
    }

    /// Store current edits and append a history step.
    pub fn save_edits(&self, id: i64, edits: Option<&str>, label: &str) -> Result<HistoryRow> {
        let mut db = self.db.lock();
        let tx = db.transaction()?;
        let at = now();
        tx.execute("UPDATE photos SET edits = ?2, edited_at = ?3 WHERE id = ?1", params![id, edits, at])?;
        tx.execute(
            "INSERT INTO history(photo_id, at, label, edits) VALUES (?1, ?2, ?3, ?4)",
            params![id, at, label, edits.unwrap_or("")],
        )?;
        let hid = tx.last_insert_rowid();
        tx.commit()?;
        Ok(HistoryRow { id: hid, at, label: label.into(), edits: edits.unwrap_or("").into() })
    }

    /// Set edits without creating a history step (e.g. jumping in history).
    pub fn set_edits_silent(&self, id: i64, edits: Option<&str>) -> Result<()> {
        self.db.lock().execute("UPDATE photos SET edits = ?2 WHERE id = ?1", params![id, edits])?;
        Ok(())
    }

    pub fn history(&self, id: i64) -> Result<Vec<HistoryRow>> {
        let db = self.db.lock();
        let mut stmt = db.prepare("SELECT id, at, label, edits FROM history WHERE photo_id = ?1 ORDER BY id")?;
        let rows = stmt
            .query_map(params![id], |r| Ok(HistoryRow { id: r.get(0)?, at: r.get(1)?, label: r.get(2)?, edits: r.get(3)? }))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn clear_history(&self, id: i64) -> Result<()> {
        self.db.lock().execute("DELETE FROM history WHERE photo_id = ?1", params![id])?;
        Ok(())
    }

    pub fn presets(&self) -> Result<Vec<PresetRow>> {
        let db = self.db.lock();
        let mut stmt = db.prepare("SELECT id, name, grp, edits FROM presets ORDER BY grp, name")?;
        let rows = stmt
            .query_map([], |r| Ok(PresetRow { id: r.get(0)?, name: r.get(1)?, group: r.get(2)?, edits: r.get(3)? }))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn save_preset(&self, name: &str, group: &str, edits: &str) -> Result<i64> {
        let db = self.db.lock();
        db.execute(
            "INSERT INTO presets(name, grp, edits, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![name, group, edits, now()],
        )?;
        Ok(db.last_insert_rowid())
    }

    pub fn delete_preset(&self, id: i64) -> Result<()> {
        self.db.lock().execute("DELETE FROM presets WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn remove_photos(&self, ids: &[i64]) -> Result<()> {
        let mut db = self.db.lock();
        let tx = db.transaction()?;
        for id in ids {
            tx.execute("DELETE FROM history WHERE photo_id = ?1", params![id])?;
            tx.execute("DELETE FROM photos WHERE id = ?1", params![id])?;
        }
        tx.execute("DELETE FROM imports WHERE id NOT IN (SELECT DISTINCT import_id FROM photos)", [])?;
        tx.commit()?;
        for id in ids {
            let _ = std::fs::remove_file(self.cache_path("t", *id));
            let _ = std::fs::remove_file(self.cache_path("p", *id));
        }
        Ok(())
    }
}

pub struct NewPhoto {
    pub path: String,
    pub sidecar: Option<String>,
    pub folder: String,
    pub filename: String,
    pub ext: String,
    pub is_raw: bool,
    pub file_size: i64,
    pub mtime: i64,
    pub capture_time: Option<String>,
}
