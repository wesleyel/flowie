//! Floating surfaces (`RenderOnce`): `Popover`, `Scrim`, and `Sheet`.

use gpui::{
    div, prelude::*, AnyElement, App, ElementId, FocusHandle, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, StyleRefinement,
    Window,
};

use crate::ui::anim::{apply_enter_motion, MotionAxis, MotionFrame};
use crate::ui::styled::floating_surface;
use crate::ui::theme::metrics::FloatingLayer;
use crate::ui::theme::ActiveTheme;

/// A popover or floating panel (`RenderOnce`: calendar, link popover, inline completion).
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    children: Vec<AnyElement>,
    style: StyleRefinement,
    motion: Option<(MotionFrame, MotionAxis)>,
    on_hover: Option<Box<dyn Fn(&bool, &mut Window, &mut App) + 'static>>,
    on_left_mouse_down: Option<Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>>,
    on_mouse_down_out: Option<Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>>,
    #[cfg(any(test, debug_assertions))]
    debug_selector: Option<String>,
}

impl Popover {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            children: Vec::new(),
            style: StyleRefinement::default(),
            motion: None,
            on_hover: None,
            on_left_mouse_down: None,
            on_mouse_down_out: None,
            #[cfg(any(test, debug_assertions))]
            debug_selector: None,
        }
    }

    /// Record this popover's painted bounds under `selector` in test/debug builds.
    #[cfg(any(test, debug_assertions))]
    pub fn debug_selector(mut self, selector: impl FnOnce() -> String) -> Self {
        self.debug_selector = Some(selector());
        self
    }

    #[cfg(not(any(test, debug_assertions)))]
    #[inline]
    pub fn debug_selector(self, _: impl FnOnce() -> String) -> Self {
        self
    }

    /// Apply Paper entrance motion (opacity + directional offset) without affecting layout or hit-testing.
    pub fn motion(mut self, frame: MotionFrame, axis: MotionAxis) -> Self {
        if !frame.is_settled() {
            self.motion = Some((frame, axis));
        }
        self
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
        let mut base = floating_surface(div().id(self.id).occlude(), &theme, FloatingLayer::Popover)
            .text_size(theme.font_size.body)
            .text_color(theme.colors.text);

        base.style().refine(&self.style);
        #[cfg(any(test, debug_assertions))]
        if let Some(selector) = self.debug_selector {
            base = base.debug_selector(move || selector);
        }
        if let Some((frame, axis)) = self.motion {
            base = apply_enter_motion(base, frame, axis);
        }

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
    motion: Option<MotionFrame>,
    on_left_mouse_down: Option<Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>>,
    on_key_down: Option<Box<dyn Fn(&KeyDownEvent, &mut Window, &mut App) + 'static>>,
}

impl Scrim {
    pub fn new() -> Self {
        Self::default()
    }

    /// Fade the backdrop opacity according to `frame` (instant when settled).
    pub fn motion(mut self, frame: MotionFrame) -> Self {
        if !frame.is_settled() {
            self.motion = Some(frame);
        }
        self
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
        let bg = match self.motion {
            Some(frame) => theme.colors.scrim.opacity(frame.scrim_factor()),
            None => theme.colors.scrim,
        };
        let mut base = div().absolute().inset_0().flex().justify_center().bg(bg).occlude();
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
    motion: Option<MotionFrame>,
    on_key_down: Option<Box<dyn Fn(&KeyDownEvent, &mut Window, &mut App) + 'static>>,
}

impl Sheet {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self { id: id.into(), focus: None, children: Vec::new(), style: StyleRefinement::default(), motion: None, on_key_down: None }
    }

    /// Apply Paper sheet entrance motion (opacity + 8px vertical settle).
    pub fn motion(mut self, frame: MotionFrame) -> Self {
        if !frame.is_settled() {
            self.motion = Some(frame);
        }
        self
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
        // Keep the header, paper and actions on one page. Only the scrim
        // dims what is behind it; standalone sheets can still turn off the lift.
        let mut base = floating_surface(div().id(self.id).occlude().overflow_hidden(), &theme, FloatingLayer::Sheet)
            .text_size(theme.font_size.body)
            .text_color(theme.colors.text)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

        base.style().refine(&self.style);
        if let Some(frame) = self.motion {
            base = apply_enter_motion(base, frame, MotionAxis::YUp);
        }

        base.when_some(self.focus, |d, f| d.track_focus(&f)).when_some(self.on_key_down, |d, h| d.on_key_down(h)).children(self.children)
    }
}
