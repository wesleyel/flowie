//! Shared text & surface typography components (`RenderOnce`).

use gpui::{div, prelude::*, AnyElement, App, FontWeight, IntoElement, SharedString, StyleRefinement, Window};

use crate::ui::styled::{v_flex, StyledExt, Surface};
use crate::ui::theme::ActiveTheme;

/// A small section label above a group (palette title, settings sidebar).
#[derive(IntoElement)]
pub struct Overline {
    label: SharedString,
    style: StyleRefinement,
}

impl Overline {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self { label: label.into(), style: StyleRefinement::default() }
    }
}

impl Styled for Overline {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Overline {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let mut base =
            div().text_size(theme.font_size.xs).font_weight(FontWeight::SEMIBOLD).text_color(theme.colors.muted).child(self.label);
        base.style().refine(&self.style);
        base
    }
}

/// A settings page or modal title, with an optional muted hint beneath it.
#[derive(IntoElement)]
pub struct PageTitle {
    title: SharedString,
    hint: Option<SharedString>,
    style: StyleRefinement,
}

impl PageTitle {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self { title: title.into(), hint: None, style: StyleRefinement::default() }
    }

    pub fn hint(mut self, hint: Option<SharedString>) -> Self {
        self.hint = hint;
        self
    }
}

impl Styled for PageTitle {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for PageTitle {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let mut base = v_flex()
            .child(div().text_size(theme.font_size.title).font_weight(FontWeight::SEMIBOLD).child(self.title))
            .when_some(self.hint, |d, hint| d.child(div().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(hint)));
        base.style().refine(&self.style);
        base
    }
}

/// A muted rounded code/excerpt surface (`RenderOnce`).
#[derive(IntoElement, Default)]
pub struct CodeBlock {
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

impl CodeBlock {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Styled for CodeBlock {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for CodeBlock {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for CodeBlock {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let mut base = div().p_2().surface(&theme, Surface::Code).text_size(theme.font_size.caption);
        base.style().refine(&self.style);
        base.children(self.children)
    }
}
