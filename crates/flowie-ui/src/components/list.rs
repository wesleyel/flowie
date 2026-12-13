//! Selectable list rows (`ListRow`, `HoverRow`) as `RenderOnce` components.

use gpui::{
    div, prelude::*, px, AnyElement, App, ClickEvent, ElementId, Hsla, IntoElement, MouseButton, MouseDownEvent, StyleRefinement, Window,
};

use crate::ui::styled::h_flex;
use crate::ui::theme::{ActiveTheme, Theme};

/// A 28px selectable list row (`RenderOnce`). `selected` fills it with the accent
/// and white text, like a focused Mac list; otherwise it shows a hover fill.
#[derive(IntoElement)]
pub struct ListRow {
    id: ElementId,
    selected: bool,
    children: Vec<AnyElement>,
    style: StyleRefinement,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
    on_left_mouse_down: Option<Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>>,
}

impl ListRow {
    pub fn new(id: impl Into<ElementId>, selected: bool) -> Self {
        Self { id: id.into(), selected, children: Vec::new(), style: StyleRefinement::default(), on_click: None, on_left_mouse_down: None }
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    pub fn on_left_mouse_down(mut self, handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_left_mouse_down = Some(Box::new(handler));
        self
    }
}

impl Styled for ListRow {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for ListRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ListRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let mut base = h_flex()
            .id(self.id)
            .flex_none()
            .gap_2()
            .px_2()
            .h(theme.control.row())
            .rounded(theme.radius.md)
            .cursor_pointer()
            .when(self.selected, |d| d.bg(theme.colors.accent).text_color(theme.colors.on_accent))
            .when(!self.selected, |d| d.hover(|s| s.bg(theme.colors.hover)));

        base.style().refine(&self.style);

        base.children(self.children)
            .when_some(self.on_click, |d, handler| d.on_click(handler))
            .when_some(self.on_left_mouse_down, |d, handler| d.on_mouse_down(MouseButton::Left, handler))
    }
}

/// A low-emphasis navigation row. The inset rule identifies the keyboard
/// cursor / current page independently of tint. It never shifts the contents.
#[derive(IntoElement)]
pub struct PaperRow {
    row: ListRow,
    disabled: bool,
}

impl PaperRow {
    pub fn new(id: impl Into<ElementId>, current: bool) -> Self {
        Self { row: ListRow::new(id, current), disabled: false }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.row = self.row.on_click(handler);
        self
    }
}

impl Styled for PaperRow {
    fn style(&mut self) -> &mut StyleRefinement {
        self.row.style()
    }
}

impl ParentElement for PaperRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.row.extend(elements);
    }
}

impl RenderOnce for PaperRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let row = self.row;
        let c = theme.colors;
        let k = theme.ui_scale;
        let mut base = h_flex()
            .id(row.id)
            .relative()
            .flex_none()
            .h(theme.control.row())
            .px(px(9. * k))
            .gap(px(7. * k))
            .rounded(theme.radius.md)
            .text_color(if self.disabled { c.faint } else { c.text })
            .when(self.disabled, |d| d.cursor_default())
            .when(!self.disabled, |d| d.cursor_pointer().active(|s| s.bg(c.pressed)))
            .when(!self.disabled && !row.selected, |d| d.hover(|s| s.bg(c.hover)))
            .when(row.selected, |d| {
                d.bg(if self.disabled { c.hover } else { c.row_selected }).font_weight(gpui::FontWeight::SEMIBOLD).child(
                    div()
                        .absolute()
                        .left(px(2. * k))
                        .top(gpui::relative(0.25))
                        .bottom(gpui::relative(0.25))
                        .w(px(2.5 * k))
                        .rounded_full()
                        .bg(if self.disabled { c.faint } else { c.accent }),
                )
            });
        base.style().refine(&row.style);
        base.children(row.children).when_some(row.on_click.filter(|_| !self.disabled), |d, handler| d.on_click(handler))
    }
}

/// The icon color on a row: white on the accent fill.
pub fn icon_color(theme: Theme, selected: bool) -> Hsla {
    if selected {
        theme.colors.on_accent
    } else {
        theme.colors.muted
    }
}

/// Secondary text on a row (a path, a hint).
pub fn detail_color(theme: Theme, selected: bool) -> Hsla {
    if selected {
        theme.colors.on_accent.opacity(0.8)
    } else {
        theme.colors.muted
    }
}

/// A row-shaped region that highlights on hover (`RenderOnce`: references, shortcuts, popovers).
#[derive(IntoElement)]
pub struct HoverRow {
    id: ElementId,
    hover_text_color: Option<Hsla>,
    children: Vec<AnyElement>,
    style: StyleRefinement,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
    on_left_mouse_down: Option<Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>>,
}

impl HoverRow {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            hover_text_color: None,
            children: Vec::new(),
            style: StyleRefinement::default(),
            on_click: None,
            on_left_mouse_down: None,
        }
    }

    pub fn hover_text_color(mut self, color: Hsla) -> Self {
        self.hover_text_color = Some(color);
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    pub fn on_left_mouse_down(mut self, handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_left_mouse_down = Some(Box::new(handler));
        self
    }
}

impl Styled for HoverRow {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for HoverRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for HoverRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let hover_fg = self.hover_text_color;
        let mut base = div().id(self.id).rounded(theme.radius.md).cursor_pointer().hover(move |s| {
            let s = s.bg(theme.colors.hover);
            match hover_fg {
                Some(fg) => s.text_color(fg),
                None => s,
            }
        });
        base.style().refine(&self.style);
        base.children(self.children)
            .when_some(self.on_click, |d, handler| d.on_click(handler))
            .when_some(self.on_left_mouse_down, |d, handler| d.on_mouse_down(MouseButton::Left, handler))
    }
}
