//! Layout primitives (`h_flex`, `v_flex`) and semantic style extension traits (`StyledExt`).

use gpui::{div, px, Div, Styled};

use crate::ui::theme::{Theme, R_LG, R_MD, R_XL};

/// Horizontal flex container with items vertically centered.
pub fn h_flex() -> Div {
    div().flex().flex_row().items_center()
}

/// Vertical flex container.
pub fn v_flex() -> Div {
    div().flex().flex_col()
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

    /// Standard bordered card container (`R_LG` radius, `input_bg` fill, `border` stroke).
    fn card_surface(self, theme: &Theme) -> Self {
        self.bg(theme.input_bg).border_1().border_color(theme.border).rounded(px(R_LG))
    }

    /// Floating elevated panel (`R_XL` radius, `bg` fill, `border` stroke, popover shadow).
    fn elevated_surface(self, theme: &Theme) -> Self {
        self.bg(theme.bg).border_1().border_color(theme.border).rounded(px(R_XL)).shadow(theme.popover_shadow())
    }

    /// Code / status surface (`R_MD` radius, `code_bg` fill).
    fn code_surface(self, theme: &Theme) -> Self {
        self.bg(theme.code_bg).rounded(px(R_MD))
    }

    /// Bottom 1px divider in the active theme's divider color.
    fn divider_b(self, theme: &Theme) -> Self {
        self.border_b_1().border_color(theme.divider)
    }

    /// Top 1px divider in the active theme's divider color.
    fn divider_t(self, theme: &Theme) -> Self {
        self.border_t_1().border_color(theme.divider)
    }

    /// Single-line truncation with ellipsis inside a flex layout.
    fn truncate_line(self) -> Self {
        self.min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis()
    }
}

impl<E: Styled> StyledExt for E {}
