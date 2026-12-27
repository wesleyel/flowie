//! Compact LaTeX bar beside the formula for in-place formula editing (`flowie-ui`).

use std::rc::Rc;

use gpui::{
    anchored, div, point, prelude::*, px, AnyElement, App, Bounds, Entity, FocusHandle, MouseButton, MouseDownEvent, Pixels, Point,
    ScrollHandle, SharedString, TextRun, Window,
};

use crate::command_schema::DispatchTarget;
use crate::components::{Popover, TextField};
use crate::ui::anim::{MotionAxis, MotionFrame};
use crate::ui::icons::icon;
use crate::ui::styled::{h_flex, v_flex};
use crate::ui::theme::ActiveTheme;

/// Optional host action guard attached to the formula input wrapper so mutating
/// outline commands do not leak out of the bar.
pub type MathBarActionGuard = Rc<dyn Fn(&FocusHandle, &DispatchTarget, &mut Window, &mut App)>;

/// Optional right-click context menu trigger anchored on mouse position.
pub type MathBarContextMenuCallback = Rc<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;

/// Where the edited formula is on screen, in window coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MathBarAnchor {
    pub left: Pixels,
    pub top: Pixels,
    pub bottom: Pixels,
    pub pane: Bounds<Pixels>,
}

impl MathBarAnchor {
    /// Top-left corner of a bar of `width` x `height` below the formula, or above it where there
    /// is no room, and whether it is above. `None` when neither fits or the formula is scrolled
    /// out of the pane: the bar then docks at the bottom.
    pub fn place(&self, width: Pixels, height: Pixels, gap: Pixels) -> Option<(Point<Pixels>, bool)> {
        let edge = px(8.);
        if self.bottom <= self.pane.top() || self.top >= self.pane.bottom() {
            return None;
        }
        let x = self.left.min(self.pane.right() - edge - width).max(self.pane.left() + edge).round();
        let below = (self.bottom + gap).round();
        let above = (self.top - gap - height).round();
        if below >= self.pane.top() && below + height <= self.pane.bottom() - edge {
            Some((point(x, below), false))
        } else if above >= self.pane.top() + edge {
            Some((point(x, above), true))
        } else {
            None
        }
    }
}

/// Pure UI view model for the compact LaTeX editor bar.
pub struct MathBarProps {
    pub field: Entity<TextField>,
    pub display: bool,
    pub available_width: Pixels,
    pub viewport_height: Pixels,
    pub status: Option<(bool, SharedString)>,
    /// `None` docks the bar at the bottom of the pane.
    pub anchor: Option<MathBarAnchor>,
    pub on_action_guard: Option<MathBarActionGuard>,
    pub on_context_menu: Option<MathBarContextMenuCallback>,
}

/// Metrics derived for one frame of [`math_bar`]: pill width and max internal scroll height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MathBarMetrics {
    pub width: Pixels,
    pub max_field_height: Pixels,
    pub bottom_clearance: Pixels,
}

impl MathBarMetrics {
    /// Measure compact bar width from text advance, growing up to `available_width` before wrapping,
    /// and cap input height at `max_field_height` for internal scrolling.
    pub fn compute(text_width: Pixels, display: bool, available_width: Pixels, viewport_height: Pixels, ui_scale: f32) -> Self {
        let max_w = (available_width - px(16.)).max(px(160.));
        let min_w = px((200. * ui_scale).round()).min(max_w);
        let badge_w = if display { px((36. * ui_scale).round()) } else { px((28. * ui_scale).round()) };
        let chrome_w = badge_w + px((36. * ui_scale).round());
        let width = (text_width + chrome_w).clamp(min_w, max_w);
        let max_field_height = px((112. * ui_scale).round()).min((viewport_height * 0.34).max(px(44.))).max(px(28.));
        let bottom_clearance = px((72. * ui_scale).round());
        Self { width, max_field_height, bottom_clearance }
    }
}

/// Measure single-line advance width of the current formula (or placeholder when empty) in the bar font.
pub fn measure_formula_text_width(text: &str, placeholder: &str, font_family: &str, font_size: Pixels, window: &Window) -> Pixels {
    let line_src = if text.is_empty() { placeholder } else { text };
    let max_line = line_src
        .split('\n')
        .map(|part| {
            if part.is_empty() {
                return px(0.);
            }
            let run = TextRun {
                len: part.len(),
                font: gpui::font(font_family.to_string()),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window.text_system().shape_line(SharedString::from(part.to_string()), font_size, &[run], None).width
        })
        .fold(px(0.), Pixels::max);
    max_line
}

/// Keep the scrollable LaTeX wrapper aligned with the caret line when wrapped past `max_height`.
fn sync_scroll_to_caret(caret_y: Option<(Pixels, Pixels)>, max_height: Pixels, scroll: &ScrollHandle) {
    let Some((top, bottom)) = caret_y else { return };
    let current = -scroll.offset().y;
    let visible_end = current + max_height;
    let next = if top < current {
        top
    } else if bottom > visible_end {
        (bottom - max_height).max(px(0.))
    } else {
        return;
    };
    if (next - current).abs() > px(0.5) {
        scroll.set_offset(point(px(0.), -next));
    }
}

/// Render the compact LaTeX bar beside its formula, or centered at the bottom of the pane.
pub fn math_bar(props: MathBarProps, scroll: &ScrollHandle, motion: MotionFrame, window: &Window, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (raw_text, placeholder, focus_handle, caret_y) = {
        let tf = props.field.read(cx);
        (tf.text().to_string(), tf.placeholder.clone(), tf.focus_handle().clone(), tf.caret_y_span())
    };
    let mut text_w = measure_formula_text_width(&raw_text, placeholder.as_ref(), theme.fonts.mono, theme.font_size.body, window);
    if let Some((_, msg)) = &props.status {
        let msg_w = measure_formula_text_width(msg.as_ref(), "", theme.fonts.ui, theme.font_size.caption, window);
        text_w = text_w.max(msg_w);
    }
    let metrics = MathBarMetrics::compute(text_w, props.display, props.available_width, props.viewport_height, theme.ui_scale);
    sync_scroll_to_caret(caret_y, metrics.max_field_height, scroll);

    let danger = theme.colors.danger;
    let warning = theme.colors.orange;
    let muted = theme.colors.muted;
    let border_color = match &props.status {
        Some((true, _)) => danger,
        Some((false, _)) => warning.opacity(0.8),
        None => theme.colors.accent.opacity(0.55),
    };

    let guard = props.on_action_guard.clone();
    let field_box = div()
        .id("math-bar-field-scroll")
        .flex_1()
        .min_w_0()
        .max_h(metrics.max_field_height)
        .overflow_y_scroll()
        .track_scroll(scroll)
        .font_family(theme.fonts.mono)
        .when_some(guard, |d, guard| {
            let focus = focus_handle.clone();
            d.on_action(move |action: &DispatchTarget, window, cx| guard(&focus, action, window, cx))
        })
        .child(props.field.clone());

    let delim = if props.display { "$$" } else { "$" };
    let badge = div()
        .flex_none()
        .px(px((5. * theme.ui_scale).round()))
        .py(px((2. * theme.ui_scale).round()))
        .rounded(theme.radius.sm)
        .bg(theme.colors.code_bg)
        .font_family(theme.fonts.mono)
        .text_size(theme.font_size.caption)
        .text_color(if props.display { theme.colors.accent } else { muted })
        .child(delim);

    let pad_x = px((10. * theme.ui_scale).round());
    let pad_y = px((6. * theme.ui_scale).round());
    let ctx_cb = props.on_context_menu;
    let gap = px((4. * theme.ui_scale).round());
    // The field's height comes from the last frame; before the first one it is a single line.
    let field_h = match scroll.bounds().size.height {
        h if h > px(0.) => h,
        _ => (theme.font_size.body * 1.6).round(),
    };
    let status_h = if props.status.is_some() { gap + (theme.font_size.caption * 1.6).round() } else { px(0.) };
    let place = props.anchor.and_then(|a| a.place(metrics.width, field_h + pad_y * 2. + px(2.) + status_h, gap));
    let axis = if place.is_some_and(|(_, above)| above) { MotionAxis::YDown } else { MotionAxis::YUp };

    let card = Popover::new("math-bar")
        .motion(motion, axis)
        .w(metrics.width)
        .px(pad_x)
        .py(pad_y)
        .border_color(border_color)
        .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
        .child(
            v_flex()
                .w_full()
                .min_w_0()
                .gap(px((4. * theme.ui_scale).round()))
                .on_mouse_down(MouseButton::Right, move |ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if let Some(cb) = &ctx_cb {
                        cb(ev.position, window, cx);
                    }
                })
                .child(h_flex().w_full().min_w_0().items_center().gap(px((8. * theme.ui_scale).round())).child(badge).child(field_box))
                .when_some(props.status, |d, (is_err, msg)| {
                    let tone = if is_err { danger } else { warning };
                    d.child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .gap_1()
                            .items_center()
                            .child(icon("triangle-alert", 11. * theme.ui_scale, tone).flex_none())
                            .child(div().flex_1().min_w_0().truncate().text_size(theme.font_size.caption).text_color(tone).child(msg)),
                    )
                }),
        );

    if let Some((at, _)) = place {
        return anchored().position(at).child(card).into_any_element();
    }

    // Non-blocking overlay wrapper at the bottom-center of the outline pane (never crossing the sidebar).
    div()
        .absolute()
        .bottom(px((12. * theme.ui_scale).round()))
        .left(px(8.))
        .right(px(8.))
        .flex()
        .justify_center()
        .child(card)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math_bar_sits_by_its_formula_and_docks_when_it_cannot() {
        let pane = Bounds::new(point(px(200.), px(50.)), gpui::size(px(600.), px(500.)));
        let at = |left: f32, top: f32| MathBarAnchor { left: px(left), top: px(top), bottom: px(top + 24.), pane };
        let place = |a: MathBarAnchor| a.place(px(240.), px(40.), px(4.));
        assert_eq!(place(at(300., 100.)), Some((point(px(300.), px(128.)), false)));
        assert_eq!(place(at(780., 100.)), Some((point(px(552.), px(128.)), false)), "stays in the pane");
        assert_eq!(place(at(300., 510.)), Some((point(px(300.), px(466.)), true)), "no room below");
        assert_eq!(place(at(300., 10.)), None, "scrolled out above");
        assert_eq!(place(at(300., 560.)), None, "scrolled out below");
        let tall = MathBarAnchor { left: px(300.), top: px(60.), bottom: px(540.), pane };
        assert_eq!(place(tall), None, "the formula fills the pane");
    }

    #[test]
    fn math_bar_width_grows_before_wrapping_and_respects_narrow_windows() {
        let narrow = MathBarMetrics::compute(px(40.), false, px(320.), px(320.), 1.0);
        assert!(narrow.width <= px(304.));
        assert!(narrow.width >= px(200.));
        assert!(narrow.max_field_height <= px(112.));

        let short = MathBarMetrics::compute(px(60.), false, px(700.), px(600.), 1.0);
        let medium = MathBarMetrics::compute(px(280.), false, px(700.), px(600.), 1.0);
        let huge = MathBarMetrics::compute(px(900.), true, px(700.), px(600.), 1.0);
        assert!(medium.width > short.width);
        assert_eq!(huge.width, px(700. - 16.));
    }
}
