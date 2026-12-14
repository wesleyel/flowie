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
        let c = theme.colors;
        let fg = if self.disabled {
            c.faint
        } else if self.variant == Variant::Destructive {
            // Keep the warning legible on both warm paper and dark sheets.
            c.danger.blend(c.text.opacity(0.26))
        } else {
            self.variant.fg(theme)
        };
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

        // A solid action, a paper action and unframed text. No hover, press or
        // warning mark participates in layout, including on multi-line prompts.
        const WARNING: &str = "button-warning";
        base = match (self.variant, self.disabled) {
            (Variant::Primary, true) => base.bg(c.control_fill),
            (Variant::Secondary, true) => base.bg(c.hover),
            (_, true) => base,
            (Variant::Primary, false) => base
                .bg(c.accent)
                .hover(|s| s.bg(c.accent.blend(c.text.opacity(0.09))))
                .active(|s| s.bg(c.accent.blend(c.text.opacity(0.18)))),
            (Variant::Secondary, false) => {
                base.bg(c.bg).border_1().border_color(c.border).hover(|s| s.bg(c.bg.blend(c.hover))).active(|s| s.bg(c.bg.blend(c.pressed)))
            }
            (Variant::Link, false) => base.hover(|s| s.underline().bg(c.link.opacity(0.05))).active(|s| s.underline().bg(c.row_selected)),
            (Variant::Plain, false) => base.hover(|s| s.bg(c.hover)).active(|s| s.bg(c.pressed)),
            (Variant::Destructive, false) => {
                base.relative().group(WARNING).hover(|s| s.bg(c.danger.opacity(0.08))).active(|s| s.bg(c.danger.opacity(0.16))).child(
                    div()
                        .absolute()
                        .left(px(1.))
                        .w(px(2.))
                        .h(theme.control.icon(self.size))
                        .rounded_full()
                        .group_hover(WARNING, move |s| s.bg(c.danger)),
                )
            }
        };

        base.style().refine(&self.style);

        base.when_some(self.icon, |d, name| d.child(icon(name, SM * theme.ui_scale, fg)))
            .when_some(self.label, |d, label| d.child(label))
            .children(self.children)
            .when(!self.disabled, |d| {
                d.when_some(self.on_click, |d, handler| {
                    d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(handler)
                })
            })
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
    badge_dot: bool,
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
            badge_dot: false,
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

    /// Subtle upper-right accent dot (e.g. collapsed-sidebar update availability indicator).
    pub fn badge_dot(mut self, badge_dot: bool) -> Self {
        self.badge_dot = badge_dot;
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

        // Keep the current tool recognizable without a box, even during a
        // press. Follow the caller's actual slot (the compact header narrows
        // it independently of glyph size) and keep the mark out of hit layout.
        let mut base = h_flex()
            .id(self.id)
            .relative()
            .flex_none()
            .size(theme.control.height(self.size))
            .justify_center()
            .rounded(theme.radius.md)
            .when(!self.disabled, |d| d.cursor_pointer().hover(|s| s.bg(theme.colors.hover)).active(|s| s.bg(theme.colors.pressed)))
            .when(self.disabled, |d| d.cursor_default())
            .child(icon(self.icon, f32::from(theme.control.icon(self.size)), color))
            .when(self.active && !self.disabled, |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom(px(1.))
                        .left(gpui::relative(0.25))
                        .right(gpui::relative(0.25))
                        .h(px(2.))
                        .rounded_full()
                        .bg(color),
                )
            })
            .when(self.badge_dot && !self.disabled, |d| {
                let outer = (7.0 * theme.ui_scale).round().max(6.0);
                let inset = (2.0 * theme.ui_scale).round().max(1.0);
                d.child(
                    div()
                        .absolute()
                        .top(px(inset))
                        .right(px(inset))
                        .size(px(outer))
                        .rounded_full()
                        .border_1()
                        .border_color(theme.colors.bg)
                        .bg(theme.colors.accent),
                )
            });

        base.style().refine(&self.style);

        let has_click = self.on_click.is_some();
        if !self.disabled {
            base = base.when_some(self.on_click, |d, handler| d.on_click(handler));
            base = match self.on_left_mouse_down {
                Some(handler) => base.on_mouse_down(MouseButton::Left, handler),
                None if has_click => base.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
                None => base,
            };
        } else if has_click {
            base = base.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        }

        base
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use crate::ui::theme::{set_active_theme, ThemeOptions, ThemeRegistry};
    use gpui::{point, size, Context, ScrollHandle, TestAppContext};

    // Hit the marks themselves, not just the label or glyph. The handlers
    // below only record input: no document, save or destructive operation.
    struct Actions {
        theme: Theme,
        row: ScrollHandle,
        enabled: bool,
        events: Vec<&'static str>,
    }

    impl Render for Actions {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            set_active_theme(self.theme, cx);
            window.set_rem_size(self.theme.rem_size());
            h_flex()
                .id("actions")
                .track_scroll(&self.row)
                .gap_1()
                .child(
                    Button::primary("save", "Save")
                        .control_size(ControlSize::Large)
                        .disabled(!self.enabled)
                        .on_click(cx.listener(|this, _, _, _| this.events.push("save"))),
                )
                .child(
                    IconButton::tool("sidebar", "panel-left")
                        .w(px(28.))
                        .active(self.enabled)
                        .badge_dot(true)
                        .disabled(!self.enabled)
                        .on_left_mouse_down(cx.listener(|this, _, _, _| this.events.push("down")))
                        .on_click(cx.listener(|this, _, _, _| this.events.push("tool"))),
                )
                .child(
                    Button::destructive("remove", "Remove")
                        .control_size(ControlSize::Large)
                        .disabled(!self.enabled)
                        .on_click(cx.listener(|this, _, _, _| this.events.push("remove"))),
                )
        }
    }

    #[gpui::test]
    fn action_marks_preserve_hit_targets_and_only_enabled_controls_dispatch(cx: &mut TestAppContext) {
        let row = ScrollHandle::new();
        let theme = ThemeRegistry::builtin().resolve(&ThemeOptions { ui_size: 18, dark: true, ..Default::default() });
        let (view, cx) = cx.add_window_view(|_, _| Actions { row: row.clone(), theme, enabled: false, events: Vec::new() });
        cx.simulate_resize(size(px(320.), px(640.)));
        let bounds = || [0, 1, 2].map(|ix| row.bounds_for_item(ix).unwrap());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let initial = bounds();
        let [save, tool, remove] = initial;
        assert_eq!(tool.size, size(px(28.), theme.control.large));
        assert!(save.right() <= tool.left() && tool.right() <= remove.left() && remove.right() <= px(320.));

        for enabled in [false, true] {
            view.update(cx, |v, cx| {
                v.enabled = enabled;
                cx.notify();
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
            assert_eq!(bounds(), initial);
            for at in [save.center(), point(tool.center().x, tool.bottom() - px(2.)), point(remove.left() + px(2.), remove.center().y)] {
                cx.simulate_mouse_down(at, MouseButton::Left, Default::default());
                cx.update(|window, cx| window.draw(cx).clear(cx));
                assert_eq!(bounds(), initial);
                cx.simulate_mouse_up(at, MouseButton::Left, Default::default());
                cx.run_until_parked();
            }
            view.read_with(cx, |v, _| {
                if enabled {
                    assert_eq!(v.events, ["save", "down", "tool", "remove"]);
                } else {
                    assert!(v.events.is_empty());
                }
            });
        }
    }
}
