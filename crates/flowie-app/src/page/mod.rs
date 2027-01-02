//! The page abstraction shared across page modules (`outline`, `settings`),
//! overlays, and `PageHost`: routing types, scroll/zoom view state, `PageEvent`, the
//! object-safe `PageSlot` wrapper, and shared outline/auxiliary page layout helpers.

use std::any::Any;
use std::rc::Rc;

use flowie_core::{BlockKind, NodeId};
use gpui::{px, AnyElement, App, Context, Entity, Global, IntoElement, Pixels, Render, SharedString, Window};

use crate::command_schema::{BindingTarget, CommandArgs, CommandId, CommandState, SettingsTabId};
use crate::services::session::DocumentSession;
use flowie_ui::config::LineSpacing;
use flowie_ui::i18n::t;
use flowie_ui::ui::theme::{ActiveTheme, ContentMetrics, Theme};

pub use flowie_ui::components::outline::{
    indent_guides, note_metrics, outline_marker_width, title_inset, OutlineGrid, INDENT, OUTLINE_MARKER_GAP, PAD_X,
};
pub use flowie_ui::components::page_chrome::{
    header_side_pad, header_side_pad_for, in_content_column, render_auxiliary_title, AuxiliaryHeaderIntent, AuxiliaryHeaderProps,
    ChromeNavProps, HEADER_H,
};

/// Section breaks belong to the page, not to the highlight behind the heading.
pub fn section_gap(kind: BlockKind, content: &ContentMetrics) -> f32 {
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

/// How an external node link presents this visit, without editing any saved folds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NodeLinkExpansion {
    #[default]
    Keep,
    All,
    None,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayRequest {
    Calendar,
    ExportPackage,
    Templates(Option<NodeId>),
    QuickCapture,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteRequest {
    Jump,
    NewPage,
    Commands,
    Link { editing_node: Option<NodeId> },
    Mirror,
    Move,
    LinkToBullet,
}

/// One-shot hint from the outline to the Format menu: when `false`, the next menu opens with
/// rich-text formatting disabled (the selection is inside a code span or block).
pub struct FormatMenuAllowsFormatting(pub bool);

impl Global for FormatMenuAllowsFormatting {}

/// Live flag maintained by `AppShell` indicating whether a shell-level modal, palette, context
/// menu, right-click format menu, or custom menu bar dropdown is currently open.
pub struct ShellOverlayActive(pub bool);

impl Global for ShellOverlayActive {}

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

/// Host-computed desktop/drawer sidebar geometry passed to auxiliary page headers so they
/// align with the active reading pane and never duplicate macOS traffic-light padding or
/// `[sidebar toggle, back, forward]` controls while the desktop sidebar is open.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PageSidebarChrome {
    pub has_sidebar: bool,
    pub sidebar_open: bool,
    pub desktop_sidebar_visible: bool,
    pub sidebar_badge_dot: bool,
    pub desktop_sidebar_width: f32,
    pub sidebar_visual_width: Option<f32>,
}

pub fn build_chrome_nav_props(
    cfg: &crate::config::AppConfig,
    show_sidebar_toggle: bool,
    sidebar_open: bool,
    can_back: bool,
    can_forward: bool,
    ui_scale: f32,
) -> ChromeNavProps {
    let tip = |key: &'static str, label: &'static str| -> SharedString {
        crate::actions::keymap::shortcut_text(key, cfg).map_or_else(|| label.to_string(), |keys| format!("{label}    {keys}")).into()
    };
    let sidebar_label = t!("shortcut.sidebar");
    let back_label = t!("shortcut.page-back");
    let forward_label = t!("shortcut.page-forward");
    ChromeNavProps {
        show_sidebar_toggle,
        sidebar_open,
        sidebar_badge_dot: false,
        sidebar_label: sidebar_label.into(),
        sidebar_tip: tip("sidebar", sidebar_label),
        can_back,
        can_forward,
        back_label: back_label.into(),
        back_tip: tip("page-back", back_label),
        forward_label: forward_label.into(),
        forward_tip: tip("page-forward", forward_label),
        tool_w: (28.0 * ui_scale).round(),
        gap: (2.0 * ui_scale).round(),
    }
}

pub fn render_auxiliary_header<P: Page>(
    title: impl Into<SharedString>,
    can_back: bool,
    can_forward: bool,
    config: &Entity<crate::services::config_store::ConfigStore>,
    window: &Window,
    cx: &Context<P>,
) -> AnyElement {
    let theme = cx.theme();
    let (left_pad, right_pad) =
        flowie_ui::components::page_chrome::auxiliary_bar_padding(f32::from(window.viewport_size().width), window, &theme);
    let cfg = config.read(cx).config();
    let tip = |key: &'static str, label: &'static str| -> SharedString {
        crate::actions::keymap::shortcut_text(key, cfg).map_or_else(|| label.to_string(), |keys| format!("{label}    {keys}")).into()
    };
    let back_label = t!("shortcut.page-back");
    let forward_label = t!("shortcut.page-forward");
    flowie_ui::components::page_chrome::render_auxiliary_header(
        AuxiliaryHeaderProps {
            title: title.into(),
            home_label: t!("common.home").into(),
            can_back,
            can_forward,
            back_label: back_label.into(),
            back_tip: tip("page-back", back_label),
            forward_label: forward_label.into(),
            forward_tip: tip("page-forward", forward_label),
            left_pad,
            right_pad,
            max_width: None,
        },
        cx,
        cx.listener(|_, intent: &AuxiliaryHeaderIntent, _, cx| match intent {
            AuxiliaryHeaderIntent::ToggleSidebar => cx.emit(PageEvent::Dispatch(BindingTarget::simple("nav.toggle_sidebar"))),
            AuxiliaryHeaderIntent::GoBack => cx.emit(PageEvent::GoBack),
            AuxiliaryHeaderIntent::GoForward => cx.emit(PageEvent::GoForward),
            AuxiliaryHeaderIntent::GoHome => cx.emit(PageEvent::Navigate(PageRoute::Node(flowie_core::ROOT))),
        }),
    )
}

pub fn render_auxiliary_header_with_sidebar<P: Page>(
    title: impl Into<SharedString>,
    chrome: PageSidebarChrome,
    can_back: bool,
    can_forward: bool,
    config: &Entity<crate::services::config_store::ConfigStore>,
    window: &Window,
    cx: &Context<P>,
) -> AnyElement {
    if !chrome.has_sidebar {
        return render_auxiliary_header(title, can_back, can_forward, config, window, cx);
    }
    let theme = cx.theme();
    let win_w = f32::from(window.viewport_size().width);
    let vis_w = chrome.sidebar_visual_width.unwrap_or(if chrome.desktop_sidebar_visible { chrome.desktop_sidebar_width } else { 0.0 });
    let column = (win_w - vis_w).max(160.0);
    let traffic_pad = flowie_ui::components::page_chrome::traffic_reserve(window, theme.ui_scale);
    let (base_left_pad, right_pad) =
        flowie_ui::components::page_chrome::content_bar_padding(column, chrome.desktop_sidebar_visible, window, &theme);
    let gutter = theme.content_gutter_for(column);
    let left_pad = if chrome.sidebar_visual_width.is_some() { (traffic_pad - vis_w).max(gutter) } else { base_left_pad };
    let show_leading_nav = !chrome.desktop_sidebar_visible;
    let leading_nav_opacity =
        if chrome.sidebar_visual_width.is_some() { (1.0 - vis_w / traffic_pad.max(1.0)).clamp(0.0, 1.0) } else { 1.0 };

    let cfg = config.read(cx).config();
    let tip = |key: &'static str, label: &'static str| -> SharedString {
        crate::actions::keymap::shortcut_text(key, cfg).map_or_else(|| label.to_string(), |keys| format!("{label}    {keys}")).into()
    };
    let back_label = t!("shortcut.page-back");
    let forward_label = t!("shortcut.page-forward");
    let nav = (show_leading_nav && leading_nav_opacity > 0.001).then(|| {
        let mut nav_props = build_chrome_nav_props(cfg, true, chrome.sidebar_open, can_back, can_forward, theme.ui_scale);
        nav_props.sidebar_badge_dot = chrome.sidebar_badge_dot;
        (nav_props, leading_nav_opacity)
    });

    flowie_ui::components::page_chrome::render_auxiliary_header_with_nav(
        AuxiliaryHeaderProps {
            title: title.into(),
            home_label: t!("common.home").into(),
            can_back,
            can_forward,
            back_label: back_label.into(),
            back_tip: tip("page-back", back_label),
            forward_label: forward_label.into(),
            forward_tip: tip("page-forward", forward_label),
            left_pad,
            right_pad,
            max_width: None,
        },
        nav,
        cx,
        cx.listener(|_, intent: &AuxiliaryHeaderIntent, _, cx| match intent {
            AuxiliaryHeaderIntent::ToggleSidebar => cx.emit(PageEvent::Dispatch(BindingTarget::simple("nav.toggle_sidebar"))),
            AuxiliaryHeaderIntent::GoBack => cx.emit(PageEvent::GoBack),
            AuxiliaryHeaderIntent::GoForward => cx.emit(PageEvent::GoForward),
            AuxiliaryHeaderIntent::GoHome => cx.emit(PageEvent::Navigate(PageRoute::Node(flowie_core::ROOT))),
        }),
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
