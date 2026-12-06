//! Buttons: stateless `Button` and `IconButton` components (`RenderOnce`).

use gpui::{
    div, prelude::*, px, AnyElement, App, ClickEvent, ElementId, Hsla, IntoElement, MouseButton, MouseDownEvent, SharedString,
    StyleRefinement, Window,
};

use crate::ui::icons::{icon, SM};
use crate::ui::styled::h_flex;
use crate::ui::theme::{ActiveTheme, ControlSize, Theme};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Variant {
    /// The accent-filled default button of a dialog (Export).
    Primary,
    /// A bordered push button (About's Reveal / Send Feedback).
    #[default]
    Secondary,
    /// Accent text, no fill until hovered (Restore, Reset All, +).
    Link,
    /// Secondary text, no fill until hovered (Back).
    Plain,
    /// Red text, no fill until hovered (Delete Forever).
    Destructive,
}

impl Variant {
    /// The label and icon color.
    pub fn fg(self, theme: Theme) -> Hsla {
        match self {
            Variant::Primary => theme.colors.on_accent,
            Variant::Secondary => theme.colors.text,
            Variant::Link => theme.colors.link,
            Variant::Plain => theme.colors.muted,
            Variant::Destructive => theme.colors.danger,
        }
    }
}

/// Stateless push button (`RenderOnce`) supporting variants, leading icon, label, disabled state, and `Styled`.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    variant: Variant,
    size: ControlSize,
    label: Option<SharedString>,
    icon: Option<&'static str>,
    children: Vec<AnyElement>,
    disabled: bool,
    style: StyleRefinement,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            variant: Variant::Secondary,
            size: ControlSize::Medium,
            label: None,
            icon: None,
            children: Vec::new(),
            disabled: false,
            style: StyleRefinement::default(),
            on_click: None,
        }
    }

    pub fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::new(id).variant(Variant::Primary).label(label)
    }

    pub fn secondary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::new(id).variant(Variant::Secondary).label(label)
    }

    pub fn link(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::new(id).variant(Variant::Link).label(label)
    }

    pub fn plain(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::new(id).variant(Variant::Plain).label(label)
    }

    pub fn destructive(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::new(id).variant(Variant::Destructive).label(label)
    }

    pub fn variant(mut self, variant: Variant) -> Self {
        self.variant = variant;
        self
    }

    /// The rung on the control scale (height, padding and glyph follow it).
    pub fn control_size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Button {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Button {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let fg = if self.disabled { theme.colors.faint } else { self.variant.fg(theme) };
        let px_pad = if matches!(self.variant, Variant::Primary | Variant::Secondary) { 12. } else { 8. };

        let mut base = div()
            .id(self.id)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .gap_1()
            .h(theme.control.height(self.size))
            .px(px(px_pad * theme.ui_scale))
            .rounded(theme.radius.md)
            .text_size(theme.font_size.body)
            .text_color(fg)
            .whitespace_nowrap()
            .when(!self.disabled, |d| d.cursor_pointer())
            .when(self.disabled, |d| d.cursor_default());

        if !self.disabled {
            base = match self.variant {
                Variant::Primary => base
                    .bg(theme.colors.accent)
                    .shadow(theme.control_shadow())
                    .hover(|s| s.bg(theme.colors.accent.opacity(0.9)))
                    .active(|s| s.bg(theme.colors.accent.opacity(0.8))),
                Variant::Secondary => base
                    .bg(theme.colors.control_selected)
                    .border_1()
                    .border_color(theme.colors.border)
                    .shadow(theme.control_shadow())
                    .hover(|s| s.bg(theme.colors.control_selected.blend(theme.colors.hover)))
                    .active(|s| s.bg(theme.colors.control_selected.blend(theme.colors.pressed))),
                _ => base.hover(|s| s.bg(theme.colors.hover)).active(|s| s.bg(theme.colors.pressed)),
            };
        }

        base.style().refine(&self.style);

        base.when_some(self.icon, |d, name| d.child(icon(name, SM * theme.ui_scale, fg)))
            .when_some(self.label, |d, label| d.child(label))
            .children(self.children)
            .when(!self.disabled, |d| d.when_some(self.on_click, |d, handler| d.on_click(handler)))
    }
}

/// Stateless square icon button (`RenderOnce`) sized by a `ControlSize` rung.
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: &'static str,
    size: ControlSize,
    color: Option<Hsla>,
    active: bool,
    disabled: bool,
    style: StyleRefinement,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
    on_left_mouse_down: Option<Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>>,
}

impl IconButton {
    /// A square icon button on the medium rung (24px with a 14px glyph at the default size).
    pub fn new(id: impl Into<ElementId>, icon: &'static str) -> Self {
        Self {
            id: id.into(),
            icon,
            size: ControlSize::Medium,
            color: None,
            active: false,
            disabled: false,
            style: StyleRefinement::default(),
            on_click: None,
            on_left_mouse_down: None,
        }
    }

    /// A toolbar button on the large rung (28px with a 16px glyph), matching the search field.
    pub fn tool(id: impl Into<ElementId>, icon: &'static str) -> Self {
        Self::new(id, icon).control_size(ControlSize::Large)
    }

    pub fn control_size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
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

impl Styled for IconButton {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for IconButton {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let color = if self.disabled {
            theme.colors.faint
        } else if let Some(c) = self.color {
            c
        } else if self.active {
            theme.colors.accent
        } else {
            theme.colors.muted
        };

        let mut base =
            h_flex()
                .id(self.id)
                .flex_none()
                .size(theme.control.height(self.size))
                .justify_center()
                .rounded(theme.radius.md)
                .when(self.active && !self.disabled, |d| d.bg(theme.colors.row_selected))
                .when(!self.disabled, |d| {
                    d.cursor_pointer()
                        .hover(|s| {
                            if self.active {
                                s.bg(theme.colors.row_selected.blend(theme.colors.hover))
                            } else {
                                s.bg(theme.colors.hover)
                            }
                        })
                        .active(|s| s.bg(theme.colors.pressed))
                })
                .when(self.disabled, |d| d.cursor_default())
                .child(icon(self.icon, f32::from(theme.control.icon(self.size)), color));

        base.style().refine(&self.style);

        if !self.disabled {
            base = base
                .when_some(self.on_click, |d, handler| d.on_click(handler))
                .when_some(self.on_left_mouse_down, |d, handler| d.on_mouse_down(MouseButton::Left, handler));
        }

        base
    }
}
