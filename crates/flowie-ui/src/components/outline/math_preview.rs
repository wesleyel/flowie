//! The result of the formula being typed, floating by its line.

use std::sync::Arc;

use gpui::{anchored, deferred, div, point, prelude::*, px, AnyElement, Bounds, MouseDownEvent, Pixels, Point, SharedString};
use mathglyph::MathLayout;

use crate::components::Popover;
use crate::text::rich::MATH_SCALE;
use crate::ui::anim::{MotionAxis, MotionFrame};
use crate::ui::icons::icon;
use crate::ui::styled::{h_flex, v_flex};
use crate::ui::theme::Theme;

/// Room between a line and a popover that belongs to it.
pub const LINE_GAP: f32 = 7.;
/// A formula wider than its popover shrinks this far before it scrolls.
const MIN_SHRINK: f32 = 0.7;

/// What a popover belongs to, in window coordinates. It lines up with `left` and keeps clear of
/// `top..bottom`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineAnchor {
    pub left: Pixels,
    pub top: Pixels,
    pub bottom: Pixels,
    pub pane: Bounds<Pixels>,
}

impl LineAnchor {
    /// Whether the text it belongs to is scrolled out of the pane.
    pub fn is_out_of_sight(&self) -> bool {
        self.bottom <= self.pane.top() || self.top >= self.pane.bottom()
    }

    /// Whether a popover `height` tall goes above: below comes first, then the roomier side.
    pub fn prefers_above(&self, height: Pixels, gap: Pixels) -> bool {
        let below = self.pane.bottom() - self.bottom - gap;
        let above = self.top - self.pane.top() - gap;
        below < height && above > below
    }

    /// The top-left corner of a popover whose text starts `inset` from its own left edge.
    pub fn place(&self, width: Pixels, height: Pixels, inset: Pixels, gap: Pixels, above: bool) -> Point<Pixels> {
        let edge = px(8.);
        let x = (self.left - inset).min(self.pane.right() - edge - width).max(self.pane.left() + edge).round();
        let y = if above { self.top - gap - height } else { self.bottom + gap };
        point(x, y.round())
    }
}

pub struct MathPreviewProps {
    pub source: SharedString,
    /// `None` when nothing of the formula can be laid out.
    pub layout: Option<Arc<MathLayout>>,
    pub fault: Option<SharedString>,
    pub font_size: f32,
    pub anchor: LineAnchor,
    pub above: bool,
}

/// The sizes of one [`math_preview`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MathPreviewMetrics {
    /// Formula font size after shrinking to fit.
    pub font_size: f32,
    pub formula: gpui::Size<Pixels>,
    pub pad: Point<Pixels>,
    pub height: Pixels,
}

impl MathPreviewMetrics {
    /// A formula's box is its ink, so equal padding above and below centers what is seen.
    pub fn measure(layout: Option<&MathLayout>, font_size: f32, pane: Pixels, fault: bool, scale: f32) -> Self {
        let pad = point(px((12. * scale).round()), px((9. * scale).round()));
        let room = f32::from((pane - pad.x * 2. - px(18.)).max(px(80.)));
        let full = font_size * MATH_SCALE;
        let natural = layout.map_or(0., |l| l.width * full);
        let size = if natural > room { full * (room / natural).max(MIN_SHRINK) } else { full };
        let formula = layout.map_or(gpui::size(px(0.), px(0.)), |l| {
            gpui::size(px((l.width * size).min(room).ceil()), px((l.total_height() * size).ceil()))
        });
        let line = if fault { px((18. * scale).round()) } else { px(0.) };
        let gap = if fault && layout.is_some() { px((5. * scale).round()) } else { px(0.) };
        Self { font_size: size, formula, pad, height: formula.height + gap + line + pad.y * 2. + px(2.) }
    }
}

/// The formula's result and nothing else; with `fault`, why part of it can't be read.
pub fn math_preview(
    props: MathPreviewProps,
    theme: &Theme,
    motion: MotionFrame,
    on_context_menu: impl Fn(Point<Pixels>, &mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let scale = theme.ui_scale;
    let m =
        MathPreviewMetrics::measure(props.layout.as_deref(), props.font_size, props.anchor.pane.size.width, props.fault.is_some(), scale);
    let at = props.anchor.place(
        m.formula.width + m.pad.x * 2. + px(2.),
        m.height,
        m.pad.x + px(1.),
        px((LINE_GAP * scale).round()),
        props.above,
    );
    let axis = if props.above { MotionAxis::YDown } else { MotionAxis::YUp };
    let formula = props.layout.map(|layout| {
        div().id("math-preview-formula").w(m.formula.width).h(m.formula.height).overflow_x_scroll().child(
            mathglyph::math(props.source, false)
                .font_choice(theme.math_font)
                .font_size(px(m.font_size))
                .color(theme.colors.text)
                .with_layout(Ok(layout)),
        )
    });
    let fault = props.fault.map(|text| {
        h_flex()
            .h(px((18. * scale).round()))
            .gap(px((5. * scale).round()))
            .text_size(theme.font_size.caption)
            .text_color(theme.colors.danger)
            .child(icon("triangle-alert", 12. * scale, theme.colors.danger).flex_none())
            .child(div().whitespace_nowrap().child(text))
    });
    let card = Popover::new("math-preview")
        .debug_selector(|| "math-preview".into())
        .motion(motion, axis)
        .px(m.pad.x)
        .py(m.pad.y)
        .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
        .child(
            v_flex()
                .gap(px((5. * scale).round()))
                .on_mouse_down(gpui::MouseButton::Right, move |ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    on_context_menu(ev.position, window, cx);
                })
                .children(formula)
                .children(fault),
        );
    deferred(anchored().position(at).snap_to_window_with_margin(px(8.)).child(card)).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anchor(left: f32, top: f32) -> LineAnchor {
        let pane = Bounds::new(point(px(200.), px(50.)), gpui::size(px(600.), px(500.)));
        LineAnchor { left: px(left), top: px(top), bottom: px(top + 24.), pane }
    }

    #[test]
    fn a_line_popover_starts_under_its_text_and_goes_above_only_without_room() {
        let (w, h, inset, gap) = (px(240.), px(40.), px(13.), px(7.));
        let at = |a: LineAnchor| a.place(w, h, inset, gap, a.prefers_above(h, gap));
        assert_eq!(at(anchor(300., 100.)), point(px(287.), px(131.)));
        assert_eq!(at(anchor(780., 100.)), point(px(552.), px(131.)), "stays in the pane");
        assert_eq!(at(anchor(300., 500.)), point(px(287.), px(453.)), "no room below");
        assert!(anchor(300., 10.).is_out_of_sight() && anchor(300., 560.).is_out_of_sight());
    }

    #[test]
    fn a_wide_formula_shrinks_before_it_scrolls() {
        let layout = mathglyph::layout("x^2+y^2=z^2", false).unwrap();
        let roomy = MathPreviewMetrics::measure(Some(&layout), 15., px(600.), false, 1.);
        assert_eq!(roomy.font_size, 15. * MATH_SCALE);
        let long = mathglyph::layout(&vec!["a+b"; 60].join("+"), false).unwrap();
        let tight = MathPreviewMetrics::measure(Some(&long), 15., px(400.), false, 1.);
        assert_eq!(tight.font_size, 15. * MATH_SCALE * MIN_SHRINK);
        assert!(tight.formula.width <= px(400.));
    }
}
