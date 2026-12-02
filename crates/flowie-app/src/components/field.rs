//! Settings & form field layout component (`RenderOnce`).

use gpui::{div, prelude::*, px, AnyElement, App, FontWeight, IntoElement, SharedString, StyleRefinement, Window};

use crate::ui::styled::{v_flex, StyledExt};
use crate::ui::theme::{ActiveTheme, TEXT_CAPTION};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum FieldDivider {
    None,
    Top,
    #[default]
    Bottom,
}

/// Standard vertical form field: optional bold label, muted hint, control slot, and optional divider.
#[derive(IntoElement)]
pub struct SettingField {
    label: Option<SharedString>,
    hint: Option<SharedString>,
    control: AnyElement,
    divider: FieldDivider,
    style: StyleRefinement,
}

impl SettingField {
    pub fn new(control: impl IntoElement) -> Self {
        Self {
            label: None,
            hint: None,
            control: control.into_any_element(),
            divider: FieldDivider::Bottom,
            style: StyleRefinement::default(),
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn divider(mut self, divider: FieldDivider) -> Self {
        self.divider = divider;
        self
    }
}

impl Styled for SettingField {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for SettingField {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let header = v_flex()
            .when_some(self.label, |d, l| d.child(div().font_weight(FontWeight::SEMIBOLD).child(l)))
            .when_some(self.hint, |d, h| d.child(div().text_size(px(TEXT_CAPTION)).text_color(theme.muted).child(h)));

        let mut base = v_flex()
            .gap_2()
            .py_3()
            .when(self.divider == FieldDivider::Bottom, |d| d.divider_b(&theme))
            .when(self.divider == FieldDivider::Top, |d| d.divider_t(&theme))
            .child(header)
            .child(self.control);

        base.style().refine(&self.style);
        base
    }
}
