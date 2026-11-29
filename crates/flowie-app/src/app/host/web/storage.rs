use std::path::{Path, PathBuf};

use flowie_core::images::ImageDir;
use flowie_core::Tree;
use flowie_doc::Workspace;
use futures::channel::mpsc::UnboundedSender;
use sqlite_wasm_rs::vfs::transfer::DbTransfer;
use sqlite_wasm_rs::vfs::VfsFilesManager;

use super::{images, opfs};
use crate::settings::Config;

const CONFIG_STORAGE_KEY: &str = "flowie.config";
const LEGACY_SYNC_STORAGE_KEY: &str = "flowie.sync";

pub fn config_path(_db: Option<&Path>) -> PathBuf {
    PathBuf::from("localStorage")
}

pub fn load_config(_path: &Path) -> Config {
    let storage = web_sys::window().and_then(|w| w.local_storage().ok().flatten());
    let Some(storage) = storage else {
        return Config::default();
    };
    let mut config: Config =
        storage.get_item(CONFIG_STORAGE_KEY).ok().flatten().and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
    // Migrate legacy `flowie.sync` localStorage seed if `flowie.config` didn't set sync yet.
    if !config.sync.enabled && config.sync.server.is_empty() {
        if let Ok(Some(raw)) = storage.get_item(LEGACY_SYNC_STORAGE_KEY) {
            if let Ok(sync) = serde_json::from_str(&raw) {
                config.sync = sync;
            }
        }
    }
    config
}

pub fn save_config(_path: &Path, config: &Config) {
    let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) else {
        return;
    };
    if let Ok(json) = serde_json::to_string_pretty(config) {
        let _ = storage.set_item(CONFIG_STORAGE_KEY, &json);
    }
}

pub fn db_label(db: Option<&Path>, fallback_in_memory: &str) -> String {
    match db {
        Some(_) => "OPFS (flowie.sqlite)".to_string(),
        None => fallback_in_memory.to_string(),
    }
}

pub fn settings_label(_path: &Path) -> String {
    "localStorage".to_string()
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
