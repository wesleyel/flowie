//! Display-only outline page header chrome: [`HeaderTrack`] budget solver,
//! [`HistoryTip`] and history buttons, [`BreadcrumbBar`] with overflow dropdown,
//! collapsible [`OutlineFindBar`] container, [`outline_top_fade`] canvas, and
//! collapsing [`outline_title_wrapper`].
//!
//! Hosts own navigation history, tree paths, search queries, popovers, and
//! command dispatch; this module renders projections and emits typed intents.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    canvas, deferred, div, fill, linear_color_stop, linear_gradient, prelude::*, px, AnyElement, App, Bounds, Context, Div, FocusHandle,
    FontWeight, Hsla, KeyDownEvent, MouseButton, Pixels, Render, SharedString, Stateful, TextRun, Window,
};

use super::PAD_X;
use crate::components::page_chrome::{
    chrome_drag_handlers, chrome_height, in_content_column, render_auxiliary_title, CONTENT_BAR_GAP, CRUMB_TEXT_PAD,
};
use crate::components::{IconButton, PaperRow};
use crate::ui::icons::{icon, Icon, SM};
use crate::ui::styled::{v_flex, StyledExt, Surface};
use crate::ui::theme::{ActiveTheme, Theme};

pub const SEARCH_CLOSED_W: f32 = 28.;
pub const SEARCH_OPEN_W: f32 = 240.;
pub const TITLE_COLLAPSE: f32 = 44.0;
pub const TOP_FADE: f32 = 24.;

/// Keep a small scroll cue when the insertion line rests at the viewport edge.
pub fn fade_above_line(top: f32, height: f32) -> f32 {
    if top + height <= 0. {
        TOP_FADE
    } else {
        top.clamp(2., TOP_FADE)
    }
}

/// Linear fade factor `[0, 1]` for the top scroll shadow.
pub fn top_fade_opacity(scroll_px: f32) -> f32 {
    (scroll_px / TOP_FADE).clamp(0., 1.)
}

/// Where a zoomed page's title starts to fade, given the height of the whole header and of a
/// title line. A title of one line fades from the first pixel; a taller one (or one with a
/// note) stays opaque until only its last line is left on screen.
pub fn title_fade_start(header_h: f32, title_line_h: f32) -> f32 {
    (header_h - title_header_height(title_line_h)).max(0.)
}

/// Height of a header holding a title of one line and no note.
pub fn title_header_height(title_line_h: f32) -> f32 {
    title_line_h + 20.
}

/// Linear collapse ratio `[0, 1]` for the zoomed page title, fading from `start`.
pub fn title_collapse_ratio(scroll_px: f32, start: f32) -> f32 {
    ((scroll_px - start) / TITLE_COLLAPSE).clamp(0., 1.)
}

/// Find needs a live input handler as soon as it takes focus. At the start
/// of the opening animation the editor is already mounted, just transparent.
pub fn mounted_find(open: bool, opacity: f32) -> Option<f32> {
    (open || opacity > 0.).then_some(opacity)
}

/// A single pixel budget for the path and the controls GPUI actually lays out.
/// Reserve Save before the first keystroke: typing must not change rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeaderTrack {
    pub inset: f32,
    pub gap: f32,
    pub tool: f32,
    pub reading: f32,
    pub references: f32,
    pub path: f32,
    pub field: f32,
    pub split: bool,
}

impl HeaderTrack {
    pub fn new(column: f32, scale: f32, actions: usize, reading: bool, digits: usize, open: bool, can_save: bool) -> Self {
        let row = (SEARCH_CLOSED_W * scale).round();
        let cells = actions + usize::from(reading) + usize::from(digits > 0);
        let compact = column < 480. * scale;
        let ideal = if compact { row.min(32.) } else { row };
        let crowded = column - PAD_X * 2. - (cells + 1) as f32 * (ideal + CONTENT_BAR_GAP) < 100.;
        let inset = (if crowded { 12. } else { PAD_X }).min(column.max(0.) * 0.25);
        let inner = (column - 2. * inset).max(0.);
        let gap = if crowded { 2. } else { CONTENT_BAR_GAP };
        let tool = if crowded { ideal.min(28.) } else { ideal };
        let slot = tool + gap;
        let mut free = (inner - cells as f32 * slot).max(0.);
        let preferred = (SEARCH_OPEN_W * scale).round();
        let save = if can_save { slot } else { 0. };
        let split = open && (compact || free < preferred + save + gap + 144.);
        let field = if !open {
            tool
        } else if split {
            (inner - save).max(0.)
        } else {
            preferred
        };
        if !split {
            free = (free - field - gap - if open { save } else { 0. }).max(0.);
        }
        let mut expand = |wanted: f32| {
            let extra = (wanted - tool).max(0.);
            if free - extra < 120. {
                return tool;
            }
            free -= extra;
            tool + extra
        };
        let references = if digits > 0 { expand((34. * scale + 9. * digits as f32).ceil()) } else { 0. };
        let reading = if reading { expand((112. * scale).ceil()) } else { 0. };
        Self { inset, gap, tool, reading, references, path: free, field, split }
    }

    /// Computes the horizontal pixel budget for the unified content top bar, where
    /// the closed search trigger button is omitted (`field == 0` when `!open`) and
    /// `leading_nav_width` accounts for `[sidebar toggle, back, forward]` when the
    /// sidebar is collapsed or in narrow-drawer mode.
    #[allow(clippy::too_many_arguments)]
    pub fn for_content_bar(
        column: f32,
        scale: f32,
        left_pad: f32,
        right_pad: f32,
        leading_nav_width: f32,
        actions: usize,
        reading: bool,
        digits: usize,
        open: bool,
        can_save: bool,
    ) -> Self {
        let row = (SEARCH_CLOSED_W * scale).round();
        let cells = actions + usize::from(reading) + usize::from(digits > 0);
        let compact = column < 480. * scale;
        let ideal = if compact { row.min(32.) } else { row };
        let inner = (column - left_pad - right_pad).max(0.);
        let crowded = inner - leading_nav_width - cells as f32 * (ideal + CONTENT_BAR_GAP) < 100.;
        let gap = if crowded { 2. } else { CONTENT_BAR_GAP };
        let tool = if crowded { ideal.min(28.) } else { ideal };
        let slot = tool + gap;
        let leading = if leading_nav_width > 0. { leading_nav_width + gap } else { 0. };
        let mut free = (inner - leading - cells as f32 * slot).max(0.);
        let preferred = (SEARCH_OPEN_W * scale).round();
        let save = if can_save { slot } else { 0. };
        let split = open && (compact || free < preferred + save + gap + 120.);
        let field = if !open {
            0.
        } else if split {
            (inner - save).max(0.)
        } else {
            preferred
        };
        if open && !split {
            free = (free - field - gap - save).max(0.);
        }
        let mut expand = |wanted: f32| {
            let extra = (wanted - tool).max(0.);
            if free - extra < 120. {
                return tool;
            }
            free -= extra;
            tool + extra
        };
        let references = if digits > 0 { expand((34. * scale + 9. * digits as f32).ceil()) } else { 0. };
        let reading = if reading { expand((112. * scale).ceil()) } else { 0. };
        Self { inset: left_pad, gap, tool, reading, references, path: free, field, split }
    }

    /// Size both directions together, independently of the current page.
    /// Home, folded ancestors and three hit widths for the nearest parent
    /// require at most 5 × 30 + 2 × 16 px, including the two separators.
    pub fn reserve_history(&mut self, column: f32, scale: f32) -> Option<f32> {
        const PATH_FLOOR: f32 = 184.;
        let slot = self.tool + self.gap;
        let pair = 2. * slot;
        // Sidebar, star, sync, calendar, reading, references, Save, plus Find
        // at its full width. Toggling any of them must not move the arrows.
        let tools = 7. * slot + (SEARCH_OPEN_W * scale).round() + self.gap;
        if self.split || column - 2. * self.inset < tools + pair + PATH_FLOOR {
            return None;
        }

        self.path -= pair;
        // Return optional label widths in reverse priority. Never shorten
        // Find, its Save slot, or the buttons themselves.
        for label in [&mut self.reading, &mut self.references] {
            if self.path < PATH_FLOOR && *label > self.tool {
                self.path += *label - self.tool;
                *label = self.tool;
            }
        }
        Some(pair)
    }
}

/// Compact tooltip rendered above Back/Forward history navigation buttons.
pub struct HistoryTip(pub SharedString);

impl Render for HistoryTip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .max_w(px(320. * theme.ui_scale))
            .px_2()
            .py_1()
            .bg(theme.colors.elevated)
            .rounded(theme.radius.sm)
            .border_1()
            .border_color(theme.colors.border)
            .text_color(theme.colors.text)
            .text_size(theme.font_size.caption)
            .line_height(px(18. * theme.ui_scale))
            .whitespace_nowrap()
            .overflow_hidden()
            .text_ellipsis()
            .child(self.0.clone())
    }
}

/// Typed navigation intent emitted by [`outline_history_pair`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryNavIntent {
    GoBack,
    GoForward,
}

/// Projection for the desktop Back/Forward button pair inside the header path.
pub struct HistoryNavProps {
    pub tool_w: f32,
    pub gap: f32,
    pub width: f32,
    pub can_back: bool,
    pub can_forward: bool,
    pub back_label: &'static str,
    pub back_tip: SharedString,
    pub forward_label: &'static str,
    pub forward_tip: SharedString,
}

/// Renders the Back/Forward button pair with [`HistoryTip`] tooltips.
pub fn outline_history_pair(props: HistoryNavProps, on_intent: impl Fn(&HistoryNavIntent, &mut Window, &mut App) + 'static) -> AnyElement {
    let on_intent: Rc<dyn Fn(&HistoryNavIntent, &mut Window, &mut App)> = Rc::new(on_intent);
    let button =
        |key: &'static str, glyph: &'static str, label: &'static str, tip: SharedString, enabled: bool, intent: HistoryNavIntent| {
            let on_click = Rc::clone(&on_intent);
            div()
                .id(key)
                .flex_none()
                .role(gpui::Role::Button)
                .aria_label(label)
                .tooltip(move |_, cx| {
                    let text = tip.clone();
                    cx.new(|_| HistoryTip(text)).into()
                })
                .when(enabled, |d| {
                    d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_click(&intent, window, cx);
                    })
                })
                .child(IconButton::tool(glyph, glyph).w(px(props.tool_w)).disabled(!enabled))
        };
    div()
        .flex_none()
        .flex()
        .items_center()
        .w(px(props.width))
        .pl(px(props.gap))
        .gap(px(props.gap))
        .child(button("page-back", "arrow-left", props.back_label, props.back_tip, props.can_back, HistoryNavIntent::GoBack))
        .child(button(
            "page-forward",
            "arrow-right",
            props.forward_label,
            props.forward_tip,
            props.can_forward,
            HistoryNavIntent::GoForward,
        ))
        .into_any_element()
}

/// Slot emitted by [`path_slots`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathPart {
    Level(usize),
    Earlier(Range<usize>),
}

/// Keep a direct route to the nearest ancestor. In a small column even Home can
/// move into the path menu; never let a clipped invisible link consume a click.
pub fn path_slots(widths: &[f32], width: f32, sep: f32, hit: f32, home_icon: bool) -> Vec<(PathPart, f32)> {
    let n = widths.len();
    if n == 0 || width <= 0. {
        return Vec::new();
    }
    let last = n - 1;
    if n == 1 {
        return vec![(PathPart::Level(0), width.min(widths[0]))];
    }
    if widths.iter().sum::<f32>() + sep * last as f32 <= width {
        return widths.iter().enumerate().map(|(i, &w)| (PathPart::Level(i), w)).collect();
    }
    if width < hit * 2. + sep {
        return vec![(PathPart::Earlier(0..n), width.min(hit))];
    }
    let root = widths[0].min(260.);
    let folded = if n > 2 { hit + sep } else { 0. };
    let closest = widths[last].min(3. * hit);
    if root + sep + folded + closest > width && !(n == 2 && home_icon) {
        return vec![(PathPart::Earlier(0..last), hit), (PathPart::Level(last), widths[last].min(width - hit - sep))];
    }
    let mut tail = last;
    let mut used = root + sep + widths[last].min(260.);
    while tail > 1 {
        let i = tail - 1;
        let extra = widths[i].min(260.) + sep;
        let reserve = if i > 1 { hit + sep } else { 0. };
        if used + extra + reserve > width {
            break;
        }
        used += extra;
        tail = i;
    }
    let (first, rest) = distribute_crumb_max_widths(widths, tail, width, sep, hit, home_icon, hit, 260.);
    let mut parts = vec![(PathPart::Level(0), first)];
    if tail > 1 {
        parts.push((PathPart::Earlier(1..tail), hit));
    }
    parts.extend(rest.into_iter().enumerate().map(|(offset, w)| (PathPart::Level(tail + offset), w)));
    parts
}

#[allow(clippy::too_many_arguments)]
pub fn distribute_crumb_max_widths(
    widths: &[f32],
    tail: usize,
    avail_width: f32,
    sep: f32,
    ellipsis: f32,
    home_icon: bool,
    icon_w: f32,
    max_cap: f32,
) -> (f32, Vec<f32>) {
    let mut home_max = if home_icon { icon_w } else { widths[0].min(max_cap) };
    let tail_count = widths.len().saturating_sub(tail);
    let sep_count = tail_count + usize::from(tail > 1);
    let overhead = home_max + if tail > 1 { ellipsis } else { 0. } + sep_count as f32 * sep;
    let tail_budget = (avail_width - overhead).max(0.);

    let mut allocs: Vec<f32> = (tail..widths.len()).map(|ix| widths[ix].min(max_cap)).collect();
    let sum: f32 = allocs.iter().sum();
    if let Some(last) = allocs.last_mut() {
        if sum > tail_budget {
            *last = (*last - (sum - tail_budget)).max(0.);
        }
    }
    let mut slack = (tail_budget - allocs.iter().sum::<f32>()).max(0.);
    for (k, alloc) in allocs.iter_mut().enumerate().rev() {
        if slack <= 0. {
            break;
        }
        let need = (widths[tail + k] + 1. - *alloc).max(0.);
        let add = need.min(slack);
        *alloc += add;
        slack -= add;
    }
    if !home_icon && slack > 0. {
        let add = ((widths[0] + 1.) - home_max).max(0.).min(slack);
        home_max += add;
    }
    (home_max, allocs)
}

/// Typed interaction intent emitted by [`BreadcrumbBar`] and [`BreadcrumbOverflowDropdown`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BreadcrumbIntent {
    Select(usize),
    ToggleOverflow(Range<usize>),
    CloseOverflow,
}

/// Describes a rendered breadcrumb slot for host-side decorators (e.g., hover popovers).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BreadcrumbSlot {
    Level { index: usize, truncated: bool },
    Earlier(Range<usize>),
}

/// Standalone floating dropdown listing folded breadcrumb ancestors.
pub struct BreadcrumbOverflowDropdown<'a> {
    pub labels: &'a [SharedString],
    pub range: Range<usize>,
    pub home_icon: bool,
    pub left: f32,
    pub top: f32,
}

impl BreadcrumbOverflowDropdown<'_> {
    pub fn paint(self, cx: &App, on_intent: impl Fn(&BreadcrumbIntent, &mut Window, &mut App) + 'static) -> AnyElement {
        let theme = cx.theme();
        let k = theme.ui_scale;
        let on_intent: Rc<dyn Fn(&BreadcrumbIntent, &mut Window, &mut App)> = Rc::new(on_intent);
        let on_key = Rc::clone(&on_intent);
        let rows = self.range.filter_map(|idx| {
            let label = self.labels.get(idx)?.clone();
            let on_pick = Rc::clone(&on_intent);
            let is_home = idx == 0 && self.home_icon;
            Some(
                PaperRow::new(("breadcrumb-overflow-row", idx), false)
                    .h(px((28. * k).round()))
                    .when(is_home, |d| d.child(Icon::new("house").size(SM).color(theme.colors.muted)))
                    .child(div().flex_1().truncate_line().text_size(theme.font_size.body).child(label))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_pick(&BreadcrumbIntent::Select(idx), window, cx);
                    }),
            )
        });
        deferred(
            div()
                .id("breadcrumb-overflow-dropdown")
                .occlude()
                .absolute()
                .left(px(self.left))
                .top(px(self.top))
                .min_w(px(160. * k))
                .max_w(px(300. * k))
                .p(px(4. * k))
                .surface(&theme, Surface::Overlay)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                    if !ev.keystroke.modifiers.modified() && ev.keystroke.key == "escape" {
                        cx.stop_propagation();
                        on_key(&BreadcrumbIntent::CloseOverflow, window, cx);
                    }
                })
                .child(v_flex().children(rows)),
        )
        .with_priority(3)
        .into_any_element()
    }
}

/// Display-only breadcrumb strip with automatic ancestor folding, optional
/// inline history navigation slot, and standalone overflow dropdown support.
pub struct BreadcrumbBar<'a> {
    pub labels: &'a [SharedString],
    pub key: &'static str,
    pub scope: usize,
    pub color: Hsla,
    pub text_size: Pixels,
    pub width: f32,
    pub primary: bool,
    pub home_icon: bool,
    pub interactive: bool,
    pub overflow_open: Option<Range<usize>>,
}

impl BreadcrumbBar<'_> {
    /// Renders the breadcrumb strip and, when `overflow_open` is set, its
    /// standalone floating [`BreadcrumbOverflowDropdown`].
    pub fn paint(
        self,
        history: Option<AnyElement>,
        window: &mut Window,
        cx: &App,
        on_intent: impl Fn(&BreadcrumbIntent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let on_intent: Rc<dyn Fn(&BreadcrumbIntent, &mut Window, &mut App)> = Rc::new(on_intent);
        let interactive = self.interactive;
        let overflow_open = self.overflow_open.clone();
        let labels = self.labels;
        let home_icon = self.home_icon;
        let theme = cx.theme();
        let height = if self.primary { f32::from(theme.control.row()) } else { f32::from(self.text_size) + 7. };
        let on_click_wrap = Rc::clone(&on_intent);
        let on_dropdown = Rc::clone(&on_intent);
        let mut overflow_x = 0.0_f32;
        let strip = self.paint_inner(
            history,
            window,
            &theme,
            move |intent, window, cx| on_intent(intent, window, cx),
            |crumb, slot, left_x| match slot {
                BreadcrumbSlot::Earlier(range) => {
                    overflow_x = left_x;
                    if interactive {
                        let on_toggle = Rc::clone(&on_click_wrap);
                        crumb.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_toggle(&BreadcrumbIntent::ToggleOverflow(range.clone()), window, cx);
                        })
                    } else {
                        crumb
                    }
                }
                BreadcrumbSlot::Level { .. } => crumb,
            },
        );
        let Some(range) = overflow_open.filter(|r| !r.is_empty()) else {
            return strip;
        };
        let dropdown = BreadcrumbOverflowDropdown { labels, range, home_icon, left: overflow_x, top: height + 4. }
            .paint(cx, move |intent, window, cx| on_dropdown(intent, window, cx));
        div().relative().w_full().min_w_0().child(strip).child(dropdown).into_any_element()
    }

    /// Renders the breadcrumb strip while letting a host decorate each crumb
    /// slot (for example, attaching hover popovers without coupling to host state).
    pub fn paint_with_decorator(
        self,
        history: Option<AnyElement>,
        window: &mut Window,
        theme: &Theme,
        on_intent: impl Fn(&BreadcrumbIntent, &mut Window, &mut App) + 'static,
        mut decorate: impl FnMut(Stateful<Div>, BreadcrumbSlot) -> Stateful<Div>,
    ) -> AnyElement {
        self.paint_inner(history, window, theme, on_intent, |crumb, slot, _| decorate(crumb, slot))
    }

    fn paint_inner(
        self,
        mut history: Option<AnyElement>,
        window: &mut Window,
        theme: &Theme,
        on_intent: impl Fn(&BreadcrumbIntent, &mut Window, &mut App) + 'static,
        mut decorate: impl FnMut(Stateful<Div>, BreadcrumbSlot, f32) -> Stateful<Div>,
    ) -> AnyElement {
        if self.labels.is_empty() || self.width <= 0. {
            return div().into_any_element();
        }
        let height = if self.primary { f32::from(theme.control.row()) } else { f32::from(self.text_size) + 7. };
        let hit = (f32::from(self.text_size) + 11.).clamp(24., 30.);
        let sep = (f32::from(self.text_size) * 0.92).round().clamp(12., 16.);
        let mut font = window.text_style().font();
        let widths: Vec<f32> = self
            .labels
            .iter()
            .enumerate()
            .map(|(ix, label)| {
                if ix == 0 && self.home_icon {
                    return hit;
                }
                font.weight = if self.primary && ix + 1 == self.labels.len() { FontWeight::MEDIUM } else { FontWeight::NORMAL };
                let run = TextRun {
                    len: label.len(),
                    font: font.clone(),
                    color: self.color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let ink = window.text_system().shape_line(label.clone(), self.text_size, &[run], None).width;
                (f32::from(ink).ceil() + 2. * CRUMB_TEXT_PAD).max(hit)
            })
            .collect();

        let on_intent: Rc<dyn Fn(&BreadcrumbIntent, &mut Window, &mut App)> = Rc::new(on_intent);
        let mut strip = div()
            .flex()
            .items_center()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .text_size(self.text_size)
            .line_height(px(height))
            .text_color(self.color);
        let has_history = history.is_some();
        let mut cursor_x = 0.0_f32;
        for (ix, (part, w)) in path_slots(&widths, self.width, sep, hit, self.home_icon).into_iter().enumerate() {
            if ix == 1 && has_history {
                // Don't draw a third arrow after Forward. This rule occupies
                // the original separator slot, outside either button's hit box.
                strip = strip.child(div().flex_none().w(px(sep)).pl(px(8.)).child(div().w(px(1.)).h(px(12.)).bg(theme.colors.divider)));
                cursor_x += sep;
            } else if ix > 0 {
                strip = strip.child(div().w(px(sep)).flex_none().flex().items_center().justify_center().child(icon(
                    "chevron-right",
                    sep.min(13.),
                    theme.colors.faint,
                )));
                cursor_x += sep;
            }
            let mut crumb = div()
                .id((self.key, self.scope.wrapping_mul(31).wrapping_add(ix)))
                .w(px(w))
                .h(px(height))
                .flex_none()
                .min_w_0()
                .rounded_sm()
                .overflow_hidden()
                .when(self.interactive, |d| d.cursor_pointer().hover(|s| s.bg(theme.colors.hover).text_color(theme.colors.text)));
            match part {
                PathPart::Level(i) => {
                    let truncated = !(i == 0 && self.home_icon) && widths[i] > w + 0.5;
                    if i == 0 && self.home_icon {
                        crumb = crumb.flex().items_center().justify_center().child(Icon::new("house").size(SM));
                    } else {
                        crumb = crumb
                            .px(px(CRUMB_TEXT_PAD))
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .when(self.primary && i + 1 == self.labels.len(), |d| {
                                d.text_color(theme.colors.text).font_weight(FontWeight::MEDIUM)
                            })
                            .child(self.labels[i].clone());
                    }
                    crumb = decorate(crumb, BreadcrumbSlot::Level { index: i, truncated }, cursor_x);
                    if self.interactive {
                        let on_select = Rc::clone(&on_intent);
                        crumb = crumb.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_select(&BreadcrumbIntent::Select(i), window, cx);
                        });
                    }
                }
                PathPart::Earlier(range) => {
                    crumb = crumb.flex().items_center().justify_center().child("…");
                    crumb = decorate(crumb, BreadcrumbSlot::Earlier(range), cursor_x);
                }
            }
            strip = strip.child(crumb);
            cursor_x += w;
            if ix == 0 {
                strip = strip.children(history.take());
            }
        }
        strip.into_any_element()
    }
}

/// Typed interaction intent emitted by [`OutlineFindBar`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutlineFindIntent {
    Open,
}

/// Collapsible find bar container: either the closed search icon trigger or
/// the open underline input shell that focuses the embedded field on click.
pub struct OutlineFindBar {
    pub opacity: Option<f32>,
    pub width: f32,
    pub active: bool,
}

impl OutlineFindBar {
    pub fn paint(
        self,
        field: Option<(AnyElement, FocusHandle)>,
        cx: &App,
        on_intent: impl Fn(&OutlineFindIntent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.paint_with_scope(field, cx, on_intent, |d| d)
    }

    pub fn paint_with_scope(
        self,
        field: Option<(AnyElement, FocusHandle)>,
        cx: &App,
        on_intent: impl Fn(&OutlineFindIntent, &mut Window, &mut App) + 'static,
        configure: impl FnOnce(Div) -> Div,
    ) -> AnyElement {
        let theme = cx.theme();
        let Some(openness) = self.opacity else {
            if self.width <= 0. {
                return div().into_any_element();
            }
            return IconButton::tool("search-icon", "search")
                .w(px(self.width))
                .color(theme.colors.muted)
                .on_click(move |_, window, cx| on_intent(&OutlineFindIntent::Open, window, cx))
                .into_any_element();
        };
        let (field_el, focus) = match field {
            Some((el, handle)) => (Some(el), Some(handle)),
            None => (None, None),
        };
        configure(
            div()
                .relative()
                .flex_none()
                .flex()
                .items_center()
                .w(px(self.width))
                .h(theme.control.row())
                .px(px(7.))
                .text_size(theme.font_size.body)
                .text_color(theme.colors.text)
                .cursor_text()
                .opacity(openness)
                .border_b_1()
                .border_color(if self.active { theme.colors.accent } else { theme.colors.border }),
        )
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            if let Some(focus) = &focus {
                if !focus.is_focused(window) {
                    window.focus(focus, cx);
                }
            }
        })
        .children(field_el)
        // Sits on the 1px border, so the focused rule is 2px in total.
        .when(self.active, |d| d.child(div().absolute().left_0().right_0().bottom_0().h(px(1.)).bg(theme.colors.accent)))
        .into_any_element()
    }
}

/// Typed interaction intent emitted by [`OutlineTopBar`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutlineHeaderIntent {
    ToggleSidebar,
    ExitReadingMode,
    ToggleStar,
    OpenSyncSettings,
    OpenCalendar,
    ToggleSaveSearch,
}

/// Fixed-width references slot in the top bar when the full reference-count chip fits.
pub fn outline_references_slot(width: f32, theme: &Theme, chip: Option<AnyElement>) -> AnyElement {
    div().flex_none().w(px(width)).h(theme.control.row()).flex().items_center().children(chip).into_any_element()
}

/// Compact link icon button used in the top bar when the reference count chip
/// must collapse to a single tool width.
pub fn outline_compact_references_button(width: f32, theme: &Theme) -> Stateful<Div> {
    div()
        .id("heading-references")
        .flex_none()
        .w(px(width))
        .h(theme.control.row())
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme.radius.md)
        .cursor_pointer()
        .hover(|s| s.bg(theme.colors.hover))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(Icon::new("link").size(SM))
}

/// Projection for the outline top bar chrome (leading nav cluster or sidebar toggle,
/// path slot, reading-mode badge, reference slot, star/sync/calendar tools, optional find + save).
pub struct OutlineTopBar {
    pub track: HeaderTrack,
    pub max_width: Option<f32>,
    pub left_pad: f32,
    pub right_pad: f32,
    pub show_sidebar_toggle: bool,
    pub sidebar_open: bool,
    pub sidebar_badge_dot: bool,
    pub reading_mode: bool,
    pub reading_mode_label: &'static str,
    pub show_star: bool,
    pub star_enabled: bool,
    pub starred: bool,
    pub star_tip: SharedString,
    pub sync_button: Option<(&'static str, bool)>,
    pub show_calendar: bool,
    pub calendar_tip: SharedString,
    pub calendar_bounds: Option<Rc<Cell<Option<Bounds<Pixels>>>>>,
    pub show_save_slot: bool,
    pub show_save_button: bool,
    pub saved: bool,
}

impl OutlineTopBar {
    pub fn paint(
        self,
        path: AnyElement,
        references: Option<AnyElement>,
        find_control: AnyElement,
        cx: &App,
        on_intent: impl Fn(&OutlineHeaderIntent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.paint_with_nav(None, path, references, Some(find_control), cx, on_intent)
    }

    pub fn paint_with_nav(
        self,
        leading_nav: Option<AnyElement>,
        path: AnyElement,
        references: Option<AnyElement>,
        find_control: Option<AnyElement>,
        cx: &App,
        on_intent: impl Fn(&OutlineHeaderIntent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let theme = cx.theme();
        let bar_h = chrome_height(theme.ui_scale);
        let track = self.track;
        let tool_h = track.tool.min((bar_h - 6.0).max(22.0));
        let on_intent: Rc<dyn Fn(&OutlineHeaderIntent, &mut Window, &mut App)> = Rc::new(on_intent);
        let tool = |id: &'static str, icon_name: &'static str, color: Hsla| {
            IconButton::tool(id, icon_name).w(px(track.tool)).h(px(tool_h)).color(color)
        };

        // The book itself is the exit affordance on a narrow rail. A short ink
        // stroke distinguishes the active mode without a pill around the text.
        let reading = self.reading_mode.then(|| {
            let on_exit = Rc::clone(&on_intent);
            div()
                .id("reading-mode-pill")
                .relative()
                .flex_none()
                .w(px(track.reading))
                .h(theme.control.row())
                .flex()
                .items_center()
                .justify_center()
                .gap(px(5.))
                .text_size(theme.font_size.caption)
                .text_color(theme.colors.text)
                .cursor_pointer()
                .rounded(theme.radius.md)
                .hover(|s| s.bg(theme.colors.hover))
                .child(Icon::new("book-open").size(SM).color(theme.colors.text))
                .when(track.reading > track.tool, |d| {
                    d.child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(self.reading_mode_label))
                })
                .child(div().absolute().bottom(px(1.)).w(px(14.)).h(px(2.)).bg(theme.colors.accent))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| on_exit(&OutlineHeaderIntent::ExitReadingMode, window, cx))
        });

        let save = self.show_save_slot.then(|| {
            let on_save = Rc::clone(&on_intent);
            div().flex_none().w(px(track.tool)).when(self.show_save_button, |d| {
                d.child(
                    tool(
                        "save-search",
                        if self.saved { "bookmark-check" } else { "bookmark" },
                        if self.saved { theme.colors.accent } else { theme.colors.muted },
                    )
                    .on_click(move |_, window, cx| on_save(&OutlineHeaderIntent::ToggleSaveSearch, window, cx)),
                )
            })
        });
        let has_find = (track.field > 0. && find_control.is_some()) || self.show_save_slot;
        let find = has_find.then(|| div().flex_none().flex().items_center().gap(px(track.gap)).children(find_control).children(save));
        let (inline, below) = if track.split {
            (None, find.map(|f| div().w_full().pl(px(self.left_pad)).pr(px(self.right_pad)).pb(px(6.)).child(f)))
        } else {
            (find, None)
        };

        let has_leading_nav = leading_nav.is_some();
        let sidebar_toggle = (!has_leading_nav && self.show_sidebar_toggle).then(|| {
            let on_sidebar = Rc::clone(&on_intent);
            IconButton::tool("sidebar-toggle", "panel-left")
                .w(px(track.tool))
                .h(px(tool_h))
                .active(self.sidebar_open)
                .badge_dot(self.sidebar_badge_dot)
                .on_click(move |_, window, cx| on_sidebar(&OutlineHeaderIntent::ToggleSidebar, window, cx))
        });

        let star_tip = self.star_tip;
        let calendar_tip = self.calendar_tip;
        let calendar_bounds = self.calendar_bounds;
        if !self.show_calendar {
            if let Some(record) = &calendar_bounds {
                record.set(None);
            }
        }

        let bar = chrome_drag_handlers(
            div()
                .id("outline-top-bar")
                .w_full()
                .h(px(bar_h))
                .pl(px(self.left_pad))
                .pr(px(self.right_pad))
                .flex()
                .items_center()
                .gap(px(track.gap))
                .children(leading_nav)
                .children(sidebar_toggle)
                .child(div().flex_1().min_w_0().child(path))
                .children(reading)
                .children(references)
                .when(self.show_star, |d| {
                    let on_star = Rc::clone(&on_intent);
                    let icon_name = if self.starred { "star-filled" } else { "star" };
                    let color = if self.starred { theme.colors.star } else { theme.colors.muted };
                    let btn = tool("star", icon_name, color)
                        .disabled(!self.star_enabled)
                        .on_click(move |_, window, cx| on_star(&OutlineHeaderIntent::ToggleStar, window, cx));
                    d.child(
                        div()
                            .id("star-slot")
                            .flex_none()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .when(!star_tip.is_empty(), |el| {
                                el.tooltip(move |_, cx| {
                                    let text = star_tip.clone();
                                    cx.new(|_| HistoryTip(text)).into()
                                })
                            })
                            .child(btn),
                    )
                })
                .when_some(self.sync_button, |d, (icon_name, problem)| {
                    let on_sync = Rc::clone(&on_intent);
                    let color = if problem { theme.colors.danger } else { theme.colors.muted };
                    d.child(
                        tool("sync", icon_name, color)
                            .on_click(move |_, window, cx| on_sync(&OutlineHeaderIntent::OpenSyncSettings, window, cx)),
                    )
                })
                .when(self.show_calendar, |d| {
                    let on_cal = Rc::clone(&on_intent);
                    let btn = tool("calendar", "calendar-days", theme.colors.muted)
                        .on_click(move |_, window, cx| on_cal(&OutlineHeaderIntent::OpenCalendar, window, cx));
                    d.child(
                        div()
                            .id("calendar-slot")
                            .debug_selector(|| "calendar-slot".into())
                            .relative()
                            .flex_none()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .when(!calendar_tip.is_empty(), |el| {
                                el.tooltip(move |_, cx| {
                                    let text = calendar_tip.clone();
                                    cx.new(|_| HistoryTip(text)).into()
                                })
                            })
                            .when_some(calendar_bounds, |el, record| {
                                el.child(canvas(move |bounds, _, _| record.set(Some(bounds)), |_, _, _, _| {}).absolute().inset_0())
                            })
                            .child(btn),
                    )
                })
                .children(inline),
        );

        let header = div().w_full().flex_none().flex().flex_col().child(bar).children(below).into_any_element();
        in_content_column(self.max_width, 0., header)
    }
}

/// Top scroll-fade gradient canvas. Hosts can pass `caret_fade_height` to
/// shorten the gradient above the active insertion line so the caret stays crisp.
pub fn outline_top_fade(
    bg: Hsla,
    shown: f32,
    caret_fade_height: impl Fn(Bounds<Pixels>, &Window, &App) -> Option<f32> + 'static,
) -> AnyElement {
    let gradient = linear_gradient(180., linear_color_stop(bg, 0.), linear_color_stop(bg.opacity(0.), 1.));
    canvas(
        |_, _, _| {},
        move |mut strip, _, window, cx| {
            if shown > 0. {
                if let Some(height) = caret_fade_height(strip, window, cx) {
                    strip.size.height = px(height);
                }
                window.paint_quad(fill(strip, gradient.opacity(shown)));
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .w_full()
    .h(px(TOP_FADE))
    .into_any_element()
}

/// Visual block kind for the zoomed outline page title wrapper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutlineTitleKind {
    Standard,
    Quote,
    Code,
}

/// Layout and fade props for [`outline_title_wrapper`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutlineTitleProps {
    pub kind: OutlineTitleKind,
    pub inset: f32,
    pub collapse: f32,
    pub note_line_h: f32,
}

/// Collapsing zoomed-page title wrapper with optional template badge,
/// reference-count chip, and note slot.
pub fn outline_title_wrapper(
    theme: &Theme,
    props: OutlineTitleProps,
    text: AnyElement,
    template_badge: Option<AnyElement>,
    references: Option<AnyElement>,
    note: Option<AnyElement>,
) -> AnyElement {
    let (font_family, font_size, line_h) = if props.kind == OutlineTitleKind::Code {
        (theme.fonts.mono, (theme.content.title.size * 0.82).round(), theme.content.title.line_height)
    } else {
        (theme.fonts.heading, theme.content.title.size, theme.content.title.line_height)
    };
    let opacity = 1.0 - props.collapse;
    let title_row = div()
        .opacity(opacity)
        .font_family(font_family)
        .text_size(px(font_size))
        .line_height(px(line_h))
        .when(props.kind != OutlineTitleKind::Code, |d| d.font_weight(FontWeight::BOLD))
        .when(props.kind == OutlineTitleKind::Quote, |d| d.border_l_2().border_color(theme.colors.quote_bar).pl(px(10.)))
        .when(props.kind == OutlineTitleKind::Code, |d| d.bg(theme.colors.code_bg).rounded(theme.radius.md).px_2().py(px(4.)))
        .flex()
        .items_start()
        .child(div().flex_1().min_w_0().child(text))
        .children(template_badge)
        .children(references);
    div()
        .pl(px(props.inset))
        .pr(px(PAD_X))
        .pt_2()
        .pb_3()
        .child(title_row)
        .children(note.map(|n| {
            div()
                .opacity(opacity)
                .pt_1()
                .font_family(theme.fonts.content)
                .text_size(px(theme.content.note.size))
                .line_height(px(props.note_line_h))
                .child(n)
        }))
        .into_any_element()
}

/// Empty-search message rendered below the page title when a filter matches zero rows.
pub fn outline_empty_search_hint(theme: &Theme, inset: f32, message: impl Into<SharedString>) -> AnyElement {
    div()
        .pl(px(inset))
        .pr(px(PAD_X))
        .py_4()
        .text_size(theme.font_size.body)
        .text_color(theme.colors.muted)
        .child(message.into())
        .into_any_element()
}

/// Page header spacing and title slot above outline rows: compact-capture 6 px spacer,
/// or zoomed title / auxiliary root title / 8 px default spacer followed by an optional
/// empty-search hint.
pub fn outline_page_header(
    theme: &Theme,
    inset: f32,
    compact_capture: bool,
    title: Option<AnyElement>,
    auxiliary_title: Option<SharedString>,
    empty_search_hint: Option<SharedString>,
) -> AnyElement {
    if compact_capture {
        return div().w_full().h(px(6.)).into_any_element();
    }
    let title = title
        .or_else(|| auxiliary_title.map(|t| div().pl(px(inset)).pr(px(PAD_X)).child(render_auxiliary_title(t, theme)).into_any_element()))
        .or_else(|| Some(div().h(px(8.)).into_any_element()));
    let empty_hint = empty_search_hint.map(|msg| outline_empty_search_hint(theme, inset, msg));
    div().children(title).children(empty_hint).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_uses_the_current_column_and_keeps_save_with_the_field() {
        for scale in [1., 18. / 13.] {
            for column in [320., 390., 960., 1280.] {
                for open in [false, true] {
                    for (actions, reading, digits) in [(2, false, 0), (3, false, 0), (4, true, 3)] {
                        let t = HeaderTrack::new(column, scale, actions, reading, digits, open, true);
                        assert_eq!(t.split, open && column <= 390.);
                        let inner = column - t.inset * 2.;
                        let slot = t.tool + t.gap;
                        let fixed = actions as f32 * slot
                            + if reading { t.reading + t.gap } else { 0. }
                            + if digits > 0 { t.references + t.gap } else { 0. };
                        let find = t.field + if open { slot } else { 0. };
                        assert!(t.path >= 74., "{t:?}");
                        assert!((t.path + fixed + if t.split { 0. } else { find + t.gap } - inner).abs() < 0.1);
                        if t.split {
                            assert!((find - inner).abs() < 0.1);
                            assert!(t.field >= 244.);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn desktop_history_keeps_home_fixed_and_budget_for_find_and_the_nearest_parent() {
        for size in [13., 18.] {
            let scale = size / 13.;
            let hit = size + 11.;
            let sep = (size * 0.92_f32).round().clamp(12., 16.);
            for view in [1280., 1440.] {
                let sidebar = crate::config::effective_sidebar_width(0, scale, view);
                for column in [960., 960_f32.min(view - sidebar), view] {
                    let base = HeaderTrack::new(column, scale, 2, false, 0, false, true);
                    for open in [false, true] {
                        for (actions, reading, digits) in [(2, false, 0), (3, false, 0), (4, true, 3), (4, true, 6)] {
                            let mut t = HeaderTrack::new(column, scale, actions, reading, digits, open, true);
                            let field = t.field;
                            let pair = t.reserve_history(column, scale).expect("desktop history");
                            let slot = t.tool + t.gap;
                            assert_eq!((t.inset, t.tool, t.gap), (base.inset, base.tool, base.gap));
                            assert_eq!(pair, 2. * slot);
                            assert!(!t.split);
                            assert_eq!(field, t.field);
                            let used = (actions + usize::from(open)) as f32 * slot
                                + field
                                + t.gap
                                + if reading { t.reading + t.gap } else { 0. }
                                + if digits > 0 { t.references + t.gap } else { 0. };
                            assert!((t.inset * 2. + t.path + pair + used - column).abs() < 0.1, "{t:?}");
                            let parts = path_slots(&[hit, 290., 198., 400.], t.path, sep, hit, true);
                            assert_eq!(parts[0], (PathPart::Level(0), hit));
                            assert_eq!(parts.last().unwrap().0, PathPart::Level(3));
                            assert!(parts.last().unwrap().1 >= 3. * hit);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn compact_history_never_borrows_a_slot_from_either_find_row() {
        for (scale, limit) in [(1., 756.), (18. / 13., 947.)] {
            for column in [320., 390., 600., limit - 1., limit] {
                for open in [false, true] {
                    let mut t = HeaderTrack::new(column, scale, 4, true, 3, open, true);
                    let before = (t.path, t.reading, t.references, t.field, t.split);
                    assert_eq!(t.reserve_history(column, scale).is_some(), column >= limit);
                    if column < limit {
                        assert_eq!((t.path, t.reading, t.references, t.field, t.split), before);
                    }
                }
            }
        }
    }

    #[test]
    fn earlier_levels_can_fold_without_losing_the_nearest_ancestor() {
        let labels = [24., 180., 112., 197.];
        let full = path_slots(&labels, 152., 12., 24., true);
        assert_eq!(full, vec![(PathPart::Level(0), 24.), (PathPart::Earlier(1..3), 24.), (PathPart::Level(3), 80.)]);
        let tight = path_slots(&labels, 112., 12., 24., true);
        assert_eq!(tight, vec![(PathPart::Earlier(0..3), 24.), (PathPart::Level(3), 76.)]);
        assert!(path_slots(&labels, 0., 12., 24., true).is_empty());
        for width in 1..=900 {
            let parts = path_slots(&labels, width as f32, 12., 24., true);
            let total = parts.iter().map(|(_, w)| *w).sum::<f32>() + 12. * parts.len().saturating_sub(1) as f32;
            assert!(total <= width as f32 && parts.iter().all(|(_, w)| *w > 0.), "{width} {parts:?}");
            let mut levels = Vec::new();
            for (part, _) in parts {
                match part {
                    PathPart::Level(i) => levels.push(i),
                    PathPart::Earlier(range) => levels.extend(range),
                }
            }
            assert_eq!(levels, [0, 1, 2, 3]);
        }
    }

    #[test]
    fn fade_keeps_the_insertion_line_clear_without_losing_the_scroll_cue() {
        assert_eq!(fade_above_line(0., 24.), 2.);
        assert_eq!(fade_above_line(9., 38.), 9.);
        assert_eq!(fade_above_line(-4., 20.), 2.);
        assert_eq!(fade_above_line(-24., 24.), TOP_FADE);
        assert_eq!(fade_above_line(32., 24.), TOP_FADE);
    }

    #[test]
    fn breadcrumb_slack_distributes_before_truncating_parent_segments() {
        let widths = [44., 120., 80., 290., 76., 150.];
        let (home_max, allocs) = distribute_crumb_max_widths(&widths, 3, 700., 18., 44., false, 26., 260.);
        assert_eq!(home_max, 45.);
        assert!(allocs[0] >= 290.9, "290px parent should use remaining slack rather than truncating at 180px: {allocs:?}");
        assert!(allocs[1] >= 77.);
        assert!(allocs[2] >= 151.);

        let (home_tight, tight_allocs) = distribute_crumb_max_widths(&widths, 3, 660., 18., 44., false, 26., 260.);
        assert_eq!(home_tight, 44.);
        assert!(tight_allocs[0] >= 272.);
    }
}
