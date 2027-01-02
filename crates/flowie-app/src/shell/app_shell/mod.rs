//! Root GPUI application shell: owns `DocumentSession`, `ConfigStore`, `FileService`,
//! `PageHost`, `OverlayStack`, `MenuBarState`, and `WindowState`; implements `CommandHost`
//! and handles `DispatchTarget` actions across keyboard shortcuts, menus, macros, and pages.

mod command_host;
mod events;
mod files;
mod overlays;
mod status;
mod window_ops;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use flowie_core::{NodeId, ROOT};
use flowie_doc::Workspace;
use futures::channel::mpsc::UnboundedSender;
use gpui::{
    prelude::*, AnyWindowHandle, App, Context, Entity, KeyContext, MouseButton, NavigationDirection, Render, Subscription, Task, Window,
};

use crate::actions::keymap::NativeMenuSignature;
use crate::command_schema::BindingTarget;
use crate::commands::tutorial::insert_tutorial;
use crate::commands::ShellRoute;
use crate::outline::whats_new::{self, OnLaunch};
use crate::overlays::context_menu::ContextMenuEvent;
use crate::overlays::palette::{PaletteChoice, PaletteMode};
use crate::overlays::quick_capture::{QuickCaptureDraft, SharedCaptureDraft};
use crate::page::{OverlayRequest, PageEvent, PageRoute, PageScroll, PaletteRequest};
use crate::services::config_store::{ConfigEvent, ConfigStore};
use crate::services::file_service::{FileEvent, FileService, PreparedPackage};
use crate::services::session::{DocumentSession, SessionEvent};
use crate::services::updater::{UpdateEvent, UpdateRelease, UpdateService, UpdateState};
use crate::shell::menu_bar::{render_menu_bar, MenuBarState};
use crate::shell::overlay_stack::{OverlayAction, OverlayStack};
use crate::shell::page_host::PageHost;
use crate::shell::window::{Place, WindowState};
use flowie_ui::components::{Banner, Button, Toast};
use flowie_ui::i18n::t;
use flowie_ui::platform::{self, WindowFrameStyle};
use flowie_ui::ui::styled::v_flex;
use flowie_ui::ui::theme::{set_active_theme, ThemeRegistry};

enum PendingWindowOp {
    Navigate(ShellRoute),
    OpenPalette(PaletteRequest),
    OpenPaletteWithQuery { mode: PaletteMode, query: String },
    InlineConfirm,
    OpenOverlay(OverlayRequest),
    OpenContextMenu { anchor: gpui::Point<gpui::Pixels>, root: NodeId, ids: Vec<NodeId> },
    OpenFormatMenu { anchor: gpui::Point<gpui::Pixels>, node: Option<NodeId>, sel: std::ops::Range<usize> },
    ShowImagePreview { key: String, node: Option<NodeId> },
    OpenPackageImport(PreparedPackage),
    Dispatch(BindingTarget),
    ApplyPaletteChoice { mode: PaletteMode, choice: PaletteChoice },
    CalendarOpenDay(String),
    CalendarSearchDate(String),
    JumpToTemplate(NodeId),
    ContextMenu(ContextMenuEvent),
    OpenExportPackage(Vec<NodeId>),
    OpenExportPackageConfigured { roots: Vec<NodeId>, description: Option<String>, include_completed: Option<bool> },
    PromptSaveExport { file_name: String, mime: &'static str, bytes: Vec<u8>, extra_images: Vec<(PathBuf, String)> },
    OpenUpdateDialog(UpdateRelease),
    RestorePageFocus,
}

pub struct AppShell {
    pub session: Entity<DocumentSession>,
    pub config: Entity<ConfigStore>,
    pub file_service: Entity<FileService>,
    pub page_host: Entity<PageHost>,
    pub overlays: Entity<OverlayStack>,
    pub updater: Entity<UpdateService>,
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
    pub window_handle: Option<AnyWindowHandle>,
    #[cfg(not(target_family = "wasm"))]
    titlebar_shield: Option<flowie_ui::platform::desktop::macos_titlebar::TitlebarShield>,
    pub quick_capture_draft: SharedCaptureDraft,
    pub(crate) external_quick_capture: Option<Rc<dyn Fn(&mut App)>>,
    pub(crate) external_quit: Option<Rc<dyn Fn(&mut App)>>,
    pub(crate) keep_alive_on_close: bool,
    quit_flush_settled: Rc<Cell<bool>>,
    #[cfg(test)]
    pub(crate) test_flush_calls: Rc<Cell<usize>>,
    #[cfg(test)]
    pub(crate) test_flush_error: Rc<RefCell<Option<String>>>,
    save_status_tx: Option<UnboundedSender<Option<String>>>,
    sync_pump_task: Option<Task<()>>,
    _startup_update_task: Option<Task<()>>,
    manual_update_check: bool,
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

        let initial_cfg = config.read(cx).config().clone();
        ThemeRegistry::with_custom(&initial_cfg.themes).install(cx);
        let first_outline = session.update(cx, |s, _| {
            if s.ws.writer.is_some() && s.ws.tree.children(ROOT).is_empty() {
                let _ = insert_tutorial(s, &initial_cfg, 0);
                s.ws.tree.take_journal();
                s.ws.persist();
                true
            } else {
                false
            }
        });

        // An explicit browser link must not create an unrelated journal entry.
        #[cfg(target_family = "wasm")]
        let linked = super::web_host::zoom_from_location_hash(true).is_some();
        #[cfg(not(target_family = "wasm"))]
        let linked = false;
        if !linked && !background && load_error.is_none() && !first_outline {
            use crate::config::StartupPage;
            initial_zoom = match &initial_cfg.startup_page {
                StartupPage::Resume => initial_zoom,
                StartupPage::Home => ROOT,
                StartupPage::Pinned(raw) => {
                    raw.parse::<NodeId>().ok().filter(|id| !id.is_virtual() && session.read(cx).ws.tree.contains(*id)).unwrap_or(ROOT)
                }
                StartupPage::Today => session.update(cx, |s, cx| s.open_day(&flowie_core::search::today(), cx)),
            };
        }
        let mut whats_new_after: Option<String> = None;
        let mut whats_new_pending_record: Option<String> = None;
        let mut start_on_whats_new = false;
        let seen = config.read(cx).config().seen_version.clone();
        let show_after = config.read(cx).config().whats_new_after_updates;
        let running = flowie_ui::build_info::running_version().to_string();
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

        let updater = cx.new(|_| UpdateService::new(config.clone()));
        let page_host = cx.new(|cx| {
            let mut host = PageHost::new(
                session.clone(),
                config.clone(),
                file_service.clone(),
                initial_zoom,
                page_scrolls,
                false,
                whats_new_after.clone(),
                cx,
            );
            host.node_page.update(cx, |np, cx| {
                np.show_first_capture = first_outline;
                if !linked && !first_outline && initial_cfg.startup_page == crate::config::StartupPage::Resume {
                    if let Some((_, saved)) = meta.iter().find(|(key, _)| key == "caret") {
                        np.resume_caret(saved, cx);
                    }
                }
            });
            host.set_updater(updater.clone(), cx);
            host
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
        subs.push(cx.subscribe(&updater, |this, _, ev: &UpdateEvent, cx| match ev {
            UpdateEvent::StateChanged => {
                let state = this.updater.read(cx).state.clone();
                match state {
                    UpdateState::UpToDate { checked_manually: true } => {
                        this.manual_update_check = false;
                        this.show_toast(t!("toast.up_to_date", version = flowie_ui::build_info::running_version()).to_string(), cx);
                    }
                    UpdateState::Failed { message, release: None } if this.manual_update_check => {
                        this.manual_update_check = false;
                        this.show_toast(t!("settings.about.updates.failed", error = message).to_string(), cx);
                    }
                    UpdateState::UpToDate { .. } | UpdateState::Available { .. } => {
                        this.manual_update_check = false;
                    }
                    _ => {}
                }
                cx.notify();
            }
            UpdateEvent::PromptAvailable(release) => {
                if matches!(this.updater.read(cx).state, UpdateState::Available { manual: true, .. }) {
                    this.pending_ops.push(PendingWindowOp::OpenUpdateDialog(release.clone()));
                }
                cx.notify();
            }
            UpdateEvent::ReadyToRelaunch => {
                let _ = this.flush(cx);
                this.quit_flush_settled.set(true);
                cx.quit();
            }
        }));

        let cached_route = page_host.read(cx).active_route(cx);
        let cached_zoom = page_host.read(cx).current_zoom(cx);
        let cached_can_back = page_host.read(cx).can_back();
        let cached_can_forward = page_host.read(cx).can_forward();

        let _startup_update_task = (platform::host(cx).capabilities().supports_updates()
            && config.read(cx).config().auto_check_updates
            && !background)
            .then(|| {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                    let _ = this.update(cx, |shell, cx| {
                        shell.updater.update(cx, |u, cx| u.check(false, flowie_ui::build_info::running_version(), cx));
                    });
                })
            });

        let mut shell = Self {
            session: session.clone(),
            config: config.clone(),
            file_service,
            page_host,
            overlays,
            updater,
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
            #[cfg(not(target_family = "wasm"))]
            titlebar_shield: None,
            quick_capture_draft: Rc::new(RefCell::new(QuickCaptureDraft::default())),
            external_quick_capture: None,
            external_quit: None,
            keep_alive_on_close: false,
            quit_flush_settled: Rc::new(Cell::new(false)),
            #[cfg(test)]
            test_flush_calls: Rc::new(Cell::new(0)),
            #[cfg(test)]
            test_flush_error: Rc::new(RefCell::new(None)),
            save_status_tx,
            sync_pump_task: None,
            _startup_update_task,
            manual_update_check: false,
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
}

impl AppShell {
    pub(super) fn cancel_active_composition(&self, mut window: Option<&mut Window>, cx: &mut App) {
        let main_np = self.page_host.read(cx).node_page.clone();
        let active_np = self.page_host.read(cx).active_node_page(cx);
        if let Some(active) = active_np {
            let same = active.entity_id() == main_np.entity_id();
            active.update(cx, |np, cx| np.cancel_composition(window.as_deref_mut(), cx));
            if !same {
                main_np.update(cx, |np, cx| np.cancel_composition(window, cx));
            }
        } else {
            main_np.update(cx, |np, cx| np.cancel_composition(window, cx));
        }
    }

    pub(super) fn sync_menu_target(&self, cx: &mut App) {
        let active_root = self.overlays.read(cx).active_context_menu().map(|m| m.read(cx).root);
        let main_np = self.page_host.read(cx).node_page.clone();
        let active_np = self.page_host.read(cx).active_node_page(cx);
        let sync_one = |np: &Entity<crate::outline::node_page::NodePage>, want: Option<NodeId>, cx: &mut App| {
            let target = want.filter(|&root| {
                let p = np.read(cx);
                p.menu_target == Some(root) || !p.block_ids().contains(&root)
            });
            if np.read(cx).menu_target != target {
                np.update(cx, |p, cx| p.set_menu_target(target, cx));
            }
        };
        if let Some(active) = active_np.as_ref() {
            sync_one(active, active_root, cx);
            if active.entity_id() != main_np.entity_id() {
                sync_one(&main_np, None, cx);
            }
        } else {
            sync_one(&main_np, None, cx);
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn open_node_link(
        &mut self,
        id: NodeId,
        expand: crate::page::NodeLinkExpansion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.overlays.read(cx).is_empty() || cx.has_active_drag() {
            self.show_toast(t!("toast.node_link_busy").to_string(), cx);
            return false;
        }
        if !self.page_host.update(cx, |host, cx| host.open_node_link(id, expand, window, cx)) {
            return false;
        }
        // An explicit cold-start destination wins over the automatic release notes.
        self.pending_ops.retain(|op| !matches!(op, PendingWindowOp::Navigate(ShellRoute::WhatsNew)));
        self.sync_cached_page_state(cx);
        cx.notify();
        true
    }

    pub fn reveal_captured_node(&mut self, parent: NodeId, node: NodeId, cx: &mut Context<Self>) {
        self.page_host.update(cx, |ph, cx| {
            ph.focus_restore_and_open(parent, node, None, cx);
        });
        self.sync_cached_page_state(cx);
        cx.notify();
    }

    fn build_key_context(&self, cx: &App) -> KeyContext {
        let mut key_ctx = KeyContext::default();
        key_ctx.add("AppShell");
        if let Some(ov_ctx) = self.overlays.read(cx).top_key_context() {
            key_ctx.add(ov_ctx);
            if ov_ctx != "Modal" {
                key_ctx.add("Modal");
            }
        } else {
            let pk = self.page_host.read(cx).key_contexts(cx);
            pk.apply_to(&mut key_ctx);
            if !pk.names.contains(&"ShortcutRecorder") {
                key_ctx.add("Page");
            }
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
        self.sync_menu_target(cx);
        self.sync_window_title_and_menus(window, cx);

        let base_theme = ThemeRegistry::global(cx).resolve(&self.config.read(cx).theme_options(window.appearance()));
        // Rem-based spacing follows the interface size, like zooming a web page.
        window.set_rem_size(base_theme.rem_size());
        let theme = self.page_host.read(cx).resolve_theme(base_theme, cx);
        set_active_theme(theme, cx);

        let shell_weak = cx.entity().downgrade();
        let cfg_clone = self.config.read(cx).config().clone();
        let menu_bar = render_menu_bar(&self.menu_bar, theme, &cfg_clone, self, window, cx, move |act, window, cx| {
            let _ = shell_weak.update(cx, |shell, cx| shell.handle_menu_bar_action(act, window, cx));
        });

        let overlay_el = self.overlays.update(cx, |ov, cx| ov.render_top(window, cx));
        let shell_overlay_active = overlay_el.is_some() || self.menu_bar.open.is_some();
        cx.set_global(crate::page::ShellOverlayActive(shell_overlay_active));
        let key_ctx = self.build_key_context(cx);

        let plat = platform::host(cx);
        let frame_style = WindowFrameStyle::from_theme(&theme);

        let mut top_banners = Vec::new();
        if let Some(err) = self.load_error.as_ref() {
            top_banners.push(Banner::danger(err.clone()).into_any_element());
        }
        if let Some(err) = self.save_error.as_ref() {
            top_banners.push(self.render_save_banner(err, cx).into_any_element());
        }
        self.page_host.read(cx).set_top_banners(top_banners);
        self.page_host.read(cx).set_modal_overlay_open(!self.overlays.read(cx).is_empty());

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
            .font_family(theme.fonts.ui)
            .relative()
            .size_full()
            .bg(theme.colors.bg)
            .text_color(theme.colors.text)
            .when_some(menu_bar, |this, bar| this.child(bar))
            .child(self.page_host.clone())
            .when_some(overlay_el, |this, ov| this.child(ov))
            .when_some(self.toast.as_ref(), |this, msg| this.child(Toast::new(msg.clone())))
            .into_any_element();

        // Note: let `flowie-debug` mark frame painted for live screenshot synchronization.
        flowie_ui::ui::probe::drew();
        plat.wrap_window_frame(content, frame_style, window)
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[gpui::test]
fn node_link_wins_at_startup_but_never_discards_an_open_draft(cx: &mut gpui::TestAppContext) {
    use crate::actions::keymap::KeymapEngine;
    use crate::command_schema::SettingsTabId;
    use crate::commands::builtin::register_builtins;
    use crate::commands::{install_commands, CommandRegistry};
    use crate::config::AppConfig;
    use crate::page::NodeLinkExpansion::Keep;
    use flowie_editor::Target;
    use gpui::EntityInputHandler as _;

    let mut config = AppConfig::default();
    config.seen_version = Some(flowie_ui::build_info::running_version().into());
    config.auto_check_updates = false;
    cx.update(|cx| {
        let host = platform::create_host();
        platform::install_platform(host.clone(), cx);
        let mut registry = CommandRegistry::new();
        register_builtins(&mut registry);
        install_commands(registry, cx);
        KeymapEngine::install(&config, host.as_ref(), cx);
    });
    let mut tree = flowie_core::Tree::new();
    let page = tree.create_at(ROOT, 0, "目标页");
    let other = tree.create_at(ROOT, 1, "另一页");
    let raw = "[原文](https://example.invalid)";
    let row = tree.create_at(page, 0, raw);
    tree.take_journal();
    let (tx, rx) = futures::channel::mpsc::unbounded();
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let mut s = AppShell::new(Workspace::new(tree), None, Vec::new(), PathBuf::new(), config, None, Some(tx), rx, false, cx);
        s.attach_window(window, cx);
        s.pending_ops.push(PendingWindowOp::Navigate(ShellRoute::WhatsNew));
        assert!(s.open_node_link(page, Keep, window, cx));
        s
    });
    cx.run_until_parked();
    let host = shell.read_with(cx, |s, _| s.page_host.clone());
    let outline = host.read_with(cx, |h, cx| {
        assert_eq!(h.active_route(cx), PageRoute::Node(page));
        h.node_page.clone()
    });
    cx.update(|w, cx| outline.update(cx, |p, cx| p.start_edit(Target::Text(row), raw.len(), w, cx)));
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    let label = outline.read_with(cx, |p, _| p.capsule_panel.as_ref().unwrap().input.clone());
    label.update(cx, |field, cx| field.set_text("未提交", false, cx));
    shell.update_in(cx, |s, w, cx| assert!(!s.open_node_link(other, Keep, w, cx)));
    outline.read_with(cx, |p, cx| {
        assert!(p.capsule_panel.is_some());
        assert_eq!(label.read(cx).text(), "未提交");
        assert_eq!(p.session.read(cx).ws.tree.node(row).text, raw);
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|w, cx| host.update(cx, |h, cx| h.navigate(PageRoute::Settings(SettingsTabId::General), Some(w), cx)));
    cx.run_until_parked();
    let search = host.read_with(cx, |h, cx| h.active_settings_page().unwrap().read(cx).search_field.clone());
    cx.update(|w, cx| {
        search.update(cx, |f, cx| {
            f.focus(w, cx);
            f.replace_and_mark_text_in_range(None, "pin", None, w, cx);
        });
    });
    shell.update_in(cx, |s, w, cx| assert!(!s.open_node_link(other, Keep, w, cx)));
    cx.update(|w, cx| search.update(cx, |f, cx| assert!(f.cancel_composition(Some(w), cx))));
    shell.update_in(cx, |s, w, cx| assert!(s.open_node_link(other, Keep, w, cx)));
    cx.run_until_parked();
    host.read_with(cx, |h, cx| assert_eq!(h.active_route(cx), PageRoute::Node(other)));
}
