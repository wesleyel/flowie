//! In-window menu bar for Windows, Linux, and Web (`platform::capabilities().menu_bar_in_window`).
//! Evaluates command `enabled` and `checked` state dynamically from `CommandRegistry` via `CommandHost`.

use gpui::{anchored, deferred, div, prelude::*, px, AnyElement, App, MouseButton, MouseDownEvent, ScrollHandle, SharedString, Window};

use crate::commands::keymap::{self, AppMenuItem};
use crate::commands::{commands, CommandHost};
use crate::config::AppConfig;
use crate::i18n::t;
use crate::platform::{self, Os, WindowFrameStyle};
use crate::ui::theme::{Theme, R_MD, R_SM};

const WEBSITE_URL: &str = "https://wesleyel.github.io/flowie/";
const REPOSITORY_URL: &str = "https://github.com/wesleyel/flowie";
const MENU_BAR_H: f32 = 28.0;
const ROW: &str = "app-menu-row";

pub struct MenuBarState {
    pub open: Option<usize>,
    pub scroll: ScrollHandle,
}

impl Default for MenuBarState {
    fn default() -> Self {
        Self { open: None, scroll: ScrollHandle::new() }
    }
}

impl MenuBarState {
    pub fn close(&mut self) -> bool {
        self.open.take().is_some()
    }
}

pub enum MenuBarAction {
    ToggleMenu(usize),
    HoverMenu(usize),
    CloseMenu,
    Dispatch(crate::commands::schema::BindingTarget),
    OpenUrl(&'static str),
}

pub fn bar_height(cx: &App) -> f32 {
    platform::host(cx).menu_bar_height()
}

pub fn render_menu_bar(
    state: &MenuBarState,
    theme: Theme,
    config: &AppConfig,
    host: &dyn CommandHost,
    window: &Window,
    cx: &App,
    on_action: impl Fn(MenuBarAction, &mut Window, &mut App) + Clone + 'static,
) -> Option<AnyElement> {
    let plat = platform::host(cx);
    if !plat.capabilities().menu_bar_in_window {
        return None;
    }

    let os = plat.capabilities().os;
    let menus = keymap::app_menus(os);
    let registry = commands(cx);
    let max_h = (window.viewport_size().height - px(MENU_BAR_H + 16.)).max(px(120.));
    let bar_bottom = MENU_BAR_H + plat.content_top(window);
    let frame_style = WindowFrameStyle { dark: theme.dark, bg: theme.bg, border: theme.border, divider: theme.divider, text: theme.text };

    let mut buttons: Vec<AnyElement> = Vec::with_capacity(menus.len());
    for (ix, menu) in menus.into_iter().enumerate() {
        let is_open = state.open == Some(ix);
        let dropdown =
            is_open.then(|| {
                let mut rows: Vec<AnyElement> = Vec::with_capacity(menu.items.len());
                for (item_ix, entry) in menu.items.into_iter().enumerate() {
                    match entry {
                        AppMenuItem::Separator => {
                            rows.push(crate::ui::menu::separator(theme).into_any_element());
                        }
                        AppMenuItem::Action { label, shortcut_id, target } => {
                            let bt = target();
                            let cmd_state = registry.evaluate(&bt, host, cx);
                            let shortcut =
                                shortcut_id.and_then(|id| keymap::keys_on(plat.capabilities().shortcut_os, id, config).into_iter().next());
                            let on = theme.on_accent;
                            let on_act = on_action.clone();
                            let display_label = cmd_state.label_override.unwrap_or_else(|| label.to_string());
                            let prefix = if cmd_state.checked { "✓ " } else { "" };
                            rows.push(
                                div()
                                    .id(("app-menu-item", ix * 100 + item_ix))
                                    .group(ROW)
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_4()
                                    .px_2()
                                    .h(px(26.))
                                    .rounded(px(R_MD))
                                    .when(cmd_state.enabled, |d| {
                                        d.cursor_pointer().text_color(theme.text).hover(|s| s.bg(theme.accent).text_color(on))
                                    })
                                    .when(!cmd_state.enabled, |d| d.text_color(theme.muted.opacity(0.45)))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(format!("{prefix}{display_label}")),
                                    )
                                    .children(shortcut.map(|k| {
                                        crate::ui::controls::shortcut(&k, theme.muted.opacity(0.75), Some((ROW, on.opacity(0.85))))
                                    }))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .when(cmd_state.enabled, |d| {
                                        d.on_click(move |_, window, cx| {
                                            on_act(MenuBarAction::CloseMenu, window, cx);
                                            on_act(MenuBarAction::Dispatch(bt.clone()), window, cx);
                                        })
                                    })
                                    .into_any_element(),
                            );
                        }
                    }
                }
                let on_out = on_action.clone();
                let card = crate::ui::menu::card(theme, SharedString::from(format!("app-menu-card-{ix}")))
                    .w(px(250.))
                    .max_h(max_h)
                    .overflow_y_scroll()
                    .track_scroll(&state.scroll)
                    .on_mouse_down_out(move |ev: &MouseDownEvent, window, cx| {
                        if f32::from(ev.position.y) < bar_bottom {
                            return;
                        }
                        on_out(MenuBarAction::CloseMenu, window, cx);
                    })
                    .children(rows);
                let scrolled = crate::ui::scrollbar::area("app-menu-scroll-bar", &state.scroll, theme, card);
                div()
                    .absolute()
                    .top(px(MENU_BAR_H - 3.))
                    .left_0()
                    .child(deferred(anchored().snap_to_window_with_margin(px(8.)).child(scrolled)).with_priority(3))
                    .into_any_element()
            });

        let on_toggle = on_action.clone();
        let on_hover = on_action.clone();
        buttons.push(
            div()
                .relative()
                .child(
                    div()
                        .id(("app-menu-btn", ix))
                        .h(px(22.))
                        .px_2()
                        .rounded(px(R_SM))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .when(is_open, |d| d.bg(theme.hover))
                        .hover(|s| s.bg(theme.hover))
                        .child(menu.name)
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_toggle(MenuBarAction::ToggleMenu(ix), window, cx);
                        })
                        .on_hover(move |hovered: &bool, window, cx| {
                            if *hovered {
                                on_hover(MenuBarAction::HoverMenu(ix), window, cx);
                            }
                        }),
                )
                .children(dropdown)
                .into_any_element(),
        );
    }

    let bar = div()
        .id("app-menu-bar")
        .flex_none()
        .h(px(MENU_BAR_H))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(2.))
        .bg(theme.bg)
        .border_b_1()
        .border_color(theme.divider)
        .text_size(px(12.5))
        .text_color(theme.text);

    let left_buttons = plat.window_buttons(true, frame_style, window, cx);
    let right_buttons = plat.window_buttons(false, frame_style, window, cx);

    let web_links = (os == Os::Web).then(|| {
        let stars = plat.github_stars_text();
        let github_label = match stars {
            Some(count) => format!("{} ★ {count}", t!("common.github")),
            None => t!("common.github").to_string(),
        };
        let mk_link = |id: &'static str, label: String, url: &'static str, cb: Box<dyn Fn(MenuBarAction, &mut Window, &mut App)>| {
            div()
                .id(id)
                .h(px(22.))
                .px_2()
                .rounded(px(R_SM))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_color(theme.muted)
                .hover(|s| s.bg(theme.hover).text_color(theme.text))
                .child(label)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| cb(MenuBarAction::OpenUrl(url), window, cx))
        };
        let on_w = on_action.clone();
        let on_g = on_action.clone();
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .child(mk_link("header-website", t!("common.website").to_string(), WEBSITE_URL, Box::new(on_w)))
            .child(mk_link("header-github", github_label, REPOSITORY_URL, Box::new(on_g)))
    });

    let draws_buttons = left_buttons.is_some() || right_buttons.is_some() || web_links.is_some();
    let bar = plat.title_bar_handlers(bar, window);
    Some(
        bar.children(left_buttons.map(|b| div().pr(px(8.)).child(b)))
            .children(buttons)
            .when(draws_buttons, |bar| bar.child(div().flex_1()))
            .children(web_links)
            .children(right_buttons)
            .into_any_element(),
    )
}
