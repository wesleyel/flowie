//! Isomorphic `SettingsPage` hosted inside `PageHost`, using real `Entity<TextField>`
//! inputs, `ConfigStore`, `PlatformCapabilities`, and `DocumentSession`.

mod about;
mod agent;
mod appearance;
mod editor;
mod general;
mod shortcuts;
mod sync;

use std::collections::HashMap;

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Entity, EventEmitter, FocusHandle, KeyDownEvent, Render, ScrollHandle, SharedString,
    Window,
};

use crate::actions::{icons, keymap};
use crate::command_schema::{CommandArgs, CommandId, CommandState, SettingsTabId};
use crate::page::{
    header_side_pad, render_auxiliary_header_with_sidebar, scroll_handle_edge, scroll_handle_page, Page, PageEvent, PageKeyContext,
    PageRoute, PageSidebarChrome, PageViewState,
};
use crate::services::config_store::{ConfigEvent, ConfigStore};
use crate::services::file_service::FileService;
use crate::services::session::{DocumentSession, SessionEvent};
use crate::services::updater::{UpdateEvent, UpdateService};
use flowie_ui::components::settings::{
    compact_settings_layout, set_settings_pane_width, settings_content_pane_with_motion, settings_tab_body, stepped_nav_tab,
    SettingsNavItem, SettingsNavSection, SettingsShell, SettingsShellIntent, SettingsSidebar,
};
use flowie_ui::components::sidebar::{DockIntent, SidebarDockChrome};
use flowie_ui::components::{EscapePolicy, TextField, TextFieldEvent};
use flowie_ui::i18n::{self, t};
use flowie_ui::platform;
use flowie_ui::text::selectable::SelectableText;
use flowie_ui::ui::anim::{EnterAnim, TAB};
use flowie_ui::ui::theme::ActiveTheme;

use shortcuts::RecordTarget;

pub struct SettingsPage {
    session: Entity<DocumentSession>,
    config: Entity<ConfigStore>,
    file_service: Entity<FileService>,
    pub tab: SettingsTabId,
    // A committed tab replaces any unfinished page entrance; never multiply the two fades.
    pub(crate) body_motion: EnterAnim,
    scroll: ScrollHandle,
    focus: FocusHandle,
    tray_available: bool,
    recording: Option<RecordTarget>,
    global_hotkey_reject: bool,
    author_name_field: Entity<TextField>,
    sync_server_field: Entity<TextField>,
    sync_token_field: Entity<TextField>,
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    agent_instructions_field: Entity<TextField>,
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    agent_http_port_field: Entity<TextField>,
    shortcut_search_field: Entity<TextField>,
    /// Filters the sidebar to the tabs whose text matches.
    pub(crate) search_field: Entity<TextField>,
    pub(crate) desktop_sidebar_open: bool,
    pub(crate) compact_navigation_open: bool,
    pub(crate) drawer_focus: FocusHandle,
    pub(crate) sidebar_chrome: PageSidebarChrome,
    // While the compact index covers the form, arrows only preview a destination.
    // Keep its source and body scroll intact until a tap or Enter confirms.
    navigation_origin: Option<SettingsTabId>,
    navigation_keyboard: bool,
    navigation_scroll: ScrollHandle,
    reveal_destination: bool,
    /// The dropdown (`Select`) that is open, by id.
    pub(crate) open_select: Option<&'static str>,
    font_search_field: Entity<TextField>,
    font_cursor: Option<usize>,
    font_scroll: ScrollHandle,
    /// Installed font families, read when a picker first opens.
    font_names: Option<std::rc::Rc<Vec<gpui::SharedString>>>,
    /// Actual fixed-width capability of the current platform font collection.
    mono_font_capabilities: HashMap<gpui::SharedString, bool>,
    labels: HashMap<&'static str, Entity<SelectableText>>,
    updater: Option<Entity<UpdateService>>,
    updater_sub: Option<gpui::Subscription>,
    _subscriptions: Vec<gpui::Subscription>,
}

impl SettingsPage {
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn has_pending_input(&self, window: &Window, cx: &App) -> bool {
        let port = self.agent_http_port_field.read(cx);
        self.recording.is_some()
            || (port.is_focused(window) && crate::config::parse_mcp_http_port(port.text()).is_none())
            || [
                &self.author_name_field,
                &self.sync_server_field,
                &self.sync_token_field,
                &self.agent_instructions_field,
                &self.agent_http_port_field,
                &self.shortcut_search_field,
                &self.search_field,
                &self.font_search_field,
            ]
            .iter()
            .any(|field| field.read(cx).is_composing())
    }

    pub fn new(
        tab: SettingsTabId,
        session: Entity<DocumentSession>,
        config: Entity<ConfigStore>,
        file_service: Entity<FileService>,
        tray_available: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial = config.read(cx).config().clone();
        let os_user_name = platform::host(cx).full_user_name();

        let focus = cx.focus_handle();
        let drawer_focus = cx.focus_handle();

        let author_name_field = {
            let page_focus = focus.clone();
            cx.new(move |cx| {
                TextField::new(cx)
                    .with_text(initial.author.name.clone())
                    .with_placeholder_fn(move || {
                        if os_user_name.is_empty() {
                            t!("settings.general.author_name.label").into()
                        } else {
                            os_user_name.clone().into()
                        }
                    })
                    .on_escape(move |w, cx| w.focus(&page_focus, cx))
            })
        };
        let sync_server_field = {
            let page_focus = focus.clone();
            cx.new(move |cx| {
                TextField::new(cx)
                    .with_text(initial.sync.server.clone())
                    .with_placeholder("https://sync.example.com")
                    .on_escape(move |w, cx| w.focus(&page_focus, cx))
            })
        };
        let sync_token_field = {
            let page_focus = focus.clone();
            cx.new(move |cx| {
                TextField::new(cx)
                    .with_text(initial.sync.token.clone())
                    .with_placeholder_fn(|| t!("settings.sync.token.placeholder").into())
                    .with_secret(true)
                    .with_wrap(true)
                    .on_escape(move |w, cx| w.focus(&page_focus, cx))
            })
        };
        let agent_instructions_field = {
            let page_focus = focus.clone();
            cx.new(move |cx| {
                TextField::new(cx)
                    .with_id("agent-instructions")
                    .with_text(initial.agent_instructions.clone())
                    .with_placeholder_fn(|| t!("settings.agent.instructions.placeholder").into())
                    .with_enter_inserts_newline(true)
                    .with_min_height(88.)
                    .on_escape(move |w, cx| w.focus(&page_focus, cx))
            })
        };
        let agent_http_port_field = {
            let page_focus = focus.clone();
            cx.new(move |cx| {
                TextField::new(cx)
                    .with_id("agent-http-port")
                    .with_text(initial.agent_http.effective_port().to_string())
                    .with_placeholder(crate::config::DEFAULT_MCP_HTTP_PORT.to_string())
                    .with_single_line_viewport(true)
                    .on_escape(move |w, cx| w.focus(&page_focus, cx))
            })
        };
        let shortcut_search_field = cx.new(|cx| {
            TextField::new(cx)
                .with_placeholder_fn(|| t!("settings.shortcuts.search").into())
                .with_leading_icon("search")
                .with_single_line_viewport(true)
                .with_clear_button(true)
                .with_escape_policy(EscapePolicy::ClearThenPropagate)
        });

        let page = cx.entity().downgrade();
        let submit = page.clone();
        let search_field = cx.new(move |cx| {
            TextField::new(cx)
                .with_placeholder_fn(|| t!("settings.search.placeholder").into())
                .with_placeholder_when_focused(true)
                .with_leading_icon("search")
                .with_single_line_viewport(true)
                .with_clear_button(true)
                .with_escape_policy(EscapePolicy::ClearThenPropagate)
                // Bound Enter goes through edit.newline, not the raw key listener.
                .on_submit(move |_, window, cx| {
                    let page = submit.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = page.update(cx, |this, cx| this.navigate_search_results(None, window, cx));
                    });
                })
                .on_key_intercept(move |event, window, cx| {
                    let stroke = &event.keystroke;
                    let m = &stroke.modifiers;
                    if m.platform || m.control || m.alt || m.shift || m.function {
                        return false;
                    }
                    let backwards = match stroke.key.as_str() {
                        "up" => Some(true),
                        "down" => Some(false),
                        "enter" => None,
                        _ => return false,
                    };
                    // The field is still borrowed during its key callback.
                    let page = page.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = page.update(cx, |this, cx| this.navigate_search_results(backwards, window, cx));
                    });
                    true
                })
        });
        let sub_settings_search = cx.subscribe(&search_field, |this, _, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Changed(_) | TextFieldEvent::Submitted(_) => {
                this.reveal_destination = true;
                // Keep the open tab among the matches, so typing shows a matching page.
                let matches = this.matching_tabs(cx);
                if !matches.contains(&this.tab) {
                    if let Some(first) = matches.first() {
                        // Filtering while typing is not an explicit tab selection.
                        this.switch_tab(*first, false, cx);
                    }
                }
                cx.notify();
            }
            TextFieldEvent::Escape | TextFieldEvent::Blurred => {}
        });

        let font_search_field = {
            let page_focus = focus.clone();
            let page = cx.entity().downgrade();
            let submit = page.clone();
            cx.new(move |cx| {
                TextField::new(cx)
                    .with_placeholder_fn(|| t!("settings.appearance.font.search").into())
                    .with_leading_icon("search")
                    .with_single_line_viewport(true)
                    .with_clear_button(true)
                    .on_submit(move |_, window, cx| {
                        let page = submit.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = page.update(cx, |this, cx| this.navigate_fonts(None, window, cx));
                        });
                    })
                    .on_key_intercept(move |event, window, cx| {
                        let stroke = &event.keystroke;
                        let m = &stroke.modifiers;
                        if m.platform || m.control || m.alt || m.shift || m.function {
                            return false;
                        }
                        let backwards = match stroke.key.as_str() {
                            "up" => Some(true),
                            "down" => Some(false),
                            "enter" => None,
                            _ => return false,
                        };
                        let page = page.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = page.update(cx, |this, cx| this.navigate_fonts(backwards, window, cx));
                        });
                        true
                    })
                    .on_escape(move |w, cx| w.focus(&page_focus, cx))
            })
        };
        let sub_font_search = cx.subscribe(&font_search_field, |this, _, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Changed(query) => {
                this.font_cursor = (!query.trim().is_empty()).then_some(0);
                this.font_scroll = ScrollHandle::new();
                cx.notify();
            }
            TextFieldEvent::Escape => {
                this.open_select = None;
                this.font_search_field.update(cx, |f, cx| f.set_text("", false, cx));
                cx.notify();
            }
            TextFieldEvent::Submitted(_) | TextFieldEvent::Blurred => {}
        });

        let sub_author = cx.subscribe(&author_name_field, |this, _, event: &TextFieldEvent, cx| {
            if let TextFieldEvent::Changed(next) = event {
                this.config.update(cx, |store, cx| {
                    store.update_mut(cx, |cfg| cfg.author.name = next.clone());
                });
            }
        });
        let sub_server = cx.subscribe(&sync_server_field, |this, _, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Changed(next) => {
                this.config.update(cx, |store, cx| {
                    store.update_mut(cx, |cfg| cfg.sync.server = next.clone());
                });
            }
            TextFieldEvent::Blurred | TextFieldEvent::Submitted(_) => {
                this.apply_sync_config(cx);
            }
            TextFieldEvent::Escape => {}
        });
        let sub_token = cx.subscribe(&sync_token_field, |this, _, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Changed(next) => {
                this.config.update(cx, |store, cx| {
                    store.update_mut(cx, |cfg| cfg.sync.token = next.clone());
                });
            }
            TextFieldEvent::Blurred | TextFieldEvent::Submitted(_) => {
                this.apply_sync_config(cx);
            }
            TextFieldEvent::Escape => {}
        });
        let sub_agent_instructions = cx.subscribe(&agent_instructions_field, |this, field, event: &TextFieldEvent, cx| {
            if let TextFieldEvent::Changed(next) = event {
                let clamped = crate::config::clamp_agent_instructions(next);
                if clamped != *next {
                    let truncated = clamped.clone();
                    field.update(cx, |f, cx| f.set_text(truncated, false, cx));
                }
                this.config.update(cx, |store, cx| {
                    store.update_mut(cx, |cfg| cfg.agent_instructions = clamped);
                });
            }
        });
        let sub_agent_http_port = cx.subscribe(&agent_http_port_field, |this, field, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Changed(next) => {
                if let Some(port) = crate::config::parse_mcp_http_port(next) {
                    this.config.update(cx, |store, cx| {
                        store.update_mut(cx, |cfg| cfg.agent_http.port = port);
                    });
                }
            }
            TextFieldEvent::Blurred | TextFieldEvent::Submitted(_) => {
                let current = this.config.read(cx).config().agent_http.effective_port().to_string();
                field.update(cx, |f, cx| {
                    if f.text() != current {
                        f.set_text(current, false, cx);
                    }
                });
            }
            TextFieldEvent::Escape => {}
        });
        let sub_search = cx.subscribe(&shortcut_search_field, |_, _, event: &TextFieldEvent, cx| {
            if matches!(event, TextFieldEvent::Changed(_)) {
                cx.notify();
            }
        });
        let sub_config = cx.subscribe(&config, |this, _, event: &ConfigEvent, cx| match event {
            ConfigEvent::ReloadedFromDisk => {
                let cfg = this.config.read(cx).config().clone();
                this.sync_fields_from_config(&cfg, cx);
                cx.notify();
            }
            ConfigEvent::Changed { .. } => {
                cx.notify();
            }
        });
        let sub_session = cx.subscribe(&session, |_, _, event: &SessionEvent, cx| match event {
            SessionEvent::SyncStatusChanged
            | SessionEvent::TreeChanged { .. }
            | SessionEvent::HistoryApplied { .. }
            | SessionEvent::WorkspaceReset => cx.notify(),
            _ => {}
        });

        tab.remember();
        Self {
            session,
            config,
            file_service,
            tab,
            body_motion: EnterAnim::settled(),
            scroll: ScrollHandle::new(),
            focus,
            tray_available,
            recording: None,
            global_hotkey_reject: false,
            author_name_field,
            sync_server_field,
            sync_token_field,
            agent_instructions_field,
            agent_http_port_field,
            shortcut_search_field,
            search_field,
            desktop_sidebar_open: true,
            compact_navigation_open: false,
            drawer_focus,
            sidebar_chrome: PageSidebarChrome::default(),
            navigation_origin: None,
            navigation_keyboard: false,
            navigation_scroll: ScrollHandle::new(),
            reveal_destination: true,
            open_select: None,
            font_search_field,
            font_cursor: None,
            font_scroll: ScrollHandle::new(),
            font_names: None,
            mono_font_capabilities: HashMap::new(),
            labels: HashMap::new(),
            updater: None,
            updater_sub: None,
            _subscriptions: vec![
                sub_author,
                sub_server,
                sub_token,
                sub_agent_instructions,
                sub_agent_http_port,
                sub_search,
                sub_settings_search,
                sub_font_search,
                sub_config,
                sub_session,
            ],
        }
    }

    pub fn set_updater(&mut self, updater: Entity<UpdateService>, cx: &mut Context<Self>) {
        let sub = cx.subscribe(&updater, |_, _, ev: &UpdateEvent, cx| {
            if matches!(ev, UpdateEvent::StateChanged) {
                cx.notify();
            }
        });
        self.updater = Some(updater);
        self.updater_sub = Some(sub);
        cx.notify();
    }

    pub(crate) fn settle_motion(&mut self) {
        self.body_motion.finish();
    }

    pub fn set_tab(&mut self, tab: SettingsTabId, cx: &mut Context<Self>) {
        self.switch_tab(tab, true, cx);
    }

    fn switch_tab(&mut self, tab: SettingsTabId, animate: bool, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            self.reveal_destination = true;
            // Search ignores folds, so a match shown while typing leaves them alone.
            if self.search_field.read(cx).text().trim().is_empty() {
                self.unfold_section_of(tab, cx);
            }
            if self.navigation_origin.is_some() {
                cx.notify();
                return;
            }
            self.body_motion = EnterAnim::start_with(TAB, !animate || platform::prefers_reduced_motion(cx));
            tab.remember();
            self.set_recording(None, cx);
            self.open_select = None;
            self.scroll = ScrollHandle::new();
            cx.notify();
        }
    }

    pub fn set_tray_available(&mut self, available: bool, cx: &mut Context<Self>) {
        if self.tray_available != available {
            self.tray_available = available;
            cx.notify();
        }
    }

    fn sync_fields_from_config(&mut self, cfg: &crate::config::AppConfig, cx: &mut Context<Self>) {
        self.author_name_field.update(cx, |f, cx| {
            if f.text() != cfg.author.name {
                f.set_text(cfg.author.name.clone(), false, cx);
            }
        });
        self.sync_server_field.update(cx, |f, cx| {
            if f.text() != cfg.sync.server {
                f.set_text(cfg.sync.server.clone(), false, cx);
            }
        });
        self.sync_token_field.update(cx, |f, cx| {
            if f.text() != cfg.sync.token {
                f.set_text(cfg.sync.token.clone(), false, cx);
            }
        });
        self.agent_instructions_field.update(cx, |f, cx| {
            if f.text() != cfg.agent_instructions {
                f.set_text(cfg.agent_instructions.clone(), false, cx);
            }
        });
        let http_port = cfg.agent_http.effective_port().to_string();
        self.agent_http_port_field.update(cx, |f, cx| {
            if f.text() != http_port {
                f.set_text(http_port, false, cx);
            }
        });
    }

    fn apply_sync_config(&mut self, cx: &mut Context<Self>) {
        let sync = self.config.read(cx).config().sync.clone();
        self.session.update(cx, |s, cx| s.apply_sync_config(&sync, false, cx));
    }

    fn rebind(&mut self, cx: &mut Context<Self>) {
        let cfg = self.config.read(cx).config().clone();
        let host_platform = platform::host(cx);
        keymap::KeymapEngine::install(&cfg, host_platform.as_ref(), cx);
    }

    fn label(&mut self, key: &'static str, text: String, cx: &mut Context<Self>) -> Entity<SelectableText> {
        let color = cx.theme().colors.selection;
        let e = self.labels.entry(key).or_insert_with(|| cx.new(|cx| SelectableText::new(text.clone(), cx))).clone();
        e.update(cx, |l, _| {
            l.set_text(text);
            l.selection_color = color;
        });
        e
    }

    fn set_recording(&mut self, next: Option<RecordTarget>, cx: &mut Context<Self>) {
        let was_active = self.recording.is_some();
        self.recording = next;
        if was_active != self.recording.is_some() {
            cx.emit(PageEvent::StateInvalidated);
        }
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(recording) = self.recording else {
            return;
        };
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        let plain = !(m.platform || m.control || m.alt || m.shift);
        if plain && ks.key == "escape" {
            self.set_recording(None, cx);
        } else if plain && ks.key == "backspace" {
            self.set_recording(None, cx);
            self.finish_recording(recording, None, cx);
        } else if !["shift", "control", "alt", "platform", "function", "fn"].contains(&ks.key.as_str()) {
            self.set_recording(None, cx);
            let mut stroke = String::new();
            if m.platform {
                stroke.push_str("cmd-");
            }
            if m.control {
                stroke.push_str("ctrl-");
            }
            if m.alt {
                stroke.push_str("alt-");
            }
            if m.shift {
                stroke.push_str("shift-");
            }
            if m.function {
                stroke.push_str("fn-");
            }
            stroke.push_str(&ks.key);
            self.finish_recording(recording, Some(stroke), cx);
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub fn try_capture_mouse(&mut self, direction: gpui::NavigationDirection, cx: &mut Context<Self>) -> bool {
        if self.recording == Some(RecordTarget::GlobalQuickCapture) {
            return false;
        }
        let Some(recording) = self.recording else {
            return false;
        };
        self.set_recording(None, cx);
        let key = match direction {
            gpui::NavigationDirection::Back => "mouse-back",
            gpui::NavigationDirection::Forward => "mouse-forward",
        };
        self.finish_recording(recording, Some(key.into()), cx);
        cx.notify();
        true
    }
}

impl EventEmitter<PageEvent> for SettingsPage {}

impl Page for SettingsPage {
    fn route(&self) -> PageRoute {
        PageRoute::Settings(self.navigation_origin.unwrap_or(self.tab))
    }

    fn title(&self, _session: &DocumentSession) -> String {
        t!("settings.heading").to_string()
    }

    fn key_contexts(&self, _cx: &App) -> PageKeyContext {
        if self.recording.is_some() {
            PageKeyContext::new(["Settings", "ShortcutRecorder"])
        } else {
            PageKeyContext::new(["Settings"]).with_var("Page", "Settings")
        }
    }

    fn render_header(&mut self, can_back: bool, can_forward: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        render_auxiliary_header_with_sidebar(t!("settings.heading"), self.sidebar_chrome, can_back, can_forward, &self.config, window, cx)
    }

    fn capture_view_state(&self, _cx: &App) -> PageViewState {
        PageViewState {
            scroll_y: -f32::from(self.scroll.offset().y),
            settings_tab: Some(self.navigation_origin.unwrap_or(self.tab)),
            ..Default::default()
        }
    }

    fn restore_view_state(&mut self, state: &PageViewState, window: &mut Window, cx: &mut Context<Self>) {
        self.body_motion.finish();
        if let Some(tab) = state.settings_tab {
            self.tab = tab;
            tab.remember();
        }
        self.set_recording(None, cx);
        self.scroll.set_offset(gpui::point(px(0.), px(-state.scroll_y)));
        self.focus_in(window, cx);
    }

    fn focus_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }

    fn on_deactivate(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.set_recording(None, cx);
        self.open_select = None;
        self.body_motion.finish();
        self.finish_navigation(false);
        self.search_field.update(cx, |f, cx| f.set_text("", false, cx));
        self.apply_sync_config(cx);
    }

    fn command_state(&self, id: &CommandId, _args: &CommandArgs, _cx: &App) -> CommandState {
        match id.as_str() {
            "search.find" | "search.escape" | "nav.page_up" | "nav.page_down" | "nav.scroll_top" | "nav.scroll_bottom" => {
                CommandState::default()
            }
            _ => CommandState { enabled: false, checked: false, label_override: None },
        }
    }

    fn handle_command(&mut self, id: &CommandId, _args: &CommandArgs, window: &mut Window, cx: &mut Context<Self>) -> Result<bool, String> {
        let scroll = if self.compact_navigation_open { self.navigation_scroll.clone() } else { self.scroll.clone() };
        match id.as_str() {
            "search.find" => {
                let compact = self.is_compact(window, cx);
                let target = if self.tab == SettingsTabId::Shortcuts && !(compact && self.compact_navigation_open) {
                    &self.shortcut_search_field
                } else {
                    if compact {
                        self.begin_navigation(cx);
                    } else if self.sidebar_chrome.has_sidebar && !self.desktop_sidebar_open {
                        self.desktop_sidebar_open = true;
                    }
                    &self.search_field
                };
                target.update(cx, |f, cx| {
                    f.focus(window, cx);
                    f.select_all_text(cx);
                });
                cx.notify();
                Ok(true)
            }
            "search.escape" => {
                if self.recording.is_some() {
                    self.set_recording(None, cx);
                    cx.notify();
                    return Ok(true);
                }
                if self.open_select.take().is_some() {
                    self.font_search_field.update(cx, |f, cx| f.set_text("", false, cx));
                    window.focus(&self.focus, cx);
                    cx.notify();
                    return Ok(true);
                }
                let navigating =
                    self.search_field.read(cx).is_focused(window) || (self.is_compact(window, cx) && self.compact_navigation_open);
                let active_search =
                    if self.tab == SettingsTabId::Shortcuts && !navigating { &self.shortcut_search_field } else { &self.search_field };
                if !active_search.read(cx).text().is_empty() {
                    active_search.update(cx, |f, cx| f.set_text("", false, cx));
                    cx.notify();
                    return Ok(true);
                }
                if self.is_compact(window, cx) && self.compact_navigation_open {
                    self.close_compact_navigation(false, window, cx);
                    return Ok(true);
                }
                if self.search_field.read(cx).is_focused(window) || self.shortcut_search_field.read(cx).is_focused(window) {
                    window.focus(&self.focus, cx);
                    cx.notify();
                    return Ok(true);
                }
                cx.emit(PageEvent::GoBack);
                Ok(true)
            }
            "nav.page_up" => {
                scroll_handle_page(&scroll, -1);
                Ok(true)
            }
            "nav.page_down" => {
                scroll_handle_page(&scroll, 1);
                Ok(true)
            }
            "nav.scroll_top" => {
                scroll_handle_edge(&scroll, false);
                Ok(true)
            }
            "nav.scroll_bottom" => {
                scroll_handle_edge(&scroll, true);
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

/// One sidebar entry: its tab, icon, label and the message keys its search covers.
#[derive(Clone, Copy)]
struct NavTab {
    id: SettingsTabId,
    icon: &'static str,
    label: &'static str,
    /// Every message under this prefix (labels, hints, choices) is searchable.
    prefix: &'static str,
}

impl NavTab {
    const fn new(id: SettingsTabId, icon: &'static str, label: &'static str, prefix: &'static str) -> Self {
        Self { id, icon, label, prefix }
    }

    /// Whether every word of `query` appears in the tab's name or its text.
    fn matches(&self, query: &str, page: &SettingsPage, cx: &App) -> bool {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return true;
        }
        let mut haystack = self.label.to_string();
        for text in i18n::texts_with_prefix(self.prefix) {
            haystack.push(' ');
            haystack.push_str(text);
        }
        // Index the actual bindings and only offer the wheel gesture where it works.
        if self.id == SettingsTabId::Appearance {
            let wheel = keymap::supports_outline_ctrl_wheel(cx.platform_info());
            haystack.push(' ');
            let os = platform::host(cx).capabilities().os;
            haystack.push_str(&appearance::outline_size_hint(page.config.read(cx).config(), os, wheel));
            if wheel {
                haystack.push(' ');
                haystack.push_str(i18n::english_text("outline.resize_with_wheel"));
            }
        }
        let haystack = haystack.to_lowercase();
        if words.iter().all(|w| haystack.contains(w.as_str())) {
            return true;
        }
        // The shortcut list is searched by command name and key, like its own filter.
        self.id == SettingsTabId::Shortcuts && {
            let cfg = page.config.read(cx).config();
            shortcuts::matches_global_query(query, cfg) || keymap::rows().iter().any(|row| shortcuts::matches_query(row, query, cfg))
        }
    }
}

struct NavCategory {
    /// Saved in the config when the section is folded.
    id: &'static str,
    title: &'static str,
    tabs: Vec<NavTab>,
}

/// The sidebar's categories, each with its tabs in order.
fn nav_sections(caps: &platform::PlatformCapabilities) -> Vec<NavCategory> {
    let tab = |id: SettingsTabId, label: &'static str, prefix: &'static str| NavTab::new(id, icons::settings_tab_svg(id), label, prefix);
    let options = vec![
        // `SettingsTabId::FIRST` names this first entry.
        tab(SettingsTabId::General, t!("settings.tab.general"), "settings.general."),
        tab(SettingsTabId::Appearance, t!("settings.tab.appearance"), "settings.appearance."),
        tab(SettingsTabId::Editor, t!("settings.tab.editor"), "settings.editor."),
        tab(SettingsTabId::Shortcuts, t!("settings.tab.shortcuts"), "settings.shortcuts."),
    ];
    let mut integrations = vec![tab(SettingsTabId::Sync, t!("settings.tab.sync"), "settings.sync.")];
    if caps.supports_local_mcp {
        integrations.push(tab(SettingsTabId::Agent, t!("settings.tab.agent"), "settings.agent."));
    }
    let app = vec![tab(SettingsTabId::About, t!("settings.tab.about"), "settings.about.")];
    vec![
        NavCategory { id: "options", title: t!("settings.nav.options"), tabs: options },
        NavCategory { id: "integrations", title: t!("settings.nav.integrations"), tabs: integrations },
        NavCategory { id: "app", title: t!("settings.nav.app"), tabs: app },
    ]
}

fn stepped_tab(matches: &[SettingsTabId], current: SettingsTabId, backwards: bool) -> Option<SettingsTabId> {
    stepped_nav_tab(matches, current, backwards)
}

impl SettingsPage {
    pub(crate) fn is_narrow(window: &Window, cx: &App) -> bool {
        flowie_ui::config::sidebar_drawer_width(cx.theme().ui_scale, f32::from(window.viewport_size().width)).is_some()
    }

    fn is_compact(&self, window: &Window, cx: &App) -> bool {
        if self.sidebar_chrome.has_sidebar {
            Self::is_narrow(window, cx)
        } else {
            compact_settings_layout(f32::from(window.viewport_size().width), cx.theme().ui_scale)
        }
    }

    pub(crate) fn is_sidebar_open(&self, narrow: bool) -> bool {
        if narrow {
            self.compact_navigation_open
        } else {
            self.desktop_sidebar_open
        }
    }

    pub(crate) fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if Self::is_narrow(window, cx) {
            if self.compact_navigation_open {
                self.close_compact_navigation(false, window, cx);
                false
            } else {
                self.begin_navigation(cx);
                self.search_field.update(cx, |f, cx| f.focus(window, cx));
                cx.notify();
                true
            }
        } else {
            self.desktop_sidebar_open = !self.desktop_sidebar_open;
            if !self.desktop_sidebar_open && self.search_field.read(cx).is_focused(window) {
                window.focus(&self.focus, cx);
            }
            cx.notify();
            self.desktop_sidebar_open
        }
    }

    pub(crate) fn dismiss_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.compact_navigation_open {
            return false;
        }
        self.close_compact_navigation(false, window, cx);
        true
    }

    fn unfold_section_of(&mut self, tab: SettingsTabId, cx: &mut Context<Self>) {
        let sections = nav_sections(platform::host(cx).capabilities());
        if let Some(section) = sections.iter().find(|s| s.tabs.iter().any(|t| t.id == tab)) {
            self.config.update(cx, |c, cx| c.set_settings_section_collapsed(section.id, false, cx));
        }
    }

    fn toggle_nav_section(&mut self, id: &'static str, cx: &mut Context<Self>) {
        self.config.update(cx, |c, cx| {
            let collapsed = c.config().settings_sections_collapsed.iter().any(|s| s == id);
            c.set_settings_section_collapsed(id, !collapsed, cx);
        });
        cx.notify();
    }

    pub(crate) fn select_nav_tab(&mut self, tab_id: SettingsTabId, window: &mut Window, cx: &mut Context<Self>) {
        self.set_tab(tab_id, cx);
        self.unfold_section_of(tab_id, cx);
        // Only Enter or a click accepts the sidebar result. Typing and arrow keys merely preview it.
        if tab_id == SettingsTabId::Shortcuts && self.recording.is_none() {
            self.seed_shortcut_filter(cx);
        }
        if self.is_compact(window, cx) {
            self.close_compact_navigation(true, window, cx);
        } else {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn seed_shortcut_filter(&mut self, cx: &mut Context<Self>) {
        let sidebar = self.search_field.read(cx);
        let local = self.shortcut_search_field.read(cx);
        let query = sidebar.text().trim();
        if query.is_empty() || !local.text().is_empty() || sidebar.is_composing() || local.is_composing() {
            return;
        }
        // The sidebar also matches section titles, hints and platform-specific strings.
        // Only seed the inner field if the current platform actually renders a matching binding.
        if query.eq_ignore_ascii_case(t!("settings.tab.shortcuts")) {
            return;
        }
        let cfg = self.config.read(cx).config();
        let global = platform::host(cx).capabilities().supports_global_hotkey && shortcuts::matches_global_query(query, cfg);
        if global || keymap::rows().iter().any(|row| shortcuts::matches_query(row, query, cfg)) {
            let query = query.to_owned();
            self.shortcut_search_field.update(cx, |field, cx| field.set_text(query, false, cx));
            scroll_handle_edge(&self.scroll, false);
        }
    }

    pub(crate) fn render_sidebar(
        &mut self,
        width_px: f32,
        dock: SidebarDockChrome,
        _window: &mut Window,
        cx: &mut Context<Self>,
        on_dock: impl Fn(DockIntent, &mut Window, &mut App) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = cx.theme();
        let caps = platform::host(cx).capabilities().clone();
        let query = self.search_field.read(cx).text().to_string();
        let (sections, _) = self.project_nav_sections(&query, &caps, cx);
        let cursor_tab = (self.compact_navigation_open && self.navigation_keyboard).then_some(self.tab);
        let entity = cx.entity();
        let folds = entity.clone();
        let (panel, revealed) = SettingsSidebar {
            width: width_px,
            sections,
            active_tab: self.tab,
            cursor_tab,
            empty_label: t!("settings.search.no_match"),
            reveal_active: self.reveal_destination,
            search_field: self.search_field.clone(),
            scroll: &self.navigation_scroll,
            dock,
        }
        .paint(
            theme,
            move |tab_id, window, app| {
                entity.update(app, |this, cx| this.select_nav_tab(tab_id, window, cx));
            },
            move |section, _, app| folds.update(app, |this, cx| this.toggle_nav_section(section, cx)),
            on_dock,
        );
        if revealed {
            self.reveal_destination = false;
        }
        panel
    }

    fn matching_tabs(&self, cx: &App) -> Vec<SettingsTabId> {
        let query = self.search_field.read(cx).text();
        nav_sections(platform::host(cx).capabilities())
            .into_iter()
            .flat_map(|section| section.tabs)
            .filter(|tab| tab.matches(query, self, cx))
            .map(|tab| tab.id)
            .collect()
    }

    fn begin_navigation(&mut self, cx: &mut Context<Self>) {
        self.body_motion.finish();
        self.navigation_origin.get_or_insert(self.tab);
        self.compact_navigation_open = true;
        self.navigation_keyboard = false;
        self.reveal_destination = true;
        self.set_recording(None, cx);
        self.open_select = None;
    }

    pub(crate) fn finish_navigation(&mut self, accept: bool) {
        self.compact_navigation_open = false;
        self.navigation_keyboard = false;
        if let Some(origin) = self.navigation_origin.take() {
            if !accept {
                self.tab = origin;
            } else if self.tab != origin {
                self.tab.remember();
                self.scroll = ScrollHandle::new();
            }
        }
    }

    fn close_compact_navigation(&mut self, accept: bool, window: &mut Window, cx: &mut Context<Self>) {
        let origin = self.navigation_origin;
        self.finish_navigation(accept);
        if origin.is_some_and(|tab| tab != self.tab) {
            self.body_motion = EnterAnim::start_with(TAB, platform::prefers_reduced_motion(cx));
        }
        self.search_field.update(cx, |f, cx| f.set_text("", false, cx));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn navigate_search_results(&mut self, backwards: Option<bool>, window: &mut Window, cx: &mut Context<Self>) {
        let matches = self.matching_tabs(cx);
        if let Some(backwards) = backwards {
            self.navigation_keyboard = true;
            if let Some(tab) = stepped_tab(&matches, self.tab, backwards) {
                self.set_tab(tab, cx);
            }
        } else if matches.contains(&self.tab) {
            self.select_nav_tab(self.tab, window, cx);
        }
    }

    /// Open the dropdown `id` as if clicked, for scripted screenshots.
    pub fn open_select(&mut self, id: &'static str, cx: &mut Context<Self>) {
        self.open_select = Some(id);
        cx.notify();
    }

    fn toggle_select(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if self.open_select == Some(id) {
            self.open_select = None;
        } else {
            self.open_select = Some(id);
            if id.starts_with("font-") {
                self.font_cursor = None;
                self.font_scroll = ScrollHandle::new();
                // Font lists are long: start each one with an empty, focused search.
                self.font_search_field.update(cx, |f, cx| f.set_text("", false, cx));
                let handle = self.font_search_field.read(cx).focus_handle().clone();
                window.focus(&handle, cx);
            }
        }
        cx.notify();
    }

    /// A tab's scrolling body: the page's padding and width around a column of groups.
    fn tab_body(&self, id: &'static str, cx: &App, groups: impl IntoIterator<Item = AnyElement>) -> AnyElement {
        settings_tab_body(id, &self.scroll, &cx.theme(), groups)
    }

    fn project_nav_sections(
        &self,
        query: &str,
        caps: &platform::PlatformCapabilities,
        cx: &App,
    ) -> (Vec<SettingsNavSection<SettingsTabId>>, Option<SharedString>) {
        let raw_sections = nav_sections(caps);
        let shown = self.navigation_origin.unwrap_or(self.tab);
        let selected_label = raw_sections
            .iter()
            .flat_map(|section| &section.tabs)
            .find(|entry| entry.id == shown)
            .map(|entry| SharedString::from(entry.label));
        let folded = &self.config.read(cx).config().settings_sections_collapsed;
        let projected = raw_sections
            .into_iter()
            .filter_map(|section| {
                // Every match stays visible while searching.
                let collapsed = query.trim().is_empty().then(|| folded.iter().any(|s| s == section.id));
                let items: Vec<SettingsNavItem<SettingsTabId>> = section
                    .tabs
                    .into_iter()
                    .filter(|t| t.matches(query, self, cx))
                    .map(|entry| SettingsNavItem {
                        tab: entry.id,
                        element_id: SharedString::from(format!("settings-tab-{}", entry.prefix)),
                        icon: entry.icon,
                        label: entry.label.into(),
                        badge: (entry.id == SettingsTabId::Sync).then(|| t!("settings.sync.beta").into()),
                    })
                    .collect();
                (!items.is_empty()).then(|| SettingsNavSection { id: section.id, title: section.title.into(), collapsed, items })
            })
            .collect();
        (projected, selected_label)
    }

    fn on_shell_intent(&mut self, intent: SettingsShellIntent<SettingsTabId>, window: &mut Window, cx: &mut Context<Self>) {
        match intent {
            SettingsShellIntent::SelectTab(tab_id) => {
                self.select_nav_tab(tab_id, window, cx);
            }
            SettingsShellIntent::ToggleSection(id) => self.toggle_nav_section(id, cx),
            SettingsShellIntent::ToggleCompactNav => {
                if self.compact_navigation_open {
                    self.close_compact_navigation(false, window, cx);
                } else {
                    self.begin_navigation(cx);
                    self.search_field.update(cx, |f, cx| f.focus(window, cx));
                    cx.notify();
                }
            }
        }
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let k = theme.ui_scale;
        let caps = platform::host(cx).capabilities().clone();
        let compact = self.is_compact(window, cx);
        if !compact && self.compact_navigation_open {
            // A wide window shows the filtered destination and its form together.
            self.finish_navigation(true);
        }
        // Drawer arrows preview a destination; leave the underlying form and scroll
        // range intact until confirmation, even when the preview is a shorter page.
        let tab = self.navigation_origin.unwrap_or(self.tab);
        let frame = self.body_motion.sample(window, cx);
        let query = self.search_field.read(cx).text().to_string();
        let (sections, active_label) = self.project_nav_sections(&query, &caps, cx);

        if self.sidebar_chrome.has_sidebar {
            let win_w = f32::from(window.viewport_size().width);
            let inset = if self.sidebar_chrome.desktop_sidebar_visible {
                self.sidebar_chrome.sidebar_visual_width.unwrap_or(self.sidebar_chrome.desktop_sidebar_width)
            } else {
                0.0
            };
            let pane_w = (win_w - inset).max(160.0);
            set_settings_pane_width(Some(pane_w), cx);
            let tab_content = match tab {
                SettingsTabId::General => self.render_general(cx),
                SettingsTabId::Editor => self.render_editor(window, cx),
                SettingsTabId::Shortcuts => self.render_shortcuts(window, cx),
                SettingsTabId::Appearance => self.render_appearance(window, cx),
                SettingsTabId::Agent => self.render_agent(cx),
                SettingsTabId::Sync => self.render_sync(cx),
                SettingsTabId::About => self.render_about(cx),
            };
            let pane =
                settings_content_pane_with_motion(active_label, tab_content, &self.scroll, tab == SettingsTabId::Shortcuts, &theme, frame);
            set_settings_pane_width(None, cx);

            return div()
                .id("settings-page")
                .track_focus(&self.focus)
                .when(self.recording.is_some(), |d| d.key_context("ShortcutRecorder"))
                .size_full()
                .flex()
                .justify_center()
                .bg(theme.colors.bg)
                .on_key_down(cx.listener(Self::handle_key_down))
                .child(pane);
        }

        let navigation_open = compact && self.compact_navigation_open;
        let max_width = Some((1040. * k).round());
        let side_pad = header_side_pad(max_width, window);
        let content = (!navigation_open).then(|| match tab {
            SettingsTabId::General => self.render_general(cx),
            SettingsTabId::Editor => self.render_editor(window, cx),
            SettingsTabId::Shortcuts => self.render_shortcuts(window, cx),
            SettingsTabId::Appearance => self.render_appearance(window, cx),
            SettingsTabId::Agent => self.render_agent(cx),
            SettingsTabId::Sync => self.render_sync(cx),
            SettingsTabId::About => self.render_about(cx),
        });

        let entity = cx.entity();
        let (body, revealed) = SettingsShell {
            sections,
            active_tab: self.tab,
            active_label,
            heading_label: t!("settings.heading"),
            back_label: t!("common.back"),
            empty_label: t!("settings.search.no_match"),
            side_pad,
            max_width,
            compact_navigation_open: self.compact_navigation_open,
            reveal_active: self.reveal_destination,
            search_field: self.search_field.clone(),
            navigation_scroll: &self.navigation_scroll,
            body_scroll: &self.scroll,
            self_scrolling_body: tab == SettingsTabId::Shortcuts,
        }
        .paint_with_tab_motion(content, frame, window, cx, move |intent, window, app| {
            entity.update(app, |this, cx| this.on_shell_intent(intent, window, cx));
        });
        if revealed {
            self.reveal_destination = false;
        }

        div()
            .id("settings-page")
            .track_focus(&self.focus)
            .when(self.recording.is_some(), |d| d.key_context("ShortcutRecorder"))
            .size_full()
            .flex()
            .justify_center()
            .bg(theme.colors.bg)
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use flowie_core::Tree;
    use flowie_doc::Workspace;
    use gpui::TestAppContext;

    use super::*;
    use crate::config::AppConfig;
    use crate::services::config_store::ConfigStore;

    #[test]
    fn compact_navigation_keeps_room_for_the_form_and_respects_scale() {
        assert!(compact_settings_layout(390., 1.));
        assert!(!compact_settings_layout(720., 1.));
        assert!(compact_settings_layout(850., 1.25));
        assert!(!compact_settings_layout(900., 1.25));
    }

    #[test]
    fn keyboard_navigation_uses_only_visible_settings_and_stops_at_the_edges() {
        use SettingsTabId::{Appearance, Editor, General, Sync};
        let tabs = [General, Editor, Sync];
        assert_eq!(stepped_tab(&tabs, General, true), Some(General));
        assert_eq!(stepped_tab(&tabs, General, false), Some(Editor));
        assert_eq!(stepped_tab(&tabs, Editor, false), Some(Sync));
        assert_eq!(stepped_tab(&tabs, Sync, false), Some(Sync));
        assert_eq!(stepped_tab(&tabs, Appearance, false), Some(General));
        assert_eq!(stepped_tab(&[], General, false), None);
    }

    #[gpui::test]
    fn compact_settings_search_keeps_keyboard_focus_until_the_choice_is_confirmed(cx: &mut TestAppContext) {
        cx.update(|cx| platform::install_platform(platform::create_host(), cx));
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let cfg = config.clone();
        let file_service = cx.new(|cx| FileService::new(std::path::PathBuf::from("/tmp/flowie-settings-compact.json"), None, cfg, rx, cx));
        let (page, vcx) = cx.add_window_view(|_, cx| SettingsPage::new(SettingsTabId::General, session, config, file_service, false, cx));
        vcx.simulate_resize(gpui::size(px(390.), px(680.)));
        vcx.run_until_parked();
        page.update_in(vcx, |p, window, cx| {
            p.handle_command(&CommandId::new("search.find"), &CommandArgs::default(), window, cx).unwrap();
            assert!(p.compact_navigation_open);
        });
        vcx.run_until_parked();
        vcx.simulate_keystrokes("down");
        vcx.run_until_parked();
        page.update_in(vcx, |p, window, cx| {
            assert_eq!(p.tab, SettingsTabId::Appearance);
            assert!(p.search_field.read(cx).is_focused(window));
        });
        vcx.simulate_keystrokes("enter");
        vcx.run_until_parked();
        page.update_in(vcx, |p, window, _| {
            assert_eq!(p.tab, SettingsTabId::Appearance);
            assert!(!p.compact_navigation_open);
            assert!(p.focus.is_focused(window));
            assert!(p.scroll.bounds().size.width > px(300.));
        });

        // Previewing the next category must not replace the route or the return destination.
        page.update_in(vcx, |p, window, cx| {
            p.handle_command(&CommandId::new("search.find"), &CommandArgs::default(), window, cx).unwrap();
            p.navigate_search_results(Some(false), window, cx);
            assert_eq!(p.tab, SettingsTabId::Editor);
            assert_eq!(p.capture_view_state(cx).settings_tab, Some(SettingsTabId::Appearance));
            p.handle_command(&CommandId::new("search.escape"), &CommandArgs::default(), window, cx).unwrap();
            assert_eq!(p.tab, SettingsTabId::Appearance);
            assert!(!p.compact_navigation_open);
            assert!(p.focus.is_focused(window));
        });
    }

    #[gpui::test]
    fn settings_shortcut_filter_follows_confirmed_rows_not_previews_or_section_names(cx: &mut TestAppContext) {
        use SettingsTabId::{General, Shortcuts};
        cx.update(|cx| platform::install_platform(platform::create_host(), cx));
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let files = cx.new(|cx| FileService::new(std::path::PathBuf::new(), None, config.clone(), rx, cx));
        let (page, vcx) = cx.add_window_view(|_, cx| SettingsPage::new(General, session, config, files, false, cx));
        vcx.simulate_resize(gpui::size(px(1280.), px(800.)));
        vcx.run_until_parked();
        page.update_in(vcx, |p, window, cx| {
            p.handle_command(&CommandId::new("search.find"), &CommandArgs::default(), window, cx).unwrap();
        });
        vcx.simulate_input("bold");
        vcx.run_until_parked();
        page.update_in(vcx, |p, window, cx| {
            assert_eq!(p.tab, Shortcuts);
            assert!(p.search_field.read(cx).is_focused(window));
            assert_eq!(p.shortcut_search_field.read(cx).text(), "");
        });
        vcx.simulate_keystrokes("enter");
        vcx.run_until_parked();
        page.update_in(vcx, |p, window, cx| {
            assert!(p.focus.is_focused(window));
            assert_eq!(p.shortcut_search_field.read(cx).text(), "bold");
            p.handle_command(&CommandId::new("search.escape"), &CommandArgs::default(), window, cx).unwrap();
            assert_eq!(p.shortcut_search_field.read(cx).text(), "");
            assert_eq!(p.search_field.read(cx).text(), "bold");

            p.search_field.update(cx, |f, cx| f.set_text(t!("settings.tab.shortcuts"), false, cx));
            p.select_nav_tab(Shortcuts, window, cx);
            assert_eq!(p.shortcut_search_field.read(cx).text(), "");
            p.search_field.update(cx, |f, cx| f.set_text("strong", false, cx));
            p.select_nav_tab(Shortcuts, window, cx);
            assert_eq!(p.shortcut_search_field.read(cx).text(), "strong");
            p.shortcut_search_field.update(cx, |f, cx| f.set_text("italic", false, cx));
            p.select_nav_tab(Shortcuts, window, cx);
            assert_eq!(p.shortcut_search_field.read(cx).text(), "italic");
            p.set_tab(General, cx);
        });

        vcx.simulate_resize(gpui::size(px(390.), px(720.)));
        vcx.run_until_parked();
        page.update_in(vcx, |p, window, cx| {
            p.handle_command(&CommandId::new("search.find"), &CommandArgs::default(), window, cx).unwrap();
            p.navigate_search_results(Some(false), window, cx);
            assert_eq!(p.tab, Shortcuts);
            assert!(p.dismiss_drawer(window, cx));
            assert_eq!(p.tab, General);
            assert_eq!(p.shortcut_search_field.read(cx).text(), "italic");
            assert!(p.focus.is_focused(window));
        });
    }

    #[gpui::test]
    fn settings_sections_fold_until_searched_or_navigated_into(cx: &mut TestAppContext) {
        use SettingsTabId::{About, General, Shortcuts, Sync};
        cx.update(|cx| platform::install_platform(platform::create_host(), cx));
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let files = cx.new(|cx| FileService::new(std::path::PathBuf::new(), None, config.clone(), rx, cx));
        let (page, vcx) = cx.add_window_view(|_, cx| SettingsPage::new(General, session, config.clone(), files, false, cx));
        vcx.simulate_resize(gpui::size(px(1280.), px(800.)));
        vcx.run_until_parked();

        // The blank right end of the first heading folds and unfolds it.
        let blank = page.read_with(vcx, |p, _| {
            let row = p.navigation_scroll.bounds_for_item(0).unwrap();
            gpui::point(row.right() - px(40.), row.bottom() - px(8.))
        });
        let folded = |vcx: &mut gpui::VisualTestContext| config.read_with(vcx, |c, _| c.config().settings_sections_collapsed.clone());
        let rows = |vcx: &mut gpui::VisualTestContext| page.read_with(vcx, |p, _| p.navigation_scroll.children_count());
        let all = rows(vcx);
        vcx.simulate_click(blank, Default::default());
        vcx.run_until_parked();
        assert_eq!(folded(vcx), ["options"]);
        assert_eq!(rows(vcx), all - 4);
        page.read_with(vcx, |p, _| assert_eq!(p.tab, General));
        vcx.simulate_click(blank, Default::default());
        vcx.run_until_parked();
        assert!(folded(vcx).is_empty());
        assert_eq!(rows(vcx), all);

        page.update_in(vcx, |p, window, cx| {
            for id in ["options", "integrations", "app"] {
                p.toggle_nav_section(id, cx);
            }
            // Search shows matches from folded sections without unfolding them.
            p.search_field.update(cx, |f, cx| f.set_text("bold", false, cx));
            p.switch_tab(Shortcuts, false, cx);
            let caps = platform::host(cx).capabilities().clone();
            let (sections, _) = p.project_nav_sections("bold", &caps, cx);
            assert!(sections.iter().all(|s| s.collapsed.is_none()));
            assert_eq!(p.config.read(cx).config().settings_sections_collapsed.len(), 3);
            // Choosing a result, or going to a tab directly, opens only its own section.
            p.select_nav_tab(Shortcuts, window, cx);
            assert_eq!(p.config.read(cx).config().settings_sections_collapsed, ["integrations", "app"]);
            p.search_field.update(cx, |f, cx| f.set_text("", false, cx));
            p.set_tab(Sync, cx);
            assert_eq!(p.config.read(cx).config().settings_sections_collapsed, ["app"]);
            p.set_tab(About, cx);
            assert!(p.config.read(cx).config().settings_sections_collapsed.is_empty());
        });
    }

    #[gpui::test]
    fn settings_tab_motion_only_follows_committed_choices_and_keeps_focus_live(cx: &mut TestAppContext) {
        use SettingsTabId::{Appearance, Editor, General};
        cx.update(|cx| platform::install_platform(platform::create_host(), cx));
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let file_service = cx.new(|cx| FileService::new("/tmp/flowie-settings-motion.json".into(), None, config.clone(), rx, cx));
        let (page, vcx) = cx.add_window_view(|_, cx| SettingsPage::new(General, session, config, file_service, false, cx));
        page.update_in(vcx, |p, window, cx| {
            let reduced = platform::prefers_reduced_motion(cx);
            let started = |p: &SettingsPage| !p.body_motion.sample_at(0.0, false).is_settled();
            assert!(!started(p));
            p.select_nav_tab(Appearance, window, cx);
            assert_eq!(started(p), !reduced);
            assert!(p.focus.is_focused(window));

            p.begin_navigation(cx);
            p.set_tab(Editor, cx);
            assert!(!started(p));
            assert_eq!(p.route(), PageRoute::Settings(Appearance));
            p.close_compact_navigation(false, window, cx);
            assert_eq!(p.tab, Appearance);
            assert!(!started(p));

            p.begin_navigation(cx);
            p.set_tab(Editor, cx);
            p.close_compact_navigation(true, window, cx);
            assert_eq!(p.tab, Editor);
            assert_eq!(started(p), !reduced);
            assert!(p.focus.is_focused(window));

            p.settle_motion();
            assert!(!started(p));
            assert_eq!(p.tab, Editor);
            assert!(p.focus.is_focused(window));

            p.switch_tab(General, false, cx);
            assert!(!started(p));
            p.set_tab(General, cx);
            assert!(!started(p));
            cx.set_reduce_motion(true);
            p.set_tab(Editor, cx);
            assert!(!started(p));
        });
    }

    #[gpui::test]
    fn settings_escape_respects_priority_and_recording_excludes_page_context(cx: &mut TestAppContext) {
        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
        });
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let cfg_for_fs = config.clone();
        let file_service =
            cx.new(|cx| FileService::new(std::path::PathBuf::from("/tmp/flowie-test-settings-esc.json"), None, cfg_for_fs, rx, cx));
        let (page, vcx) = cx.add_window_view(|_, cx| SettingsPage::new(SettingsTabId::General, session, config, file_service, false, cx));

        let went_back = Rc::new(RefCell::new(0usize));
        let wb = went_back.clone();
        let _sub = vcx.update(|_, cx| {
            cx.subscribe(&page, move |_, ev: &PageEvent, _| {
                if matches!(ev, PageEvent::GoBack) {
                    *wb.borrow_mut() += 1;
                }
            })
        });

        let esc = CommandId::new("search.escape");
        let empty = CommandArgs::default();

        // 1. Recording excludes `Page` var and is cleared first on Escape.
        page.update_in(vcx, |p, window, cx| {
            p.recording = Some(RecordTarget::GlobalQuickCapture);
            p.open_select = Some("font-ui");
            p.font_search_field.update(cx, |f, cx| f.set_text("inter", false, cx));
            p.search_field.update(cx, |f, cx| f.set_text("sync", false, cx));
            let rec_ctx = p.key_contexts(cx);
            assert!(rec_ctx.names.contains(&"ShortcutRecorder"));
            assert!(!rec_ctx.vars.iter().any(|(k, _)| *k == "Page"));
            assert!(p.handle_command(&esc, &empty, window, cx).unwrap());
            assert!(p.recording.is_none());
            assert_eq!(p.open_select, Some("font-ui"));
        });
        assert_eq!(*went_back.borrow(), 0);

        // 2. Open select is dismissed next, resetting font search.
        page.update_in(vcx, |p, window, cx| {
            assert!(p.handle_command(&esc, &empty, window, cx).unwrap());
            assert!(p.open_select.is_none());
            assert_eq!(p.font_search_field.read(cx).text(), "");
            assert_eq!(p.search_field.read(cx).text(), "sync");
        });
        assert_eq!(*went_back.borrow(), 0);

        // 3. Non-empty active search is cleared next.
        page.update_in(vcx, |p, window, cx| {
            assert!(p.handle_command(&esc, &empty, window, cx).unwrap());
            assert_eq!(p.search_field.read(cx).text(), "");
        });
        assert_eq!(*went_back.borrow(), 0);

        // 4. Focused empty search blurs back to Settings without exiting.
        page.update_in(vcx, |p, window, cx| {
            p.search_field.update(cx, |f, cx| f.focus(window, cx));
            assert!(p.search_field.read(cx).is_focused(window));
            assert!(p.handle_command(&esc, &empty, window, cx).unwrap());
            assert!(!p.search_field.read(cx).is_focused(window));
        });
        assert_eq!(*went_back.borrow(), 0);

        // 5. Idle Escape emits GoBack.
        page.update_in(vcx, |p, window, cx| {
            assert!(p.handle_command(&esc, &empty, window, cx).unwrap());
        });
        assert_eq!(*went_back.borrow(), 1);
    }

    #[gpui::test]
    fn settings_nav_order_and_search_match_reorganized_tabs(cx: &mut TestAppContext) {
        cx.update(|cx| platform::install_platform(platform::create_host(), cx));
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let cfg = config.clone();
        let file_service = cx.new(|cx| FileService::new(std::path::PathBuf::from("/tmp/flowie-test-settings-nav.json"), None, cfg, rx, cx));
        let (page, vcx) = cx.add_window_view(|_, cx| SettingsPage::new(SettingsTabId::FIRST, session, config, file_service, false, cx));

        page.update_in(vcx, |p, _, cx| {
            assert_eq!(SettingsTabId::FIRST, SettingsTabId::General);
            assert_eq!(p.tab, SettingsTabId::General);

            let tabs = p.matching_tabs(cx);
            assert_eq!(
                tabs,
                vec![
                    SettingsTabId::General,
                    SettingsTabId::Appearance,
                    SettingsTabId::Editor,
                    SettingsTabId::Shortcuts,
                    SettingsTabId::Sync,
                    SettingsTabId::Agent,
                    SettingsTabId::About,
                ]
            );

            p.search_field.update(cx, |f, cx| f.set_text("language", false, cx));
            assert_eq!(p.matching_tabs(cx), vec![SettingsTabId::General]);

            p.search_field.update(cx, |f, cx| f.set_text("author id", false, cx));
            assert_eq!(p.matching_tabs(cx), vec![SettingsTabId::General]);

            p.search_field.update(cx, |f, cx| f.set_text("settings.json", false, cx));
            assert_eq!(p.matching_tabs(cx), vec![SettingsTabId::General, SettingsTabId::Appearance]);

            p.search_field.update(cx, |f, cx| f.set_text("line spacing", false, cx));
            assert_eq!(p.matching_tabs(cx), vec![SettingsTabId::Editor]);

            p.search_field.update(cx, |f, cx| f.set_text("software update", false, cx));
            assert_eq!(p.matching_tabs(cx), vec![SettingsTabId::About]);
        });

        use gpui::{OperatingSystem, PlatformInfo, PlatformTarget};
        for (os, target, wheel) in [
            (OperatingSystem::Linux, PlatformTarget::Native, true),
            (OperatingSystem::Windows, PlatformTarget::Native, true),
            (OperatingSystem::Mac, PlatformTarget::Native, false),
            (OperatingSystem::Linux, PlatformTarget::Web, false),
        ] {
            vcx.set_platform_info(PlatformInfo { os, target });
            page.update(vcx, |p, cx| {
                p.search_field.update(cx, |f, cx| f.set_text("mouse wheel", false, cx));
                assert_eq!(p.matching_tabs(cx).contains(&SettingsTabId::Appearance), wheel);
            });
        }
    }
}
