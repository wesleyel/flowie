//! Floating surfaces (`RenderOnce`): `Popover`, `Scrim`, and `Sheet`.

use gpui::{
    div, prelude::*, AnyElement, App, ElementId, FocusHandle, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, StyleRefinement,
    Window,
};

use crate::ui::styled::{StyledExt, Surface};
use crate::ui::theme::ActiveTheme;

/// A popover or floating panel (`RenderOnce`: calendar, link popover, inline completion).
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    children: Vec<AnyElement>,
    style: StyleRefinement,
    on_hover: Option<Box<dyn Fn(&bool, &mut Window, &mut App) + 'static>>,
    on_left_mouse_down: Option<Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>>,
    on_mouse_down_out: Option<Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>>,
}

impl Popover {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            children: Vec::new(),
            style: StyleRefinement::default(),
            on_hover: None,
            on_left_mouse_down: None,
            on_mouse_down_out: None,
        }
    }

    pub fn on_hover(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_hover = Some(Box::new(handler));
        self
    }

    pub fn on_left_mouse_down(mut self, handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_left_mouse_down = Some(Box::new(handler));
        self
    }

    pub fn on_mouse_down_out(mut self, handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_mouse_down_out = Some(Box::new(handler));
        self
    }
}

impl Styled for Popover {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Popover {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Popover {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let mut base =
            div().id(self.id).occlude().surface(&theme, Surface::Overlay).text_size(theme.font_size.body).text_color(theme.colors.text);

        base.style().refine(&self.style);

        base.when_some(self.on_hover, |d, h| d.on_hover(h))
            .when_some(self.on_left_mouse_down, |d, h| d.on_mouse_down(MouseButton::Left, h))
            .when_some(self.on_mouse_down_out, |d, h| d.on_mouse_down_out(h))
            .children(self.children)
    }
}

/// The dimmed layer behind a modal sheet (`RenderOnce`); intercepts clicks outside the sheet.
#[derive(IntoElement, Default)]
pub struct Scrim {
    focus: Option<FocusHandle>,
    children: Vec<AnyElement>,
    style: StyleRefinement,
    on_left_mouse_down: Option<Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>>,
    on_key_down: Option<Box<dyn Fn(&KeyDownEvent, &mut Window, &mut App) + 'static>>,
}

impl Scrim {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn on_left_mouse_down(mut self, handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_left_mouse_down = Some(Box::new(handler));
        self
    }

    pub fn on_key_down(mut self, handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_key_down = Some(Box::new(handler));
        self
    }
}

impl Styled for Scrim {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Scrim {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Scrim {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let mut base = div().absolute().inset_0().flex().justify_center().bg(theme.colors.scrim).occlude();
        base.style().refine(&self.style);
        base.when_some(self.focus, |d, f| d.track_focus(&f))
            .when_some(self.on_left_mouse_down, |d, h| d.on_mouse_down(MouseButton::Left, h))
            .when_some(self.on_key_down, |d, h| d.on_key_down(h))
            .children(self.children)
    }
}

/// A sheet on a [`Scrim`] (`RenderOnce`); clicks inside it don't reach the scrim.
#[derive(IntoElement)]
pub struct Sheet {
    id: ElementId,
    focus: Option<FocusHandle>,
    children: Vec<AnyElement>,
    style: StyleRefinement,
    on_key_down: Option<Box<dyn Fn(&KeyDownEvent, &mut Window, &mut App) + 'static>>,
}

impl Sheet {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self { id: id.into(), focus: None, children: Vec::new(), style: StyleRefinement::default(), on_key_down: None }
    }

    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn on_key_down(mut self, handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_key_down = Some(Box::new(handler));
        self
    }
}

impl Styled for Sheet {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Sheet {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Sheet {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let mut base = div()
            .id(self.id)
            .occlude()
            .overflow_hidden()
            .surface(&theme, Surface::Overlay)
            .text_size(theme.font_size.body)
            .text_color(theme.colors.text)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

        base.style().refine(&self.style);

        base.when_some(self.focus, |d, f| d.track_focus(&f)).when_some(self.on_key_down, |d, h| d.on_key_down(h)).children(self.children)
    }
}
