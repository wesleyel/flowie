//! Root GPUI application shell: owns `DocumentSession`, `ConfigStore`, `FileService`,
//! `PageHost`, `OverlayStack`, `MenuBarState`, and `WindowState`; implements `CommandHost`
//! and handles `DispatchTarget` actions across keyboard shortcuts, menus, macros, and pages.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use flowie_core::{io, markup, BlockKind, Caret, Item, NodeId, ROOT};
use flowie_doc::Workspace;
use futures::channel::mpsc::UnboundedSender;
use gpui::{
    prelude::*, AnyWindowHandle, App, ClipboardItem, Context, Entity, KeyContext, MouseButton, NavigationDirection, Render, Subscription,
    Task, Window,
};

use crate::command_schema::{BindingTarget, CommandArgs, CommandId, ContextSnapshot, DispatchTarget};
use crate::commands::builtin::parse_block_kind;
use crate::commands::dispatcher::CommandDispatcher;
use crate::commands::keymap::{self, KeymapEngine, NativeMenuSignature};
use crate::commands::{
    commands, ActiveRouteKind, CommandHost, CommandState, ExportKind, OverlayRequest, PaletteRequest, SettingsTabId, ShellRoute,
};
use crate::components::{Banner, Button, Toast};
use crate::config::{decide_close, CloseAction, CloseDecision, ConfigEvent, ConfigStore};
use crate::i18n::{self, t};
use crate::overlays::calendar::CalendarOverlay;
use crate::overlays::close_dialog::CloseDialog;
use crate::overlays::context_menu::{BulletContextMenu, ContextMenuEvent};
use crate::overlays::format_menu::FormatMenu;
use crate::overlays::image_preview::ImagePreviewModal;
use crate::overlays::palette::{PaletteChoice, PaletteModal, PaletteMode};
use crate::pages::node_page::navigation::PageScroll;
use crate::pages::node_page::structure::MoveTarget;
use crate::pages::node_page::Target;
use crate::pages::whats_new::{self, OnLaunch};
use crate::pages::{PageEvent, PageRoute};
use crate::platform::{self, OpenSpec, SaveSpec, WindowFrameStyle};
use crate::services::file_service::{FileEvent, FileService, PreparedPackage, StorageHealth};
use crate::services::session::{DocumentSession, SessionEvent};
use crate::share::export::PackageExportModal;
use crate::share::import::PackageImportModal;
use crate::shell::menu_bar::{render_menu_bar, MenuBarAction, MenuBarState};
use crate::shell::overlay_stack::{OverlayAction, OverlayStack};
use crate::shell::page_host::PageHost;
use crate::shell::window::{Place, WindowState};
use crate::tutorial::{append_and_commit_tutorial, insert_tutorial};
use crate::ui::styled::v_flex;
use crate::ui::theme::{set_active_theme, Theme, UI_FONT};

enum PendingWindowOp {
    Navigate(ShellRoute),
    OpenPalette(PaletteRequest),
    #[cfg(feature = "screenshots")]
    OpenPaletteWithQuery {
        mode: PaletteMode,
        query: String,
    },
    OpenOverlay(OverlayRequest),
    OpenContextMenu {
        anchor: gpui::Point<gpui::Pixels>,
        root: NodeId,
        ids: Vec<NodeId>,
    },
    OpenFormatMenu {
        anchor: gpui::Point<gpui::Pixels>,
        sel: std::ops::Range<usize>,
    },
    ShowImagePreview {
        key: String,
        node: Option<NodeId>,
    },
    OpenPackageImport(PreparedPackage),
    Dispatch(BindingTarget),
    ApplyPaletteChoice {
        mode: PaletteMode,
        choice: PaletteChoice,
    },
    CalendarOpenDay(String),
    CalendarSearchDate(String),
    ContextMenu(ContextMenuEvent),
    OpenExportPackage(Vec<NodeId>),
    #[cfg(feature = "screenshots")]
    OpenExportPackageConfigured {
        roots: Vec<NodeId>,
        description: Option<String>,
        include_completed: Option<bool>,
    },
    PromptSaveExport {
        file_name: String,
        mime: &'static str,
        bytes: Vec<u8>,
        extra_images: Vec<(PathBuf, String)>,
    },
    RestorePageFocus,
}

pub struct AppShell {
    pub session: Entity<DocumentSession>,
    pub config: Entity<ConfigStore>,
    pub file_service: Entity<FileService>,
    pub page_host: Entity<PageHost>,
    pub overlays: Entity<OverlayStack>,
    pub window_state: WindowState,
    pub menu_bar: MenuBarState,
    pub toast: Option<String>,
    toast_timer: Option<Task<()>>,
    pub load_error: Option<String>,
    pub save_error: Option<String>,
    last_title: String,
    last_menu_signature: Option<NativeMenuSignature>,
    cached_route: PageRoute,
    cached_zoom: NodeId,
    cached_can_back: bool,
    cached_can_forward: bool,
    window_handle: Option<AnyWindowHandle>,
    save_status_tx: Option<UnboundedSender<Option<String>>>,
    sync_pump_task: Option<Task<()>>,
    pending_ops: Vec<PendingWindowOp>,
    whats_new_pending_record: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl AppShell {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        ws: Workspace,
        db_path: Option<PathBuf>,
        meta: Vec<(String, String)>,
        config_path: PathBuf,
        initial_config: crate::config::AppConfig,
        load_error: Option<String>,
        save_status_tx: Option<UnboundedSender<Option<String>>>,
        save_status_rx: futures::channel::mpsc::UnboundedReceiver<Option<String>>,
        background: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut initial_zoom = ROOT;
        let mut page_scrolls: HashMap<NodeId, PageScroll> = HashMap::new();
        for (k, v) in &meta {
            match k.as_str() {
                "zoom" => initial_zoom = v.parse().unwrap_or(ROOT),
                "scroll" => page_scrolls.extend(PageScroll::decode(v)),
                _ => {}
            }
        }
        if !ws.tree.contains(initial_zoom) {
            initial_zoom = ROOT;
        }
        let saved_place = meta.iter().find(|(k, _)| k == "window").and_then(|(_, v)| Place::parse(v));

        let config = cx.new(|_| ConfigStore::new(initial_config));
        config.update(cx, |store, cx| {
            store.ensure_author(cx);
        });

        let session = cx.new(|_| DocumentSession::new(ws, db_path.clone(), &meta, save_status_tx.clone()));
        let file_service = cx.new(|cx| FileService::new(config_path, db_path.clone(), config.clone(), save_status_rx, cx));

        let plat = platform::host(cx);
        let initial_cfg = config.read(cx).config().clone();
        session.update(cx, |s, _| {
            if s.ws.writer.is_some() && s.ws.tree.children(ROOT).is_empty() {
                let _ = insert_tutorial(s, &initial_cfg, plat.as_ref(), 0);
                s.ws.tree.take_journal();
                s.ws.persist();
            }
        });

        let mut whats_new_after: Option<String> = None;
        let mut whats_new_pending_record: Option<String> = None;
        let mut start_on_whats_new = false;
        let seen = config.read(cx).config().seen_version.clone();
        let show_after = config.read(cx).config().whats_new_after_updates;
        let running = whats_new::running_version().to_string();
        match whats_new::on_launch(seen.as_deref(), &running) {
            OnLaunch::Show if show_after => {
                whats_new_after = seen;
                whats_new_pending_record = Some(running);
                if !background {
                    start_on_whats_new = true;
                }
            }
            _ => {
                if seen.as_deref() != Some(running.as_str()) {
                    config.update(cx, |store, cx| {
                        store.update(cx, |c| c.seen_version = Some(running.clone()));
                    });
                }
            }
        }

        let page_host = cx.new(|cx| {
            PageHost::new(
                session.clone(),
                config.clone(),
                file_service.clone(),
                initial_zoom,
                page_scrolls,
                false,
                whats_new_after.clone(),
                cx,
            )
        });
        let overlays = cx.new(|_| OverlayStack::new());

        let mut subs = Vec::new();
        subs.push(cx.subscribe(&config, |this, _, ev: &ConfigEvent, cx| {
            this.handle_config_event(ev, cx);
        }));
        subs.push(cx.subscribe(&file_service, |this, _, ev: &FileEvent, cx| {
            this.handle_file_event(ev, cx);
        }));
        subs.push(cx.subscribe(&session, |this, _, ev: &SessionEvent, cx| {
            this.handle_session_event(ev, cx);
        }));
        subs.push(cx.subscribe(&page_host, |this, _, ev: &PageEvent, cx| {
            this.handle_page_event(ev, cx);
        }));
        subs.push(cx.subscribe(&overlays, |this, _, ev: &OverlayAction, cx| {
            this.handle_overlay_action(ev, cx);
        }));

        let cached_route = page_host.read(cx).active_route(cx);
        let cached_zoom = page_host.read(cx).current_zoom(cx);
        let cached_can_back = page_host.read(cx).can_back();
        let cached_can_forward = page_host.read(cx).can_forward();

        let mut shell = Self {
            session: session.clone(),
            config: config.clone(),
            file_service,
            page_host,
            overlays,
            window_state: WindowState::new(saved_place),
            menu_bar: MenuBarState::default(),
            toast: None,
            toast_timer: None,
            load_error,
            save_error: None,
            last_title: String::new(),
            last_menu_signature: None,
            cached_route,
            cached_zoom,
            cached_can_back,
            cached_can_forward,
            window_handle: None,
            save_status_tx,
            sync_pump_task: None,
            pending_ops: Vec::new(),
            whats_new_pending_record,
            _subscriptions: subs,
        };

        if start_on_whats_new {
            shell.pending_ops.push(PendingWindowOp::Navigate(ShellRoute::WhatsNew));
        }

        let sync_cfg = config.read(cx).config().sync.clone();
        let locked = shell.is_sync_editing_locked(cx);
        shell.session.update(cx, |s, cx| {
            s.apply_sync_config(&sync_cfg, locked, cx);
        });
        shell.file_service.update(cx, |fs, cx| {
            fs.start_startup_image_gc(cx);
        });
        shell.ensure_sync_pump(cx);
        shell
    }

    pub fn sync_cached_page_state(&mut self, cx: &App) {
        let ph = self.page_host.read(cx);
        self.cached_route = ph.active_route(cx);
        self.cached_zoom = ph.current_zoom(cx);
        self.cached_can_back = ph.can_back();
        self.cached_can_forward = ph.can_forward();
    }

    pub fn flush(&mut self, cx: &mut App) -> Result<(), String> {
        self.sync_cached_page_state(cx);
        let zoom = self.cached_zoom;
        let place = self.window_state.observed_place().cloned();
        self.page_host.update(cx, |ph, cx| {
            ph.node_page.update(cx, |np, cx| np.save_scroll_meta(cx));
        });
        self.file_service.update(cx, |fs, cx| fs.flush_config_sync(cx));
        self.session.update(cx, |s, _| {
            s.set_meta("zoom", &zoom.to_string());
            if let Some(p) = place {
                s.set_meta("window", &p.encode());
            }
            s.flush()
        })
    }

    pub fn set_tray_available(&mut self, available: bool, cx: &mut App) {
        self.page_host.update(cx, |ph, cx| ph.set_tray_available(available, cx));
    }

    pub fn attach_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window_handle = Some(window.window_handle());
        self.menu_bar.close();
        self.overlays.update(cx, |ov, cx| {
            ov.clear(Some(window), cx);
        });
        self.page_host.update(cx, |ph, cx| {
            ph.focus_active(window, cx);
        });
        self.sync_cached_page_state(cx);

        let subs = vec![
            cx.observe_window_bounds(window, |this, window, cx| {
                this.window_state.bounds_changed(window, cx);
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.record_whats_new_if_pending(cx);
                    this.session.update(cx, |s, cx| s.pump_sync(cx));
                }
            }),
            cx.observe_window_appearance(window, |_this, _window, cx| {
                cx.notify();
            }),
        ];
        self.window_state.attach(window, cx, subs);
        self.sync_window_title_and_menus(window, cx);
        cx.notify();
    }

    pub fn handle_window_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let plat = platform::host(cx);
        let action = self.config.read(cx).config().close_action;
        match decide_close(plat.capabilities().os, action, self.window_state.tray_available()) {
            CloseDecision::HideToTray => {
                if let Err(err) = self.flush(cx) {
                    self.save_error = Some(err);
                    cx.notify();
                    return false;
                }
                self.window_handle = None;
                true
            }
            CloseDecision::Quit => {
                if self.flush(cx).is_ok() {
                    self.window_handle = None;
                    true
                } else {
                    cx.notify();
                    false
                }
            }
            CloseDecision::Ask => {
                let dlg = cx.new(|cx| CloseDialog::new(window, cx));
                self.overlays.update(cx, |ov, cx| ov.push_close_dialog(dlg, cx));
                cx.notify();
                false
            }
        }
    }

    pub fn request_quit(&mut self, window: &mut Window, cx: &mut App) -> bool {
        match self.flush(cx) {
            Ok(()) => true,
            Err(err) => {
                self.save_error = Some(err.clone());
                let detail = t!("outline.quit_unsaved_detail", error = err);
                let answer = window.prompt(
                    gpui::PromptLevel::Critical,
                    t!("outline.quit_unsaved"),
                    Some(&detail),
                    &[gpui::PromptButton::cancel(t!("outline.keep_open")), gpui::PromptButton::new(t!("outline.quit_without_saving"))],
                    cx,
                );
                cx.spawn(async move |cx| {
                    if matches!(answer.await, Ok(1)) {
                        cx.update(|cx| cx.quit());
                    }
                })
                .detach();
                false
            }
        }
    }

    pub fn open_package_file(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.file_service.update(cx, |fs, cx| {
            fs.open_package_path(path.to_path_buf(), cx);
        });
    }

    pub fn open_package_bytes(&mut self, name: String, bytes: Vec<u8>, cx: &mut Context<Self>) {
        self.file_service.update(cx, |fs, cx| {
            fs.open_package_picked(platform::PickedFile::Bytes { name, bytes }, cx);
        });
    }

    pub(crate) fn reset_workspace_now(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let db_path = self.session.read(cx).db_path.clone();
        let save_tx = self.save_status_tx.clone();
        self.session.update(cx, |s, _| FileService::reset_workspace(&mut s.ws, db_path.as_deref(), save_tx))?;
        self.session.update(cx, |s, cx| {
            s.saved_searches.clear();
            s.ws.tree.take_journal();
            s.ws.persist();
            cx.emit(SessionEvent::WorkspaceReset);
        });
        Ok(())
    }

    #[cfg(feature = "screenshots")]
    pub(crate) fn shot_clear_overlays_and_toasts(&mut self, cx: &mut Context<Self>) {
        self.menu_bar.close();
        self.toast = None;
        self.toast_timer = None;
        self.overlays.update(cx, |ov, cx| {
            let _ = ov.clear(None, cx);
        });
        self.page_host.update(cx, |ph, cx| {
            ph.node_page.update(cx, |np, _| {
                np.popover.close();
                np.inline = None;
                np.popup_scroll = gpui::ScrollHandle::new();
            });
        });
    }

    #[cfg(feature = "screenshots")]
    pub(crate) fn shot_open_palette_jump(&mut self, query: String, cx: &mut Context<Self>) {
        self.pending_ops.push(PendingWindowOp::OpenPaletteWithQuery { mode: PaletteMode::Jump, query });
        cx.notify();
    }

    #[cfg(feature = "screenshots")]
    pub(crate) fn shot_open_calendar(&mut self, cx: &mut Context<Self>) {
        self.pending_ops.push(PendingWindowOp::OpenOverlay(OverlayRequest::Calendar));
        cx.notify();
    }

    #[cfg(feature = "screenshots")]
    pub(crate) fn shot_open_bullet_menu(&mut self, anchor: gpui::Point<gpui::Pixels>, root: NodeId, id: NodeId, cx: &mut Context<Self>) {
        self.pending_ops.push(PendingWindowOp::OpenContextMenu { anchor, root, ids: vec![id] });
        cx.notify();
    }

    #[cfg(feature = "screenshots")]
    pub(crate) fn shot_open_package_export(
        &mut self,
        id: NodeId,
        description: Option<String>,
        include_completed: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        self.pending_ops.push(PendingWindowOp::OpenExportPackageConfigured { roots: vec![id], description, include_completed });
        cx.notify();
    }

    #[cfg(feature = "screenshots")]
    pub(crate) fn shot_open_package_file_sync(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.show_toast(t!("package.import.unreadable", path = path.display(), error = e), cx);
                return false;
            }
        };
        let len = bytes.len();
        match flowie_core::package::Package::read(&bytes) {
            Ok(package) => match self.session.read(cx).compare_package(&package) {
                Ok(comparison) => {
                    self.pending_ops.push(PendingWindowOp::OpenPackageImport(PreparedPackage { package, comparison, bytes: len }));
                    cx.notify();
                    true
                }
                Err(msg) => {
                    self.show_toast(msg, cx);
                    false
                }
            },
            Err(e) => {
                let msg = match e {
                    flowie_core::package::PackageError::Newer(_) => t!("package.import.newer").to_string(),
                    flowie_core::package::PackageError::TooLarge => t!("package.import.too_large").to_string(),
                    flowie_core::package::PackageError::NotAPackage => t!("package.import.not_a_package").to_string(),
                    flowie_core::package::PackageError::Damaged(_) => t!("package.import.damaged").to_string(),
                };
                self.show_toast(msg, cx);
                false
            }
        }
    }

    #[cfg(feature = "screenshots")]
    pub(crate) fn shot_open_image_preview(&mut self, key: String, node: Option<NodeId>, cx: &mut Context<Self>) {
        self.pending_ops.push(PendingWindowOp::ShowImagePreview { key, node });
        cx.notify();
    }

    pub fn record_whats_new_if_pending(&mut self, cx: &mut Context<Self>) {
        if let Some(ver) = self.whats_new_pending_record.take() {
            self.config.update(cx, |store, cx| {
                store.update(cx, |c| c.seen_version = Some(ver));
            });
        }
    }

    fn is_sync_editing_locked(&self, cx: &App) -> bool {
        matches!(self.page_host.read(cx).active_route(cx), PageRoute::Settings(SettingsTabId::Sync))
    }

    fn ensure_sync_pump(&mut self, cx: &mut Context<Self>) {
        let running = self.session.read(cx).sync.session.is_some();
        if !running {
            self.sync_pump_task = None;
            return;
        }
        if self.sync_pump_task.is_some() {
            return;
        }
        self.sync_pump_task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let keep_going = this
                .update(cx, |shell, cx| {
                    shell.session.update(cx, |s, cx| s.pump_sync(cx));
                    shell.session.read(cx).sync.session.is_some()
                })
                .unwrap_or(false);
            if !keep_going {
                let _ = this.update(cx, |shell, _| {
                    shell.sync_pump_task = None;
                });
                break;
            }
        }));
    }

    pub fn show_toast(&mut self, msg: String, cx: &mut Context<Self>) {
        self.toast = Some(msg);
        self.toast_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |shell, cx| {
                shell.toast = None;
                shell.toast_timer = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn sync_native_menus_if_needed(&mut self, cx: &mut App) {
        let plat = platform::host(cx);
        let reg = commands(cx);
        let (menus, sig) = KeymapEngine::build_native_menus(plat.as_ref(), &reg, Some(self), cx);
        if self.last_menu_signature.as_ref() != Some(&sig) {
            self.last_menu_signature = Some(sig);
            plat.sync_native_menus(menus, cx);
        }
    }

    fn sync_window_title_and_menus(&mut self, window: &mut Window, cx: &mut App) {
        self.sync_cached_page_state(cx);
        let title = self.page_host.read(cx).title(cx);
        if title != self.last_title {
            self.last_title = title.clone();
            window.set_window_title(&title);
        }
        self.sync_native_menus_if_needed(cx);
    }

    fn handle_config_event(&mut self, ev: &ConfigEvent, cx: &mut Context<Self>) {
        let cfg = self.config.read(cx).config().clone();
        let plat = platform::host(cx);
        let (language_changed, bindings_changed, sync_changed) = match ev {
            ConfigEvent::Changed { language, bindings, sync, .. } => (*language, *bindings, *sync),
            ConfigEvent::ReloadedFromDisk => (true, true, true),
        };
        if language_changed {
            i18n::set(&cfg.language);
            self.window_state.refresh_tray_labels();
            self.last_menu_signature = None;
        }
        if bindings_changed {
            KeymapEngine::install(&cfg, plat.as_ref(), cx);
            self.last_menu_signature = None;
        }
        if language_changed || bindings_changed {
            self.sync_native_menus_if_needed(cx);
        }
        if sync_changed {
            let locked = self.is_sync_editing_locked(cx);
            self.session.update(cx, |s, cx| s.apply_sync_config(&cfg.sync, locked, cx));
            self.ensure_sync_pump(cx);
        }
        cx.notify();
    }

    fn handle_file_event(&mut self, ev: &FileEvent, cx: &mut Context<Self>) {
        match ev {
            FileEvent::ConfigReloaded(_) => {}
            FileEvent::StorageHealthChanged(health) => {
                self.save_error = match health {
                    StorageHealth::Healthy => None,
                    StorageHealth::Error(msg) => Some(msg.clone()),
                };
                cx.notify();
            }
            FileEvent::ImageGcComplete { .. } => {}
            FileEvent::DocumentsImported(docs) => {
                let count: usize = docs.iter().map(|d| Item::count(d)).sum();
                if count == 0 {
                    self.show_toast(t!("toast.nothing_to_import").to_string(), cx);
                    return;
                }
                let mut first_inserted = None;
                self.page_host.update(cx, |ph, cx| {
                    ph.node_page.update(cx, |np, cx| {
                        let zoom = np.zoom;
                        let editing = np.editing_node().filter(|id| *id != zoom);
                        np.session.update(cx, |s, cx| {
                            let (parent, index) = match editing {
                                Some(id) => (s.ws.tree.parent(id), s.ws.tree.index_in_parent(id) + 1),
                                None => (zoom, s.ws.tree.children(zoom).len()),
                            };
                            let mut inserted = Vec::new();
                            for doc in docs {
                                inserted.extend(s.ws.tree.insert_items(parent, index + inserted.len(), doc));
                            }
                            first_inserted = inserted.first().copied();
                            s.commit_structure(None, first_inserted.map(|node| Caret { node, offset: 0 }), None, true, true, cx);
                        });
                    });
                });
                self.show_toast(t!("toast.imported", count = count), cx);
                if let Some(id) = first_inserted {
                    let zoom = self.page_host.read(cx).current_zoom(cx);
                    self.page_host.update(cx, |ph, cx| {
                        ph.focus_restore_and_open(zoom, id, None, cx);
                    });
                }
                self.sync_cached_page_state(cx);
            }
            FileEvent::PackageParsed { package, bytes } => {
                let comp = self.session.read(cx).compare_package(package);
                match comp {
                    Ok(comparison) => {
                        self.pending_ops.push(PendingWindowOp::OpenPackageImport(PreparedPackage {
                            package: (**package).clone(),
                            comparison,
                            bytes: *bytes,
                        }));
                        cx.notify();
                    }
                    Err(msg) => self.show_toast(msg, cx),
                }
            }
            FileEvent::ImagesLoaded(loaded) => {
                if loaded.is_empty() {
                    return;
                }
                let bytes: Vec<Vec<u8>> = loaded.iter().map(|(_, b)| b.clone()).collect();
                self.page_host.update(cx, |ph, cx| {
                    ph.node_page.update(cx, |np, cx| np.insert_images(bytes, None, None, cx));
                });
            }
            FileEvent::ExportFinished(res) => match res {
                Ok(msg) | Err(msg) => self.show_toast(msg.clone(), cx),
            },
            FileEvent::ErrorToast(msg) => self.show_toast(msg.clone(), cx),
        }
    }

    fn handle_session_event(&mut self, ev: &SessionEvent, cx: &mut Context<Self>) {
        match ev {
            SessionEvent::SyncStatusChanged => {
                self.ensure_sync_pump(cx);
                cx.notify();
            }
            SessionEvent::WorkspaceReset => {
                self.page_host.update(cx, |ph, cx| {
                    ph.clear_history();
                    ph.navigate(PageRoute::Node(ROOT), None, cx);
                });
                self.sync_cached_page_state(cx);
                cx.notify();
            }
            SessionEvent::Toast(msg) => self.show_toast(msg.clone(), cx),
            SessionEvent::TreeChanged { .. }
            | SessionEvent::HistoryApplied { .. }
            | SessionEvent::DisplayPrefChanged
            | SessionEvent::SavedSearchesChanged => {
                self.sync_cached_page_state(cx);
                cx.notify();
            }
        }
    }

    fn handle_page_event(&mut self, ev: &PageEvent, cx: &mut Context<Self>) {
        self.sync_cached_page_state(cx);
        match ev {
            PageEvent::Navigate(route) => {
                self.pending_ops.push(PendingWindowOp::Navigate(to_shell_route(*route)));
                cx.notify();
            }
            PageEvent::GoBack | PageEvent::GoForward | PageEvent::FocusRestoreAndOpen { .. } => {
                cx.notify();
            }
            PageEvent::OpenPalette(req) => {
                self.pending_ops.push(PendingWindowOp::OpenPalette(*req));
                cx.notify();
            }
            PageEvent::OpenOverlay(req) => {
                self.pending_ops.push(PendingWindowOp::OpenOverlay(*req));
                cx.notify();
            }
            PageEvent::OpenContextMenu { anchor, root, ids } => {
                self.pending_ops.push(PendingWindowOp::OpenContextMenu { anchor: *anchor, root: *root, ids: ids.clone() });
                cx.notify();
            }
            PageEvent::OpenFormatMenu { anchor, node: _, sel } => {
                self.pending_ops.push(PendingWindowOp::OpenFormatMenu { anchor: *anchor, sel: sel.clone() });
                cx.notify();
            }
            PageEvent::ShowImagePreview { key } => {
                let node_page = self.page_host.read(cx).node_page.clone();
                let node = node_page.read(cx).edit.as_ref().map(|e| e.target.node());
                self.pending_ops.push(PendingWindowOp::ShowImagePreview { key: key.clone(), node });
                cx.notify();
            }
            PageEvent::Dispatch(target) => {
                self.pending_ops.push(PendingWindowOp::Dispatch(target.clone()));
                cx.notify();
            }
            PageEvent::Toast(msg) => self.show_toast(msg.clone(), cx),
            PageEvent::ResetWorkspace => {
                if let Err(e) = self.reset_workspace_now(cx) {
                    self.show_toast(t!("settings.sync.start_over.failed", error = e), cx);
                }
            }
            PageEvent::StateInvalidated => {
                cx.notify();
            }
        }
    }

    fn handle_overlay_action(&mut self, ev: &OverlayAction, cx: &mut Context<Self>) {
        match ev {
            OverlayAction::PaletteSelected { mode, choice } => {
                self.pending_ops.push(PendingWindowOp::ApplyPaletteChoice { mode: mode.clone(), choice: choice.clone() });
                cx.notify();
            }
            OverlayAction::CalendarOpenDay(date) => {
                self.pending_ops.push(PendingWindowOp::CalendarOpenDay(date.clone()));
                cx.notify();
            }
            OverlayAction::CalendarSearchDate(date) => {
                self.pending_ops.push(PendingWindowOp::CalendarSearchDate(date.clone()));
                cx.notify();
            }
            OverlayAction::ContextMenu(ev) => {
                self.pending_ops.push(PendingWindowOp::ContextMenu(ev.clone()));
                cx.notify();
            }
            OverlayAction::FormatRun(target) => {
                self.pending_ops.push(PendingWindowOp::Dispatch(target.clone()));
                cx.notify();
            }
            OverlayAction::ExportPackage { file_name, bytes } => {
                self.pending_ops.push(PendingWindowOp::PromptSaveExport {
                    file_name: file_name.clone(),
                    mime: "application/octet-stream",
                    bytes: bytes.clone(),
                    extra_images: Vec::new(),
                });
                cx.notify();
            }
            OverlayAction::OpenGeneralSettings => {
                self.pending_ops.push(PendingWindowOp::Navigate(ShellRoute::Settings(SettingsTabId::General)));
                cx.notify();
            }
            OverlayAction::ImportApplied { parent, highlight_nodes: _, reveal_node, toast } => {
                self.show_toast(toast.clone(), cx);
                let focus = reveal_node.unwrap_or(*parent);
                self.page_host.update(cx, |ph, cx| {
                    ph.focus_restore_and_open(*parent, focus, None, cx);
                });
                self.sync_cached_page_state(cx);
            }
            OverlayAction::CloseDialogHideToTray { remember } => {
                if *remember {
                    self.config.update(cx, |store, cx| {
                        store.update(cx, |c| c.close_action = CloseAction::Tray);
                    });
                }
                if self.flush(cx).is_ok() {
                    if let Some(handle) = self.window_handle.take() {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                }
            }
            OverlayAction::CloseDialogQuit { remember } => {
                if *remember {
                    self.config.update(cx, |store, cx| {
                        store.update(cx, |c| c.close_action = CloseAction::Quit);
                    });
                }
                if self.flush(cx).is_ok() {
                    cx.quit();
                }
            }
            OverlayAction::Toast(msg) => self.show_toast(msg.clone(), cx),
            OverlayAction::ClosedAll => {
                self.pending_ops.push(PendingWindowOp::RestorePageFocus);
                cx.notify();
            }
        }
    }

    fn flush_pending_window_ops(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while !self.pending_ops.is_empty() {
            let ops = std::mem::take(&mut self.pending_ops);
            for op in ops {
                self.exec_window_op(op, window, cx);
            }
        }
        self.sync_cached_page_state(cx);
    }

    fn exec_window_op(&mut self, op: PendingWindowOp, window: &mut Window, cx: &mut Context<Self>) {
        match op {
            PendingWindowOp::Navigate(route) => {
                self.navigate(route, window, cx);
            }
            PendingWindowOp::OpenPalette(req) => {
                self.open_palette(req, window, cx);
            }
            #[cfg(feature = "screenshots")]
            PendingWindowOp::OpenPaletteWithQuery { mode, query } => {
                let modal = cx.new(|cx| PaletteModal::new(mode, self.session.clone(), window, cx));
                if !query.is_empty() {
                    modal.update(cx, |m, cx| {
                        m.query_field.update(cx, |f, cx| f.set_text(query, false, cx));
                        m.refresh(cx);
                    });
                }
                self.overlays.update(cx, |ov, cx| ov.push_palette(modal, true, cx));
            }
            PendingWindowOp::OpenOverlay(req) => {
                self.open_overlay(req, window, cx);
            }
            PendingWindowOp::OpenContextMenu { anchor, root, ids } => {
                let sess = self.page_host.read(cx).active_session(cx);
                let menu = cx.new(|cx| BulletContextMenu::new(sess, self.config.clone(), anchor, root, ids, window, cx));
                self.overlays.update(cx, |ov, cx| ov.push_context_menu(menu, cx));
            }
            PendingWindowOp::OpenFormatMenu { anchor, sel } => {
                let has_sel = sel.start != sel.end;
                let menu = cx.new(|cx| FormatMenu::new(self.config.clone(), anchor, has_sel, window, cx));
                self.overlays.update(cx, |ov, cx| ov.push_format_menu(menu, cx));
            }
            PendingWindowOp::ShowImagePreview { key, node } => {
                let sess = self.page_host.read(cx).active_session(cx);
                let modal = cx.new(|cx| {
                    let mut m = ImagePreviewModal::new(sess, key, window, cx);
                    m.node = node;
                    m
                });
                self.overlays.update(cx, |ov, cx| ov.push_image_preview(modal, cx));
            }
            PendingWindowOp::OpenPackageImport(prepared) => {
                let modal = cx.new(|cx| PackageImportModal::new(prepared, self.session.clone(), window, cx));
                self.overlays.update(cx, |ov, cx| ov.push_import_package(modal, cx));
            }
            PendingWindowOp::Dispatch(target) => {
                if let Err(err) = CommandDispatcher::dispatch(&target, self, window, cx) {
                    self.show_toast(err, cx);
                }
            }
            PendingWindowOp::ApplyPaletteChoice { mode, choice } => {
                self.apply_palette_choice(mode, choice, window, cx);
            }
            PendingWindowOp::CalendarOpenDay(date) => {
                let id = self.session.update(cx, |s, cx| s.open_day(&date, cx));
                self.navigate(ShellRoute::Node(id), window, cx);
            }
            PendingWindowOp::CalendarSearchDate(date) => {
                let zoom = self.page_host.read(cx).current_zoom(cx);
                self.navigate(ShellRoute::Node(zoom), window, cx);
                self.page_host.update(cx, |ph, cx| {
                    ph.node_page.update(cx, |np, cx| np.search_for(&format!("date:{date}"), window, cx));
                });
            }
            PendingWindowOp::ContextMenu(ev) => {
                self.apply_context_menu_event(ev, window, cx);
            }
            PendingWindowOp::OpenExportPackage(roots) => {
                let sess = self.page_host.read(cx).active_session(cx);
                let zoom = self.page_host.read(cx).active_zoom(cx);
                if let Some(entity) = PackageExportModal::open(roots, zoom, sess, self.config.clone(), window, cx) {
                    self.overlays.update(cx, |ov, cx| ov.push_export_package(entity, cx));
                } else {
                    self.show_toast(t!("toast.nothing_to_export").to_string(), cx);
                }
            }
            #[cfg(feature = "screenshots")]
            PendingWindowOp::OpenExportPackageConfigured { roots, description, include_completed } => {
                let zoom = self.page_host.read(cx).current_zoom(cx);
                if let Some(entity) = PackageExportModal::open(roots, zoom, self.session.clone(), self.config.clone(), window, cx) {
                    entity.update(cx, |m, cx| {
                        if let Some(desc) = description {
                            m.desc_field.update(cx, |f, cx| f.set_text(desc, false, cx));
                            m.recompute(cx);
                        }
                        if let Some(inc) = include_completed {
                            m.set_include_completed(inc, cx);
                        }
                    });
                    self.overlays.update(cx, |ov, cx| ov.push_export_package(entity, cx));
                } else {
                    self.show_toast(t!("toast.nothing_to_export").to_string(), cx);
                }
            }
            PendingWindowOp::PromptSaveExport { file_name, mime, bytes, extra_images } => {
                self.spawn_save_export(file_name, mime, bytes, extra_images, cx);
            }
            PendingWindowOp::RestorePageFocus => {
                self.page_host.update(cx, |ph, cx| ph.focus_active(window, cx));
            }
        }
    }

    fn apply_palette_choice(&mut self, mode: PaletteMode, choice: PaletteChoice, window: &mut Window, cx: &mut Context<Self>) {
        match mode {
            PaletteMode::Jump => match choice {
                PaletteChoice::Node(id) => self.navigate(ShellRoute::Node(id), window, cx),
                PaletteChoice::Search(q) => {
                    let zoom = self.page_host.read(cx).current_zoom(cx);
                    self.navigate(ShellRoute::Node(zoom), window, cx);
                    self.page_host.update(cx, |ph, cx| {
                        ph.node_page.update(cx, |np, cx| np.search_for(&q, window, cx));
                    });
                }
                PaletteChoice::NewPage(title) => {
                    let id = self.session.update(cx, |s, cx| {
                        let idx = s.ws.tree.children(ROOT).len();
                        let id = s.ws.tree.create_at(ROOT, idx, &title);
                        s.commit_structure(None, Some(Caret { node: id, offset: 0 }), None, true, true, cx);
                        id
                    });
                    self.navigate(ShellRoute::Node(id), window, cx);
                }
            },
            PaletteMode::MoveTo(ids) => {
                let target = match choice {
                    PaletteChoice::Node(id) => MoveTarget::Node(id),
                    PaletteChoice::NewPage(title) => MoveTarget::NewPage(title),
                    PaletteChoice::Search(_) => return,
                };
                if let Some(np) = self.page_host.read(cx).active_node_page(cx) {
                    np.update(cx, |np, cx| np.move_nodes_to(&ids, target, cx));
                }
            }
            PaletteMode::MirrorTo(ids) => {
                let sess = self.page_host.read(cx).active_session(cx);
                let target = match choice {
                    PaletteChoice::Node(id) => MoveTarget::Node(id),
                    PaletteChoice::NewPage(title) => MoveTarget::NewPage(title),
                    PaletteChoice::Search(_) => return,
                };
                let before = self.page_host.read(cx).active_node_page(cx).and_then(|np| np.read(cx).caret());
                let done = sess.update(cx, |s, cx| {
                    let mark = s.ws.tree.journal_mark();
                    let target = target.resolve(&mut s.ws.tree);
                    let mut idx = s.ws.tree.children(target).len();
                    let mut count = 0;
                    for &src in &ids {
                        let source = s.ws.tree.source(src);
                        if s.ws.tree.contains(source) && s.ws.tree.create_mirror(source, target, idx).is_some() {
                            idx += 1;
                            count += 1;
                        }
                    }
                    if count == 0 {
                        // Nothing to mirror: no new page either.
                        s.ws.tree.rollback_to(mark);
                        return None;
                    }
                    s.commit_structure(before, ids.first().copied().map(|node| Caret { node, offset: 0 }), None, false, true, cx);
                    Some((count, s.node_label(target)))
                });
                if let Some((count, target_label)) = done {
                    self.show_toast(t!("toast.mirrored", count = count, target = target_label), cx);
                }
            }
            PaletteMode::Mirror { after } => {
                if let PaletteChoice::Node(src) = choice {
                    if let Some(np) = self.page_host.read(cx).active_node_page(cx) {
                        np.update(cx, |np, cx| np.insert_mirror(after, src, cx));
                    }
                }
            }
            PaletteMode::LinkTo { node, at } => match choice {
                PaletteChoice::Node(target) => {
                    if let Some(np) = self.page_host.read(cx).active_node_page(cx) {
                        np.update(cx, |np, cx| np.insert_link_to(node, at, target, window, cx));
                    }
                }
                PaletteChoice::NewPage(name) => {
                    if let Some(np) = self.page_host.read(cx).active_node_page(cx) {
                        np.update(cx, |np, cx| np.link_to_new_page(node, at, &name, window, cx));
                    }
                }
                PaletteChoice::Search(_) => {}
            },
            PaletteMode::ImportTo => {
                let target = match choice {
                    PaletteChoice::Node(id) => id,
                    PaletteChoice::NewPage(title) => self.session.update(cx, |s, cx| {
                        let idx = s.ws.tree.children(ROOT).len();
                        let id = s.ws.tree.create_at(ROOT, idx, &title);
                        s.commit_structure(None, Some(Caret { node: id, offset: 0 }), None, true, true, cx);
                        id
                    }),
                    PaletteChoice::Search(_) => return,
                };
                self.overlays.update(cx, |ov, cx| ov.set_import_parent(target, cx));
            }
        }
    }

    fn apply_context_menu_event(&mut self, ev: ContextMenuEvent, window: &mut Window, cx: &mut Context<Self>) {
        let active_np = self.page_host.read(cx).active_node_page(cx);
        let sess = self.page_host.read(cx).active_session(cx);
        match ev {
            ContextMenuEvent::ZoomIn(id) => {
                if let Some(np) = active_np {
                    if np.read(cx).ephemeral {
                        np.update(cx, |np, cx| np.open_zoom(id, true, window, cx));
                        return;
                    }
                }
                self.navigate(ShellRoute::Node(id), window, cx);
            }
            ContextMenuEvent::ExpandSubtree { ids, level } => {
                let first = ids.first().copied();
                if let Some(np) = active_np {
                    np.update(cx, |np, cx| {
                        if let Some(id) = first {
                            np.set_edit_only(Some(crate::pages::node_page::Edit::new(Target::Text(id), 0)), cx);
                        }
                        np.show_levels(level, cx);
                    });
                }
            }
            ContextMenuEvent::ToggleComplete(ids) => {
                if let Some(np) = active_np {
                    for id in ids {
                        np.update(cx, |np, cx| np.toggle_checkbox(id, cx));
                    }
                }
            }
            ContextMenuEvent::ToggleStar(id) => {
                let starred = !sess.read(cx).ws.tree.is_starred(id);
                let shortcut = keymap::hint("jump", self.config.read(cx).config());
                sess.update(cx, |s, cx| s.set_starred(id, starred, &shortcut, cx));
            }
            ContextMenuEvent::MarkSeen(ids) => {
                sess.update(cx, |s, cx| {
                    for id in ids {
                        s.mark_seen(id);
                    }
                    cx.emit(SessionEvent::DisplayPrefChanged);
                });
            }
            ContextMenuEvent::SetKind { ids, kind } => {
                if let Some(np) = active_np {
                    np.update(cx, |np, cx| {
                        if let Some(first) = ids.first().copied() {
                            np.set_edit_only(Some(crate::pages::node_page::Edit::new(Target::Text(first), 0)), cx);
                        }
                        np.set_kind_of_targets(kind, cx);
                    });
                }
            }
            ContextMenuEvent::Copy(ids) => {
                if let Some(np) = active_np {
                    np.update(cx, |np, cx| np.copy_items(&ids, cx));
                }
            }
            ContextMenuEvent::CopyLink(ids) => {
                if let Some(id) = ids.first().copied() {
                    let s = sess.read(cx);
                    let src = s.ws.tree.source(id);
                    let Some(node) = s.ws.tree.get(src) else { return };
                    let title = markup::plain_text(&node.text);
                    let link = if title.is_empty() { format!("[[{src}]]") } else { format!("[{}](#{src})", title.trim()) };
                    platform::host(cx).write_clipboard(ClipboardItem::new_string(link), cx);
                    self.show_toast(t!("toast.link_copied").to_string(), cx);
                }
            }
            ContextMenuEvent::Duplicate(ids) => {
                let count = ids.len();
                sess.update(cx, |s, cx| {
                    let mut last = None;
                    for id in ids {
                        let parent = s.ws.tree.parent(id);
                        let index = s.ws.tree.index_in_parent(id) + 1;
                        let items = s.ws.tree.to_items(&[id]);
                        let new_ids = s.ws.tree.insert_items(parent, index, &items);
                        last = new_ids.first().copied().or(last);
                    }
                    s.commit_structure(None, last.map(|node| Caret { node, offset: 0 }), None, false, true, cx);
                });
                if count > 0 {
                    self.show_toast(t!("toast.duplicated", count = count), cx);
                }
            }
            ContextMenuEvent::MoveTo(ids) => {
                let mode = if ids.is_empty() && self.overlays.read(cx).active_import().is_some() {
                    PaletteMode::ImportTo
                } else {
                    PaletteMode::MoveTo(ids)
                };
                let modal = cx.new(|cx| PaletteModal::new(mode, sess, window, cx));
                let keep_stack = self.overlays.read(cx).active_import().is_some();
                self.overlays.update(cx, |ov, cx| ov.push_palette(modal, !keep_stack, cx));
            }
            ContextMenuEvent::MirrorTo(ids) => {
                let modal = cx.new(|cx| PaletteModal::new(PaletteMode::MirrorTo(ids), sess, window, cx));
                self.overlays.update(cx, |ov, cx| ov.push_palette(modal, true, cx));
            }
            ContextMenuEvent::ExportMarkdown(ids) => {
                let s = sess.read(cx);
                let ids: Vec<NodeId> = ids.into_iter().filter(|id| s.ws.tree.contains(*id)).collect();
                let Some(node) = ids.first().and_then(|&first| s.ws.tree.get(s.ws.tree.source(first))) else { return };
                let title = markup::plain_text(&node.text);
                let items: Vec<Item> = s.ws.tree.to_items(&ids);
                let name = if title.trim().is_empty() { t!("common.untitled").to_string() } else { title.trim().to_string() };
                self.export_document_items(name, items, ExportKind::Markdown, cx);
            }
            ContextMenuEvent::ExportPackage(ids) => {
                self.pending_ops.push(PendingWindowOp::OpenExportPackage(ids));
                cx.notify();
            }
            ContextMenuEvent::Delete(ids) => {
                sess.update(cx, |s, cx| {
                    for id in ids {
                        if id != ROOT && s.ws.tree.contains(id) {
                            s.ws.tree.trash(id);
                        }
                    }
                    s.commit_structure(None, None, None, false, true, cx);
                });
            }
            ContextMenuEvent::Close => {}
        }
    }

    fn spawn_save_export(
        &mut self,
        file_name: String,
        mime: &'static str,
        bytes: Vec<u8>,
        extra_images: Vec<(PathBuf, String)>,
        cx: &mut App,
    ) {
        let task = platform::host(cx).pick_save_target(SaveSpec { file_name, mime }, cx);
        let file_service = self.file_service.clone();
        let shell_weak = self.page_host.read(cx).node_page.downgrade();
        let _ = shell_weak;
        cx.spawn(async move |cx| {
            let res = task.await;
            cx.update(|cx| match res {
                Ok(Some(target)) => {
                    file_service.update(cx, |fs, cx| fs.write_export(target, bytes, extra_images, cx));
                }
                Ok(None) => {}
                Err(err) => {
                    file_service.update(cx, |_, cx| {
                        cx.emit(FileEvent::ErrorToast(err.display_message()));
                    });
                }
            });
        })
        .detach();
    }

    fn export_document_items(&mut self, title: String, mut items: Vec<Item>, kind: ExportKind, cx: &mut App) {
        if items.is_empty() {
            let msg = t!("toast.nothing_to_export").to_string();
            self.toast = Some(msg);
            return;
        }
        if let Some(np) = self.page_host.read(cx).active_node_page(cx) {
            np.update(cx, |np, cx| np.resolve_item_images(&mut items, None, cx));
        }
        let mut used_images = Vec::new();
        fn walk_imgs(items: &[Item], out: &mut Vec<String>) {
            for item in items {
                if !item.image.is_empty() && !out.contains(&item.image) {
                    out.push(item.image.clone());
                }
                walk_imgs(&item.children, out);
            }
        }
        walk_imgs(&items, &mut used_images);
        let extra_images = self.session.read(cx).ws.image_dir.as_ref().map_or_else(Vec::new, |dir| {
            used_images
                .into_iter()
                .filter_map(|name| {
                    let p = dir.path(&name)?;
                    Some((p, name))
                })
                .collect()
        });
        let (ext, mime, text) = match kind {
            ExportKind::Opml => ("opml", "text/xml;charset=utf-8", io::to_opml(&title, &items)),
            ExportKind::Markdown => ("md", "text/markdown;charset=utf-8", io::to_markdown(&items)),
            ExportKind::Text => ("txt", "text/plain;charset=utf-8", io::to_plain_text(&items)),
        };
        let safe = title.chars().map(|c| if "/\\:*?\"<>|".contains(c) || c.is_control() { '-' } else { c }).take(60).collect::<String>();
        let stem = safe.trim().trim_matches('.');
        let stem = if stem.is_empty() { "Flowie" } else { stem };
        let file_name = format!("{stem}.{ext}");
        self.spawn_save_export(file_name, mime, text.into_bytes(), extra_images, cx);
    }

    fn on_dispatch_action(&mut self, action: &DispatchTarget, window: &mut Window, cx: &mut Context<Self>) {
        if action.target.simple_command_id() == Some("window.close") {
            if self.handle_window_close(window, cx) {
                window.remove_window();
            }
            return;
        }
        if let Err(err) = CommandDispatcher::dispatch(&action.target, self, window, cx) {
            self.show_toast(err, cx);
        }
        self.sync_window_title_and_menus(window, cx);
        cx.notify();
    }

    fn handle_global_mouse_nav(&mut self, button: MouseButton, window: &mut Window, cx: &mut Context<Self>) {
        let dir = match button {
            MouseButton::Navigate(NavigationDirection::Back) => NavigationDirection::Back,
            MouseButton::Navigate(NavigationDirection::Forward) => NavigationDirection::Forward,
            _ => return,
        };
        if self.page_host.update(cx, |ph, cx| ph.try_capture_settings_mouse(dir, cx)) {
            cx.stop_propagation();
            return;
        }
        let mouse_btn = match dir {
            NavigationDirection::Back => crate::command_schema::MouseNavButton::MouseBack,
            NavigationDirection::Forward => crate::command_schema::MouseNavButton::MouseForward,
        };
        let snap = self.context_snapshot(window, cx);
        let cfg = self.config.read(cx).config().clone();
        if let Some(target) = keymap::resolve_mouse_target(mouse_btn, &cfg, &snap) {
            cx.stop_propagation();
            let _ = CommandDispatcher::dispatch(&target, self, window, cx);
            self.sync_window_title_and_menus(window, cx);
            cx.notify();
        }
    }

    fn handle_menu_bar_action(&mut self, act: MenuBarAction, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            MenuBarAction::ToggleMenu(ix) => {
                self.overlays.update(cx, |ov, cx| {
                    ov.clear(Some(window), cx);
                });
                self.menu_bar.open = if self.menu_bar.open == Some(ix) { None } else { Some(ix) };
                self.menu_bar.scroll = gpui::ScrollHandle::new();
                cx.notify();
            }
            MenuBarAction::HoverMenu(ix) => {
                if self.menu_bar.open.is_some() && self.menu_bar.open != Some(ix) {
                    self.menu_bar.open = Some(ix);
                    self.menu_bar.scroll = gpui::ScrollHandle::new();
                    cx.notify();
                }
            }
            MenuBarAction::CloseMenu => {
                if self.menu_bar.close() {
                    cx.notify();
                }
            }
            MenuBarAction::Dispatch(target) => {
                self.menu_bar.close();
                if let Err(err) = CommandDispatcher::dispatch(&target, self, window, cx) {
                    self.show_toast(err, cx);
                }
                self.sync_window_title_and_menus(window, cx);
                cx.notify();
            }
            MenuBarAction::OpenUrl(url) => {
                platform::host(cx).open_url(url, cx);
            }
        }
    }
}

fn to_shell_route(route: PageRoute) -> ShellRoute {
    match route {
        PageRoute::Node(id) => ShellRoute::Node(id),
        PageRoute::Trash => ShellRoute::Trash,
        PageRoute::WhatsNew => ShellRoute::WhatsNew,
        PageRoute::Settings(tab) => ShellRoute::Settings(tab),
    }
}

fn to_page_route(route: ShellRoute) -> PageRoute {
    match route {
        ShellRoute::Node(id) => PageRoute::Node(id),
        ShellRoute::Trash => PageRoute::Trash,
        ShellRoute::WhatsNew => PageRoute::WhatsNew,
        ShellRoute::Settings(tab) => PageRoute::Settings(tab),
    }
}

impl CommandHost for AppShell {
    fn route_kind(&self) -> ActiveRouteKind {
        match self.cached_route {
            PageRoute::Node(_) => ActiveRouteKind::Node,
            PageRoute::Trash => ActiveRouteKind::Trash,
            PageRoute::WhatsNew => ActiveRouteKind::WhatsNew,
            PageRoute::Settings(_) => ActiveRouteKind::Settings,
        }
    }

    fn current_zoom(&self) -> NodeId {
        self.cached_zoom
    }

    fn current_caret(&self, cx: &App) -> Option<Caret> {
        self.page_host.read(cx).active_node_page(cx).and_then(|np| np.read(cx).caret())
    }

    fn editing_node(&self, cx: &App) -> Option<NodeId> {
        self.page_host.read(cx).active_node_page(cx).and_then(|np| np.read(cx).editing_node())
    }

    fn context_snapshot(&self, _window: &Window, cx: &App) -> ContextSnapshot {
        let mut snap = ContextSnapshot::default();
        if let Some(overlay_ctx) = self.overlays.read(cx).top_key_context() {
            snap.flags.push(overlay_ctx);
            if overlay_ctx != "Modal" {
                snap.flags.push("Modal");
            }
        }
        let pk = self.page_host.read(cx).key_contexts(cx);
        for name in pk.names {
            if !snap.flags.contains(&name) {
                snap.flags.push(name);
            }
        }
        for (k, v) in pk.vars {
            snap.vars.insert(k, v);
        }
        snap
    }

    fn can_go_back(&self) -> bool {
        self.cached_can_back
    }

    fn can_go_forward(&self) -> bool {
        self.cached_can_forward
    }

    fn page_command_state(&self, id: &CommandId, args: &CommandArgs, cx: &App) -> CommandState {
        self.page_host.read(cx).command_state(id, args, cx)
    }

    fn run_page_command(&mut self, id: &CommandId, args: &CommandArgs, window: &mut Window, cx: &mut App) -> Result<bool, String> {
        if id.as_str() == "format.block_kind" {
            if let Some(kind_name) = args.get("kind").and_then(|v| v.as_str()) {
                if let Some(kind) = parse_block_kind(kind_name) {
                    let _ = BlockKind::Bullet;
                    let _ = kind;
                }
            }
        }
        self.page_host.update(cx, |ph, cx| ph.run_command(id, args, window, cx))
    }

    fn navigate(&mut self, route: ShellRoute, window: &mut Window, cx: &mut App) {
        self.overlays.update(cx, |ov, cx| {
            ov.clear(Some(window), cx);
        });
        let page_route = to_page_route(route);
        self.page_host.update(cx, |ph, cx| {
            ph.navigate(page_route, Some(window), cx);
        });
        self.sync_cached_page_state(cx);
    }

    fn go_back(&mut self, window: &mut Window, cx: &mut App) -> bool {
        let ok = self.page_host.update(cx, |ph, cx| ph.go_back(Some(window), cx));
        self.sync_cached_page_state(cx);
        ok
    }

    fn go_forward(&mut self, window: &mut Window, cx: &mut App) -> bool {
        let ok = self.page_host.update(cx, |ph, cx| ph.go_forward(Some(window), cx));
        self.sync_cached_page_state(cx);
        ok
    }

    fn open_overlay(&mut self, overlay: OverlayRequest, window: &mut Window, cx: &mut App) {
        match overlay {
            OverlayRequest::Calendar => {
                let menu_bar_h = platform::host(cx).menu_bar_height();
                let cal = cx.new(|cx| CalendarOverlay::new(self.session.clone(), menu_bar_h, window, cx));
                self.overlays.update(cx, |ov, cx| ov.push_calendar(cal, cx));
            }
            OverlayRequest::ExportPackage => {
                self.trigger_export_package(window, cx);
            }
        }
    }

    fn open_palette(&mut self, request: PaletteRequest, window: &mut Window, cx: &mut App) {
        let mut sess = self.page_host.read(cx).active_session(cx);
        let active_np = self.page_host.read(cx).active_node_page(cx);
        let mode = match request {
            PaletteRequest::Jump => {
                sess = self.session.clone();
                PaletteMode::Jump
            }
            PaletteRequest::Link { .. } => {
                if let Some(np) = active_np {
                    np.update(cx, |np, cx| np.insert_markdown_link(cx));
                }
                return;
            }
            PaletteRequest::LinkToBullet => {
                let Some(np) = active_np else { return };
                let np_ref = np.read(cx);
                let Some(edit) = np_ref.edit.as_ref() else { return };
                PaletteMode::LinkTo { node: edit.target.node(), at: edit.caret() }
            }
            PaletteRequest::Mirror => {
                let Some(edit_node) = self.editing_node(cx) else { return };
                let active_zoom = self.page_host.read(cx).active_zoom(cx);
                let after = if edit_node == active_zoom { ROOT } else { edit_node };
                PaletteMode::Mirror { after }
            }
            PaletteRequest::Move => {
                let Some(np) = active_np else { return };
                let ids = np.read(cx).targets(cx);
                if ids.is_empty() {
                    return;
                }
                PaletteMode::MoveTo(ids)
            }
        };
        let modal = cx.new(|cx| PaletteModal::new(mode, sess, window, cx));
        self.overlays.update(cx, |ov, cx| ov.push_palette(modal, true, cx));
    }

    fn close_overlays_or_escape(&mut self, window: &mut Window, cx: &mut App) -> bool {
        if self.menu_bar.close() {
            return true;
        }
        if self.overlays.update(cx, |ov, cx| ov.pop(Some(window), cx)) {
            return true;
        }
        false
    }

    fn trigger_import(&mut self, _window: &mut Window, cx: &mut App) {
        let task = platform::host(cx)
            .pick_files(OpenSpec { accept: ".md,.markdown,.txt,.opml,.flowie", prompt: t!("import.prompt"), multiple: true }, cx);
        let file_service = self.file_service.clone();
        cx.spawn(async move |cx| {
            let res = task.await;
            cx.update(|cx| match res {
                Ok(Some(files)) => {
                    file_service.update(cx, |fs, cx| fs.import_picked_files(files, cx));
                }
                Ok(None) => {}
                Err(err) => {
                    file_service.update(cx, |_, cx| cx.emit(FileEvent::ErrorToast(err.display_message())));
                }
            });
        })
        .detach();
    }

    fn trigger_insert_image(&mut self, _window: &mut Window, cx: &mut App) {
        if let Some(np) = self.page_host.read(cx).active_node_page(cx) {
            np.update(cx, |np, cx| np.pick_and_insert_images(None, cx));
        }
    }

    fn trigger_export(&mut self, kind: ExportKind, _window: &mut Window, cx: &mut App) {
        let opml = matches!(kind, ExportKind::Opml);
        let Some(np) = self.page_host.read(cx).active_node_page(cx) else { return };
        let (title, items) = np.read(cx).export_items(opml, cx);
        self.export_document_items(title, items, kind, cx);
    }

    fn trigger_export_package(&mut self, window: &mut Window, cx: &mut App) {
        let sess = self.page_host.read(cx).active_session(cx);
        let Some(np_entity) = self.page_host.read(cx).active_node_page(cx) else { return };
        let np = np_entity.read(cx);
        let mut roots = np.targets(cx);
        if roots.is_empty() {
            let z = np.zoom;
            if z != ROOT {
                roots = vec![z];
            } else {
                roots = sess.read(cx).ws.tree.children(ROOT).to_vec();
            }
        }
        let zoom = np.zoom;
        let _ = np;
        if let Some(entity) = PackageExportModal::open(roots, zoom, sess, self.config.clone(), window, cx) {
            self.overlays.update(cx, |ov, cx| ov.push_export_package(entity, cx));
        } else {
            self.toast = Some(t!("toast.nothing_to_export").to_string());
        }
    }

    fn open_tutorial(&mut self, window: &mut Window, cx: &mut App) {
        let cfg = self.config.read(cx).config().clone();
        let plat = platform::host(cx);
        let id = self.session.update(cx, |s, cx| append_and_commit_tutorial(s, &cfg, plat.as_ref(), cx));
        self.navigate(ShellRoute::Node(id), window, cx);
    }

    fn toggle_completed_visibility(&mut self, _window: &mut Window, cx: &mut App) {
        let sess = self.page_host.read(cx).active_session(cx);
        sess.update(cx, |s, cx| s.toggle_hide_completed(cx));
    }

    fn cycle_content_width(&mut self, _window: &mut Window, cx: &mut App) {
        let next = self.config.update(cx, |store, cx| store.cycle_content_width(cx));
        self.toast = Some(t!("toast.content_width", width = next.label()));
    }

    fn save_current_search(&mut self, _window: &mut Window, cx: &mut App) {
        let Some(np) = self.page_host.read(cx).active_node_page(cx) else { return };
        if np.read(cx).ephemeral {
            return;
        }
        let query = np.read(cx).query.clone();
        if query.trim().is_empty() {
            return;
        }
        let cfg = self.config.read(cx).config().clone();
        let jump_shortcut =
            keymap::keys_on(platform::host(cx).capabilities().shortcut_os, "jump", &cfg).into_iter().next().unwrap_or_default();
        self.session.update(cx, |s, cx| s.toggle_saved_search(&query, &jump_shortcut, cx));
    }

    fn open_today_journal(&mut self, window: &mut Window, cx: &mut App) {
        let today = flowie_core::search::today();
        let id = self.session.update(cx, |s, cx| s.open_day(&today, cx));
        self.navigate(ShellRoute::Node(id), window, cx);
    }

    fn toast(&mut self, msg: String, _cx: &mut App) {
        self.toast = Some(msg);
    }

    fn open_url(&self, url: &str, cx: &mut App) {
        platform::host(cx).open_url(url, cx);
    }

    fn quit(&mut self, window: &mut Window, cx: &mut App) {
        if self.request_quit(window, cx) {
            if platform::host(cx).capabilities().os == platform::Os::Mac {
                window.remove_window();
            } else {
                cx.quit();
            }
        }
    }

    fn session(&self) -> &Entity<DocumentSession> {
        &self.session
    }

    fn active_session(&self, cx: &App) -> Entity<DocumentSession> {
        self.page_host.read(cx).active_session(cx)
    }

    fn config(&self) -> &Entity<ConfigStore> {
        &self.config
    }

    fn file_service(&self) -> &Entity<FileService> {
        &self.file_service
    }
}

impl AppShell {
    fn build_key_context(&self, cx: &App) -> KeyContext {
        let mut key_ctx = KeyContext::default();
        key_ctx.add("AppShell");
        if let Some(ov_ctx) = self.overlays.read(cx).top_key_context() {
            key_ctx.add(ov_ctx);
            if ov_ctx != "Modal" {
                key_ctx.add("Modal");
            }
        } else {
            self.page_host.read(cx).key_contexts(cx).apply_to(&mut key_ctx);
        }
        key_ctx
    }

    fn render_save_banner(&self, err: &str, cx: &mut Context<Self>) -> Banner {
        Banner::danger(t!("outline.save_error", error = err)).action(Button::secondary("save-retry", t!("outline.save_retry")).on_click(
            cx.listener(|this, _, _, cx| {
                if this.flush(cx).is_ok() {
                    this.save_error = None;
                }
                cx.notify();
            }),
        ))
    }
}

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.flush_pending_window_ops(window, cx);
        self.sync_window_title_and_menus(window, cx);

        let base_theme = {
            let cfg = self.config.read(cx).config();
            Theme::build(window.appearance(), cfg.theme.forced_dark(), &cfg.accent)
        };
        let theme = self.page_host.read(cx).resolve_theme(base_theme, cx);
        set_active_theme(theme, cx);

        let shell_weak = cx.entity().downgrade();
        let cfg_clone = self.config.read(cx).config().clone();
        let menu_bar = render_menu_bar(&self.menu_bar, theme, &cfg_clone, self, window, cx, move |act, window, cx| {
            let _ = shell_weak.update(cx, |shell, cx| shell.handle_menu_bar_action(act, window, cx));
        });

        let overlay_el = self.overlays.update(cx, |ov, cx| ov.render_top(window, cx));
        let key_ctx = self.build_key_context(cx);

        let plat = platform::host(cx);
        let frame_style =
            WindowFrameStyle { dark: theme.dark, bg: theme.bg, border: theme.border, divider: theme.divider, text: theme.text };

        let content = v_flex()
            .key_context(key_ctx)
            .on_action(cx.listener(Self::on_dispatch_action))
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, ev: &gpui::MouseDownEvent, window, cx| {
                    this.handle_global_mouse_nav(ev.button, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, ev: &gpui::MouseDownEvent, window, cx| {
                    this.handle_global_mouse_nav(ev.button, window, cx);
                }),
            )
            .font_family(UI_FONT)
            .relative()
            .size_full()
            .bg(theme.bg)
            .text_color(theme.text)
            .when_some(menu_bar, |this, bar| this.child(bar))
            .when_some(self.load_error.as_ref(), |this, err| this.child(Banner::danger(err.clone())))
            .when_some(self.save_error.as_ref(), |this, err| this.child(self.render_save_banner(err, cx)))
            .child(self.page_host.clone())
            .when_some(overlay_el, |this, ov| this.child(ov))
            .when_some(self.toast.as_ref(), |this, msg| this.child(Toast::new(msg.clone())))
            .into_any_element();

        // Note: let `dev/shots.rs::drew` mark frame painted for screenshot synchronization.
        #[cfg(feature = "screenshots")]
        crate::dev::shots::drew();
        plat.wrap_window_frame(content, frame_style, window)
    }
}
