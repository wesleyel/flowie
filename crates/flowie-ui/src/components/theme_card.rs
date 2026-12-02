//! A selectable miniature of a theme, drawn from its swatch (`RenderOnce`).

use gpui::{div, prelude::*, px, App, ClickEvent, ElementId, IntoElement, SharedString, Window};

use crate::ui::styled::{h_flex, v_flex};
use crate::ui::theme::{ActiveTheme, ThemeSwatch};

/// A small window sketch in a theme's own colors: a sidebar, two lines of text and
/// an accent mark, with the theme's name under it. Works for any theme the
/// registry holds, built-in or user-defined.
#[derive(IntoElement)]
pub struct ThemeCard {
    id: ElementId,
    name: SharedString,
    swatch: ThemeSwatch,
    selected: bool,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
}

impl ThemeCard {
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, swatch: ThemeSwatch) -> Self {
        Self { id: id.into(), name: name.into(), swatch, selected: false, on_click: None }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for ThemeCard {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let s = self.swatch;
        let line = |w: f32, color| div().h(px(3.)).w(px(w)).rounded_full().bg(color);
        let sketch = h_flex()
            .size_full()
            .items_stretch()
            .rounded(theme.radius.md)
            .overflow_hidden()
            .bg(s.bg)
            .border_1()
            .border_color(s.border)
            .child(v_flex().w(px(18.)).flex_none().gap(px(4.)).p(px(5.)).bg(s.elevated).child(line(8., s.muted)).child(line(6., s.muted)))
            .child(
                v_flex()
                    .flex_1()
                    .gap(px(5.))
                    .p(px(7.))
                    .child(h_flex().gap(px(4.)).child(div().size(px(4.)).rounded_full().bg(s.accent)).child(line(28., s.text)))
                    .child(h_flex().gap(px(4.)).child(div().size(px(4.)).rounded_full().bg(s.muted)).child(line(20., s.muted)))
                    .child(div().mt(px(2.)).h(px(6.)).w(px(18.)).rounded_sm().bg(s.accent)),
            );
        let ring = if self.selected { theme.colors.accent } else { gpui::transparent_black() };
        v_flex()
            .id(self.id)
            .flex_none()
            .items_center()
            .gap_1()
            .cursor_pointer()
            .child(
                div()
                    .w(px(84.))
                    .h(px(56.))
                    .p(px(2.))
                    .rounded(theme.radius.lg)
                    .border_2()
                    .border_color(ring)
                    .when(!self.selected, |d| d.hover(|st| st.border_color(theme.colors.border)))
                    .child(sketch),
            )
            .child(
                div()
                    .text_size(theme.font_size.xs)
                    .text_color(if self.selected { theme.colors.text } else { theme.colors.muted })
                    .child(self.name),
            )
            .when_some(self.on_click, |d, h| d.on_click(h))
    }
}
