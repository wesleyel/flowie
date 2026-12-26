//! A bounded, scrollable list of choices with a check on the selected one
//! (`RenderOnce`). Each row may be drawn in its own font, which makes it a font
//! picker when fed the system's font names.

use std::rc::Rc;

use gpui::{
    canvas, div, point, prelude::*, px, App, ElementId, Hsla, IntoElement, PathBuilder, Pixels, ScrollHandle, SharedString,
    StyleRefinement, Window,
};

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
    /// A color dot before the label (an accent or theme picker).
    pub swatch: Option<Swatch>,
}

/// The color dot of a [`Choice`]: one color, or two halves split by the diagonal from
/// top right to bottom left (a theme: its background above, its accent below).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swatch {
    pub color: Hsla,
    pub second: Option<Hsla>,
}

impl Swatch {
    /// The dot, `size` across, with a hairline `border`.
    pub fn dot(self, size: Pixels, border: Hsla) -> impl IntoElement {
        div()
            .flex_none()
            .relative()
            .size(size)
            .rounded_full()
            .bg(self.color)
            .when_some(self.second, |d, second| {
                d.child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let c = bounds.center();
                            let r = bounds.size.width.min(bounds.size.height) / 2.;
                            let d = r * std::f32::consts::FRAC_1_SQRT_2;
                            let mut path = PathBuilder::fill();
                            path.move_to(point(c.x + d, c.y - d));
                            // Clockwise round the bottom right, then back along the diagonal.
                            path.arc_to(point(r, r), px(0.), false, true, point(c.x - d, c.y + d));
                            path.close();
                            if let Ok(path) = path.build() {
                                window.paint_path(path, second);
                            }
                        },
                    )
                    .absolute()
                    .size_full(),
                )
            })
            .child(div().absolute().size_full().rounded_full().border_1().border_color(border))
    }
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
        self.swatch = Some(Swatch { color, second: None });
        self
    }
}

type OnSelect = Rc<dyn Fn(&SharedString, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct ChoiceList {
    id: ElementId,
    choices: Vec<Choice>,
    selected: SharedString,
    preview: Option<(Option<usize>, ScrollHandle)>,
    max_height: Pixels,
    row_radius: Option<Pixels>,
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
            preview: None,
            max_height: px(220.),
            row_radius: None,
            empty: None,
            on_select: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn choices(mut self, choices: impl IntoIterator<Item = Choice>) -> Self {
        self.choices.extend(choices);
        self
    }

    /// Keyboard focus is independent from the checkmark for the saved choice.
    pub fn preview(mut self, index: Option<usize>, scroll: &ScrollHandle) -> Self {
        self.preview = Some((index, scroll.clone()));
        self
    }

    pub fn max_height(mut self, height: Pixels) -> Self {
        self.max_height = height;
        self
    }

    pub fn row_radius(mut self, radius: Pixels) -> Self {
        self.row_radius = Some(radius);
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let narrow = f32::from(window.viewport_size().width) < 580. * theme.ui_scale;
        let row_h = if narrow { theme.control.large.max(px(38.)) } else { theme.control.large };
        let preview = self.preview.as_ref().and_then(|(cursor, _)| *cursor);
        let check = f32::from(theme.control.icon_small);
        let mut base = v_flex()
            .id(self.id)
            .min_w_0()
            .when_some(self.preview, |d, (_, scroll)| d.track_scroll(&scroll))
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
        let row_radius = self.row_radius.unwrap_or(theme.radius.md);
        let swatch_size = px(12. * theme.ui_scale);
        base.children(self.choices.into_iter().enumerate().map(|(ix, choice)| {
            let on = choice.value == selected;
            let focused = preview.map_or(on, |i| i == ix);
            let handler = self.on_select.clone();
            let value = choice.value.clone();
            h_flex()
                .id(ix)
                .flex_none()
                .h(row_h)
                .px_2()
                .gap_2()
                .rounded(row_radius)
                .cursor_pointer()
                .when(focused, |d| d.bg(theme.colors.row_selected))
                .when(!focused, |d| d.hover(|s| s.bg(theme.colors.hover)))
                .child(div().flex_none().w(px(check)).when(on, |d| d.child(icon("check", check, theme.colors.accent))))
                .when_some(choice.swatch, |d, s| d.child(s.dot(swatch_size, theme.colors.border)))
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
