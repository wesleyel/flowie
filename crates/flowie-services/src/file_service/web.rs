//! Browser half of [`FileService`](super::FileService): settings in
//! `localStorage`, picked files as in-memory bytes, downloads for exports, and
//! OPFS snapshot/reset. `native.rs` exposes the same items.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use flowie_core::images::ImageDir;
use flowie_core::Tree;
use flowie_doc::Workspace;
use futures::channel::mpsc::UnboundedSender;
use gpui::{AsyncApp, Context, Task};
use sqlite_wasm_rs::vfs::transfer::DbTransfer;
use sqlite_wasm_rs::vfs::VfsFilesManager;

use flowie_ui::config::AppConfig;
use flowie_ui::i18n::t;
use flowie_ui::platform::web::{images, opfs};
use flowie_ui::platform::{PickedFile, SaveTarget};

use super::{FileService, MAX_PACKAGE_BYTES};

const CONFIG_STORAGE_KEY: &str = "flowie.config";
const LEGACY_SYNC_STORAGE_KEY: &str = "flowie.sync";

/// Nothing to track in the browser: settings live in `localStorage` and there is
/// no external editor to watch for.
#[derive(Clone)]
pub struct ConfigDisk;

impl ConfigDisk {
    pub fn new(_path: &Path) -> Self {
        Self
    }

    pub fn note_written(&self, _path: &Path) {}

    pub async fn write_config(&self, path: PathBuf, json: String, _cx: &mut AsyncApp) {
        let _ = write_config_atomic(&path, &json);
    }
}

pub fn spawn_config_watcher(
    _path: PathBuf,
    _last_written: Arc<Mutex<Option<String>>>,
    _disk: ConfigDisk,
    _cx: &mut Context<FileService>,
) -> Task<()> {
    Task::ready(())
}

/// Unused images are collected by the OPFS image store, not at startup.
pub fn start_startup_image_gc(_db_path: Option<PathBuf>, _cx: &mut Context<FileService>) {}

/// Trigger a browser download of the exported bytes.
pub async fn export(
    target: SaveTarget,
    bytes: Vec<u8>,
    _extra_images: Vec<(PathBuf, String)>,
    _cx: &mut AsyncApp,
) -> Result<String, String> {
    match target {
        SaveTarget::Download { file_name, mime } => match flowie_ui::platform::web::download_bytes(&file_name, &bytes, mime) {
            Ok(()) => Ok(t!("toast.exported", path = file_name)),
            Err(e) => Err(t!("toast.export_failed", error = e)),
        },
        SaveTarget::Path(_) => Err("path target is only used on desktop".to_string()),
    }
}

pub fn read_picked_text(file: PickedFile) -> Option<String> {
    match file {
        PickedFile::Path(_) => None,
        PickedFile::Bytes { bytes, .. } => String::from_utf8(bytes).ok(),
    }
}

pub fn read_picked_bytes(file: PickedFile) -> Option<Vec<u8>> {
    match file {
        PickedFile::Path(_) => None,
        PickedFile::Bytes { bytes, .. } => Some(bytes),
    }
}

pub fn read_package_bytes(file: PickedFile) -> Result<Vec<u8>, String> {
    match file {
        PickedFile::Path(path) => Err(t!("package.import.unreadable", path = path.display(), error = "")),
        PickedFile::Bytes { bytes, .. } => {
            if bytes.len() as u64 > MAX_PACKAGE_BYTES {
                return Err(t!("package.import.too_large").to_string());
            }
            Ok(bytes)
        }
    }
}

pub fn load_config(_path: &Path) -> AppConfig {
    let storage = web_sys::window().and_then(|w| w.local_storage().ok().flatten());
    let Some(storage) = storage else {
        return AppConfig::default();
    };
    let mut config: AppConfig =
        storage.get_item(CONFIG_STORAGE_KEY).ok().flatten().and_then(|raw| AppConfig::from_json_str(&raw).ok()).unwrap_or_default();
    if !config.sync.enabled && config.sync.server.is_empty() {
        if let Ok(Some(raw)) = storage.get_item(LEGACY_SYNC_STORAGE_KEY) {
            if let Ok(sync) = serde_json::from_str(&raw) {
                config.sync = sync;
            }
        }
    }
    config
}

pub fn write_config_atomic(_path: &Path, json: &str) -> std::io::Result<()> {
    if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = storage.set_item(CONFIG_STORAGE_KEY, json);
    }
    Ok(())
}

pub fn snapshot_before_sync(ws: &mut Workspace, _db_path: Option<&Path>) -> Result<(), String> {
    ws.flush()?;
    if !opfs::js_has_opfs() {
        return Ok(());
    }
    let util = opfs::mem_vfs()?;
    let bytes = util.export_db(opfs::DB_NAME).map_err(|e| e.to_string())?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    opfs::js_save_snapshot(&format!("{}.before-sync-{stamp}", opfs::DB_NAME), &bytes);
    Ok(())
}

pub fn reset_workspace(
    ws: &mut Workspace,
    _db_path: Option<&Path>,
    save_status: Option<UnboundedSender<Option<String>>>,
) -> Result<(), String> {
    drop(std::mem::replace(ws, Workspace::new(Tree::new())));
    let util = opfs::mem_vfs()?;
    if opfs::js_has_opfs() {
        if let Ok(old_bytes) = util.export_db(opfs::DB_NAME) {
            let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
            opfs::js_save_snapshot(&format!("{}.replaced-{stamp}", opfs::DB_NAME), &old_bytes);
        }
    }
    let _ = util.remove(opfs::DB_NAME);
    images::clear_cache();
    if opfs::js_has_opfs() {
        opfs::js_clear_images();
    }
    let (mut new_ws, _meta) = Workspace::open(Path::new(opfs::DB_NAME), ImageDir::new(PathBuf::from("images")), move |status| {
        if let Some(tx) = &save_status {
            let _ = tx.unbounded_send(status);
        }
    })
    .map_err(|e| e.to_string())?;
    new_ws.image_dir = None;
    opfs::install_commit_hook(new_ws.writer.as_ref());
    *ws = new_ws;
    opfs::flush_db_to_opfs();
    Ok(())
}
