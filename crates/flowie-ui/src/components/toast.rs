//! Floating status notification. The host still owns its lifetime and fading.

use gpui::{div, prelude::*, px, App, IntoElement, Pixels, SharedString, Window};

use super::banner::NoticeLayout;
use crate::ui::theme::ActiveTheme;

/// Transient status notification rendered in the bottom-right corner of the window.
#[derive(IntoElement)]
pub struct Toast {
    message: SharedString,
    opacity: f32,
}

impl Toast {
    pub fn new(message: impl Into<SharedString>) -> Self {
        Self { message: message.into(), opacity: 1.0 }
    }

    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }
}

/// Keep room for the action and its shortcut around an item name.
/// Full notices, particularly errors, retain their original copy.
pub fn confirmation_title(name: &str) -> String {
    super::search::clip_columns(name, 18)
}

fn toast_width(view: Pixels, edge: Pixels, body: Pixels) -> Pixels {
    (view - edge * 2.).max(px(0.)).min(body * 30.)
}

impl RenderOnce for Toast {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let view = window.viewport_size();
        let layout = NoticeLayout::measure(view, theme);
        let width = toast_width(view.width, layout.edge, theme.font_size.body);
        let copy = layout.message("toast", self.message, layout.toast_limit(), window);
        // Keep a short confirmation intrinsic, not a full-width bottom bar.
        // The copy already provides its own trailing scrollbar gutter.
        div()
            .absolute()
            .bottom(layout.edge)
            .right(layout.edge)
            .max_w(width)
            .min_w_0()
            .pl(px((12. * theme.ui_scale).round()))
            .py(layout.pad)
            .rounded(theme.radius.lg)
            .bg(theme.colors.elevated)
            .border_1()
            .border_color(theme.colors.divider)
            .shadow(theme.popover_shadow())
            .text_size(theme.font_size.sub)
            .text_color(theme.colors.text)
            .opacity(self.opacity)
            .child(copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_measure_reserves_both_edges_and_caps_a_desktop_line() {
        assert_eq!(toast_width(px(320.), px(8.), px(18.)), px(304.));
        assert_eq!(toast_width(px(390.), px(8.), px(13.)), px(374.));
        assert_eq!(toast_width(px(1280.), px(16.), px(13.)), px(390.));
        assert_eq!(toast_width(px(0.), px(8.), px(18.)), px(0.));
    }
}
