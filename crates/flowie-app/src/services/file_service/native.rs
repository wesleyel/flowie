//! Desktop half of [`FileService`](super::FileService): settings on disk with an
//! mtime watcher, `std::fs` picked-file reads, path exports, and SQLite
//! snapshot/reset beside the database file. `web.rs` exposes the same items.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use flowie_core::Tree;
use flowie_doc::Workspace;
use futures::channel::mpsc::UnboundedSender;
use gpui::{AsyncApp, Context, Task};

use crate::config::AppConfig;
use flowie_ui::i18n::t;
use flowie_ui::platform::{PickedFile, SaveTarget};

use super::{FileEvent, FileService, MAX_PACKAGE_BYTES};

const CONFIG_POLL_INTERVAL: Duration = Duration::from_millis(1500);

/// The outline database: `FLOWIE_DB`, or `flowie.sqlite` in the platform's data folder.
pub fn data_path() -> PathBuf {
    match std::env::var_os("FLOWIE_DB") {
        Some(p) => PathBuf::from(p),
        None => flowie_ui::platform::desktop::data_dir().join("flowie.sqlite"),
    }
}

pub fn config_path(db: Option<&Path>) -> PathBuf {
    match db.and_then(|p| p.parent()) {
        Some(dir) => dir.join("settings.json"),
        None => data_path().with_file_name("settings.json"),
    }
}

/// Modification time of the settings file as last seen or written by us, so the
/// watcher can tell our own writes from external edits.
#[derive(Clone)]
pub struct ConfigDisk {
    last_mtime: Arc<Mutex<Option<SystemTime>>>,
}

impl ConfigDisk {
    pub fn new(path: &Path) -> Self {
        Self { last_mtime: Arc::new(Mutex::new(mtime_of(path))) }
    }

    /// Record the mtime of the settings file after a synchronous write.
    pub fn note_written(&self, path: &Path) {
        if let Some(mtime) = mtime_of(path) {
            self.store(mtime);
        }
    }

    /// Write the settings file on the background executor and record its mtime.
    pub async fn write_config(&self, path: PathBuf, json: String, cx: &mut AsyncApp) {
        let written_mtime = cx
            .background_executor()
            .spawn(async move {
                let _ = write_config_atomic(&path, &json);
                mtime_of(&path)
            })
            .await;
        if let Some(mtime) = written_mtime {
            self.store(mtime);
        }
    }

    fn load(&self) -> Option<SystemTime> {
        self.last_mtime.lock().ok().and_then(|g| *g)
    }

    fn store(&self, mtime: SystemTime) {
        if let Ok(mut guard) = self.last_mtime.lock() {
            *guard = Some(mtime);
        }
    }
}

fn mtime_of(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok().and_then(|m| m.modified().ok())
}

/// Poll the settings file and apply external edits to the config store.
pub fn spawn_config_watcher(
    path: PathBuf,
    last_written: Arc<Mutex<Option<String>>>,
    disk: ConfigDisk,
    cx: &mut Context<FileService>,
) -> Task<()> {
    cx.spawn(async move |this, cx| loop {
        cx.background_executor().timer(CONFIG_POLL_INTERVAL).await;
        let p = path.clone();
        let prev_mtime = disk.load();
        let prev_written = last_written.lock().ok().and_then(|g| g.clone());

        let maybe_reloaded = cx
            .background_executor()
            .spawn(async move {
                let mtime = mtime_of(&p)?;
                if prev_mtime == Some(mtime) {
                    return None;
                }
                let raw = std::fs::read_to_string(&p).ok()?;
                if prev_written.as_deref() == Some(raw.as_str()) {
                    return Some((mtime, None));
                }
                let cfg = AppConfig::from_json_str(&raw).ok()?;
                Some((mtime, Some((raw, cfg))))
            })
            .await;

        if let Some((mtime, payload)) = maybe_reloaded {
            disk.store(mtime);
            if let Some((raw, cfg)) = payload {
                if let Ok(mut guard) = last_written.lock() {
                    *guard = Some(raw);
                }
                let _ = this.update(cx, |this, cx| {
                    this.config_store.update(cx, |store, cx| {
                        store.apply_external_reload(cfg.clone(), cx);
                    });
                    cx.emit(FileEvent::ConfigReloaded(cfg));
                });
            }
        }
    })
}

/// Run startup unused-image cleanup off the UI thread.
pub fn start_startup_image_gc(db_path: Option<PathBuf>, cx: &mut Context<FileService>) {
    let Some(db) = db_path else {
        return;
    };
    cx.spawn(async move |this, cx| {
        let removed = cx.background_executor().spawn(async move { flowie_doc::collect_unused_images(&db).len() }).await;
        let _ = this.update(cx, |_, cx| {
            cx.emit(FileEvent::ImageGcComplete { removed });
        });
    })
    .detach();
}

/// Write an export to the chosen path, copying referenced images beside it.
pub async fn export(target: SaveTarget, bytes: Vec<u8>, extra_images: Vec<(PathBuf, String)>, cx: &mut AsyncApp) -> Result<String, String> {
    match target {
        SaveTarget::Path(path) => {
            cx.background_executor()
                .spawn(async move {
                    let copy_images = || -> std::io::Result<()> {
                        if extra_images.is_empty() {
                            return Ok(());
                        }
                        let dir = path.parent().unwrap_or(Path::new(".")).join("images");
                        std::fs::create_dir_all(&dir)?;
                        for (from, name) in &extra_images {
                            std::fs::copy(from, dir.join(name))?;
                        }
                        Ok(())
                    };
                    match std::fs::write(&path, bytes) {
                        Ok(()) => match copy_images() {
                            Ok(()) => Ok(t!("toast.exported", path = path.display())),
                            Err(e) => Err(t!("image.export_images_failed", error = e)),
                        },
                        Err(e) => Err(t!("toast.export_failed", error = e)),
                    }
                })
                .await
        }
        SaveTarget::Download { .. } => Err("download target is only used on web".to_string()),
    }
}

pub fn read_picked_text(file: PickedFile) -> Option<String> {
    match file {
        PickedFile::Path(path) => std::fs::read_to_string(path).ok(),
        PickedFile::Bytes { .. } => None,
    }
}

pub fn read_package_bytes(file: PickedFile) -> Result<Vec<u8>, String> {
    match file {
        PickedFile::Path(path) => {
            let meta = std::fs::metadata(&path).map_err(|e| t!("package.import.unreadable", path = path.display(), error = e))?;
            if meta.len() > MAX_PACKAGE_BYTES {
                return Err(t!("package.import.too_large").to_string());
            }
            std::fs::read(&path).map_err(|e| t!("package.import.unreadable", path = path.display(), error = e))
        }
        PickedFile::Bytes { name, .. } => Err(t!("package.import.unreadable", path = name, error = "")),
    }
}

pub fn load_config(path: &Path) -> AppConfig {
    std::fs::read_to_string(path).ok().and_then(|s| AppConfig::from_json_str(&s).ok()).unwrap_or_default()
}

pub fn write_config_atomic(path: &Path, json: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("settings.json");
    let tmp = path.with_file_name(format!("{file_name}.tmp"));
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path)
}

pub fn snapshot_before_sync(ws: &mut Workspace, db_path: Option<&Path>) -> Result<(), String> {
    let Some(db) = db_path else { return Ok(()) };
    ws.flush()?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let name = format!("{}.before-sync-{stamp}", db.file_name().and_then(|n| n.to_str()).unwrap_or("flowie.sqlite"));
    flowie_core::store::snapshot(db, &db.with_file_name(name)).map_err(|e| e.to_string())
}

pub fn reset_workspace(
    ws: &mut Workspace,
    db_path: Option<&Path>,
    save_status: Option<UnboundedSender<Option<String>>>,
) -> Result<(), String> {
    let db = db_path.ok_or("no database")?;
    drop(std::mem::replace(ws, Workspace::new(Tree::new())));
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let aside = db.with_file_name(format!("{}.replaced-{stamp}", db.file_name().and_then(|n| n.to_str()).unwrap_or("flowie.sqlite")));
    let images = flowie_core::images::ImageDir::beside(db);
    let moved = std::fs::rename(db, &aside).and_then(|()| {
        for suffix in ["-wal", "-shm"] {
            let side = PathBuf::from(format!("{}{suffix}", db.display()));
            if side.exists() {
                std::fs::rename(&side, format!("{}{suffix}", aside.display()))?;
            }
        }
        if images.root().exists() {
            std::fs::rename(images.root(), flowie_core::images::ImageDir::beside(&aside).root())?;
        }
        Ok(())
    });
    let (new_ws, _meta) = Workspace::open(db, images, move |s| {
        if let Some(tx) = &save_status {
            let _ = tx.unbounded_send(s);
        }
    })
    .map_err(|e| e.to_string())?;
    *ws = new_ws;
    moved.map_err(|e| e.to_string())?;
    Ok(())
}
