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

use gpui::{div, prelude::*, px, AnyElement, App, Context, Entity, EventEmitter, FocusHandle, KeyDownEvent, Render, ScrollHandle, Window};

use crate::command_schema::{CommandArgs, CommandId};
use crate::commands::keymap;
use crate::commands::{CommandState, SettingsTabId};
use crate::components::{IconSlot, ListRow, ScrollArea, TextField, TextFieldEvent};
use crate::config::{ConfigEvent, ConfigStore, FontRole};
use crate::i18n::t;
use crate::pages::{
    header_side_pad, render_auxiliary_header, scroll_handle_edge, scroll_handle_page, Page, PageEvent, PageKeyContext, PageRoute,
    PageViewState,
};
use crate::platform;
use crate::services::file_service::FileService;
use crate::services::session::{DocumentSession, SessionEvent};
use crate::text::selectable::SelectableText;
use crate::ui::icons::MD;
use crate::ui::styled::v_flex;
use crate::ui::theme::ActiveTheme;

use shortcuts::Recording;

pub struct SettingsPage {
    session: Entity<DocumentSession>,
    config: Entity<ConfigStore>,
    file_service: Entity<FileService>,
    pub tab: SettingsTabId,
    scroll: ScrollHandle,
    focus: FocusHandle,
    tray_available: bool,
    recording: Option<Recording>,
    author_name_field: Entity<TextField>,
    sync_server_field: Entity<TextField>,
    sync_token_field: Entity<TextField>,
    shortcut_search_field: Entity<TextField>,
    /// The font slot whose picker is open on the Appearance tab.
    font_picker: Option<FontRole>,
    font_search_field: Entity<TextField>,
    /// Installed font families, read when a picker first opens.
    font_names: Option<std::rc::Rc<Vec<gpui::SharedString>>>,
    labels: HashMap<&'static str, Entity<SelectableText>>,
    _subscriptions: Vec<gpui::Subscription>,
}

impl SettingsPage {
    pub fn new(
        tab: SettingsTabId,
        session: Entity<DocumentSession>,
        config: Entity<ConfigStore>,
        file_service: Entity<FileService>,
        tray_available: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial = config.read(cx).config().clone();
        let initial_author_placeholder = {
            let os_name = platform::host(cx).full_user_name();
            if os_name.is_empty() {
                t!("settings.general.author_name.label").to_string()
            } else {
                os_name
            }
        };

        let author_name_field = cx.new(|cx| {
            TextField::new(cx).with_text(initial.author.name.clone()).with_placeholder(initial_author_placeholder).with_width(260.0)
        });
        let sync_server_field = cx.new(|cx| {
            TextField::new(cx).with_text(initial.sync.server.clone()).with_placeholder("https://sync.example.com").with_width(340.0)
        });
        let sync_token_field = cx.new(|cx| {
            TextField::new(cx)
                .with_text(initial.sync.token.clone())
                .with_placeholder(t!("settings.sync.token.placeholder"))
                .with_secret(true)
                .with_wrap(true)
                .with_width(340.0)
        });
        let shortcut_search_field = cx.new(|cx| {
            TextField::new(cx)
                .with_placeholder(t!("settings.shortcuts.search"))
                .with_leading_icon("search")
                .with_clear_button(true)
                .with_width(210.0)
        });

        let font_search_field = cx.new(|cx| {
            TextField::new(cx)
                .with_placeholder(t!("settings.appearance.font.search"))
                .with_leading_icon("search")
                .with_clear_button(true)
                .with_width(260.0)
        });
        let sub_font_search = cx.subscribe(&font_search_field, |this, _, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Changed(_) => cx.notify(),
            TextFieldEvent::Escape => {
                this.font_picker = None;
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
        let sub_search = cx.subscribe(&shortcut_search_field, |this, _, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Changed(_) => cx.notify(),
            TextFieldEvent::Escape => {
                this.shortcut_search_field.update(cx, |f, cx| f.set_text("", false, cx));
                cx.notify();
            }
            TextFieldEvent::Submitted(_) | TextFieldEvent::Blurred => {}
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

        Self {
            session,
            config,
            file_service,
            tab,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            tray_available,
            recording: None,
            author_name_field,
            sync_server_field,
            sync_token_field,
            shortcut_search_field,
            font_picker: None,
            font_search_field,
            font_names: None,
            labels: HashMap::new(),
            _subscriptions: vec![sub_author, sub_server, sub_token, sub_search, sub_font_search, sub_config, sub_session],
        }
    }

    pub fn set_tab(&mut self, tab: SettingsTabId, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            self.recording = None;
            self.font_picker = None;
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

    fn handle_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(recording) = self.recording else {
            return;
        };
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        let plain = !(m.platform || m.control || m.alt || m.shift);
        if plain && ks.key == "escape" {
            self.recording = None;
        } else if plain && ks.key == "backspace" {
            self.recording = None;
            self.finish_recording(recording, None, cx);
        } else if !["shift", "control", "alt", "platform", "function", "fn"].contains(&ks.key.as_str()) {
            self.recording = None;
            let mut stroke = String::new();
            if m.control {
                stroke.push_str("ctrl-");
            }
            if m.alt {
                stroke.push_str("alt-");
            }
            if m.shift {
                stroke.push_str("shift-");
            }
            if m.platform {
                stroke.push_str("cmd-");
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
        let Some(recording) = self.recording.take() else {
            return false;
        };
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
        PageRoute::Settings(self.tab)
    }

    fn title(&self, _session: &DocumentSession) -> String {
        t!("settings.heading").to_string()
    }

    fn key_contexts(&self, _cx: &App) -> PageKeyContext {
        let ctx = PageKeyContext::new(["Settings"]).with_var("Page", "Settings");
        if self.recording.is_some() {
            PageKeyContext::new(["Settings", "ShortcutRecorder"]).with_var("Page", "Settings")
        } else {
            ctx
        }
    }

    fn render_header(&mut self, _can_back: bool, _can_forward: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let max_width = self.config.read(cx).config().content_width.max_px();
        let side_pad = header_side_pad(max_width, window);
        // Align the header title with the tab icons inside `ListRow` (`px_2` = 8px inset).
        render_auxiliary_header(t!("settings.heading"), side_pad + 8., side_pad, max_width, cx)
    }

    fn capture_view_state(&self, _cx: &App) -> PageViewState {
        PageViewState { scroll_y: -f32::from(self.scroll.offset().y), settings_tab: Some(self.tab), ..Default::default() }
    }

    fn restore_view_state(&mut self, state: &PageViewState, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = state.settings_tab {
            self.tab = tab;
        }
        self.recording = None;
        self.scroll.set_offset(gpui::point(px(0.), px(-state.scroll_y)));
        self.focus_in(window, cx);
    }

    fn focus_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }

    fn on_deactivate(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.recording = None;
        self.apply_sync_config(cx);
    }

    fn command_state(&self, id: &CommandId, _args: &CommandArgs, _cx: &App) -> CommandState {
        match id.as_str() {
            "search.escape" | "nav.page_up" | "nav.page_down" | "nav.scroll_top" | "nav.scroll_bottom" => CommandState::default(),
            _ => CommandState { enabled: false, checked: false, label_override: None },
        }
    }

    fn handle_command(
        &mut self,
        id: &CommandId,
        _args: &CommandArgs,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool, String> {
        match id.as_str() {
            "search.escape" => {
                if self.recording.take().is_some() {
                    cx.notify();
                    return Ok(true);
                }
                cx.emit(PageEvent::GoBack);
                Ok(true)
            }
            "nav.page_up" => {
                scroll_handle_page(&self.scroll, -1);
                Ok(true)
            }
            "nav.page_down" => {
                scroll_handle_page(&self.scroll, 1);
                Ok(true)
            }
            "nav.scroll_top" => {
                scroll_handle_edge(&self.scroll, false);
                Ok(true)
            }
            "nav.scroll_bottom" => {
                scroll_handle_edge(&self.scroll, true);
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let caps = platform::host(cx).capabilities().clone();
        let tab = self.tab;
        let mut tabs = vec![
            (SettingsTabId::General, t!("settings.tab.general"), "user"),
            (SettingsTabId::Editor, t!("settings.tab.editor"), "notebook-pen"),
            (SettingsTabId::Shortcuts, t!("settings.tab.shortcuts"), "keyboard"),
            (SettingsTabId::Appearance, t!("settings.tab.appearance"), "sun-moon"),
        ];
        if caps.supports_local_mcp {
            tabs.push((SettingsTabId::Agent, t!("settings.tab.agent"), "bot"));
        }
        tabs.extend([(SettingsTabId::Sync, t!("settings.tab.sync"), "cloud"), (SettingsTabId::About, t!("settings.tab.about"), "info")]);

        let max_width = self.config.read(cx).config().content_width.max_px();
        let side_pad = header_side_pad(max_width, window);
        let sidebar = v_flex()
            .w(px(190.))
            .flex_none()
            .pl(px(side_pad))
            .pr_4()
            .py_3()
            .gap_1()
            .border_r_1()
            .border_color(theme.colors.divider)
            .children(tabs.into_iter().map(|(t_id, label, icon)| {
                let on = t_id == tab;
                ListRow::new(icon, on)
                    .child(IconSlot::new(icon).size(MD).color(if on { theme.colors.on_accent } else { theme.colors.accent }))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_tab(t_id, cx);
                    }))
            }));

        let scroll = self.scroll.clone();
        let content = match tab {
            SettingsTabId::General => self.render_general(window, cx),
            SettingsTabId::Editor => self.render_editor(cx),
            SettingsTabId::Shortcuts => self.render_shortcuts(window, cx),
            SettingsTabId::Appearance => self.render_appearance(window, cx),
            SettingsTabId::Agent => self.render_agent(cx),
            SettingsTabId::Sync => self.render_sync(window, cx),
            SettingsTabId::About => self.render_about(cx),
        };
        let content = if tab == SettingsTabId::Shortcuts {
            content
        } else {
            ScrollArea::new("settings-bar", &scroll, content).size_full().into_any_element()
        };

        div()
            .id("settings-page")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .justify_center()
            .bg(theme.colors.bg)
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(
                div()
                    .w_full()
                    .when_some(max_width, |d, max| d.max_w(px(max)))
                    .h_full()
                    .flex()
                    .child(sidebar)
                    .child(v_flex().flex_1().min_w_0().h_full().child(content)),
            )
    }
}
