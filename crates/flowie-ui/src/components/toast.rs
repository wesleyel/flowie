//! Stateless floating toast notification component (`RenderOnce`).

use gpui::{div, prelude::*, px, App, IntoElement, SharedString, Window};

use crate::ui::theme::{ActiveTheme, TEXT_SUB, TOAST_BOTTOM, TOAST_RADIUS, TOAST_RIGHT};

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

impl RenderOnce for Toast {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .absolute()
            .bottom(px(TOAST_BOTTOM))
            .right(px(TOAST_RIGHT))
            .px_3()
            .py(px(7.))
            .rounded(px(TOAST_RADIUS))
            .bg(theme.input_bg)
            .border_1()
            .border_color(theme.divider)
            .shadow(theme.popover_shadow())
            .text_size(px(TEXT_SUB))
            .text_color(theme.text)
            .opacity(self.opacity)
            .child(self.message)
    }
}
