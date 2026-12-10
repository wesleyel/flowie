//! In-window menu bar for Windows, Linux, and Web (`platform::capabilities().menu_bar_in_window`).
//! Evaluates command `enabled` and `checked` state dynamically from `CommandRegistry` via `CommandHost`.

use gpui::{anchored, deferred, div, prelude::*, px, AnyElement, App, MouseButton, MouseDownEvent, ScrollHandle, SharedString, Window};

use flowie_commands::keymap::{self, AppMenuItem};
use flowie_commands::{commands, CommandHost};
use flowie_ui::components::controls::Shortcut;
use flowie_ui::components::menu::{MenuCard, MenuSeparator};
use flowie_ui::config::AppConfig;
use flowie_ui::i18n::t;
use flowie_ui::platform::{self, Os, WindowFrameStyle};
use flowie_ui::ui::styled::h_flex;
use flowie_ui::ui::theme::Theme;

const WEBSITE_URL: &str = "https://flowie.org/";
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
    Dispatch(flowie_ui::command_schema::BindingTarget),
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
    let frame_style = WindowFrameStyle {
        dark: theme.dark,
        bg: theme.colors.bg,
        border: theme.colors.border,
        divider: theme.colors.divider,
        text: theme.colors.text,
    };

    let mut buttons: Vec<AnyElement> = Vec::with_capacity(menus.len());
    for (ix, menu) in menus.into_iter().enumerate() {
        let is_open = state.open == Some(ix);
        let dropdown = is_open.then(|| {
            #[allow(clippy::too_many_arguments)]
            fn push_menu_rows(
                entries: Vec<AppMenuItem>,
                ix: usize,
                item_seq: &mut usize,
                rows: &mut Vec<AnyElement>,
                theme: Theme,
                config: &AppConfig,
                plat: &dyn flowie_ui::platform::PlatformHost,
                registry: &flowie_commands::CommandRegistry,
                host: &dyn CommandHost,
                cx: &App,
                on_action: &(impl Fn(MenuBarAction, &mut Window, &mut App) + Clone + 'static),
            ) {
                for entry in entries {
                    match entry {
                        AppMenuItem::Separator => {
                            rows.push(MenuSeparator::new().into_any_element());
                        }
                        AppMenuItem::Submenu { label, items, .. } => {
                            rows.push(MenuSeparator::new().into_any_element());
                            rows.push(
                                div()
                                    .flex_none()
                                    .px_2()
                                    .pt_1()
                                    .pb(px(2.))
                                    .text_size(theme.font_size.xs)
                                    .text_color(theme.colors.muted)
                                    .child(label)
                                    .into_any_element(),
                            );
                            push_menu_rows(items, ix, item_seq, rows, theme, config, plat, registry, host, cx, on_action);
                        }
                        AppMenuItem::Action(act) => {
                            let item_ix = *item_seq;
                            *item_seq += 1;
                            let bt = act.target();
                            let cmd_state = registry.evaluate(&bt, host, cx);
                            let shortcut = keymap::primary_key_for_action_on(plat.capabilities().shortcut_os, act, config);
                            let on = theme.colors.on_accent;
                            let on_act = on_action.clone();
                            let display_label = cmd_state.label_override.unwrap_or_else(|| act.menu_label().to_string());
                            let prefix = if cmd_state.checked { "✓ " } else { "" };
                            rows.push(
                                div()
                                    .id(("app-menu-item", ix * 1000 + item_ix))
                                    .group(ROW)
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_4()
                                    .px_2()
                                    .h(px(26.))
                                    .rounded(theme.radius.md)
                                    .when(cmd_state.enabled, |d| {
                                        d.cursor_pointer().text_color(theme.colors.text).hover(|s| s.bg(theme.colors.accent).text_color(on))
                                    })
                                    .when(!cmd_state.enabled, |d| d.text_color(theme.colors.muted.opacity(0.45)))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(format!("{prefix}{display_label}")),
                                    )
                                    .when_some(shortcut, |d, k| {
                                        d.child(Shortcut::new(k, theme.colors.muted.opacity(0.75)).hover_in(ROW, on.opacity(0.85)))
                                    })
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
            }

            let mut rows: Vec<AnyElement> = Vec::with_capacity(menu.items.len());
            let mut item_seq = 0usize;
            push_menu_rows(menu.items, ix, &mut item_seq, &mut rows, theme, config, plat.as_ref(), &registry, host, cx, &on_action);
            let on_out = on_action.clone();
            let card = MenuCard::new(SharedString::from(format!("app-menu-card-{ix}")))
                .w(px(250.))
                .scrollable("app-menu-scroll-bar", &state.scroll, max_h)
                .on_mouse_down_out(move |ev: &MouseDownEvent, window, cx| {
                    if f32::from(ev.position.y) < bar_bottom {
                        return;
                    }
                    on_out(MenuBarAction::CloseMenu, window, cx);
                })
                .children(rows);
            div()
                .absolute()
                .top(px(MENU_BAR_H - 3.))
                .left_0()
                .child(deferred(anchored().snap_to_window_with_margin(px(8.)).child(card)).with_priority(3))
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
                        .rounded(theme.radius.sm)
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .when(is_open, |d| d.bg(theme.colors.hover))
                        .hover(|s| s.bg(theme.colors.hover))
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
                .when_some(dropdown, |d, menu| d.child(menu))
                .into_any_element(),
        );
    }

    let bar = h_flex()
        .id("app-menu-bar")
        .flex_none()
        .h(px(MENU_BAR_H))
        .px(px(10.))
        .gap(px(2.))
        .bg(theme.colors.bg)
        .border_b_1()
        .border_color(theme.colors.divider)
        .text_size(theme.font_size.sub)
        .text_color(theme.colors.text);

    let left_buttons = plat.window_buttons(true, frame_style, window, cx);
    let right_buttons = plat.window_buttons(false, frame_style, window, cx);

    let web_links =
        (os == Os::Web).then(|| {
            let stars = plat.github_stars_text();
            let github_label = match stars {
                Some(count) => format!("{} ★ {count}", t!("common.github")),
                None => t!("common.github").to_string(),
            };
            let mk_link = |id: &'static str, label: String, url: &'static str, cb: Box<dyn Fn(MenuBarAction, &mut Window, &mut App)>| {
                h_flex()
                    .id(id)
                    .h(px(22.))
                    .px_2()
                    .rounded(theme.radius.sm)
                    .cursor_pointer()
                    .text_color(theme.colors.muted)
                    .hover(|s| s.bg(theme.colors.hover).text_color(theme.colors.text))
                    .child(label)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, cx| cb(MenuBarAction::OpenUrl(url), window, cx))
            };
            let on_w = on_action.clone();
            let on_g = on_action.clone();
            h_flex()
                .gap(px(2.))
                .child(mk_link("header-website", t!("common.website").to_string(), WEBSITE_URL, Box::new(on_w)))
                .child(mk_link("header-github", github_label, flowie_ui::platform::REPOSITORY_URL, Box::new(on_g)))
        });

    let draws_buttons = left_buttons.is_some() || right_buttons.is_some() || web_links.is_some();
    let bar = plat.title_bar_handlers(bar, window);
    Some(
        bar.when_some(left_buttons, |b, btns| b.child(div().pr(px(8.)).child(btns)))
            .children(buttons)
            .when(draws_buttons, |bar| bar.child(div().flex_1()))
            .when_some(web_links, |b, links| b.child(links))
            .when_some(right_buttons, |b, btns| b.child(btns))
            .into_any_element(),
    )
}
