//! Menus (`RenderOnce` components): floating `MenuCard`, `MenuItem`, `MenuSeparator`,
//! `MenuHeading`, `MenuCell`, `ColorSwatch`, and window placement helpers.

use gpui::{
    anchored, deferred, div, point, prelude::*, px, AnyElement, App, ClickEvent, ElementId, FocusHandle, FontWeight, Hsla, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point, ScrollHandle, SharedString, StyleRefinement, Window,
};

use crate::components::controls::Shortcut;
use crate::ui::icons::{VisualIcon, VisualIconSlot};
use crate::ui::scrollbar::ScrollArea;
use crate::ui::styled::{h_flex, v_flex, StyledExt, Surface};
use crate::ui::theme::ActiveTheme;

pub const MENU_W: f32 = 256.;
/// The icon and shortcut follow the same quiet hover as the label.
const ROW: &str = "menu-row";
const ICON: f32 = 14.;

/// Floating card container for context menus, format menus, and menu-bar dropdowns (`RenderOnce`).
#[derive(IntoElement)]
pub struct MenuCard {
    id: ElementId,
    focus: Option<FocusHandle>,
    scroll: Option<(ElementId, ScrollHandle, Pixels)>,
    children: Vec<AnyElement>,
    style: StyleRefinement,
    on_mouse_down_out: Option<Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>>,
    on_key_down: Option<Box<dyn Fn(&KeyDownEvent, &mut Window, &mut App) + 'static>>,
}

impl MenuCard {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            focus: None,
            scroll: None,
            children: Vec::new(),
            style: StyleRefinement::default(),
            on_mouse_down_out: None,
            on_key_down: None,
        }
    }

    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn scrollable(mut self, bar_id: impl Into<ElementId>, scroll: &ScrollHandle, max_h: Pixels) -> Self {
        self.scroll = Some((bar_id.into(), scroll.clone(), max_h));
        self
    }

    pub fn on_mouse_down_out(mut self, handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_mouse_down_out = Some(Box::new(handler));
        self
    }

    pub fn on_key_down(mut self, handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_key_down = Some(Box::new(handler));
        self
    }
}

impl Styled for MenuCard {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for MenuCard {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for MenuCard {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let mut card = v_flex()
            .id(self.id)
            .occlude()
            .w(px((MENU_W * theme.ui_scale).round()))
            .p(px(6.))
            .surface(&theme, Surface::Overlay)
            .text_size(theme.font_size.body)
            .text_color(theme.colors.text);

        card.style().refine(&self.style);

        card = card
            .when_some(self.focus, |d, f| d.track_focus(&f))
            .when_some(self.on_mouse_down_out, |d, h| d.on_mouse_down_out(h))
            .when_some(self.on_key_down, |d, h| d.on_key_down(h))
            .children(self.children);

        if let Some((bar_id, scroll, max_h)) = self.scroll {
            ScrollArea::new(bar_id, &scroll, card.max_h(max_h).overflow_y_scroll().track_scroll(&scroll)).into_any_element()
        } else {
            card.into_any_element()
        }
    }
}

/// One menu row for contextual actions or application commands. The mark column
/// stays reserved so that toggling a checked command never shifts its label.
#[derive(IntoElement)]
pub struct MenuItem {
    id: ElementId,
    icon: Option<VisualIcon>,
    disabled: bool,
    label: SharedString,
    shortcut: Option<SharedString>,
    danger: bool,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
}

impl MenuItem {
    pub fn new(id: impl Into<ElementId>, icon: impl Into<VisualIcon>, label: impl Into<SharedString>) -> Self {
        Self { id: id.into(), icon: Some(icon.into()), disabled: false, label: label.into(), shortcut: None, danger: false, on_click: None }
    }

    pub fn command(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self { icon: checked.then_some(VisualIcon::Svg("check")), ..Self::new(id, "check", label) }
    }

    pub fn disabled(mut self, value: bool) -> Self {
        self.disabled = value;
        self
    }

    pub fn shortcut(mut self, shortcut: Option<impl Into<SharedString>>) -> Self {
        self.shortcut = shortcut.map(Into::into);
        self
    }

    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for MenuItem {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let c = theme.colors;
        let (ink, glyph, fill) = if self.disabled {
            (c.faint, c.faint, c.hover)
        } else if self.danger {
            (c.danger, c.danger, c.danger.opacity(0.1))
        } else {
            (c.text, c.muted, c.row_selected)
        };
        let shortcut_ink = if self.disabled { c.faint } else { c.muted };
        let leading = if let Some(icon) = self.icon {
            VisualIconSlot::new(icon)
                .size(ICON)
                .color(glyph)
                .dimmed(self.disabled)
                .when(!self.disabled, |v| v.hover_in(ROW, ink))
                .into_any_element()
        } else {
            div().flex_none().size(px((ICON + 4.) * theme.ui_scale)).into_any_element()
        };
        h_flex()
            .id(self.id)
            .group(ROW)
            .flex_none()
            .gap_2()
            .px_2()
            .h(theme.control.row())
            .rounded(theme.radius.md)
            .text_color(ink)
            .when(self.disabled, |d| d.cursor_default())
            .when(!self.disabled, |d| d.cursor_pointer().hover(move |s| s.bg(fill)).active(|s| s.bg(c.pressed)))
            .child(leading)
            .child(div().flex_1().min_w_0().truncate().child(self.label))
            .when_some(self.shortcut, |d, k| {
                let hint = Shortcut::new(k, shortcut_ink);
                d.child(if self.disabled { hint } else { hint.hover_in(ROW, ink) })
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when_some(self.on_click.filter(|_| !self.disabled), |d, handler| d.on_click(handler))
    }
}

/// A horizontal divider line inside a menu (`RenderOnce`).
#[derive(IntoElement, Default)]
pub struct MenuSeparator;

impl MenuSeparator {
    pub fn new() -> Self {
        Self
    }
}

impl RenderOnce for MenuSeparator {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        div().flex_none().py(px(4.)).px_2().child(div().h(px(1.)).bg(theme.colors.divider))
    }
}

/// A section label inside a menu (`RenderOnce`).
#[derive(IntoElement)]
pub struct MenuHeading {
    label: SharedString,
}

impl MenuHeading {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self { label: label.into() }
    }
}

impl RenderOnce for MenuHeading {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .flex_none()
            .px_2()
            .pt_1()
            .pb(px(2.))
            .text_size(theme.font_size.xs)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.colors.muted)
            .child(self.label)
    }
}

/// A small 24px square choice inside a row of choices (`RenderOnce`: block types, colors).
#[derive(IntoElement)]
pub struct MenuCell {
    id: ElementId,
    selected: bool,
    children: Vec<AnyElement>,
    style: StyleRefinement,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
}

impl MenuCell {
    pub fn new(id: impl Into<ElementId>, selected: bool) -> Self {
        Self { id: id.into(), selected, children: Vec::new(), style: StyleRefinement::default(), on_click: None }
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl Styled for MenuCell {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for MenuCell {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for MenuCell {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let mut base = h_flex()
            .id(self.id)
            .flex_none()
            .size(px(24.))
            .justify_center()
            .rounded(theme.radius.md)
            .cursor_pointer()
            .when(self.selected, |d| d.bg(theme.colors.row_selected))
            .when(!self.selected, |d| d.hover(|s| s.bg(theme.colors.hover)))
            .active(|s| s.bg(theme.colors.pressed))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        base.style().refine(&self.style);
        base.children(self.children).when_some(self.on_click, |d, handler| d.on_click(handler))
    }
}

/// A color choice (`RenderOnce`): a 12px dot inside a 24px circular cell.
#[derive(IntoElement)]
pub struct ColorSwatch {
    id: ElementId,
    color: Hsla,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
}

impl ColorSwatch {
    pub fn new(id: impl Into<ElementId>, color: Hsla) -> Self {
        Self { id: id.into(), color, on_click: None }
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for ColorSwatch {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut cell = MenuCell::new(self.id, false).rounded_full().child(dot(self.color));
        if let Some(handler) = self.on_click {
            cell = cell.on_click(handler);
        }
        cell
    }
}

/// The 12px color dot, also used in inline completion rows.
pub fn dot(color: Hsla) -> gpui::Div {
    div().size(px(12.)).rounded_full().bg(color)
}

/// Compute the maximum menu height that fits inside the current window.
pub fn max_menu_height(window: &Window) -> Pixels {
    window.viewport_size().height - px(16.)
}

/// Place a card at a window position, kept inside the window.
pub fn place(at: Point<Pixels>, card: impl IntoElement) -> AnyElement {
    deferred(anchored().position(at + point(px(2.), px(2.))).snap_to_window_with_margin(px(8.)).child(card))
        .with_priority(2)
        .into_any_element()
}
