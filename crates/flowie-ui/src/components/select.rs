//! A dropdown select (`RenderOnce`): a push-button trigger naming the current choice,
//! and, while open, a floating list of [`Choice`]s under it (with an optional search
//! field on top, for long lists such as fonts).
//!
//! The caller owns the open state: `open` draws the list, `on_toggle` flips it,
//! `on_dismiss` closes it on a click outside, `on_select` reports the pick.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    anchored, canvas, deferred, div, prelude::*, px, Anchor, AnyElement, App, Bounds, ElementId, Hsla, IntoElement, Pixels, SharedString,
    Window,
};

use crate::components::{Choice, ChoiceList};
use crate::ui::icons::icon;
use crate::ui::styled::{h_flex, v_flex, StyledExt, Surface};
use crate::ui::theme::ActiveTheme;

type Handler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;
type OnSelect = Rc<dyn Fn(&SharedString, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct Select {
    id: ElementId,
    selected: SharedString,
    choices: Vec<Choice>,
    /// Shown on the trigger in place of the selected choice's label.
    label: Option<SharedString>,
    open: bool,
    search: Option<AnyElement>,
    empty: Option<SharedString>,
    menu_width: Option<Pixels>,
    on_toggle: Option<Handler>,
    on_dismiss: Option<Handler>,
    on_select: Option<OnSelect>,
}

impl Select {
    pub fn new(id: impl Into<ElementId>, selected: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            selected: selected.into(),
            choices: Vec::new(),
            label: None,
            open: false,
            search: None,
            empty: None,
            menu_width: None,
            on_toggle: None,
            on_dismiss: None,
            on_select: None,
        }
    }

    pub fn choices(mut self, choices: impl IntoIterator<Item = Choice>) -> Self {
        self.choices.extend(choices);
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// A field drawn above the choices (the caller filters them).
    pub fn search(mut self, field: impl IntoElement) -> Self {
        self.search = Some(field.into_any_element());
        self
    }

    pub fn empty_label(mut self, label: impl Into<SharedString>) -> Self {
        self.empty = Some(label.into());
        self
    }

    pub fn menu_width(mut self, width: Pixels) -> Self {
        self.menu_width = Some(width);
        self
    }

    pub fn on_toggle(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }

    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }

    pub fn on_select(mut self, handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Select {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let k = theme.ui_scale;
        let current = self.choices.iter().find(|c| c.value == self.selected).cloned();
        let label = self.label.or_else(|| current.as_ref().map(|c| c.label.clone())).unwrap_or_default();
        let font = current.as_ref().and_then(|c| c.font.clone());
        let swatch: Option<Hsla> = current.as_ref().and_then(|c| c.swatch);

        // Where the trigger was drawn, so a click on it isn't also taken as a click
        // outside the open list (that runs first, and would reopen it).
        let trigger_bounds: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::default();
        let record = trigger_bounds.clone();
        let toggle = self.on_toggle.clone();
        let trigger = h_flex()
            .id(self.id.clone())
            .relative()
            .flex_none()
            .h(theme.control.row())
            .pl(px(10. * k))
            .pr(px(6. * k))
            .gap(px(6. * k))
            .rounded(theme.radius.md)
            .bg(theme.colors.control_selected)
            .border_1()
            .border_color(theme.colors.border)
            .shadow(theme.control_shadow())
            .cursor_pointer()
            .whitespace_nowrap()
            .text_size(theme.font_size.body)
            .text_color(theme.colors.text)
            .hover(|s| s.bg(theme.colors.control_selected.blend(theme.colors.hover)))
            .when_some(swatch, |d, c| {
                d.child(div().flex_none().size(px(12. * k)).rounded_full().bg(c).border_1().border_color(theme.colors.border))
            })
            .child(div().when_some(font, |d, f| d.font_family(f)).child(label))
            .child(icon("chevrons-up-down", f32::from(theme.control.icon_small), theme.colors.muted))
            .child(canvas(move |bounds, _, _| record.set(Some(bounds)), |_, _, _, _| {}).absolute().size_full())
            .when_some(toggle, |d, h| d.on_click(move |_, window, cx| h(window, cx)));

        let menu = self.open.then(|| {
            let dismiss = self.on_dismiss.clone();
            let on_select = self.on_select.clone();
            let mut list = ChoiceList::new(ElementId::from(SharedString::from(format!("{}-list", self.id))), self.selected.clone())
                .choices(self.choices)
                .border_0()
                .bg(gpui::transparent_black())
                .p_0();
            if let Some(empty) = self.empty {
                list = list.empty_label(empty);
            }
            if let Some(h) = on_select {
                list = list.on_select(move |value, window, cx| h(value, window, cx));
            }
            let card = v_flex()
                .id(ElementId::from(SharedString::from(format!("{}-menu", self.id))))
                .occlude()
                .w(self.menu_width.unwrap_or(px(220. * k)))
                .p(px(4. * k))
                .gap(px(4. * k))
                .surface(&theme, Surface::Overlay)
                .when_some(self.search, |d, s| d.child(s))
                .child(list)
                .when_some(dismiss, |d, h| {
                    d.on_mouse_down_out(move |ev, window, cx| {
                        if !trigger_bounds.get().is_some_and(|b| b.contains(&ev.position)) {
                            h(window, cx);
                        }
                    })
                });
            // A zero-size anchor at the trigger's bottom right; the list hangs from it.
            div()
                .absolute()
                .top_full()
                .right_0()
                .mt(px(4.))
                .child(deferred(anchored().anchor(Anchor::TopRight).snap_to_window_with_margin(px(8.)).child(card)).with_priority(2))
        });

        div().relative().flex_none().child(trigger).when_some(menu, |d, m| d.child(m))
    }
}
