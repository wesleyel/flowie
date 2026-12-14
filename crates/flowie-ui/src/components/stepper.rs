//! A compact `− value +` control for small integer settings (`RenderOnce`).

use gpui::{div, prelude::*, px, App, ClickEvent, ElementId, FontWeight, IntoElement, SharedString, StyleRefinement, Window};

use crate::components::button::IconButton;
use crate::ui::styled::h_flex;
use crate::ui::theme::{ActiveTheme, ControlSize};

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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let compact = f32::from(window.viewport_size().width) < 580. * theme.ui_scale;
        let target = theme.control.large.max(px(if compact { 40. } else { 28. }));
        let step = |suffix: &'static str, icon: &'static str, enabled: bool, handler: Option<Handler>| {
            IconButton::new((self.id.clone(), suffix), icon)
                .control_size(ControlSize::Medium)
                .size(target)
                .color(theme.colors.text)
                .disabled(!enabled)
                .when_some(handler.filter(|_| enabled), |b, h| b.on_click(h))
        };
        let mut base = h_flex().id(self.id.clone()).flex_none().gap(px(2.));
        base.style().refine(&self.style);
        base.child(step("dec", "minus", self.can_decrement, self.on_decrement))
            .child(
                // Reserve the width of a two-digit size and its unit. The
                // two targets stay put when proportional digits change.
                div()
                    .min_w(theme.control.medium * 2.)
                    .line_height(target)
                    .whitespace_nowrap()
                    .text_center()
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(theme.font_size.body)
                    .text_color(theme.colors.text)
                    .child(self.value),
            )
            .child(step("inc", "plus", self.can_increment, self.on_increment))
    }
}
