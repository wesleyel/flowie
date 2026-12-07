//! A compact `− value +` control for small integer settings (`RenderOnce`).

use gpui::{div, prelude::*, px, App, ClickEvent, ElementId, IntoElement, SharedString, StyleRefinement, Window};

use crate::components::button::IconButton;
use crate::ui::styled::h_flex;
use crate::ui::theme::{ActiveTheme, ControlSize, Radii};

type Handler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// A value between a minus and a plus button. The caller owns the value and its
/// bounds: it passes the label to show and whether each direction can move.
#[derive(IntoElement)]
pub struct Stepper {
    id: ElementId,
    value: SharedString,
    can_decrement: bool,
    can_increment: bool,
    on_decrement: Option<Handler>,
    on_increment: Option<Handler>,
    style: StyleRefinement,
}

impl Stepper {
    pub fn new(id: impl Into<ElementId>, value: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            value: value.into(),
            can_decrement: true,
            can_increment: true,
            on_decrement: None,
            on_increment: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn can_decrement(mut self, can: bool) -> Self {
        self.can_decrement = can;
        self
    }

    pub fn can_increment(mut self, can: bool) -> Self {
        self.can_increment = can;
        self
    }

    pub fn on_decrement(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_decrement = Some(Box::new(handler));
        self
    }

    pub fn on_increment(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_increment = Some(Box::new(handler));
        self
    }
}

impl Styled for Stepper {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Stepper {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let inner_radius = Radii::inner(theme.radius.md);
        let step = |suffix: &'static str, icon: &'static str, enabled: bool, handler: Option<Handler>| {
            IconButton::new((self.id.clone(), suffix), icon)
                .control_size(ControlSize::Small)
                .rounded(inner_radius)
                .disabled(!enabled)
                .when_some(handler.filter(|_| enabled), |b, h| b.on_click(h))
        };
        let mut base =
            h_flex().id(self.id.clone()).flex_none().p(px(1.)).gap(px(2.)).rounded(theme.radius.md).bg(theme.colors.control_fill);
        base.style().refine(&self.style);
        base.child(step("dec", "minus", self.can_decrement, self.on_decrement))
            .child(
                div()
                    .min_w(theme.control.medium)
                    .text_center()
                    .text_size(theme.font_size.body)
                    .text_color(theme.colors.text)
                    .child(self.value),
            )
            .child(step("inc", "plus", self.can_increment, self.on_increment))
    }
}
