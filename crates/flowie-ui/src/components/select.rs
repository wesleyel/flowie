//! A dropdown select (`RenderOnce`): a push-button trigger naming the current choice,
//! and, while open, a floating list of [`Choice`]s under it (with an optional search
//! field on top, for long lists such as fonts).
//!
//! The caller owns the open state: `open` draws the list, `on_toggle` flips it,
//! `on_dismiss` closes it on a click outside, `on_select` reports the pick.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    anchored, canvas, deferred, div, point, prelude::*, px, size, Anchor, AnchoredPositionMode, AnyElement, App, Bounds, ElementId,
    IntoElement, Pixels, ScrollHandle, SharedString, Window,
};

use crate::components::{Choice, ChoiceList};
use crate::ui::icons::icon;
use crate::ui::styled::{h_flex, v_flex, StyledExt, Surface};
use crate::ui::theme::ActiveTheme;

type Handler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;
type OnSelect = Rc<dyn Fn(&SharedString, &mut Window, &mut App) + 'static>;

const MENU_MARGIN: f32 = 8.;

// Snapping moves the popup but cannot shrink it. Reserve both gutters before
// layout so the search field (including its clear button) gets the real width.
fn menu_width_in_viewport(preferred: Pixels, viewport: Pixels) -> Pixels {
    preferred.min(viewport - px(2. * MENU_MARGIN)).max(px(0.))
}

#[derive(IntoElement)]
pub struct Select {
    id: ElementId,
    selected: SharedString,
    choices: Vec<Choice>,
    /// Shown on the trigger in place of the selected choice's label.
    label: Option<SharedString>,
    open: bool,
    search: Option<AnyElement>,
    preview: Option<(Option<usize>, ScrollHandle)>,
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
            preview: None,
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

    pub fn preview(mut self, index: Option<usize>, scroll: &ScrollHandle) -> Self {
        self.preview = Some((index, scroll.clone()));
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let k = theme.ui_scale;
        let viewport = window.viewport_size();
        let narrow = f32::from(viewport.width) < 580. * k;
        let height = if narrow { theme.control.row().max(px(38.)) } else { theme.control.row() };
        let current = self.choices.iter().find(|c| c.value == self.selected).cloned();
        let label = self.label.or_else(|| current.as_ref().map(|c| c.label.clone())).unwrap_or_default();
        let font = current.as_ref().and_then(|c| c.font.clone());
        let swatch = current.as_ref().and_then(|c| c.swatch);

        // Where the trigger was drawn, so a click on it isn't also taken as a click
        // outside the open list (that runs first, and would reopen it).
        let trigger_bounds: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::default();
        let record = trigger_bounds.clone();
        let toggle = self.on_toggle.clone();
        let trigger = h_flex()
            .id(self.id.clone())
            .debug_selector(|| format!("select-trigger-{}", self.id))
            .relative()
            .min_w_0()
            .max_w(gpui::relative(1.))
            .h(height)
            .pl(px(10. * k))
            .pr(px(6. * k))
            .gap(px(6. * k))
            .rounded(theme.radius.md)
            .bg(if self.open { theme.colors.row_selected } else { theme.colors.control_fill })
            .cursor_pointer()
            .whitespace_nowrap()
            .text_size(theme.font_size.body)
            .text_color(theme.colors.text)
            .hover(|s| s.bg(theme.colors.control_fill.blend(theme.colors.hover)))
            .when_some(swatch, |d, s| d.child(s.dot(px(12. * k), theme.colors.border)))
            .child(div().max_w(px(240. * k)).truncate_line().when_some(font, |d, f| d.font_family(f)).child(label))
            .child(icon("chevrons-up-down", f32::from(theme.control.icon_small), theme.colors.muted))
            .child(canvas(move |bounds, _, _| record.set(Some(bounds)), |_, _, _, _| {}).absolute().size_full())
            .when_some(toggle, |d, h| d.on_click(move |_, window, cx| h(window, cx)));

        let menu = self.open.then(|| {
            let dismiss = self.on_dismiss.clone();
            let on_select = self.on_select.clone();
            let space_for_search = if self.search.is_some() { theme.control.row() + px(4. * k) } else { px(0.) };
            let available = viewport.height - px(2. * MENU_MARGIN + 8. * k + 2.) - space_for_search;
            let mut list = ChoiceList::new(ElementId::from(SharedString::from(format!("{}-list", self.id))), self.selected.clone())
                .choices(self.choices)
                .max_height(available.max(px(0.)).min(px(220.)))
                .row_radius((theme.radius.xl - px(5.)).max(px(0.)))
                .border_0()
                .bg(gpui::transparent_black())
                .p_0();
            if let Some((index, scroll)) = self.preview {
                list = list.preview(index, &scroll);
            }
            if let Some(empty) = self.empty {
                list = list.empty_label(empty);
            }
            if let Some(h) = on_select {
                list = list.on_select(move |value, window, cx| h(value, window, cx));
            }
            let preferred = self.menu_width.unwrap_or(px(220. * k));
            let width = menu_width_in_viewport(preferred, viewport.width);
            let card = v_flex()
                .id(ElementId::from(SharedString::from(format!("{}-menu", self.id))))
                .debug_selector(|| format!("select-menu-{}", self.id))
                .occlude()
                .min_w_0()
                .w(width)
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
            // GPUI only snaps after an edge crosses the viewport. Include the
            // gutters in the measured box so that even a 2px near miss snaps.
            // Only the inner card occludes or handles clicks.
            let inset = px(MENU_MARGIN);
            let frame = div().w(width + inset + inset).p(inset).child(card);
            // This local origin sits at the trigger's bottom-right corner. A
            // real attachment lets GPUI flip above the trigger near the bottom.
            let target = Bounds::new(point(px(0.), -height), size(px(0.), height));
            let popup = anchored()
                .position_mode(AnchoredPositionMode::Local)
                .anchor(Anchor::TopRight)
                .attach(target, Anchor::BottomRight)
                .offset(point(inset, px(4.) - inset))
                .snap_to_window()
                .child(frame);
            div().absolute().top_full().right_0().child(deferred(popup).with_priority(2))
        });

        div().relative().min_w_0().max_w(gpui::relative(1.)).child(trigger).when_some(menu, |d, m| d.child(m))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::{DEFAULT_UI_SIZE, UI_SIZES};

    #[test]
    fn font_menu_keeps_both_gutters_at_maximum_ui_size() {
        let scale = f32::from(*UI_SIZES.end()) / DEFAULT_UI_SIZE;
        let font_menu = px(280. * scale);
        assert_eq!(menu_width_in_viewport(font_menu, px(320.)), px(304.));
        assert_eq!(menu_width_in_viewport(font_menu, px(390.)), px(374.));
        assert_eq!(menu_width_in_viewport(font_menu, px(1280.)), font_menu);
    }

    #[test]
    fn menu_width_never_expands_or_goes_negative() {
        assert_eq!(menu_width_in_viewport(px(280.), px(320.)), px(280.));
        assert_eq!(menu_width_in_viewport(px(220.), px(236.)), px(220.));
        assert_eq!(menu_width_in_viewport(px(220.), px(17.)), px(1.));
        assert_eq!(menu_width_in_viewport(px(220.), px(16.)), px(0.));
        assert_eq!(menu_width_in_viewport(px(220.), px(0.)), px(0.));
    }
}
