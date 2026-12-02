//! Segmented controls (`Segmented` track + `Segment` item as `RenderOnce`).

use gpui::{div, prelude::*, px, AnyElement, App, ClickEvent, ElementId, FontWeight, IntoElement, SharedString, StyleRefinement, Window};

use crate::ui::styled::h_flex;
use crate::ui::theme::{ActiveTheme, Radii};

/// The track segmented items sit in (`RenderOnce`).
#[derive(IntoElement, Default)]
pub struct Segmented {
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

impl Segmented {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Styled for Segmented {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Segmented {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Segmented {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let mut base = div()
            .self_start()
            .flex()
            .flex_wrap()
            .p(px(1.))
            .gap(px(1.))
            .rounded(theme.radius.md)
            .bg(theme.colors.control_fill)
            .text_size(theme.font_size.body);
        base.style().refine(&self.style);
        base.children(self.children)
    }
}

/// One segment inside [`Segmented`]; the selected one is raised (`RenderOnce`).
#[derive(IntoElement)]
pub struct Segment {
    id: ElementId,
    selected: bool,
    label: Option<SharedString>,
    children: Vec<AnyElement>,
    style: StyleRefinement,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
}

impl Segment {
    pub fn new(id: impl Into<ElementId>, selected: bool) -> Self {
        Self { id: id.into(), selected, label: None, children: Vec::new(), style: StyleRefinement::default(), on_click: None }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl Styled for Segment {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Segment {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Segment {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let mut base = h_flex()
            .id(self.id)
            .h(theme.control.medium - px(2.))
            .px_3()
            .justify_center()
            .rounded(Radii::inner(theme.radius.md))
            .cursor_pointer()
            .text_color(theme.colors.text)
            .when(self.selected, |d| d.bg(theme.colors.control_selected).shadow(theme.control_shadow()).font_weight(FontWeight::MEDIUM))
            .when(!self.selected, |d| d.hover(|s| s.bg(theme.colors.hover)).active(|s| s.bg(theme.colors.pressed)));
        base.style().refine(&self.style);
        base.when_some(self.label, |d, label| d.child(label))
            .children(self.children)
            .when_some(self.on_click, |d, handler| d.on_click(handler))
    }
}
