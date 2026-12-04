//! Touch-friendly mobile chrome: keyboard accessory toolbar above the software keyboard
//! and compact bottom navigation bar below the outline.

use gpui::{div, prelude::*, px, AnyElement, App, ClickEvent, MouseButton, Pixels, SharedString, Window};

use crate::command_schema::BindingTarget;
use crate::commands::builtin::wrap_target;
use crate::i18n::t;
use crate::ui::icons::{icon, MD};
use crate::ui::styled::{h_flex, v_flex};
use crate::ui::theme::ActiveTheme;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MobileTab {
    Today,
    Home,
    Search,
    Settings,
}

/// Compact keyboard accessory bar anchored directly above the iOS software keyboard.
pub fn render_keyboard_bar<F, H>(window: &mut Window, cx: &App, on_dispatch: F, on_hide_keyboard: H) -> AnyElement
where
    F: Fn(BindingTarget, &mut Window, &mut App) + 'static,
    H: Fn(&mut Window, &mut App) + 'static,
{
    let theme = cx.theme();
    let on_dispatch = std::rc::Rc::new(on_dispatch);
    let _ = window;

    let actions: [(&'static str, &'static str, BindingTarget); 8] = [
        ("kb-outdent", "arrow-left-to-line", BindingTarget::simple("edit.outdent")),
        ("kb-indent", "arrow-right-to-line", BindingTarget::simple("edit.indent")),
        ("kb-up", "arrow-up", BindingTarget::simple("outline.move_up")),
        ("kb-down", "arrow-down", BindingTarget::simple("outline.move_down")),
        ("kb-done", "check", BindingTarget::simple("outline.complete")),
        ("kb-bold", "bold", wrap_target("**", "**")),
        ("kb-undo", "rotate-ccw", BindingTarget::simple("edit.undo")),
        ("kb-redo", "refresh-cw", BindingTarget::simple("edit.redo")),
    ];

    let buttons = actions.into_iter().map(|(id, icon_name, target)| {
        let cb = on_dispatch.clone();
        h_flex()
            .id(id)
            .flex_1()
            .max_w(px(44.))
            .h(px(36.))
            .justify_center()
            .items_center()
            .rounded(theme.radius.md)
            .cursor_pointer()
            .hover(|s| s.bg(theme.colors.hover))
            .active(|s| s.bg(theme.colors.pressed))
            .child(icon(icon_name, MD, theme.colors.text))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_: &ClickEvent, window, cx| {
                cx.stop_propagation();
                cb(target.clone(), window, cx);
            })
    });

    h_flex()
        .id("mobile-keyboard-bar")
        .flex_none()
        .w_full()
        .h(px(44.))
        .px_2()
        .gap(px(2.))
        .items_center()
        .bg(theme.colors.elevated)
        .border_t_1()
        .border_color(theme.colors.divider)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(buttons)
        .child(div().w(px(1.)).h(px(20.)).mx(px(2.)).bg(theme.colors.divider))
        .child(
            h_flex()
                .id("kb-hide")
                .w(px(40.))
                .h(px(36.))
                .justify_center()
                .items_center()
                .rounded(theme.radius.md)
                .cursor_pointer()
                .hover(|s| s.bg(theme.colors.hover))
                .active(|s| s.bg(theme.colors.pressed))
                .child(icon("keyboard", MD, theme.colors.muted))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    on_hide_keyboard(window, cx);
                }),
        )
        .into_any_element()
}

/// Bottom navigation bar for compact screens (`Today`, `Home`, `Search`, `Settings`).
pub fn render_bottom_tabs<F>(active: Option<MobileTab>, bottom_safe: Pixels, cx: &App, on_select: F) -> AnyElement
where
    F: Fn(MobileTab, &mut Window, &mut App) + 'static,
{
    let theme = cx.theme();
    let on_select = std::rc::Rc::new(on_select);

    let tabs: [(MobileTab, &'static str, &'static str, SharedString); 4] = [
        (MobileTab::Today, "mob-tab-today", "calendar-days", t!("slash.today").into()),
        (MobileTab::Home, "mob-tab-home", "house", t!("common.home").into()),
        (MobileTab::Search, "mob-tab-search", "search", t!("common.search").into()),
        (MobileTab::Settings, "mob-tab-settings", "list", t!("settings.heading").into()),
    ];

    let items = tabs.into_iter().map(|(tab, id, icon_name, label)| {
        let on = active == Some(tab);
        let color = if on { theme.colors.accent } else { theme.colors.muted };
        let cb = on_select.clone();
        v_flex()
            .id(id)
            .flex_1()
            .py(px(6.))
            .items_center()
            .justify_center()
            .gap(px(2.))
            .cursor_pointer()
            .text_color(color)
            .active(|s| s.opacity(0.65))
            .child(icon(icon_name, MD, color))
            .child(div().text_size(px(11.)).line_height(px(14.)).child(label))
            .on_click(move |_: &ClickEvent, window, cx| {
                cb(tab, window, cx);
            })
    });

    h_flex()
        .id("mobile-bottom-tabs")
        .flex_none()
        .w_full()
        .pb(bottom_safe)
        .bg(theme.colors.elevated)
        .border_t_1()
        .border_color(theme.colors.divider)
        .children(items)
        .into_any_element()
}
