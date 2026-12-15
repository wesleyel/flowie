//! Unified window chrome, top-bar navigation cluster (`[sidebar toggle, back, forward]`),
//! sidebar top bar, auxiliary page chrome bar, and reading-column helpers (`in_content_column`,
//! `header_side_pad`). Display-only: hosts supply localized labels and handle typed intents.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, App, Div, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, SharedString,
    Stateful, Window,
};

use super::outline::header::HistoryTip;
use super::IconButton;
use crate::ui::icons::icon;
use crate::ui::styled::h_flex;
use crate::ui::theme::{ActiveTheme, Theme};

pub const CHROME_H_BASE: f32 = 38.0;
pub const HEADER_H: f32 = CHROME_H_BASE;
pub const TRAFFIC_RESERVE_MAC: f32 = 76.0;
pub const CHROME_PAD_NON_MAC: f32 = 12.0;
pub const WINDOW_DRAG_THRESHOLD_PX: f32 = 4.0;

pub(super) const CONTENT_BAR_GAP: f32 = 4.;
pub(super) const CRUMB_TEXT_PAD: f32 = 4.;
const AUX_HOME_PAD: f32 = 6.;
const AUX_NAV_GAP: f32 = 6.;

thread_local! {
    static CHROME_DRAG_ORIGIN: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
}

/// Unified top-bar height (`>= 38px` so macOS traffic lights always sit centered).
pub fn chrome_height(ui_scale: f32) -> f32 {
    (CHROME_H_BASE * ui_scale).round().max(CHROME_H_BASE)
}

/// Left padding needed to clear macOS traffic lights in windowed mode, or standard
/// horizontal padding in fullscreen and on Windows / Linux / Web.
pub fn traffic_reserve_for(is_mac: bool, is_fullscreen: bool, ui_scale: f32) -> f32 {
    if is_mac && !is_fullscreen {
        TRAFFIC_RESERVE_MAC
    } else {
        (CHROME_PAD_NON_MAC * ui_scale).round()
    }
}

/// Computes the active window's leading top-bar inset (`76px` on macOS windowed,
/// `12px * ui_scale` in fullscreen and on non-macOS platforms).
pub fn traffic_reserve(window: &Window, ui_scale: f32) -> f32 {
    traffic_reserve_for(cfg!(target_os = "macos"), window.is_fullscreen(), ui_scale)
}

/// Attaches empty-space window drag (after a 4px movement threshold so 1-3px pointer
/// jitter never hijacks single/double clicks) and double-click titlebar zoom on macOS.
/// Interactive children stop left `MouseDown` propagation so their clicks stay crisp.
pub fn chrome_drag_handlers(bar: Stateful<Div>) -> Stateful<Div> {
    if !cfg!(target_os = "macos") {
        return bar;
    }
    bar.on_mouse_down(MouseButton::Left, |ev: &MouseDownEvent, window, _| {
        if ev.click_count == 2 {
            CHROME_DRAG_ORIGIN.set(None);
            window.titlebar_double_click();
        } else if ev.click_count == 1 && !window.is_fullscreen() {
            CHROME_DRAG_ORIGIN.set(Some(ev.position));
        } else {
            CHROME_DRAG_ORIGIN.set(None);
        }
    })
    .on_mouse_up(MouseButton::Left, |_, _, _| {
        CHROME_DRAG_ORIGIN.set(None);
    })
    .on_mouse_move(|ev: &MouseMoveEvent, window, _| {
        if ev.pressed_button != Some(MouseButton::Left) {
            CHROME_DRAG_ORIGIN.set(None);
            return;
        }
        if let Some(origin) = CHROME_DRAG_ORIGIN.get() {
            let dx = f32::from(ev.position.x - origin.x);
            let dy = f32::from(ev.position.y - origin.y);
            if dx * dx + dy * dy >= WINDOW_DRAG_THRESHOLD_PX * WINDOW_DRAG_THRESHOLD_PX {
                CHROME_DRAG_ORIGIN.set(None);
                window.start_window_move();
            }
        }
    })
}

/// Typed interaction intent emitted by the unified navigation cluster (`[◧, <, >]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromeNavIntent {
    ToggleSidebar,
    GoBack,
    GoForward,
}

/// Plain projection for `[sidebar toggle, back, forward]` in either the sidebar top row
/// or the collapsed-sidebar / narrow-window content top bar.
#[derive(Clone, Debug, PartialEq)]
pub struct ChromeNavProps {
    pub show_sidebar_toggle: bool,
    pub sidebar_open: bool,
    pub sidebar_badge_dot: bool,
    pub sidebar_label: SharedString,
    pub sidebar_tip: SharedString,
    pub can_back: bool,
    pub can_forward: bool,
    pub back_label: SharedString,
    pub back_tip: SharedString,
    pub forward_label: SharedString,
    pub forward_tip: SharedString,
    pub tool_w: f32,
    pub gap: f32,
}

/// Exact horizontal width occupied by [`render_chrome_nav_cluster`].
pub fn chrome_nav_cluster_width(show_sidebar_toggle: bool, tool_w: f32, gap: f32) -> f32 {
    let count = 2 + usize::from(show_sidebar_toggle);
    count as f32 * tool_w + count.saturating_sub(1) as f32 * gap
}

/// Renders `[sidebar toggle, back, forward]` (or `[back, forward]` when
/// `show_sidebar_toggle` is false) with shortcut tooltips and drag-safe hit targets.
pub fn render_chrome_nav_cluster(
    props: ChromeNavProps,
    on_intent: impl Fn(&ChromeNavIntent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let on_intent: Rc<dyn Fn(&ChromeNavIntent, &mut Window, &mut App)> = Rc::new(on_intent);
    let tool_w = props.tool_w;
    let nav_btn = |key: &'static str,
                   glyph: &'static str,
                   label: SharedString,
                   tip: SharedString,
                   enabled: bool,
                   badge_dot: bool,
                   intent: ChromeNavIntent| {
        let on_click = Rc::clone(&on_intent);
        div()
            .id(key)
            .flex_none()
            .role(gpui::Role::Button)
            .aria_label(label)
            .when(!tip.is_empty(), |d| {
                d.tooltip(move |_, cx| {
                    let text = tip.clone();
                    cx.new(|_| HistoryTip(text)).into()
                })
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(enabled, |d| {
                d.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_click(&intent, window, cx);
                })
            })
            .child(IconButton::tool((key, 0usize), glyph).w(px(tool_w)).h(px(tool_w)).badge_dot(badge_dot).disabled(!enabled))
    };

    h_flex()
        .flex_none()
        .gap(px(props.gap))
        .when(props.show_sidebar_toggle, |d| {
            d.child(nav_btn(
                "sidebar-toggle",
                "panel-left",
                props.sidebar_label,
                props.sidebar_tip,
                true,
                props.sidebar_badge_dot,
                ChromeNavIntent::ToggleSidebar,
            ))
        })
        .child(nav_btn("page-back", "chevron-left", props.back_label, props.back_tip, props.can_back, false, ChromeNavIntent::GoBack))
        .child(nav_btn(
            "page-forward",
            "chevron-right",
            props.forward_label,
            props.forward_tip,
            props.can_forward,
            false,
            ChromeNavIntent::GoForward,
        ))
        .into_any_element()
}

/// Renders the top chrome row of the sidebar (`[traffic lights reserve, sidebar toggle, back, forward]`),
/// matching the sidebar surface and continuous right divider while supporting empty-space drag & zoom.
pub fn render_sidebar_top_bar(
    width_px: f32,
    left_pad: f32,
    nav: ChromeNavProps,
    cx: &App,
    on_intent: impl Fn(&ChromeNavIntent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    render_sidebar_top_bar_with_nav_opacity(width_px, left_pad, 1.0, 0.0, nav, cx, on_intent)
}

/// Like [`render_sidebar_top_bar`], modulating the navigation cluster opacity
/// and horizontal counter-shift during rail/drawer slides so buttons stay
/// pinned clear of macOS traffic lights while the panel glides beneath them.
pub fn render_sidebar_top_bar_with_nav_opacity(
    width_px: f32,
    left_pad: f32,
    nav_opacity: f32,
    nav_offset_x: f32,
    mut nav: ChromeNavProps,
    cx: &App,
    on_intent: impl Fn(&ChromeNavIntent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = cx.theme();
    let bar_h = chrome_height(theme.ui_scale);
    let count = (2 + usize::from(nav.show_sidebar_toggle)) as f32;
    let max_tool = ((width_px - left_pad - 8.0 - (count - 1.0) * nav.gap) / count).floor().max(22.0);
    nav.tool_w = nav.tool_w.min(max_tool).min((bar_h - 6.0).max(22.0));
    let nav_opacity = nav_opacity.clamp(0.0, 1.0);
    let cluster = (nav_opacity > 0.001).then(|| {
        let el = render_chrome_nav_cluster(nav, on_intent);
        if nav_opacity < 1.0 || nav_offset_x.abs() > 0.05 {
            div().relative().left(px(nav_offset_x)).opacity(nav_opacity).child(el).into_any_element()
        } else {
            el
        }
    });

    chrome_drag_handlers(
        h_flex()
            .id("sidebar-top-bar")
            .flex_none()
            .overflow_hidden()
            .w(px(width_px.max(0.)))
            .h(px(bar_h))
            .pl(px(left_pad))
            .pr(px(8.))
            .bg(theme.colors.sidebar_bg)
            .children(cluster),
    )
    .into_any_element()
}

/// Typed interaction intent emitted by an auxiliary page header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuxiliaryHeaderIntent {
    ToggleSidebar,
    GoBack,
    GoForward,
    GoHome,
}

/// Plain projection for an auxiliary page header bar (Settings, Trash, What's New).
#[derive(Clone, Debug, PartialEq)]
pub struct AuxiliaryHeaderProps {
    pub title: SharedString,
    pub home_label: SharedString,
    pub can_back: bool,
    pub can_forward: bool,
    pub back_label: SharedString,
    pub back_tip: SharedString,
    pub forward_label: SharedString,
    pub forward_tip: SharedString,
    pub left_pad: f32,
    pub right_pad: f32,
    pub max_width: Option<f32>,
}

/// Horizontal padding `(left_pad, right_pad)` for the outline top bar, keeping
/// breadcrumbs aligned with the page side gutter when the desktop sidebar is open,
/// clearing macOS traffic lights when it is collapsed/overlaid, and optically aligning
/// trailing tool buttons with the right gutter.
pub fn content_bar_padding_for(
    available_w: f32,
    desktop_sidebar_visible: bool,
    is_mac: bool,
    is_fullscreen: bool,
    theme: &Theme,
) -> (f32, f32) {
    let gutter = theme.content_gutter_for(available_w);
    let left_pad = if desktop_sidebar_visible { gutter } else { traffic_reserve_for(is_mac, is_fullscreen, theme.ui_scale) };
    let right_pad = (gutter - 7.0 * theme.ui_scale).round().max((12.0 * theme.ui_scale).round());
    (left_pad, right_pad)
}

/// Computes `(left_pad, right_pad)` for the active window's outline top bar.
pub fn content_bar_padding(available_w: f32, desktop_sidebar_visible: bool, window: &Window, theme: &Theme) -> (f32, f32) {
    content_bar_padding_for(available_w, desktop_sidebar_visible, cfg!(target_os = "macos"), window.is_fullscreen(), theme)
}

/// Computes `(left_pad, right_pad)` for an auxiliary top bar (Trash, What's New, Settings).
pub fn auxiliary_bar_padding(available_w: f32, window: &Window, theme: &Theme) -> (f32, f32) {
    (traffic_reserve(window, theme.ui_scale), theme.content_gutter_for(available_w))
}

pub fn in_content_column(max_width_px: Option<f32>, gutter_px: f32, item: AnyElement) -> AnyElement {
    let gutter = gutter_px.max(0.);
    if max_width_px.is_none() && gutter <= 0. {
        return item;
    }
    let mut inner = div().w_full().min_w_0();
    if let Some(max) = max_width_px {
        inner = inner.max_w(px(max));
    }
    div().w_full().px(px(gutter)).flex().justify_center().child(inner.child(item)).into_any_element()
}

pub fn header_side_pad(max_width: Option<f32>, window: &Window) -> f32 {
    header_side_pad_for(max_width, f32::from(window.viewport_size().width))
}

pub fn header_side_pad_for(max_width: Option<f32>, available_w: f32) -> f32 {
    let outer_gap = max_width.map_or(0., |max| ((available_w - max) * 0.5).max(0.));
    (16.0 - outer_gap).max(0.)
}

/// Renders the unified top chrome bar for auxiliary pages (`Settings`, `Trash`, `What's New`):
/// `[traffic lights reserve, back, forward, Home › Title]` with empty-space drag and double-click zoom.
pub fn render_auxiliary_header(
    props: AuxiliaryHeaderProps,
    cx: &App,
    on_intent: impl Fn(&AuxiliaryHeaderIntent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = cx.theme();
    let k = theme.ui_scale;
    let bar_h = chrome_height(k);
    let tool_w = (28.0 * k).round().min((bar_h - 6.0).max(22.0));
    let nav_gap = (2.0 * k).round();
    let nav = ChromeNavProps {
        show_sidebar_toggle: false,
        sidebar_open: false,
        sidebar_badge_dot: false,
        sidebar_label: SharedString::default(),
        sidebar_tip: SharedString::default(),
        can_back: props.can_back,
        can_forward: props.can_forward,
        back_label: props.back_label.clone(),
        back_tip: props.back_tip.clone(),
        forward_label: props.forward_label.clone(),
        forward_tip: props.forward_tip.clone(),
        tool_w,
        gap: nav_gap,
    };
    render_auxiliary_header_with_nav(props, Some((nav, 1.0)), cx, on_intent)
}

/// Like [`render_auxiliary_header`], optionally hiding or cross-fading the leading navigation
/// cluster (`[sidebar toggle, back, forward]`) when a desktop sidebar is already open on the left
/// so navigation controls and macOS traffic-light padding are never duplicated.
pub fn render_auxiliary_header_with_nav(
    props: AuxiliaryHeaderProps,
    nav: Option<(ChromeNavProps, f32)>,
    cx: &App,
    on_intent: impl Fn(&AuxiliaryHeaderIntent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = cx.theme();
    let k = theme.ui_scale;
    let bar_h = chrome_height(k);
    let row_h = theme.control.row();
    let sep = (f32::from(theme.font_size.body) * 0.92).round().clamp(12., 16.);

    let on_intent: Rc<dyn Fn(&AuxiliaryHeaderIntent, &mut Window, &mut App)> = Rc::new(on_intent);
    let on_home = Rc::clone(&on_intent);

    let shared_rail = nav.as_ref().is_none_or(|(props, _)| props.show_sidebar_toggle);
    let leading_nav = nav.and_then(|(mut nav_props, opacity)| {
        let opacity = opacity.clamp(0.0, 1.0);
        if opacity <= 0.001 {
            return None;
        }
        nav_props.tool_w = nav_props.tool_w.min((bar_h - 6.0).max(22.0));
        let on_nav = Rc::clone(&on_intent);
        let cluster = render_chrome_nav_cluster(nav_props, move |intent, window, cx| match intent {
            ChromeNavIntent::ToggleSidebar => on_nav(&AuxiliaryHeaderIntent::ToggleSidebar, window, cx),
            ChromeNavIntent::GoBack => on_nav(&AuxiliaryHeaderIntent::GoBack, window, cx),
            ChromeNavIntent::GoForward => on_nav(&AuxiliaryHeaderIntent::GoForward, window, cx),
        });
        Some(if opacity < 1.0 { div().opacity(opacity).child(cluster).into_any_element() } else { cluster })
    });

    // Keep the Home hit area and drag boundaries fixed. The standalone
    // two-button header has no outline counterpart, so keep its original inset.
    let gap = (AUX_NAV_GAP * k).round();
    let (home_left, home_right) =
        if shared_rail { auxiliary_home_padding(leading_nav.is_some().then_some(gap)) } else { (AUX_HOME_PAD, AUX_HOME_PAD) };
    let crumbs = h_flex()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .text_size(theme.font_size.body)
        .line_height(row_h)
        .child(
            div()
                .id("aux-home-crumb")
                .flex_none()
                .h(row_h)
                .pl(px(home_left))
                .pr(px(home_right))
                .rounded_sm()
                .text_color(theme.colors.muted)
                .cursor_pointer()
                .hover(|s| s.bg(theme.colors.hover).text_color(theme.colors.text))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_home(&AuxiliaryHeaderIntent::GoHome, window, cx);
                })
                .child(props.home_label),
        )
        .child(div().w(px(sep)).flex_none().flex().items_center().justify_center().child(icon(
            "chevron-right",
            sep.min(13.),
            theme.colors.faint,
        )))
        .child(
            div()
                .min_w_0()
                .h(row_h)
                .px(px(4.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.colors.text)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(props.title),
        );

    chrome_drag_handlers(
        h_flex()
            .id("auxiliary-top-bar")
            .w_full()
            .flex_none()
            .h(px(bar_h))
            .pl(px(props.left_pad))
            .pr(px(props.right_pad))
            .gap(px(gap))
            .children(leading_nav)
            .child(crumbs),
    )
    .into_any_element()
}

fn auxiliary_home_padding(nav_gap: Option<f32>) -> (f32, f32) {
    let left = CRUMB_TEXT_PAD + nav_gap.map_or(0., |gap| CONTENT_BAR_GAP - gap);
    let total = 2. * AUX_HOME_PAD;
    // Outside the supported type scale prefer the original target to clipping.
    if (0.0..=total).contains(&left) {
        (left, total - left)
    } else {
        (AUX_HOME_PAD, AUX_HOME_PAD)
    }
}

pub fn render_auxiliary_title(title: impl Into<SharedString>, theme: &Theme) -> Div {
    let t = theme.content.title;
    let mut heading = div()
        .font_family(theme.fonts.heading)
        .text_size(px(t.size))
        .line_height(px(t.line_height))
        .font_weight(FontWeight::BOLD)
        .child(title.into());
    if let Some(fallbacks) = theme.heading_fallbacks() {
        heading.text_style().font_fallbacks = Some(fallbacks);
    }
    div().pt_2().pb_3().child(heading)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_ink_tracks_the_outline_without_changing_hit_width() {
        use crate::ui::theme::{DEFAULT_UI_SIZE, UI_SIZES};

        for size in UI_SIZES {
            let gap = (AUX_NAV_GAP * (f32::from(size) / DEFAULT_UI_SIZE)).round();
            for nav in [None, Some(gap)] {
                let (left, right) = auxiliary_home_padding(nav);
                assert!(left >= 0. && right >= 0.);
                assert_eq!(left + right, 2. * AUX_HOME_PAD);
                assert_eq!(left + nav.unwrap_or(0.), CRUMB_TEXT_PAD + nav.map_or(0., |_| CONTENT_BAR_GAP));
            }
        }
        assert_eq!(auxiliary_home_padding(Some(CONTENT_BAR_GAP + CRUMB_TEXT_PAD + 1.)), (AUX_HOME_PAD, AUX_HOME_PAD));
    }

    #[test]
    fn header_side_pad_tracks_outer_column_gap() {
        assert_eq!(header_side_pad_for(None, 1280.), 16.);
        assert_eq!(header_side_pad_for(Some(800.), 1280.), 0.);
        assert_eq!(header_side_pad_for(Some(800.), 820.), 6.);
        assert_eq!(header_side_pad_for(Some(800.), 640.), 16.);
    }

    #[test]
    fn unified_chrome_metrics_clear_traffic_lights_and_drop_reserve_in_fullscreen() {
        assert_eq!(chrome_height(11. / 13.), 38.);
        assert_eq!(chrome_height(1.), 38.);
        assert_eq!(chrome_height(18. / 13.), 53.);

        assert_eq!(traffic_reserve_for(true, false, 1.), TRAFFIC_RESERVE_MAC);
        assert_eq!(traffic_reserve_for(true, true, 1.), 12.);
        assert_eq!(traffic_reserve_for(false, false, 1.), 12.);
        assert_eq!(traffic_reserve_for(false, false, 18. / 13.), 17.);

        assert_eq!(chrome_nav_cluster_width(true, 28., 2.), 88.);
        assert_eq!(chrome_nav_cluster_width(false, 28., 2.), 58.);
    }

    #[test]
    fn content_bar_padding_follows_page_gutter_when_sidebar_is_visible() {
        let theme = Theme::light();
        assert_eq!(content_bar_padding_for(960., true, true, false, &theme), (28., 21.));
        assert_eq!(content_bar_padding_for(960., false, true, false, &theme), (TRAFFIC_RESERVE_MAC, 21.));
        assert_eq!(content_bar_padding_for(960., false, true, true, &theme), (12., 21.));
        assert_eq!(content_bar_padding_for(390., false, true, false, &theme), (TRAFFIC_RESERVE_MAC, 12.));
    }
}
