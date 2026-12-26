//! Layout primitives (`h_flex`, `v_flex`) and semantic style extension traits (`StyledExt`).

use gpui::{div, Div, Styled};

use crate::ui::theme::metrics::FloatingLayer;
use crate::ui::theme::Theme;

/// Horizontal flex container with items vertically centered.
pub fn h_flex() -> Div {
    div().flex().flex_row().items_center()
}

/// Vertical flex container.
pub fn v_flex() -> Div {
    div().flex().flex_col()
}

/// The kinds of surface a panel can be. Each picks its fill, stroke, radius and
/// elevation from the theme, so a theme that squares its corners or deepens its
/// shadows restyles every panel of that kind at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// A bordered card on the page (import summary, previews).
    Card,
    /// A compact floating panel, such as a menu or a destination picker.
    Overlay,
    /// Code and status blocks: a tinted fill, no stroke.
    Code,
}

/// Share the same one-pixel keyline across floating surfaces, including
/// high-contrast themes where paper and elevated fills can be identical.
pub(crate) fn floating_surface<T: Styled>(el: T, theme: &Theme, layer: FloatingLayer) -> T {
    let fill = match layer {
        FloatingLayer::Flyout | FloatingLayer::Popover => theme.colors.elevated,
        FloatingLayer::Sheet => theme.colors.bg,
    };
    el.bg(fill).border_1().border_color(theme.colors.border).rounded(layer.radius(theme.radius)).shadow(vec![layer.lift(theme.dark)])
}

/// Semantic layout and surface helpers for any GPUI `Styled` element.
pub trait StyledExt: Styled + Sized {
    /// Arrange children in a horizontally aligned, vertically centered row.
    fn h_flex(self) -> Self {
        self.flex().flex_row().items_center()
    }

    /// Arrange children in a vertical column.
    fn v_flex(self) -> Self {
        self.flex().flex_col()
    }

    /// Fill, stroke, corner radius and shadow for a kind of surface.
    fn surface(self, theme: &Theme, kind: Surface) -> Self {
        let c = &theme.colors;
        match kind {
            Surface::Card => self.bg(c.input_bg).border_1().border_color(c.border).rounded(theme.radius.lg),
            Surface::Overlay => floating_surface(self, theme, FloatingLayer::Flyout),
            Surface::Code => self.bg(c.code_bg).rounded(theme.radius.md),
        }
    }

    /// Bottom 1px divider in the active theme's divider color.
    fn divider_b(self, theme: &Theme) -> Self {
        self.border_b_1().border_color(theme.colors.divider)
    }

    /// Top 1px divider in the active theme's divider color.
    fn divider_t(self, theme: &Theme) -> Self {
        self.border_t_1().border_color(theme.colors.divider)
    }

    /// Single-line truncation with ellipsis inside a flex layout.
    fn truncate_line(self) -> Self {
        self.min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis()
    }
}

impl<E: Styled> StyledExt for E {}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{px, Refineable, Style};

    fn resolved(mut panel: Div) -> Style {
        let mut style = Style::default();
        style.refine(panel.style());
        style
    }

    #[test]
    fn floating_surfaces_keep_one_keyline_and_separate_lifts() {
        for theme in [Theme::light(), Theme::dark()] {
            let compact = resolved(div().surface(&theme, Surface::Overlay));
            let note = resolved(floating_surface(div(), &theme, FloatingLayer::Popover));
            let sheet = resolved(floating_surface(div(), &theme, FloatingLayer::Sheet));
            let mut last = (px(0.), px(0.), 0.);
            for (panel, fill, radius) in [
                (compact, theme.colors.elevated, theme.radius.md),
                (note, theme.colors.elevated, theme.radius.lg),
                (sheet, theme.colors.bg, theme.radius.xl),
            ] {
                assert_eq!(panel.background, Some(fill.into()));
                assert_eq!(panel.corner_radii.top_left, radius.into());
                assert_eq!(panel.border_widths.top, px(1.).into());
                assert_eq!(panel.border_color, Some(theme.colors.border));
                assert_eq!(panel.box_shadow.len(), 1);
                let s = &panel.box_shadow[0];
                assert!(s.offset.y > last.0 && s.blur_radius > last.1 && s.color.a > last.2);
                last = (s.offset.y, s.blur_radius, s.color.a);
            }
        }
    }

    #[test]
    fn paper_respects_square_corners_no_shadow_and_inset_fills() {
        let mut theme = Theme::light();
        theme.radius.xl = px(0.);
        let mut sheet = floating_surface(div(), &theme, FloatingLayer::Sheet);
        let mut custom = div().bg(theme.colors.bg.opacity(0.)).shadow(Vec::new());
        sheet.style().refine(custom.style());
        let sheet = resolved(sheet);
        assert_eq!(sheet.corner_radii.top_left, px(0.).into());
        assert_eq!(sheet.background, Some(theme.colors.bg.opacity(0.).into()));
        assert!(sheet.box_shadow.is_empty());
        for (kind, fill) in [(Surface::Card, theme.colors.input_bg), (Surface::Code, theme.colors.code_bg)] {
            let panel = resolved(div().surface(&theme, kind));
            assert_eq!(panel.background, Some(fill.into()));
            assert!(panel.box_shadow.is_empty());
        }
    }
}
