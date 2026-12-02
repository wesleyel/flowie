//! A bounded, scrollable list of choices with a check on the selected one
//! (`RenderOnce`). Each row may be drawn in its own font, which makes it a font
//! picker when fed the system's font names.

use std::rc::Rc;

use gpui::{div, prelude::*, px, App, ElementId, Hsla, IntoElement, Pixels, SharedString, StyleRefinement, Window};

use crate::ui::icons::icon;
use crate::ui::styled::{h_flex, v_flex};
use crate::ui::theme::ActiveTheme;

/// One row of a [`ChoiceList`].
#[derive(Clone)]
pub struct Choice {
    pub value: SharedString,
    pub label: SharedString,
    /// Draw the label in this family (a font picker previews each font).
    pub font: Option<SharedString>,
    /// A color dot before the label (an accent picker).
    pub swatch: Option<Hsla>,
}

impl Choice {
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self { value: value.into(), label: label.into(), font: None, swatch: None }
    }

    pub fn font(mut self, family: impl Into<SharedString>) -> Self {
        self.font = Some(family.into());
        self
    }

    pub fn swatch(mut self, color: Hsla) -> Self {
        self.swatch = Some(color);
        self
    }
}

type OnSelect = Rc<dyn Fn(&SharedString, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct ChoiceList {
    id: ElementId,
    choices: Vec<Choice>,
    selected: SharedString,
    max_height: Pixels,
    empty: Option<SharedString>,
    on_select: Option<OnSelect>,
    style: StyleRefinement,
}

impl ChoiceList {
    pub fn new(id: impl Into<ElementId>, selected: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            choices: Vec::new(),
            selected: selected.into(),
            max_height: px(220.),
            empty: None,
            on_select: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn choices(mut self, choices: impl IntoIterator<Item = Choice>) -> Self {
        self.choices.extend(choices);
        self
    }

    pub fn max_height(mut self, height: Pixels) -> Self {
        self.max_height = height;
        self
    }

    /// Shown in place of the rows when there are none.
    pub fn empty_label(mut self, label: impl Into<SharedString>) -> Self {
        self.empty = Some(label.into());
        self
    }

    pub fn on_select(mut self, handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl Styled for ChoiceList {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for ChoiceList {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let row_h = theme.control.large;
        let check = f32::from(theme.control.icon_small);
        let mut base = v_flex()
            .id(self.id)
            .max_h(self.max_height)
            .overflow_y_scroll()
            // GPUI scrolls every scroll container under the cursor; blocking the
            // ancestors' hitboxes keeps the surrounding page still while the list scrolls.
            .occlude()
            .p(px(3.))
            .rounded(theme.radius.md)
            .border_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.input_bg)
            .text_size(theme.font_size.body);
        base.style().refine(&self.style);
        if self.choices.is_empty() {
            let label = self.empty.unwrap_or_default();
            return base.child(div().px_2().h(row_h).flex().items_center().text_color(theme.colors.muted).child(label));
        }
        let selected = self.selected;
        base.children(self.choices.into_iter().enumerate().map(|(ix, choice)| {
            let on = choice.value == selected;
            let handler = self.on_select.clone();
            let value = choice.value.clone();
            h_flex()
                .id(ix)
                .flex_none()
                .h(row_h)
                .px_2()
                .gap_2()
                .rounded(theme.radius.sm)
                .cursor_pointer()
                .hover(|s| s.bg(theme.colors.hover))
                .when(on, |d| d.bg(theme.colors.row_selected))
                .child(div().flex_none().w(px(check)).when(on, |d| d.child(icon("check", check, theme.colors.accent))))
                .when_some(choice.swatch, |d, c| {
                    d.child(div().flex_none().size(px(12.)).rounded_full().bg(c).border_1().border_color(theme.colors.border))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.colors.text)
                        .when_some(choice.font, |d, f| d.font_family(f))
                        .child(choice.label),
                )
                .when_some(handler, move |d, h| d.on_click(move |_, window, cx| h(&value, window, cx)))
        }))
    }
}
