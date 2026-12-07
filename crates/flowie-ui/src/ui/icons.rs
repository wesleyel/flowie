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

/// Whether `assets/icons/<name>.svg` is bundled in [`ICONS`].
pub fn has_icon(name: &str) -> bool {
    let target = format!("icons/{name}.svg");
    ICONS.iter().any(|(p, _)| *p == target)
}

/// Structured visual icon descriptor shared across menus, palettes, inline popups, and settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisualIcon {
    /// Named Lucide SVG asset (`assets/icons/<name>.svg`).
    Svg(&'static str),
    /// Semantic text color swatch (`0..7` indexing `ThemeColors::palette`: red .. gray).
    ColorDot(usize),
}

impl From<&'static str> for VisualIcon {
    fn from(name: &'static str) -> Self {
        Self::Svg(name)
    }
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

/// Stateless renderer for [`VisualIcon`] inside a fixed `(size + 4)px` square slot (`RenderOnce`).
#[derive(IntoElement)]
pub struct VisualIconSlot {
    icon: VisualIcon,
    size: f32,
    selected: bool,
    dimmed: bool,
    color: Option<Hsla>,
    hover: Option<(&'static str, Hsla)>,
}

impl VisualIconSlot {
    pub fn new(icon: impl Into<VisualIcon>) -> Self {
        Self { icon: icon.into(), size: MD, selected: false, dimmed: false, color: None, hover: None }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn dimmed(mut self, dimmed: bool) -> Self {
        self.dimmed = dimmed;
        self
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }

    pub fn hover_in(mut self, group: &'static str, color: Hsla) -> Self {
        self.hover = Some((group, color));
        self
    }
}

impl RenderOnce for VisualIconSlot {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let scaled = self.size * theme.ui_scale;
        let box_sz = px(scaled + 4.0 * theme.ui_scale);
        match self.icon {
            VisualIcon::Svg(name) => {
                let default_fg = if self.selected {
                    theme.colors.on_accent
                } else if self.dimmed {
                    theme.colors.faint
                } else {
                    theme.colors.muted
                };
                let fg = self.color.unwrap_or(default_fg);
                let mut glyph = icon(name, scaled, fg);
                if let Some((group, hover_fg)) = self.hover {
                    glyph = glyph.group_hover(group, move |s| s.text_color(hover_fg));
                }
                div().flex_none().size(box_sz).flex().items_center().justify_center().child(glyph)
            }
            VisualIcon::ColorDot(idx) => {
                let palette = theme.colors.palette();
                let mut swatch = palette[idx.min(palette.len() - 1)];
                if self.dimmed {
                    swatch = swatch.opacity(0.45);
                }
                let dot_sz = px((self.size * 0.68).max(10.0) * theme.ui_scale);
                let ring = theme.colors.on_accent;
                let mut circle =
                    div().flex_none().size(dot_sz).rounded_full().bg(swatch).when(self.selected, |d| d.border(px(1.5)).border_color(ring));
                if let Some((group, _)) = self.hover {
                    circle = circle.group_hover(group, move |s| s.border(px(1.5)).border_color(ring));
                }
                div().flex_none().size(box_sz).flex().items_center().justify_center().child(circle)
            }
        }
    }
}
