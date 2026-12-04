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

use crate::command_schema::{BindingTarget, CommandArgs, CommandId};
use crate::commands::{CommandState, OverlayRequest, PaletteRequest, SettingsTabId};
use crate::components::Button;
use crate::config::LineSpacing;
use crate::i18n::t;
use crate::services::session::DocumentSession;
use crate::ui::styled::h_flex;
use crate::ui::theme::{ActiveTheme, ContentMetrics, Theme};

// Outline layout. Text sizes and line heights come from `theme.content`, which follows
// the content font size; the gutters stay fixed so indentation reads the same at any size.
pub const HEADER_H: f32 = 44.0;
pub const PAD_X: f32 = 20.0;
pub const INDENT: f32 = 24.0;
pub const COMPACT_WIDTH: f32 = 600.0;

pub fn is_compact(window: &Window) -> bool {
    f32::from(window.viewport_size().width) < COMPACT_WIDTH
}

pub fn is_touch_ui(cx: &App) -> bool {
    crate::platform::host(cx).capabilities().supports_touch_ui
}

/// Horizontal padding, per-level indent, and max displayed depth for the current viewport.
/// Narrow screens use tighter gutters and cap depth so deep bullets keep at least ~55% of width.
pub fn indent_metrics(viewport_w: f32, compact: bool) -> (f32, f32, u16) {
    if !compact {
        return (PAD_X, INDENT, u16::MAX);
    }
    let pad_x = 24.0;
    let indent = 16.0;
    let room = (viewport_w * 0.45 - pad_x * 2.0 - 20.0).max(0.0);
    let max_depth = (room / indent).floor().max(1.0) as u16;
    (pad_x, indent, max_depth)
}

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
    /// An outline page's scroll as a row, which survives the page being rebuilt.
    pub anchor: Option<crate::pages::node_page::navigation::PageScroll>,
    pub focus_node: Option<NodeId>,
    pub caret: Option<usize>,
    /// The caret was in `focus_node`'s note rather than its text.
    pub in_note: bool,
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

/// Font size, line height and top pad of an outline row of `kind`.
pub fn row_metrics_with(kind: BlockKind, spacing: LineSpacing, content: &ContentMetrics) -> (f32, f32, f32) {
    let m = match kind {
        BlockKind::H1 => content.h1,
        BlockKind::H2 => content.h2,
        BlockKind::H3 => content.h3,
        BlockKind::Code => content.code,
        _ => content.body,
    };
    (m.size, spacing.scale_line_h(m.line_height), m.top_pad + spacing.extra_row_pad())
}

/// Font size and line height of a row's note.
pub fn note_metrics(spacing: LineSpacing, content: &ContentMetrics) -> (f32, f32) {
    (content.note.size, spacing.scale_line_h(content.note.line_height))
}

pub fn bullet_row_with(depth: u16, top_pad: f32, bottom_pad: f32) -> Div {
    bullet_row_with_metrics(depth, PAD_X, INDENT, u16::MAX, top_pad, bottom_pad)
}

pub fn bullet_row_with_metrics(depth: u16, pad_x: f32, indent: f32, max_depth: u16, top_pad: f32, bottom_pad: f32) -> Div {
    let shown = depth.min(max_depth) as f32;
    div().relative().flex().items_start().pl(px(pad_x + shown * indent)).pr(px(pad_x)).pt(px(top_pad)).pb(px(bottom_pad))
}

pub fn indent_guides(depth: u16, theme: Theme) -> impl Iterator<Item = Div> {
    indent_guides_with_metrics(depth, PAD_X, INDENT, u16::MAX, theme)
}

pub fn indent_guides_with_metrics(depth: u16, pad_x: f32, indent: f32, max_depth: u16, theme: Theme) -> impl Iterator<Item = Div> {
    let shown = depth.min(max_depth);
    (0..shown).map(move |level| {
        div().absolute().top_0().bottom_0().left(px(pad_x + level as f32 * indent + 8.5)).w(px(1.)).bg(theme.colors.guide)
    })
}

pub fn bullet_dot(theme: Theme, folded: bool, mirror: bool, completed: bool) -> Div {
    div()
        .size(px(17.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .when(folded, |dot| dot.bg(theme.colors.bullet_ring))
        .when(mirror, |dot| dot.border_1().border_color(theme.colors.accent.opacity(0.7)))
        .hover(|style| style.bg(theme.colors.bullet_ring))
        .child(div().size(px(6.)).rounded_full().bg(if completed { theme.colors.faint } else { theme.colors.bullet }))
}

pub fn in_content_column(max_width_px: Option<f32>, item: AnyElement) -> AnyElement {
    match max_width_px {
        None => item,
        Some(max) => div().w_full().flex().justify_center().child(div().w_full().max_w(px(max)).child(item)).into_any_element(),
    }
}

pub fn header_side_pad(max_width: Option<f32>, window: &Window) -> f32 {
    let viewport_w = f32::from(window.viewport_size().width);
    let outer_gap = max_width.map_or(0., |max| ((viewport_w - max) * 0.5).max(0.));
    (16.0 - outer_gap).max(0.)
}

pub fn render_auxiliary_header<P: Page>(
    title: impl Into<SharedString>,
    left_pad: f32,
    right_pad: f32,
    max_width: Option<f32>,
    cx: &Context<P>,
) -> AnyElement {
    let theme = cx.theme();
    let inner = h_flex()
        .w_full()
        .pl(px(left_pad))
        .pr(px(right_pad))
        .pt(px(10.))
        .pb(px(6.))
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(13.))
                .line_height(px(20.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(theme.colors.text)
                .overflow_hidden()
                .whitespace_nowrap()
                .child(title.into()),
        )
        .child(Button::plain("aux-back-btn", t!("common.back")).icon("arrow-left").on_click(cx.listener(|_, _, _, cx| {
            cx.emit(PageEvent::GoBack);
        })))
        .into_any_element();

    div().w_full().flex_none().child(in_content_column(max_width, inner)).into_any_element()
}

pub fn render_auxiliary_title(title: impl Into<SharedString>, theme: &Theme) -> Div {
    let t = theme.content.title;
    div().pt_2().pb_3().child(
        div()
            .font_family(theme.fonts.content)
            .text_size(px(t.size))
            .line_height(px(t.line_height))
            .font_weight(gpui::FontWeight::BOLD)
            .child(title.into()),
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
