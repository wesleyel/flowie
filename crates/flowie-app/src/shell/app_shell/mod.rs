//! Root GPUI application shell: owns `DocumentSession`, `ConfigStore`, `FileService`,
//! `PageHost`, `OverlayStack`, `MenuBarState`, and `WindowState`; implements `CommandHost`
//! and handles `DispatchTarget` actions across keyboard shortcuts, menus, macros, and pages.

mod command_host;
mod events;
mod files;
mod overlays;
mod status;
mod window_ops;

use std::collections::HashMap;
use std::path::PathBuf;

use flowie_core::{NodeId, ROOT};
use flowie_doc::Workspace;
use futures::channel::mpsc::UnboundedSender;
use gpui::{
    prelude::*, AnyWindowHandle, App, Context, Entity, KeyContext, MouseButton, NavigationDirection, Render, Subscription, Task, Window,
};

use crate::command_schema::BindingTarget;
use crate::commands::keymap::NativeMenuSignature;
use crate::commands::{OverlayRequest, PaletteRequest, ShellRoute};
use crate::components::{Banner, Button, Toast};
use crate::config::{ConfigEvent, ConfigStore};
use crate::i18n::t;
use crate::overlays::context_menu::ContextMenuEvent;
use crate::overlays::palette::{PaletteChoice, PaletteMode};
use crate::pages::node_page::navigation::PageScroll;
use crate::pages::whats_new::{self, OnLaunch};
use crate::pages::{PageEvent, PageRoute};
use crate::platform::{self, WindowFrameStyle};
use crate::services::file_service::{FileEvent, FileService, PreparedPackage};
use crate::services::session::{DocumentSession, SessionEvent};
use crate::shell::menu_bar::{render_menu_bar, MenuBarState};
use crate::shell::overlay_stack::{OverlayAction, OverlayStack};
use crate::shell::page_host::PageHost;
use crate::shell::window::{Place, WindowState};
use crate::tutorial::insert_tutorial;
use crate::ui::styled::v_flex;
use crate::ui::theme::{set_active_theme, ThemeRegistry};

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
    last_ime_bottom: gpui::Pixels,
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

        let initial_cfg = config.read(cx).config().clone();
        ThemeRegistry::with_custom(&initial_cfg.themes).install(cx);
        session.update(cx, |s, _| {
            if s.ws.writer.is_some() && s.ws.tree.children(ROOT).is_empty() {
                let _ = insert_tutorial(s, &initial_cfg, 0);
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
            last_ime_bottom: gpui::px(0.),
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

        let base_theme = ThemeRegistry::global(cx).resolve(&self.config.read(cx).config().theme_options(window.appearance()));
        // Rem-based spacing follows the interface size, like zooming a web page.
        window.set_rem_size(base_theme.rem_size());
        let theme = self.page_host.read(cx).resolve_theme(base_theme, cx);
        set_active_theme(theme, cx);

        #[cfg(target_os = "ios")]
        crate::shell::ios_host::set_status_bar_dark_background(theme.dark);

        let insets = window.insets();
        if insets.ime.bottom > self.last_ime_bottom {
            if let Some(np) = self.page_host.read(cx).active_node_page(cx) {
                np.update(cx, |np, _| np.follow_edit());
            }
        }
        self.last_ime_bottom = insets.ime.bottom;

        let shell_weak = cx.entity().downgrade();
        let cfg_clone = self.config.read(cx).config().clone();
        let menu_bar = render_menu_bar(&self.menu_bar, theme, &cfg_clone, self, window, cx, move |act, window, cx| {
            let _ = shell_weak.update(cx, |shell, cx| shell.handle_menu_bar_action(act, window, cx));
        });

        let overlay_el = self.overlays.update(cx, |ov, cx| ov.render_top(window, cx));
        let key_ctx = self.build_key_context(cx);
        let overlay_open = self.overlays.read(cx).top_key_context().is_some();

        let plat = platform::host(cx);
        let is_touch = plat.capabilities().supports_touch_ui;
        let is_compact = crate::pages::is_compact(window);
        let editing_outline = self.page_host.read(cx).active_node_page(cx).is_some_and(|np| np.read(cx).editing_node().is_some());

        let keyboard_bar = (is_touch && insets.ime.bottom > gpui::px(0.) && !overlay_open && editing_outline).then(|| {
            let weak_kb = cx.entity().downgrade();
            crate::shell::mobile_bar::render_keyboard_bar(
                window,
                cx,
                move |target, window, cx| {
                    let _ = weak_kb.update(cx, |shell, cx| shell.handle_mobile_dispatch(target, window, cx));
                },
                |window, _cx| {
                    window.dismiss_virtual_keyboard();
                },
            )
        });

        let active_mobile_tab = match self.cached_route {
            PageRoute::Settings(_) => Some(crate::shell::mobile_bar::MobileTab::Settings),
            PageRoute::Node(id) => {
                let today = flowie_core::search::today();
                let is_today = flowie_core::journal::find_day(&self.session.read(cx).ws.tree, &today) == Some(id);
                if is_today {
                    Some(crate::shell::mobile_bar::MobileTab::Today)
                } else if id == ROOT {
                    Some(crate::shell::mobile_bar::MobileTab::Home)
                } else {
                    None
                }
            }
            _ => None,
        };
        let bottom_tabs = (is_compact && insets.ime.bottom <= gpui::px(0.) && !overlay_open).then(|| {
            let weak_tab = cx.entity().downgrade();
            crate::shell::mobile_bar::render_bottom_tabs(active_mobile_tab, insets.safe_area.bottom, cx, move |tab, window, cx| {
                let _ = weak_tab.update(cx, |shell, cx| shell.handle_mobile_tab(tab, window, cx));
            })
        });
        let has_bottom_tabs = bottom_tabs.is_some();

        let frame_style = WindowFrameStyle {
            dark: theme.dark,
            bg: theme.colors.bg,
            border: theme.colors.border,
            divider: theme.colors.divider,
            text: theme.colors.text,
        };

        let content = v_flex()
            .key_context(key_ctx)
            .on_action(cx.listener(Self::on_dispatch_action))
            .on_back_gesture(cx.listener(Self::handle_back_gesture))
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
            .when(insets.safe_area.top > gpui::px(0.), |this| this.child(gpui::div().flex_none().h(insets.safe_area.top)))
            .when_some(menu_bar, |this, bar| this.child(bar))
            .when_some(self.load_error.as_ref(), |this, err| this.child(Banner::danger(err.clone())))
            .when_some(self.save_error.as_ref(), |this, err| this.child(self.render_save_banner(err, cx)))
            .child(
                gpui::div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .pl(insets.safe_area.left)
                    .pr(insets.safe_area.right)
                    .flex()
                    .flex_col()
                    .child(self.page_host.clone()),
            )
            .when_some(keyboard_bar, |this, bar| this.child(bar))
            .when_some(bottom_tabs, |this, tabs| this.child(tabs))
            .when(insets.ime.bottom > gpui::px(0.), |this| this.child(gpui::div().flex_none().h(insets.ime.bottom)))
            .when(!has_bottom_tabs && insets.ime.bottom <= gpui::px(0.) && insets.safe_area.bottom > gpui::px(0.), |this| {
                this.child(gpui::div().flex_none().h(insets.safe_area.bottom))
            })
            .when_some(overlay_el, |this, ov| this.child(ov))
            .when_some(self.toast.as_ref(), |this, msg| this.child(Toast::new(msg.clone())))
            .into_any_element();

        // Note: let `dev/shots.rs::drew` mark frame painted for screenshot synchronization.
        #[cfg(feature = "screenshots")]
        crate::ui::probe::drew();
        plat.wrap_window_frame(content, frame_style, window)
    }
}
