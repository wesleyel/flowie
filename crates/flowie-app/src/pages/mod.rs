//! Page abstraction, routing types, shared outline/auxiliary page metrics,
//! and object-safe `PageSlot` wrapper used by `PageHost`.

pub mod node_page;
pub mod settings;
pub mod trash;
pub mod whats_new;

use std::any::Any;
use std::rc::Rc;

use flowie_core::{BlockKind, NodeId};
use gpui::{div, prelude::*, px, AnyElement, App, Context, Div, Entity, Pixels, Render, SharedString, Window};

use crate::commands::schema::{BindingTarget, CommandArgs, CommandId};
use crate::commands::{CommandState, OverlayRequest, PaletteRequest, SettingsTabId};
use crate::config::LineSpacing;
use crate::i18n::t;
use crate::services::session::DocumentSession;
use crate::ui::button::{button, Variant};
use crate::ui::theme::{active_theme, Theme};

pub const HEADER_H: f32 = 44.0;
pub const TITLE_SIZE: f32 = 26.0;
pub const PAD_X: f32 = 36.0;
pub const INDENT: f32 = 24.0;
pub const FONT_SIZE: f32 = 15.0;
pub const LINE_H: f32 = 24.0;
pub const NOTE_FONT_SIZE: f32 = 13.0;
pub const NOTE_LINE_H: f32 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageRoute {
    Node(NodeId),
    Trash,
    WhatsNew,
    Settings(SettingsTabId),
}

#[derive(Clone, Debug, Default)]
pub struct PageKeyContext {
    pub names: Vec<&'static str>,
    pub vars: Vec<(&'static str, &'static str)>,
}

impl PageKeyContext {
    pub fn new(names: impl IntoIterator<Item = &'static str>) -> Self {
        Self { names: names.into_iter().collect(), vars: Vec::new() }
    }

    pub fn with_var(mut self, k: &'static str, v: &'static str) -> Self {
        self.vars.push((k, v));
        self
    }

    pub fn apply_to(&self, ctx: &mut gpui::KeyContext) {
        for name in &self.names {
            ctx.add(*name);
        }
        for (k, v) in &self.vars {
            ctx.set(*k, *v);
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PageViewState {
    pub scroll_y: f32,
    pub focus_node: Option<NodeId>,
    pub caret: Option<usize>,
    pub settings_tab: Option<SettingsTabId>,
}

/// Optional page-scoped theme override applied uniformly by `PageHost` via `ActiveTheme` + `ThemeScope`.
#[derive(Clone, Default)]
pub struct ThemeScope {
    pub override_fn: Option<Rc<dyn Fn(Theme) -> Theme>>,
}

impl ThemeScope {
    pub fn resolve(&self, base: Theme) -> Theme {
        match &self.override_fn {
            Some(f) => f(base),
            None => base,
        }
    }
}

/// Events emitted by any active `Page` entity up to `PageHost` / `AppShell`.
#[derive(Clone, Debug)]
pub enum PageEvent {
    Navigate(PageRoute),
    GoBack,
    GoForward,
    FocusRestoreAndOpen { parent: NodeId, focus_node: NodeId },
    OpenPalette(PaletteRequest),
    OpenOverlay(OverlayRequest),
    OpenContextMenu { anchor: gpui::Point<Pixels>, root: NodeId, ids: Vec<NodeId> },
    OpenFormatMenu { anchor: gpui::Point<Pixels>, node: NodeId, sel: std::ops::Range<usize> },
    ShowImagePreview { key: String },
    Dispatch(BindingTarget),
    Toast(String),
    ResetWorkspace,
    StateInvalidated,
}

/// Unified page contract implemented by every first-class view in `PageHost`.
pub trait Page: Render + gpui::EventEmitter<PageEvent> + 'static {
    fn route(&self) -> PageRoute;
    fn title(&self, session: &DocumentSession) -> String;

    fn theme_scope(&self) -> ThemeScope {
        ThemeScope::default()
    }

    fn key_contexts(&self, cx: &App) -> PageKeyContext;

    fn render_header(&mut self, can_back: bool, can_forward: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement;

    fn capture_view_state(&self, cx: &App) -> PageViewState;

    fn restore_view_state(&mut self, state: &PageViewState, window: &mut Window, cx: &mut Context<Self>);

    fn focus_in(&mut self, window: &mut Window, cx: &mut Context<Self>);

    fn on_deactivate(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    fn command_state(&self, _id: &CommandId, _args: &CommandArgs, _cx: &App) -> CommandState {
        CommandState { enabled: false, checked: false, label_override: None }
    }

    fn handle_command(
        &mut self,
        _id: &CommandId,
        _args: &CommandArgs,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Result<bool, String> {
        Ok(false)
    }
}

/// Object-safe wrapper allowing `PageHost` to store any active `Entity<P: Page>` uniformly.
pub trait PageSlot {
    fn route(&self, cx: &App) -> PageRoute;
    fn title(&self, session: &DocumentSession, cx: &App) -> String;
    fn resolve_theme(&self, base: Theme, cx: &App) -> Theme;
    fn key_contexts(&self, cx: &App) -> PageKeyContext;
    fn render_header(&mut self, can_back: bool, can_forward: bool, window: &mut Window, cx: &mut App) -> AnyElement;
    fn render_body(&self) -> AnyElement;
    fn capture_view_state(&self, cx: &App) -> PageViewState;
    fn restore_view_state(&mut self, state: &PageViewState, window: &mut Window, cx: &mut App);
    fn focus_in(&mut self, window: &mut Window, cx: &mut App);
    fn on_deactivate(&mut self, window: &mut Window, cx: &mut App);
    fn command_state(&self, id: &CommandId, args: &CommandArgs, cx: &App) -> CommandState;
    fn handle_command(&mut self, id: &CommandId, args: &CommandArgs, window: &mut Window, cx: &mut App) -> Result<bool, String>;
    fn entity_id(&self) -> gpui::EntityId;
    fn subscribe_events(&self, cx: &mut App, handler: Box<dyn Fn(&PageEvent, &mut App) + 'static>) -> gpui::Subscription;
    fn as_any(&self) -> &dyn Any;
}

impl<P: Page> PageSlot for Entity<P> {
    fn route(&self, cx: &App) -> PageRoute {
        self.read(cx).route()
    }

    fn title(&self, session: &DocumentSession, cx: &App) -> String {
        self.read(cx).title(session)
    }

    fn resolve_theme(&self, base: Theme, cx: &App) -> Theme {
        self.read(cx).theme_scope().resolve(base)
    }

    fn key_contexts(&self, cx: &App) -> PageKeyContext {
        self.read(cx).key_contexts(cx)
    }

    fn render_header(&mut self, can_back: bool, can_forward: bool, window: &mut Window, cx: &mut App) -> AnyElement {
        self.update(cx, |page, cx| page.render_header(can_back, can_forward, window, cx))
    }

    fn render_body(&self) -> AnyElement {
        self.clone().into_any_element()
    }

    fn capture_view_state(&self, cx: &App) -> PageViewState {
        self.read(cx).capture_view_state(cx)
    }

    fn restore_view_state(&mut self, state: &PageViewState, window: &mut Window, cx: &mut App) {
        self.update(cx, |page, cx| page.restore_view_state(state, window, cx));
    }

    fn focus_in(&mut self, window: &mut Window, cx: &mut App) {
        self.update(cx, |page, cx| page.focus_in(window, cx));
    }

    fn on_deactivate(&mut self, window: &mut Window, cx: &mut App) {
        self.update(cx, |page, cx| page.on_deactivate(window, cx));
    }

    fn command_state(&self, id: &CommandId, args: &CommandArgs, cx: &App) -> CommandState {
        self.read(cx).command_state(id, args, cx)
    }

    fn handle_command(&mut self, id: &CommandId, args: &CommandArgs, window: &mut Window, cx: &mut App) -> Result<bool, String> {
        self.update(cx, |page, cx| page.handle_command(id, args, window, cx))
    }

    fn entity_id(&self) -> gpui::EntityId {
        Entity::entity_id(self)
    }

    fn subscribe_events(&self, cx: &mut App, handler: Box<dyn Fn(&PageEvent, &mut App) + 'static>) -> gpui::Subscription {
        cx.subscribe(self, move |_, event: &PageEvent, cx| handler(event, cx))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

// ------------------------------------------------------------------ shared UI helpers for pages

pub fn row_metrics_with(kind: BlockKind, spacing: LineSpacing) -> (f32, f32, f32) {
    let (fs, base_lh, base_top) = match kind {
        BlockKind::H1 => (22.0, 32.0, 8.0),
        BlockKind::H2 => (18.5, 28.0, 6.0),
        BlockKind::H3 => (16.5, 26.0, 4.0),
        BlockKind::Code => (13.0, 21.0, 3.0),
        _ => (FONT_SIZE, LINE_H, 3.0),
    };
    (fs, spacing.scale_line_h(base_lh), base_top + spacing.extra_row_pad())
}

pub fn bullet_row_with(depth: u16, top_pad: f32, bottom_pad: f32) -> Div {
    div().relative().flex().items_start().pl(px(PAD_X + depth as f32 * INDENT)).pr(px(PAD_X)).pt(px(top_pad)).pb(px(bottom_pad))
}

pub fn indent_guides(depth: u16, theme: Theme) -> impl Iterator<Item = Div> {
    (0..depth).map(move |level| div().absolute().top_0().bottom_0().left(px(PAD_X + level as f32 * INDENT + 8.5)).w(px(1.)).bg(theme.guide))
}

pub fn bullet_dot(theme: Theme, folded: bool, mirror: bool, completed: bool) -> Div {
    div()
        .size(px(17.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .when(folded, |dot| dot.bg(theme.bullet_ring))
        .when(mirror, |dot| dot.border_1().border_color(theme.accent.opacity(0.7)))
        .hover(|style| style.bg(theme.bullet_ring))
        .child(div().size(px(6.)).rounded_full().bg(if completed { theme.faint } else { theme.bullet }))
}

pub fn in_content_column(max_width_px: Option<f32>, item: AnyElement) -> AnyElement {
    match max_width_px {
        None => item,
        Some(max) => div().w_full().flex().justify_center().child(div().w_full().max_w(px(max)).child(item)).into_any_element(),
    }
}

pub fn render_auxiliary_header<P: Page>(title: impl Into<SharedString>, can_back: bool, can_forward: bool, cx: &Context<P>) -> AnyElement {
    let theme = active_theme(cx);
    let back_fg = if can_back { theme.text } else { theme.faint };
    let fwd_fg = if can_forward { theme.text } else { theme.faint };
    div()
        .h(px(HEADER_H))
        .flex_none()
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .border_b_1()
        .border_color(theme.divider)
        .child(
            button(theme, "page-back", Variant::Plain)
                .w(px(26.))
                .h(px(26.))
                .when(!can_back, |b| b.cursor_default().hover(|s| s))
                .child(crate::ui::icons::icon("chevron-left", crate::ui::icons::MD, back_fg))
                .when(can_back, |b| {
                    b.on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(PageEvent::GoBack);
                    }))
                }),
        )
        .child(
            button(theme, "page-forward", Variant::Plain)
                .w(px(26.))
                .h(px(26.))
                .when(!can_forward, |b| b.cursor_default().hover(|s| s))
                .child(crate::ui::icons::icon("chevron-right", crate::ui::icons::MD, fwd_fg))
                .when(can_forward, |b| {
                    b.on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(PageEvent::GoForward);
                    }))
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(14.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.text)
                .overflow_hidden()
                .whitespace_nowrap()
                .child(title.into()),
        )
        .child(
            button(theme, "aux-back-btn", Variant::Plain)
                .child(crate::ui::icons::icon("arrow-left", crate::ui::icons::SM, Variant::Plain.fg(theme)))
                .child(t!("common.back"))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(PageEvent::GoBack);
                })),
        )
        .into_any_element()
}

pub fn render_auxiliary_title<P: Page>(title: impl Into<SharedString>, back_id: &'static str, theme: Theme, cx: &Context<P>) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .pt_2()
        .pb_3()
        .child(div().text_size(px(TITLE_SIZE)).line_height(px(TITLE_SIZE * 1.35)).font_weight(gpui::FontWeight::BOLD).child(title.into()))
        .child(
            button(theme, back_id, Variant::Plain)
                .child(crate::ui::icons::icon("arrow-left", crate::ui::icons::SM, Variant::Plain.fg(theme)))
                .child(t!("common.back"))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(PageEvent::GoBack);
                })),
        )
}

pub fn scroll_handle_page(scroll: &gpui::ScrollHandle, dir: i32) {
    let cur = f32::from(scroll.offset().y);
    let page = f32::from(scroll.bounds().size.height).max(200.) * 0.85;
    scroll.set_offset(gpui::point(px(0.), px((cur - dir as f32 * page).min(0.))));
}

pub fn scroll_handle_edge(scroll: &gpui::ScrollHandle, bottom: bool) {
    let y = if bottom { -f32::from(scroll.max_offset().y) } else { 0.0 };
    scroll.set_offset(gpui::point(px(0.), px(y)));
}
