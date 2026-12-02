//! Layout primitives (`h_flex`, `v_flex`) and semantic style extension traits (`StyledExt`).

use gpui::{div, Div, Styled};

use crate::ui::theme::{Elevation, Theme};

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
    /// A floating panel: menus, popovers, sheets.
    Overlay,
    /// Code and status blocks: a tinted fill, no stroke.
    Code,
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
            Surface::Overlay => {
                self.bg(c.elevated).border_1().border_color(c.border).rounded(theme.radius.xl).shadow(theme.shadow(Elevation::Overlay))
            }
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
