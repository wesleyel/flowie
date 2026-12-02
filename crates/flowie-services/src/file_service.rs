//! Asynchronous filesystem, configuration persistence, document/package IO,
//! storage health monitoring, and workspace snapshot/reset service.
//!
//! Keeps all blocking disk IO, debounced atomic settings writes, external file
//! polling, and startup image GC out of GPUI views and off the UI thread.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flowie_core::io;
use flowie_core::package::{ImportComparison, Package, PackageError, EXTENSION};
use flowie_doc::Workspace;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender};
use futures::StreamExt;
use gpui::{Context, Entity, EventEmitter, Task};

use flowie_ui::config::{AppConfig, ConfigEvent, ConfigStore};
use flowie_ui::i18n::t;
use flowie_ui::platform::{PickedFile, SaveTarget};

/// Largest `.flowie` share package allowed on open.
pub const MAX_PACKAGE_BYTES: u64 = 512 << 20;

const CONFIG_SAVE_DEBOUNCE: Duration = Duration::from_millis(150);
#[cfg(not(target_family = "wasm"))]
const CONFIG_POLL_INTERVAL: Duration = Duration::from_millis(1500);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StorageHealth {
    Healthy,
    Error(String),
}

pub struct PreparedPackage {
    pub package: Package,
    pub comparison: ImportComparison,
    pub bytes: usize,
}

#[derive(Clone)]
pub enum FileEvent {
    ConfigReloaded(AppConfig),
    StorageHealthChanged(StorageHealth),
    ImageGcComplete {
        #[cfg_attr(target_family = "wasm", allow(dead_code))]
        removed: usize,
    },
    DocumentsImported(Vec<Vec<io::Item>>),
    PackageParsed {
        package: Arc<Package>,
        bytes: usize,
    },
    ImagesLoaded(Vec<(String, Vec<u8>)>),
    ExportFinished(Result<String, String>),
    ErrorToast(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum ImportSelection<'a> {
    Package(&'a PickedFile),
    MultipleWithPackage,
    Documents,
}

pub fn is_package_path(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

pub fn classify_import_selection(files: &[PickedFile]) -> ImportSelection<'_> {
    let any_pkg = files.iter().any(|f| is_package_path(&f.name_path()));
    if !any_pkg {
        return ImportSelection::Documents;
    }
    if files.len() == 1 {
        ImportSelection::Package(&files[0])
    } else {
        ImportSelection::MultipleWithPackage
    }
}

pub struct FileService {
    config_path: PathBuf,
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    db_path: Option<PathBuf>,
    config_store: Entity<ConfigStore>,
    storage_health: StorageHealth,
    last_written_json: Arc<Mutex<Option<String>>>,
    #[cfg(not(target_family = "wasm"))]
    last_mtime: Arc<Mutex<Option<std::time::SystemTime>>>,
    pending_config_write: Option<Task<()>>,
    _save_status_task: Task<()>,
    #[cfg(not(target_family = "wasm"))]
    _watch_task: Task<()>,
    _subscriptions: Vec<gpui::Subscription>,
}

impl EventEmitter<FileEvent> for FileService {}

impl FileService {
    pub fn new(
        config_path: PathBuf,
        db_path: Option<PathBuf>,
        config_store: Entity<ConfigStore>,
        mut save_status_rx: UnboundedReceiver<Option<String>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_json = serde_json::to_string_pretty(config_store.read(cx).config()).ok();
        let last_written_json = Arc::new(Mutex::new(initial_json));
        #[cfg(not(target_family = "wasm"))]
        let last_mtime = Arc::new(Mutex::new(std::fs::metadata(&config_path).ok().and_then(|m| m.modified().ok())));

        let sub = cx.subscribe(&config_store, |this, store, event: &ConfigEvent, cx| {
            if matches!(event, ConfigEvent::Changed { persist: true, .. }) {
                let cfg = store.read(cx).config().clone();
                this.schedule_config_save(cfg, cx);
            }
        });

        let save_status_task = cx.spawn(async move |this, cx| {
            while let Some(status) = save_status_rx.next().await {
                let health = match status {
                    Some(err) => StorageHealth::Error(err),
                    None => StorageHealth::Healthy,
                };
                let _ = this.update(cx, |this, cx| {
                    if this.storage_health != health {
                        this.storage_health = health.clone();
                        cx.emit(FileEvent::StorageHealthChanged(health));
                    }
                });
            }
        });

        #[cfg(not(target_family = "wasm"))]
        let watch_task = Self::spawn_config_watcher(config_path.clone(), Arc::clone(&last_written_json), Arc::clone(&last_mtime), cx);

        Self {
            config_path,
            db_path,
            config_store,
            storage_health: StorageHealth::Healthy,
            last_written_json,
            #[cfg(not(target_family = "wasm"))]
            last_mtime,
            pending_config_write: None,
            _save_status_task: save_status_task,
            #[cfg(not(target_family = "wasm"))]
            _watch_task: watch_task,
            _subscriptions: vec![sub],
        }
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    pub fn storage_health(&self) -> &StorageHealth {
        &self.storage_health
    }

    pub fn set_storage_health(&mut self, health: StorageHealth, cx: &mut Context<Self>) {
        if self.storage_health != health {
            self.storage_health = health.clone();
            cx.emit(FileEvent::StorageHealthChanged(health));
        }
    }

    /// Load `AppConfig` synchronously at startup before GPUI window creation.
    pub fn load_config_sync(path: &Path) -> AppConfig {
        imp::load_config(path)
    }

    /// Flush configuration synchronously (used on app shutdown).
    pub fn flush_config_sync(&mut self, cx: &gpui::App) {
        self.pending_config_write = None;
        let cfg = self.config_store.read(cx).config().clone();
        if let Ok(json) = serde_json::to_string_pretty(&cfg) {
            if let Ok(mut guard) = self.last_written_json.lock() {
                *guard = Some(json.clone());
            }
            let _ = imp::write_config_atomic(&self.config_path, &json);
            #[cfg(not(target_family = "wasm"))]
            if let Ok(mtime) = std::fs::metadata(&self.config_path).and_then(|m| m.modified()) {
                if let Ok(mut guard) = self.last_mtime.lock() {
                    *guard = Some(mtime);
                }
            }
        }
    }

    fn schedule_config_save(&mut self, cfg: AppConfig, cx: &mut Context<Self>) {
        let Ok(json) = serde_json::to_string_pretty(&cfg) else {
            return;
        };
        let path = self.config_path.clone();
        let last_written = Arc::clone(&self.last_written_json);
        #[cfg(not(target_family = "wasm"))]
        let last_mtime = Arc::clone(&self.last_mtime);

        self.pending_config_write = Some(cx.spawn(async move |_this, cx| {
            cx.background_executor().timer(CONFIG_SAVE_DEBOUNCE).await;
            if let Ok(mut guard) = last_written.lock() {
                *guard = Some(json.clone());
            }
            #[cfg(not(target_family = "wasm"))]
            {
                let written_mtime = cx
                    .background_executor()
                    .spawn(async move {
                        let _ = imp::write_config_atomic(&path, &json);
                        std::fs::metadata(&path).ok().and_then(|m| m.modified().ok())
                    })
                    .await;
                if let Some(mtime) = written_mtime {
                    if let Ok(mut guard) = last_mtime.lock() {
                        *guard = Some(mtime);
                    }
                }
            }
            #[cfg(target_family = "wasm")]
            {
                let _ = imp::write_config_atomic(&path, &json);
            }
        }));
    }

    #[cfg(not(target_family = "wasm"))]
    fn spawn_config_watcher(
        path: PathBuf,
        last_written: Arc<Mutex<Option<String>>>,
        last_mtime: Arc<Mutex<Option<std::time::SystemTime>>>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(CONFIG_POLL_INTERVAL).await;
            let p = path.clone();
            let prev_mtime = last_mtime.lock().ok().and_then(|g| *g);
            let prev_written = last_written.lock().ok().and_then(|g| g.clone());

            let maybe_reloaded = cx
                .background_executor()
                .spawn(async move {
                    let meta = std::fs::metadata(&p).ok()?;
                    let mtime = meta.modified().ok()?;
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
                if let Ok(mut guard) = last_mtime.lock() {
                    *guard = Some(mtime);
                }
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
    pub fn start_startup_image_gc(&self, cx: &mut Context<Self>) {
        #[cfg(not(target_family = "wasm"))]
        {
            let Some(db) = self.db_path.clone() else {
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
        #[cfg(target_family = "wasm")]
        {
            let _ = cx;
        }
    }

    /// Import user-selected documents or a single `.flowie` share package off the UI thread.
    pub fn import_picked_files(&self, files: Vec<PickedFile>, cx: &mut Context<Self>) {
        if files.is_empty() {
            return;
        }
        match classify_import_selection(&files) {
            ImportSelection::Package(file) => {
                let file = file.clone();
                self.open_package_picked(file, cx);
            }
            ImportSelection::MultipleWithPackage => {
                cx.emit(FileEvent::ErrorToast(t!("toast.import_package_alone").to_string()));
            }
            ImportSelection::Documents => {
                cx.spawn(async move |this, cx| {
                    let docs = cx
                        .background_executor()
                        .spawn(async move {
                            let mut out = Vec::new();
                            for file in files {
                                if let Some(text) = read_picked_text(file) {
                                    out.push(io::parse_text(&text));
                                }
                            }
                            out
                        })
                        .await;
                    let _ = this.update(cx, |_, cx| {
                        cx.emit(FileEvent::DocumentsImported(docs));
                    });
                })
                .detach();
            }
        }
    }

    pub fn open_package_path(&self, path: PathBuf, cx: &mut Context<Self>) {
        self.open_package_picked(PickedFile::Path(path), cx);
    }

    pub fn open_package_picked(&self, file: PickedFile, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let bytes = read_package_bytes(file)?;
                    let len = bytes.len();
                    let package = Package::read(&bytes).map_err(|e| match e {
                        PackageError::Newer(_) => t!("package.import.newer").to_string(),
                        PackageError::TooLarge => t!("package.import.too_large").to_string(),
                        PackageError::NotAPackage => t!("package.import.not_a_package").to_string(),
                        PackageError::Damaged(_) => t!("package.import.damaged").to_string(),
                    })?;
                    Ok::<(Package, usize), String>((package, len))
                })
                .await;
            let _ = this.update(cx, |_, cx| match result {
                Ok((package, bytes)) => cx.emit(FileEvent::PackageParsed { package: Arc::new(package), bytes }),
                Err(msg) => cx.emit(FileEvent::ErrorToast(msg)),
            });
        })
        .detach();
    }

    /// Read picked image files off the UI thread and emit [`FileEvent::ImagesLoaded`].
    pub fn load_image_files(&self, files: Vec<PickedFile>, cx: &mut Context<Self>) {
        if files.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    let mut out = Vec::new();
                    for file in files {
                        let name = file.name_path().to_string_lossy().to_string();
                        if let Some(bytes) = read_picked_bytes(file) {
                            out.push((name, bytes));
                        }
                    }
                    out
                })
                .await;
            let _ = this.update(cx, |_, cx| {
                cx.emit(FileEvent::ImagesLoaded(loaded));
            });
        })
        .detach();
    }

    /// Write an exported document or package to disk (desktop) or download (web).
    pub fn write_export(&self, target: SaveTarget, bytes: Vec<u8>, extra_images: Vec<(PathBuf, String)>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let outcome = match target {
                #[cfg(not(target_family = "wasm"))]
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
                #[cfg(not(target_family = "wasm"))]
                SaveTarget::Download { .. } => {
                    let _ = extra_images;
                    Err("download target is only used on web".to_string())
                }
                #[cfg(target_family = "wasm")]
                SaveTarget::Download { file_name, mime } => {
                    let _ = extra_images;
                    match flowie_ui::platform::web::download_bytes(&file_name, &bytes, mime) {
                        Ok(()) => Ok(t!("toast.exported", path = file_name)),
                        Err(e) => Err(t!("toast.export_failed", error = e)),
                    }
                }
                #[cfg(target_family = "wasm")]
                SaveTarget::Path(_) => Err("path target is only used on desktop".to_string()),
            };
            let _ = this.update(cx, |_, cx| {
                cx.emit(FileEvent::ExportFinished(outcome));
            });
        })
        .detach();
    }

    pub fn snapshot_before_sync(ws: &mut Workspace, db_path: Option<&Path>) -> Result<(), String> {
        imp::snapshot_before_sync(ws, db_path)
    }

    pub fn reset_workspace(
        ws: &mut Workspace,
        db_path: Option<&Path>,
        save_status: Option<UnboundedSender<Option<String>>>,
    ) -> Result<(), String> {
        imp::reset_workspace(ws, db_path, save_status)
    }
}

fn read_picked_text(file: PickedFile) -> Option<String> {
    match file {
        #[cfg(not(target_family = "wasm"))]
        PickedFile::Path(path) => std::fs::read_to_string(path).ok(),
        #[cfg(target_family = "wasm")]
        PickedFile::Path(_) => None,
        #[cfg(target_family = "wasm")]
        PickedFile::Bytes { bytes, .. } => String::from_utf8(bytes).ok(),
        #[cfg(not(target_family = "wasm"))]
        PickedFile::Bytes { .. } => None,
    }
}

fn read_picked_bytes(file: PickedFile) -> Option<Vec<u8>> {
    match file {
        #[cfg(not(target_family = "wasm"))]
        PickedFile::Path(path) => std::fs::read(path).ok(),
        #[cfg(target_family = "wasm")]
        PickedFile::Path(_) => None,
        #[cfg(target_family = "wasm")]
        PickedFile::Bytes { bytes, .. } => Some(bytes),
        #[cfg(not(target_family = "wasm"))]
        PickedFile::Bytes { .. } => None,
    }
}

fn read_package_bytes(file: PickedFile) -> Result<Vec<u8>, String> {
    match file {
        #[cfg(not(target_family = "wasm"))]
        PickedFile::Path(path) => {
            let meta = std::fs::metadata(&path).map_err(|e| t!("package.import.unreadable", path = path.display(), error = e))?;
            if meta.len() > MAX_PACKAGE_BYTES {
                return Err(t!("package.import.too_large").to_string());
            }
            std::fs::read(&path).map_err(|e| t!("package.import.unreadable", path = path.display(), error = e))
        }
        #[cfg(target_family = "wasm")]
        PickedFile::Path(path) => Err(t!("package.import.unreadable", path = path.display(), error = "")),
        #[cfg(target_family = "wasm")]
        PickedFile::Bytes { bytes, .. } => {
            if bytes.len() as u64 > MAX_PACKAGE_BYTES {
                return Err(t!("package.import.too_large").to_string());
            }
            Ok(bytes)
        }
        #[cfg(not(target_family = "wasm"))]
        PickedFile::Bytes { name, .. } => Err(t!("package.import.unreadable", path = name, error = "")),
    }
}

#[cfg(not(target_family = "wasm"))]
mod imp {
    use std::path::{Path, PathBuf};

    use flowie_core::Tree;
    use flowie_doc::Workspace;
    use futures::channel::mpsc::UnboundedSender;

    use flowie_ui::config::AppConfig;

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
}

#[cfg(target_family = "wasm")]
mod imp {
    use std::path::{Path, PathBuf};

    use flowie_core::images::ImageDir;
    use flowie_core::Tree;
    use flowie_doc::Workspace;
    use futures::channel::mpsc::UnboundedSender;
    use sqlite_wasm_rs::vfs::transfer::DbTransfer;
    use sqlite_wasm_rs::vfs::VfsFilesManager;

    use flowie_ui::config::AppConfig;
    use flowie_ui::platform::web::{images, opfs};

    const CONFIG_STORAGE_KEY: &str = "flowie.config";
    const LEGACY_SYNC_STORAGE_KEY: &str = "flowie.sync";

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
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use std::path::PathBuf;

    use super::{classify_import_selection, ImportSelection};
    use flowie_ui::platform::PickedFile;

    #[test]
    fn packages_must_be_selected_alone_for_import() {
        let package = PickedFile::Path(PathBuf::from("notes.flowie"));
        let document = PickedFile::Path(PathBuf::from("notes.md"));
        assert_eq!(classify_import_selection(std::slice::from_ref(&package)), ImportSelection::Package(&package));
        assert_eq!(classify_import_selection(&[document.clone(), package.clone()]), ImportSelection::MultipleWithPackage);
        assert_eq!(
            classify_import_selection(&[package, PickedFile::Path(PathBuf::from("other.flowie"))]),
            ImportSelection::MultipleWithPackage
        );
        assert_eq!(classify_import_selection(&[document, PickedFile::Path(PathBuf::from("outline.opml"))]), ImportSelection::Documents);
    }
}
