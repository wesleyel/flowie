//! Stateless floating toast notification component (`RenderOnce`).

use gpui::{div, prelude::*, px, App, IntoElement, SharedString, Window};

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

impl RenderOnce for Toast {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .absolute()
            .bottom(px(18.))
            .right(px(20.))
            .px_3()
            .py(px(7.))
            .rounded(theme.radius.lg)
            .bg(theme.colors.input_bg)
            .border_1()
            .border_color(theme.colors.divider)
            .shadow(theme.popover_shadow())
            .text_size(theme.font_size.sub)
            .text_color(theme.colors.text)
            .opacity(self.opacity)
            .child(self.message)
    }
}
