//! Lucide icons (ISC license, see assets/icons/LICENSE), embedded at build
//! time. Every icon sits in a fixed square slot so lists line up.

use gpui::{div, prelude::*, px, svg, App, Hsla, IntoElement, SharedString, Svg, Window};

use crate::ui::theme::ActiveTheme;

include!(concat!(env!("OUT_DIR"), "/icons.rs"));

/// Icon sizes. Lists, menus and toolbars use `MD`; dense UI and key caps `SM`.
pub const MD: f32 = 16.0;
pub const SM: f32 = 13.0;
pub const KEY: f32 = 11.0;

pub fn path(name: &str) -> SharedString {
    format!("icons/{name}.svg").into()
}

/// A bare icon at `size`.
pub fn icon(name: &str, size: f32, color: Hsla) -> Svg {
    svg().path(path(name)).size(px(size)).flex_none().text_color(color)
}

/// An icon centered in a square slot (slot = size + 4), for aligned lists.
pub fn slot(name: &str, size: f32, color: Hsla) -> gpui::Div {
    div().flex_none().size(px(size + 4.0)).flex().items_center().justify_center().child(icon(name, size, color))
}

/// Stateless icon component (`RenderOnce`) defaulting to `SM` and `theme.colors.muted`.
#[derive(IntoElement)]
pub struct Icon {
    name: SharedString,
    size: f32,
    color: Option<Hsla>,
}

impl Icon {
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self { name: name.into(), size: SM, color: None }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for Icon {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        icon(&self.name, self.size * theme.ui_scale, self.color.unwrap_or(theme.colors.muted))
    }
}

/// Stateless icon centered inside a fixed `(size + 4)px` square slot (`RenderOnce`).
#[derive(IntoElement)]
pub struct IconSlot {
    name: SharedString,
    size: f32,
    color: Option<Hsla>,
}

impl IconSlot {
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self { name: name.into(), size: MD, color: None }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for IconSlot {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        slot(&self.name, self.size * theme.ui_scale, self.color.unwrap_or(theme.colors.muted))
    }
}
