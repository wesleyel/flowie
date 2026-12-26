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
            .min_w_0()
            .max_w(gpui::relative(1.))
            .flex()
            .flex_wrap()
            .p(px(1.))
            .gap(px(1.))
            .rounded(theme.radius.md)
            .bg(theme.colors.input_bg)
            .text_size(theme.font_size.body);
        base.style().refine(&self.style);
        base.children(self.children)
    }
}

/// One segment inside [`Segmented`]. A short mark identifies the current choice.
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let compact = f32::from(window.viewport_size().width) < 580. * theme.ui_scale;
        let target = theme.control.large.max(px(if compact { 36. } else { 28. }));
        let mut base = h_flex()
            .id(self.id)
            .relative()
            .min_h(target)
            .min_w(target)
            .max_w(gpui::relative(1.))
            .px_3()
            .py(px(5.))
            .line_height(px((18. * theme.ui_scale).round()))
            .text_center()
            .justify_center()
            .rounded(Radii::inner(theme.radius.md))
            .cursor_pointer()
            .text_color(theme.colors.text)
            .when(self.selected, |d| {
                // Keep the mark out of the flex flow, including when the
                // caller stacks choices or the label takes a second line.
                d.font_weight(FontWeight::SEMIBOLD)
                    .child(div().absolute().bottom(px(2.)).w(theme.control.icon_medium).h(px(2.)).rounded_full().bg(theme.colors.accent))
            })
            .when(!self.selected, |d| d.hover(|s| s.bg(theme.colors.hover)).active(|s| s.bg(theme.colors.pressed)));
        base.style().refine(&self.style);
        base.when_some(self.label, |d, label| d.child(div().min_w_0().whitespace_normal().child(label)))
            .children(self.children)
            .when_some(self.on_click, |d, handler| d.on_click(handler))
    }
}
