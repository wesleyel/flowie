//! Menus (`RenderOnce` components): floating `MenuCard`, `MenuItem`, `MenuSeparator`,
//! `MenuHeading`, `MenuCell`, `ColorSwatch`, scroll fade/auto-scroll chrome, and placement helpers.

pub mod bar;
pub mod reading;

use gpui::{
    anchored, canvas, deferred, div, fill, linear_color_stop, linear_gradient, point, prelude::*, px, size, AnyElement, App, Bounds,
    ClickEvent, Corners, DispatchPhase, ElementId, FocusHandle, FontWeight, Hsla, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, Pixels, Point, ScrollHandle, SharedString, StyleRefinement, Window,
};

use crate::components::controls::Shortcut;
use crate::platform::Instant;
use crate::ui::anim::{apply_enter_motion, MotionAxis, MotionFrame};
use crate::ui::icons::{VisualIcon, VisualIconSlot};
use crate::ui::scrollbar::scrollbar;
use crate::ui::styled::{h_flex, v_flex, StyledExt, Surface};
use crate::ui::theme::{ActiveTheme, Radii, Theme};

pub const MENU_W: f32 = 256.;
/// Unscaled height of the subtle top/bottom scroll-overflow fade strips inside a scrollable menu.
pub const MENU_FADE_H: f32 = 22.;
/// Scroll distance over which each top/bottom fade strip ramps from `0.0` to `1.0`.
pub const MENU_FADE_RAMP: f32 = 16.;
/// Unscaled pointer hover zone height at the top/bottom of a scrollable menu that triggers auto-scroll.
pub const MENU_EDGE_SCROLL_ZONE: f32 = 24.;
/// Maximum auto-scroll speed (logical px/s) when resting at the extreme top/bottom edge of a menu.
pub const MENU_EDGE_SCROLL_SPEED: f32 = 190.;

/// The icon and shortcut follow the same quiet hover as the label.
const ROW: &str = "menu-row";
const ICON: f32 = 14.;

/// Rows, section titles and rules share the same optical left edge. Reserve
/// the mark even on unchecked rows so a changing command never shifts text.
#[derive(Clone, Copy)]
struct MenuAxis {
    pad: f32,
    mark: f32,
    gap: f32,
}

impl MenuAxis {
    fn new(scale: f32) -> Self {
        Self { pad: 6., mark: (ICON + 4.) * scale, gap: (6. * scale).round() }
    }

    fn label_x(self) -> f32 {
        self.pad + self.mark + self.gap
    }
}

fn menu_width(requested: f32, viewport: f32) -> f32 {
    requested.min(viewport - 16.).max(0.)
}

/// Opacity factors `(top_fade, bottom_fade)` in `0.0..=1.0` for a scrollable menu list.
/// Returns `(0.0, 0.0)` when `max_scroll <= 0.5` (all rows fit without scrolling).
pub fn scroll_fade_factors(scroll_top: f32, max_scroll: f32, ramp_px: f32) -> (f32, f32) {
    if max_scroll <= 0.5 {
        return (0.0, 0.0);
    }
    let ramp = ramp_px.max(1.0);
    let clamped = scroll_top.clamp(0.0, max_scroll);
    let top = (clamped / ramp).clamp(0.0, 1.0);
    let bottom = ((max_scroll - clamped) / ramp).clamp(0.0, 1.0);
    (top, bottom)
}

/// Signed auto-scroll velocity (logical px/s; `< 0` scrolls up toward `0`, `> 0` scrolls down
/// toward `max_scroll`) when the pointer rests at `rel_y` inside a `viewport_h`-tall scrollable menu.
pub fn edge_autoscroll_velocity(rel_y: f32, viewport_h: f32, scroll_top: f32, max_scroll: f32, zone_px: f32, max_speed: f32) -> f32 {
    if max_scroll <= 0.5 || zone_px <= 0.0 || max_speed <= 0.0 || viewport_h <= 0.0 || rel_y < 0.0 || rel_y > viewport_h {
        return 0.0;
    }
    let zone = zone_px.min(viewport_h * 0.35);
    if zone <= 0.5 {
        return 0.0;
    }
    if rel_y < zone && scroll_top > 0.5 {
        let depth = ((zone - rel_y) / zone).clamp(0.0, 1.0);
        -((0.25 + 0.75 * depth * depth) * max_speed)
    } else if rel_y > viewport_h - zone && scroll_top < max_scroll - 0.5 {
        let depth = ((rel_y - (viewport_h - zone)) / zone).clamp(0.0, 1.0);
        (0.25 + 0.75 * depth * depth) * max_speed
    } else {
        0.0
    }
}

#[derive(Default)]
struct MenuEdgeScrollState {
    pointer: Option<Point<Pixels>>,
    last_tick: Option<Instant>,
}

fn menu_scroll_chrome(id: ElementId, scroll: ScrollHandle, theme: Theme) -> AnyElement {
    let bg = theme.colors.elevated;
    let inner_r = Radii::inner(theme.radius.md);
    let fade_want = (MENU_FADE_H * theme.ui_scale).round();
    let ramp = MENU_FADE_RAMP * theme.ui_scale;
    let zone = MENU_EDGE_SCROLL_ZONE * theme.ui_scale;
    let speed = MENU_EDGE_SCROLL_SPEED * theme.ui_scale;

    let scroll_prepaint = scroll.clone();
    div()
        .absolute()
        .inset(px(1.))
        .child(
            canvas(
                move |bounds, window, cx| {
                    let state = window.use_keyed_state(id, cx, |_, _| MenuEdgeScrollState::default());
                    let max_scroll = f32::from(scroll_prepaint.max_offset().y).max(0.0);
                    let mut scroll_top = f32::from(-scroll_prepaint.offset().y).clamp(0.0, max_scroll);
                    let view_h = f32::from(bounds.size.height);

                    let pointer = state.read(cx).pointer;
                    let vel = pointer.filter(|pt| bounds.contains(pt)).map_or(0.0, |pt| {
                        edge_autoscroll_velocity(f32::from(pt.y - bounds.top()), view_h, scroll_top, max_scroll, zone, speed)
                    });

                    if vel != 0.0 {
                        let now = Instant::now();
                        let prev = state.read(cx).last_tick;
                        if let Some(prev) = prev {
                            let dt = now.duration_since(prev).as_secs_f32().clamp(1.0 / 120.0, 0.05);
                            scroll_top = (scroll_top + vel * dt).clamp(0.0, max_scroll);
                            scroll_prepaint.set_offset(point(scroll_prepaint.offset().x, px(-scroll_top)));
                        }
                        state.update(cx, |s, _| s.last_tick = Some(now));
                        let still_can_move = (vel < 0.0 && scroll_top > 0.5) || (vel > 0.0 && scroll_top < max_scroll - 0.5);
                        if still_can_move {
                            window.request_animation_frame();
                            crate::ui::probe::animating();
                        }
                    } else if state.read(cx).last_tick.is_some() {
                        state.update(cx, |s, _| s.last_tick = None);
                    }

                    (state, scroll_top, max_scroll)
                },
                move |bounds, (state, scroll_top, max_scroll), window, _cx| {
                    let (top_a, bot_a) = scroll_fade_factors(scroll_top, max_scroll, ramp);
                    let fade_h = px(fade_want.min((f32::from(bounds.size.height) * 0.35).floor()).max(0.0));
                    if fade_h > Pixels::ZERO {
                        if top_a > 0.01 {
                            let strip = Bounds::new(bounds.origin, size(bounds.size.width, fade_h));
                            let grad = linear_gradient(180., linear_color_stop(bg, 0.), linear_color_stop(bg.opacity(0.), 1.));
                            let corners = Corners { top_left: inner_r, top_right: inner_r, bottom_left: px(0.), bottom_right: px(0.) };
                            window.paint_quad(fill(strip, grad.opacity(top_a)).corner_radii(corners));
                        }
                        if bot_a > 0.01 {
                            let strip = Bounds::new(
                                point(bounds.left(), (bounds.bottom() - fade_h).max(bounds.top())),
                                size(bounds.size.width, fade_h),
                            );
                            let grad = linear_gradient(180., linear_color_stop(bg.opacity(0.), 0.), linear_color_stop(bg, 1.));
                            let corners = Corners { top_left: px(0.), top_right: px(0.), bottom_left: inner_r, bottom_right: inner_r };
                            window.paint_quad(fill(strip, grad.opacity(bot_a)).corner_radii(corners));
                        }
                    }

                    if max_scroll > 0.5 {
                        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble {
                                return;
                            }
                            let inside = bounds.contains(&ev.position);
                            let prev_inside = state.read(cx).pointer.is_some_and(|p| bounds.contains(&p));
                            let next_ptr = inside.then_some(ev.position);
                            if state.read(cx).pointer != next_ptr {
                                state.update(cx, |s, _| {
                                    s.pointer = next_ptr;
                                    if !inside {
                                        s.last_tick = None;
                                    }
                                });
                                if inside {
                                    let rel_y = f32::from(ev.position.y - bounds.top());
                                    let cur_top = f32::from(-scroll.offset().y).clamp(0.0, max_scroll);
                                    let v =
                                        edge_autoscroll_velocity(rel_y, f32::from(bounds.size.height), cur_top, max_scroll, zone, speed);
                                    if v != 0.0 {
                                        window.refresh();
                                    }
                                } else if prev_inside {
                                    window.refresh();
                                }
                            }
                        });
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// Floating card container for context menus, format menus, and menu-bar dropdowns (`RenderOnce`).
#[derive(IntoElement)]
pub struct MenuCard {
    id: ElementId,
    focus: Option<FocusHandle>,
    scroll: Option<(ElementId, ScrollHandle, Pixels)>,
    children: Vec<AnyElement>,
    style: StyleRefinement,
    motion: Option<(MotionFrame, MotionAxis)>,
    on_mouse_down_out: Option<Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>>,
    on_key_down: Option<Box<dyn Fn(&KeyDownEvent, &mut Window, &mut App) + 'static>>,
}

impl MenuCard {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            focus: None,
            scroll: None,
            children: Vec::new(),
            style: StyleRefinement::default(),
            motion: None,
            on_mouse_down_out: None,
            on_key_down: None,
        }
    }

    /// Apply Paper entrance motion to this menu card (no-op once settled).
    pub fn motion(mut self, frame: MotionFrame, axis: MotionAxis) -> Self {
        if !frame.is_settled() {
            self.motion = Some((frame, axis));
        }
        self
    }

    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn scrollable(mut self, bar_id: impl Into<ElementId>, scroll: &ScrollHandle, max_h: Pixels) -> Self {
        self.scroll = Some((bar_id.into(), scroll.clone(), max_h));
        self
    }

    pub fn on_mouse_down_out(mut self, handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_mouse_down_out = Some(Box::new(handler));
        self
    }

    pub fn on_key_down(mut self, handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_key_down = Some(Box::new(handler));
        self
    }
}

impl Styled for MenuCard {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for MenuCard {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for MenuCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let width = menu_width((MENU_W * theme.ui_scale).round(), f32::from(window.viewport_size().width));
        let pad_y = self.scroll.as_ref().map_or(6.0, |(_, _, max_h)| ((f32::from(*max_h) - 2.0) * 0.5).clamp(0.0, 6.0));
        let mut card = v_flex()
            .id(self.id.clone())
            .occlude()
            .w(px(width))
            .px(px(6.))
            .py(px(pad_y))
            .surface(&theme, Surface::Overlay)
            .text_size(theme.font_size.body)
            .text_color(theme.colors.text);

        card.style().refine(&self.style);

        card = card
            .when_some(self.focus, |d, f| d.track_focus(&f))
            .when_some(self.on_mouse_down_out, |d, h| d.on_mouse_down_out(h))
            .when_some(self.on_key_down, |d, h| d.on_key_down(h))
            .children(self.children);

        let el = if let Some((bar_id, scroll, max_h)) = self.scroll {
            let clamped = max_h.max(px(0.));
            let chrome_id: ElementId = (self.id, "menu-scroll-chrome").into();
            div()
                .relative()
                .max_h(clamped)
                .child(card.max_h(clamped).overflow_y_scroll().track_scroll(&scroll))
                .child(menu_scroll_chrome(chrome_id, scroll.clone(), theme))
                .child(scrollbar(bar_id, &scroll, theme))
                .into_any_element()
        } else {
            card.into_any_element()
        };
        if let Some((frame, axis)) = self.motion {
            apply_enter_motion(div().child(el), frame, axis).into_any_element()
        } else {
            el
        }
    }
}

/// One menu row for contextual actions or application commands. The mark column
/// stays reserved so that toggling a checked command never shifts its label.
#[derive(IntoElement)]
pub struct MenuItem {
    id: ElementId,
    icon: Option<VisualIcon>,
    disabled: bool,
    checked: bool,
    selected: bool,
    label: SharedString,
    shortcut: Option<SharedString>,
    danger: bool,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
    on_hover: Option<Box<dyn Fn(&bool, &mut Window, &mut App) + 'static>>,
}

impl MenuItem {
    pub fn new(id: impl Into<ElementId>, icon: impl Into<VisualIcon>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon: Some(icon.into()),
            disabled: false,
            checked: false,
            selected: false,
            label: label.into(),
            shortcut: None,
            danger: false,
            on_click: None,
            on_hover: None,
        }
    }

    pub fn command(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self { checked, icon: checked.then_some(VisualIcon::Svg("check")), ..Self::new(id, "check", label) }
    }

    /// The action glyph occupies the mark column only when there is no check.
    pub fn action_icon(mut self, icon: VisualIcon) -> Self {
        if !self.checked {
            self.icon = Some(icon);
        }
        self
    }

    pub fn disabled(mut self, value: bool) -> Self {
        self.disabled = value;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn shortcut(mut self, shortcut: Option<impl Into<SharedString>>) -> Self {
        self.shortcut = shortcut.map(Into::into);
        self
    }

    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    pub fn on_hover(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_hover = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for MenuItem {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let c = theme.colors;
        let axis = MenuAxis::new(theme.ui_scale);
        let highlighted = self.selected && !self.disabled;
        let (ink, glyph) = if self.disabled {
            (c.faint, c.faint)
        } else if self.danger {
            (c.danger, c.danger)
        } else if self.checked {
            (c.text, c.accent)
        } else if highlighted {
            (c.text, c.text)
        } else {
            (c.text, c.muted)
        };
        let fill = c.row_selected;
        let shortcut_ink = if self.disabled {
            c.faint
        } else if highlighted {
            ink
        } else {
            c.muted
        };
        let leading = self.icon.map(|icon| {
            VisualIconSlot::new(icon)
                .size(ICON)
                .color(glyph)
                .dimmed(self.disabled)
                .when(!self.disabled && !self.checked && !highlighted, |v| v.hover_in(ROW, ink))
        });
        h_flex()
            .id(self.id)
            .group(ROW)
            .relative()
            .flex_none()
            .min_w_0()
            .gap(px(axis.gap))
            .px(px(axis.pad))
            .py(px(3.))
            .min_h(theme.control.row())
            .rounded(theme.radius.md)
            .text_color(ink)
            .when(highlighted || (self.checked && !self.disabled), |d| d.bg(fill))
            .when(self.disabled, |d| d.cursor_default())
            .when(!self.disabled, |d| d.cursor_pointer().hover(move |s| s.bg(fill)).active(|s| s.bg(c.pressed)))
            .child(h_flex().flex_none().size(px(axis.mark)).justify_center().children(leading))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_normal()
                    .line_height(px((17. * theme.ui_scale).round()))
                    .when(self.checked, |d| d.font_weight(FontWeight::MEDIUM))
                    .child(self.label),
            )
            .when_some(self.shortcut, |d, k| {
                let hint = Shortcut::new(k, shortcut_ink);
                d.child(if self.disabled || highlighted { hint } else { hint.hover_in(ROW, ink) })
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when_some(self.on_hover.filter(|_| !self.disabled), |d, handler| d.on_hover(handler))
            .when_some(self.on_click.filter(|_| !self.disabled), |d, handler| d.on_click(handler))
    }
}

/// A horizontal divider line inside a menu (`RenderOnce`).
#[derive(IntoElement, Default)]
pub struct MenuSeparator;

impl MenuSeparator {
    pub fn new() -> Self {
        Self
    }
}

impl RenderOnce for MenuSeparator {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let axis = MenuAxis::new(theme.ui_scale);
        div().flex_none().py(px(4.)).pl(px(axis.label_x())).pr(px(axis.pad)).child(div().h(px(1.)).bg(theme.colors.divider))
    }
}

/// A section label inside a menu (`RenderOnce`).
#[derive(IntoElement)]
pub struct MenuHeading {
    label: SharedString,
}

impl MenuHeading {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self { label: label.into() }
    }
}

impl RenderOnce for MenuHeading {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let axis = MenuAxis::new(theme.ui_scale);
        div()
            .flex_none()
            .pl(px(axis.label_x()))
            .pr(px(axis.pad))
            .pt_1()
            .pb(px(2.))
            .text_size(theme.font_size.xs)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.colors.muted)
            .child(self.label)
    }
}

/// A small 24px square choice inside a row of choices (`RenderOnce`: block types, colors).
#[derive(IntoElement)]
pub struct MenuCell {
    id: ElementId,
    selected: bool,
    highlighted: bool,
    children: Vec<AnyElement>,
    style: StyleRefinement,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
}

impl MenuCell {
    pub fn new(id: impl Into<ElementId>, selected: bool) -> Self {
        Self { id: id.into(), selected, highlighted: false, children: Vec::new(), style: StyleRefinement::default(), on_click: None }
    }

    pub fn highlighted(mut self, highlighted: bool) -> Self {
        self.highlighted = highlighted;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl Styled for MenuCell {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for MenuCell {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for MenuCell {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let filled = self.selected || self.highlighted;
        let mut base = h_flex()
            .id(self.id)
            .flex_none()
            .size(px(24.))
            .justify_center()
            .rounded(theme.radius.md)
            .cursor_pointer()
            .when(filled, |d| d.bg(theme.colors.row_selected))
            .when(self.selected && self.highlighted, |d| d.border_1().border_color(theme.colors.focus))
            .when(!filled, |d| d.hover(|s| s.bg(theme.colors.row_selected)))
            .active(|s| s.bg(theme.colors.pressed))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        base.style().refine(&self.style);
        base.children(self.children).when_some(self.on_click, |d, handler| d.on_click(handler))
    }
}

/// A color choice (`RenderOnce`): a 12px dot inside a 24px circular cell.
#[derive(IntoElement)]
pub struct ColorSwatch {
    id: ElementId,
    color: Hsla,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
}

impl ColorSwatch {
    pub fn new(id: impl Into<ElementId>, color: Hsla) -> Self {
        Self { id: id.into(), color, on_click: None }
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for ColorSwatch {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut cell = MenuCell::new(self.id, false).rounded_full().child(dot(self.color));
        if let Some(handler) = self.on_click {
            cell = cell.on_click(handler);
        }
        cell
    }
}

/// The 12px color dot, also used in inline completion rows.
pub fn dot(color: Hsla) -> gpui::Div {
    div().size(px(12.)).rounded_full().bg(color)
}

/// Compute the maximum menu height that fits inside the current window.
pub fn max_menu_height(window: &Window) -> Pixels {
    (window.viewport_size().height - px(16.)).max(px(0.))
}

/// Place a card at a window position, kept inside the window.
pub fn place(at: Point<Pixels>, card: impl IntoElement) -> AnyElement {
    deferred(anchored().position(at + point(px(2.), px(2.))).snap_to_window_with_margin(px(8.)).child(card))
        .with_priority(2)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_glyph_never_hides_a_check_or_moves_the_caption() {
        let checked = MenuItem::command("reading", "Reading", true).action_icon(VisualIcon::Svg("book-open")).disabled(true);
        let regular = MenuItem::command("reading", "Reading", false).action_icon(VisualIcon::Svg("book-open")).selected(true);
        assert_eq!(checked.icon, Some(VisualIcon::Svg("check")));
        assert_eq!(regular.icon, Some(VisualIcon::Svg("book-open")));
        assert!(checked.disabled && checked.checked && !regular.checked && regular.selected);
        assert_eq!(MenuAxis::new(1.).label_x(), 30.);
    }

    #[test]
    fn default_width_respects_the_overlay_margin_before_user_overrides() {
        assert_eq!(menu_width(MENU_W, 390.), 256.);
        assert_eq!(menu_width(MENU_W * 18. / 13., 320.), 304.);
        assert_eq!(menu_width(MENU_W, 8.), 0.);
    }

    #[test]
    fn scroll_fade_and_edge_autoscroll_respect_bounds_and_ends() {
        assert_eq!(scroll_fade_factors(0.0, 0.0, 16.0), (0.0, 0.0));
        assert_eq!(scroll_fade_factors(0.0, 120.0, 16.0), (0.0, 1.0));
        assert_eq!(scroll_fade_factors(8.0, 120.0, 16.0), (0.5, 1.0));
        assert_eq!(scroll_fade_factors(60.0, 120.0, 16.0), (1.0, 1.0));
        assert_eq!(scroll_fade_factors(120.0, 120.0, 16.0), (1.0, 0.0));

        // No overflow -> never auto-scrolls.
        assert_eq!(edge_autoscroll_velocity(4.0, 300.0, 0.0, 0.0, 24.0, 180.0), 0.0);
        // At top end (`scroll_top == 0`), resting near top does not scroll up, resting near bottom scrolls down.
        assert_eq!(edge_autoscroll_velocity(4.0, 300.0, 0.0, 120.0, 24.0, 180.0), 0.0);
        assert!(edge_autoscroll_velocity(294.0, 300.0, 0.0, 120.0, 24.0, 180.0) > 0.0);
        // Mid-scroll: top edge scrolls up (< 0), middle stays 0, bottom edge scrolls down (> 0), deeper edge scrolls faster.
        let gentle_up = edge_autoscroll_velocity(20.0, 300.0, 40.0, 120.0, 24.0, 180.0);
        let fast_up = edge_autoscroll_velocity(2.0, 300.0, 40.0, 120.0, 24.0, 180.0);
        assert!(fast_up < gentle_up && gentle_up < 0.0);
        assert_eq!(edge_autoscroll_velocity(150.0, 300.0, 40.0, 120.0, 24.0, 180.0), 0.0);
        let gentle_down = edge_autoscroll_velocity(280.0, 300.0, 40.0, 120.0, 24.0, 180.0);
        let fast_down = edge_autoscroll_velocity(298.0, 300.0, 40.0, 120.0, 24.0, 180.0);
        assert!(fast_down > gentle_down && gentle_down > 0.0);
        // At bottom end (`scroll_top == max_scroll`), resting near bottom stops.
        assert_eq!(edge_autoscroll_velocity(298.0, 300.0, 120.0, 120.0, 24.0, 180.0), 0.0);
    }
}
