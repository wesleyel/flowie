//! The page abstraction shared across page crates (`flowie-outline`, `flowie-settings`),
//! overlays, and `PageHost`: routing types, scroll/zoom view state, `PageEvent`, the
//! object-safe `PageSlot` wrapper, and shared outline/auxiliary page layout helpers.

use std::any::Any;
use std::rc::Rc;

use flowie_core::{BlockKind, NodeId};
use gpui::{div, prelude::*, px, AnyElement, App, Context, Div, Entity, Pixels, Render, SharedString, Window};

use crate::services::session::DocumentSession;
use flowie_ui::command_schema::{BindingTarget, CommandArgs, CommandId, CommandState, OverlayRequest, PaletteRequest, SettingsTabId};
use flowie_ui::components::Button;
use flowie_ui::config::LineSpacing;
use flowie_ui::i18n::t;
use flowie_ui::ui::styled::h_flex;
use flowie_ui::ui::theme::{ActiveTheme, ContentMetrics, Theme};

// Outline layout. Text sizes and line heights come from `theme.content`, which follows
// the content font size. The outer paper inset stays fixed at every depth.
pub const HEADER_H: f32 = 44.0;
pub const PAD_X: f32 = 20.0;
pub const INDENT: f32 = 24.0;
pub const OUTLINE_MARKER_GAP: f32 = 6.0;

pub fn outline_marker_width(content: &ContentMetrics) -> f32 {
    content.len(18.)
}

/// A single grid for the visible hierarchy, its guides and drag targets.
/// A default-font phone or a wider page retains the original 24 px pitch.
/// In a tight column, leave roughly six em for an ISO date six levels in.
/// Never squeeze a level below the 18 px disclosure hit area.
#[derive(Clone, Copy)]
pub(crate) struct OutlineGrid {
    pitch: f32,
}

impl OutlineGrid {
    pub(crate) fn new(column: f32, content: &ContentMetrics) -> Self {
        let available = column - 2. * PAD_X - outline_marker_width(content) - OUTLINE_MARKER_GAP;
        let pitch = ((available - 6. * content.body.size) / 6.).round().clamp(18., INDENT);
        Self { pitch }
    }

    pub(crate) fn left(self, depth: u16) -> f32 {
        PAD_X + f32::from(depth) * self.pitch
    }

    pub(crate) fn drop_depth(self, x: f32) -> u16 {
        ((x - PAD_X) / self.pitch).floor().max(0.) as u16
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollRow {
    Header,
    Bullet(NodeId),
    Footer,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageScroll {
    pub row: ScrollRow,
    pub offset: Pixels,
    // Visible ancestors (nearest first), then the neighboring occurrences. The old index
    // also gives us a nearby row if an entire branch was removed.
    pub nearby: Vec<NodeId>,
    pub index: usize,
}

impl PageScroll {
    pub fn encode(&self, zoom: NodeId) -> String {
        let row = match self.row {
            ScrollRow::Header => zoom.to_string(),
            ScrollRow::Bullet(id) => id.to_string(),
            ScrollRow::Footer => "footer".to_owned(),
        };
        let mut s = format!("{zoom}:{row}:{}:{}", f32::from(self.offset), self.index);
        for id in &self.nearby {
            use std::fmt::Write as _;
            write!(s, ":{id}").unwrap();
        }
        s
    }

    pub fn decode(v: &str) -> Option<(NodeId, Self)> {
        let mut it = v.split(':');
        let zoom = it.next()?.parse().ok()?;
        let row = match it.next()? {
            "footer" => ScrollRow::Footer,
            id => match id.parse().ok()? {
                id if id == zoom => ScrollRow::Header,
                id => ScrollRow::Bullet(id),
            },
        };
        let offset: f32 = it.next()?.parse().ok()?;
        if !offset.is_finite() || offset < 0. {
            return None;
        }
        // Older workspaces store just zoom, row and offset.
        let index = it.next().map(str::parse).transpose().ok()?.unwrap_or(0);
        let nearby = it.map(str::parse).collect::<Result<_, _>>().ok()?;
        Some((zoom, Self { row, offset: px(offset), nearby, index }))
    }
}

/// The outline occurrence through which this visit was reached. Going up consumes one
/// level. Back and Forward restore the chain belonging to that particular visit.
#[derive(Clone, Debug)]
pub struct ZoomOrigin {
    pub parent: NodeId,
    pub entry: NodeId,
    pub up: NodeId,
    pub screen_y: Option<Pixels>,
    pub outer: Option<Rc<ZoomOrigin>>,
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

#[derive(Clone, Debug, PartialEq)]
pub struct SavedEdit {
    pub target: flowie_editor::Target,
    pub selection: std::ops::Range<usize>,
    pub reversed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PageViewState {
    pub scroll_y: f32,
    /// An outline page's scroll as a row, which survives the page being rebuilt.
    pub anchor: Option<PageScroll>,
    pub edit: Option<SavedEdit>,
    pub zoom_origin: Option<Rc<ZoomOrigin>>,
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
    FocusRestoreAndOpen {
        parent: NodeId,
        focus_node: NodeId,
    },
    OpenPalette(PaletteRequest),
    OpenOverlay(OverlayRequest),
    OpenContextMenu {
        anchor: gpui::Point<Pixels>,
        root: NodeId,
        ids: Vec<NodeId>,
    },
    OpenFormatMenu {
        anchor: gpui::Point<Pixels>,
        node: NodeId,
        sel: std::ops::Range<usize>,
    },
    ShowImagePreview {
        key: String,
    },
    /// Save `bytes` as a file the user picks (a download on the web).
    SaveFile {
        file_name: String,
        mime: &'static str,
        bytes: Vec<u8>,
    },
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

/// Section breaks belong to the page, not to the highlight behind the heading.
pub(crate) fn section_gap(kind: BlockKind, content: &ContentMetrics) -> f32 {
    match kind {
        BlockKind::H1 => content.len(6.),
        BlockKind::H2 => content.len(3.),
        BlockKind::H3 => content.len(1.),
        _ => 0.,
    }
}

/// Font size, line height and top pad of an outline row of `kind`.
pub fn row_metrics_with(kind: BlockKind, spacing: LineSpacing, content: &ContentMetrics) -> (f32, f32, f32) {
    let m = match kind {
        BlockKind::H1 => content.h1,
        BlockKind::H2 => content.h2,
        BlockKind::H3 => content.h3,
        BlockKind::Code => content.code,
        _ => content.body,
    };
    (m.size, spacing.scale_line_h(m.line_height), m.top_pad + spacing.extra_row_pad() + section_gap(kind, content))
}

/// Font size and line height of a row's note.
pub fn note_metrics(spacing: LineSpacing, content: &ContentMetrics) -> (f32, f32) {
    (content.note.size, spacing.scale_line_h(content.note.line_height))
}

pub fn bullet_row_with(left: f32, top_pad: f32, bottom_pad: f32) -> Div {
    div().relative().flex().items_start().pl(px(left)).pr(px(PAD_X)).pt(px(top_pad)).pb(px(bottom_pad))
}

/// Each ancestor owns a continuous spine through wrapped text, notes and
/// pictures. Only split the immediate parent's line behind a disclosure.
/// A note may lead into a visible child; start its spine under the marker
/// so that it joins the child's guide at the same pixel.
pub(crate) fn indent_guides(
    depth: u16,
    grid: OutlineGrid,
    theme: Theme,
    disclosure: Option<(f32, f32)>,
    note_start: Option<f32>,
) -> impl Iterator<Item = Div> {
    let center = (outline_marker_width(&theme.content) - 1.) / 2.;
    let ink = theme.colors.guide;
    let guide = move |level: u16| div().absolute().left(px(grid.left(level) + center)).w(px(1.)).bg(ink);
    let gap = disclosure.filter(|_| depth > 0);
    let tail = gap.map(|(_, end)| guide(depth - 1).top(px(end)).bottom_0());
    (0..depth)
        .map(move |level| {
            let line = guide(level).top_0();
            match gap {
                Some((start, _)) if level + 1 == depth => line.h(px(start)),
                _ => line.bottom_0(),
            }
        })
        .chain(tail)
        .chain(note_start.map(|start| guide(depth).top(px(start)).bottom_0()))
}

pub fn bullet_dot(theme: Theme, content: &ContentMetrics, folded: bool, mirror: bool, completed: bool) -> Div {
    let marker = div().rounded_full().size(px(content.len(if mirror { 8. } else { 6. })));
    let marker = if mirror {
        marker.border_1().border_color(if completed { theme.colors.muted } else { theme.colors.accent })
    } else {
        marker.bg(if completed { theme.colors.faint } else { theme.colors.bullet })
    };
    div()
        .size(px(content.len(17.)))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .when(folded, |dot| dot.bg(theme.colors.row_selected))
        .hover(|style| style.bg(theme.colors.bullet_ring))
        .child(marker)
}

pub fn in_content_column(max_width_px: Option<f32>, item: AnyElement) -> AnyElement {
    match max_width_px {
        None => item,
        Some(max) => div().w_full().flex().justify_center().child(div().w_full().max_w(px(max)).child(item)).into_any_element(),
    }
}

pub fn header_side_pad(max_width: Option<f32>, window: &Window) -> f32 {
    header_side_pad_for(max_width, f32::from(window.viewport_size().width))
}

pub fn header_side_pad_for(max_width: Option<f32>, available_w: f32) -> f32 {
    let outer_gap = max_width.map_or(0., |max| ((available_w - max) * 0.5).max(0.));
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
        .h(px(HEADER_H))
        .pl(px(left_pad))
        .pr(px(right_pad))
        .gap_2()
        .child(Button::plain("aux-back-btn", t!("common.back")).icon("arrow-left").on_click(cx.listener(|_, _, _, cx| {
            cx.emit(PageEvent::GoBack);
        })))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(theme.font_size.body)
                .line_height(px(20.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(theme.colors.text)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(title.into()),
        )
        .into_any_element();

    div().w_full().flex_none().border_b_1().border_color(theme.colors.divider).child(in_content_column(max_width, inner)).into_any_element()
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
