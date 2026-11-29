use std::path::{Path, PathBuf};

use futures::channel::mpsc::UnboundedSender;

use crate::settings::Config;

pub fn config_path(db: Option<&Path>) -> PathBuf {
    match db.and_then(|p| p.parent()) {
        Some(dir) => dir.join("settings.json"),
        None => super::data_path().with_file_name("settings.json"),
    }
}

pub fn load_config(path: &Path) -> Config {
    std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save_config(path: &Path, config: &Config) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(s) = serde_json::to_string_pretty(config) {
        let _ = std::fs::write(path, s);
    }
}

pub fn db_label(db: Option<&Path>, fallback_in_memory: &str) -> String {
    db.map_or_else(|| fallback_in_memory.to_string(), |p| p.display().to_string())
}

pub fn settings_label(path: &Path) -> String {
    path.display().to_string()
}

pub fn snapshot_before_sync(ws: &mut flowie_doc::Workspace, db_path: Option<&Path>) -> Result<(), String> {
    let Some(db) = db_path else { return Ok(()) };
    ws.flush()?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let name = format!("{}.before-sync-{stamp}", db.file_name().and_then(|n| n.to_str()).unwrap_or("flowie.sqlite"));
    flowie_core::store::snapshot(db, &db.with_file_name(name)).map_err(|e| e.to_string())
}

pub fn reset_workspace(
    ws: &mut flowie_doc::Workspace,
    db_path: Option<&Path>,
    save_status: Option<UnboundedSender<Option<String>>>,
) -> Result<(), String> {
    let db = db_path.ok_or("no database")?;
    // Dropping the workspace saves what is left and closes the database.
    drop(std::mem::replace(ws, flowie_doc::Workspace::new(flowie_core::Tree::new())));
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
    let (new_ws, _meta) = flowie_doc::Workspace::open(db, images, move |s| {
        if let Some(tx) = &save_status {
            let _ = tx.unbounded_send(s);
        }
    })
    .map_err(|e| e.to_string())?;
    *ws = new_ws;
    moved.map_err(|e| e.to_string())?;
    Ok(())
}
