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
    ImageGcComplete { removed: usize },
    DocumentsImported(Vec<Vec<io::Item>>),
    PackageParsed { package: Arc<Package>, bytes: usize },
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
    db_path: Option<PathBuf>,
    config_store: Entity<ConfigStore>,
    storage_health: StorageHealth,
    last_written_json: Arc<Mutex<Option<String>>>,
    disk: imp::ConfigDisk,
    pending_config_write: Option<Task<()>>,
    _save_status_task: Task<()>,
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
        let disk = imp::ConfigDisk::new(&config_path);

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

        let watch_task = imp::spawn_config_watcher(config_path.clone(), Arc::clone(&last_written_json), disk.clone(), cx);

        Self {
            config_path,
            db_path,
            config_store,
            storage_health: StorageHealth::Healthy,
            last_written_json,
            disk,
            pending_config_write: None,
            _save_status_task: save_status_task,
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
            self.disk.note_written(&self.config_path);
        }
    }

    fn schedule_config_save(&mut self, cfg: AppConfig, cx: &mut Context<Self>) {
        let Ok(json) = serde_json::to_string_pretty(&cfg) else {
            return;
        };
        let path = self.config_path.clone();
        let last_written = Arc::clone(&self.last_written_json);
        let disk = self.disk.clone();

        self.pending_config_write = Some(cx.spawn(async move |_this, cx| {
            cx.background_executor().timer(CONFIG_SAVE_DEBOUNCE).await;
            if let Ok(mut guard) = last_written.lock() {
                *guard = Some(json.clone());
            }
            disk.write_config(path, json, cx).await;
        }));
    }

    /// Run startup unused-image cleanup off the UI thread.
    pub fn start_startup_image_gc(&self, cx: &mut Context<Self>) {
        imp::start_startup_image_gc(self.db_path.clone(), cx);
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
                                if let Some(text) = imp::read_picked_text(file) {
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
                    let bytes = imp::read_package_bytes(file)?;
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
                        if let Some(bytes) = imp::read_picked_bytes(file) {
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
            let outcome = imp::export(target, bytes, extra_images, cx).await;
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

#[cfg(not(target_family = "wasm"))]
#[path = "native.rs"]
mod imp;
#[cfg(target_family = "wasm")]
#[path = "web.rs"]
mod imp;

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
