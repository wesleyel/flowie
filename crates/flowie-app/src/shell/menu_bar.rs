//! Evaluate only the open menu and keep actions on the application side of the bar.

use std::rc::Rc;

use gpui::{AnyElement, App, ScrollHandle, Window};

use crate::actions::keymap::{self, AppMenuItem};
use crate::actions::ActionId;
use crate::command_schema::BindingTarget;
use crate::commands::{commands, CommandHost};
use crate::config::AppConfig;
use flowie_ui::components::menu::bar::{BarRow, MenuBar, MenuIntent, MenuTitle, WebLabels, WebLink};
use flowie_ui::i18n::t;
use flowie_ui::platform::{self, Os, WindowFrameStyle};
use flowie_ui::ui::theme::Theme;

const WEBSITE_URL: &str = "https://flowie.org/";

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
    Dispatch(BindingTarget),
    OpenUrl(&'static str),
}

// Section headings and separators are not actions and never advance a token.
fn push_menu_rows(entries: Vec<AppMenuItem>, rows: &mut Vec<BarRow>, project: &mut impl FnMut(ActionId) -> BarRow) {
    let mut divided = rows.is_empty();
    for entry in entries {
        match entry {
            AppMenuItem::Separator => {
                if !divided {
                    rows.push(BarRow::Separator);
                }
                divided = true;
            }
            AppMenuItem::Submenu { label, items, .. } => {
                if !divided {
                    rows.push(BarRow::Separator);
                }
                divided = false;
                rows.push(BarRow::Heading(label));
                push_menu_rows(items, rows, project);
            }
            AppMenuItem::Action(act) => {
                divided = false;
                rows.push(project(act));
            }
        }
    }
}

// Resolve against the snapshot that produced the click, not the menu that
// happens to be open after its close handler runs.
fn route(intent: MenuIntent, targets: &[BindingTarget], mut emit: impl FnMut(MenuBarAction)) {
    match intent {
        MenuIntent::Toggle(ix) => emit(MenuBarAction::ToggleMenu(ix)),
        MenuIntent::Hover(ix) => emit(MenuBarAction::HoverMenu(ix)),
        MenuIntent::Close => emit(MenuBarAction::CloseMenu),
        MenuIntent::Pick(token) => {
            if let Some(target) = targets.get(token) {
                emit(MenuBarAction::CloseMenu);
                emit(MenuBarAction::Dispatch(target.clone()));
            }
        }
        MenuIntent::WebLink(WebLink::Website) => emit(MenuBarAction::OpenUrl(WEBSITE_URL)),
        MenuIntent::WebLink(WebLink::Repository) => emit(MenuBarAction::OpenUrl(platform::REPOSITORY_URL)),
    }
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
    let mut targets = Vec::new();
    let titles = menus
        .into_iter()
        .enumerate()
        .map(|(ix, menu)| {
            let dropdown = (state.open == Some(ix)).then(|| {
                let mut rows = Vec::with_capacity(menu.items.len());
                push_menu_rows(menu.items, &mut rows, &mut |act| {
                    let target = act.target();
                    let cmd = registry.evaluate(&target, host, cx);
                    let token = targets.len();
                    targets.push(target);
                    BarRow::Item {
                        token,
                        label: cmd.label_override.unwrap_or_else(|| act.menu_label().to_string()),
                        icon: if act == ActionId::Complete { "square-check".into() } else { act.icon() },
                        danger: act == ActionId::DeleteBullet,
                        checked: cmd.checked,
                        disabled: !cmd.enabled,
                        shortcut: keymap::primary_key_for_action_on(plat.capabilities().shortcut_os, act, config),
                    }
                });
                rows
            });
            MenuTitle { name: menu.name, dropdown }
        })
        .collect();
    // No shared allocation on a closed bar. While open, item listeners
    // share the snapshot rather than copying every command for each row.
    let snapshot = (!targets.is_empty()).then(|| Rc::new(targets));
    let links = (os == Os::Web).then(|| WebLabels {
        website: t!("common.website"),
        repository: t!("common.github"),
        #[cfg(target_family = "wasm")]
        stars: super::web_host::stars::github_stars_text(),
        #[cfg(not(target_family = "wasm"))]
        stars: None,
    });
    let frame_style = WindowFrameStyle::from_theme(&theme);

    let bar = MenuBar {
        titles,
        links,
        scroll: &state.scroll,
        content_top: plat.content_top(window),
        left_buttons: plat.window_buttons(true, frame_style, window, cx),
        right_buttons: plat.window_buttons(false, frame_style, window, cx),
    };
    Some(bar.paint(
        theme,
        window,
        |bar| plat.title_bar_handlers(bar, window),
        move |intent, window, cx| {
            let targets = snapshot.as_deref().map(Vec::as_slice).unwrap_or_default();
            route(intent, targets, |action| on_action(action, window, cx));
        },
    ))
}

// Compile the same pure cache policy tests on desktop without a browser host.
#[cfg(all(test, not(target_family = "wasm")))]
#[path = "web_host/stars.rs"]
mod stars;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_uses_its_snapshot_after_close_and_rejects_unknown_slots() {
        let targets = [BindingTarget::simple("nav.star"), BindingTarget::simple("nav.toggle_sidebar")];
        let mut actions = Vec::new();
        route(MenuIntent::Pick(2), &targets, |a| actions.push(a));
        assert!(actions.is_empty());
        route(MenuIntent::Pick(1), &targets, |a| actions.push(a));
        assert!(matches!(actions.as_slice(), [MenuBarAction::CloseMenu, MenuBarAction::Dispatch(t)] if t == &targets[1]));
    }

    #[test]
    fn nested_section_labels_and_rules_do_not_consume_action_slots() {
        let menu = vec![
            AppMenuItem::Separator,
            AppMenuItem::Action(ActionId::Complete),
            AppMenuItem::Submenu { label: "More", label_key: "", items: vec![AppMenuItem::Action(ActionId::DeleteBullet)] },
        ];
        let mut actions = Vec::new();
        let mut rows = Vec::new();
        push_menu_rows(menu, &mut rows, &mut |act| {
            actions.push(act);
            BarRow::Item {
                token: actions.len() - 1,
                label: String::new(),
                icon: "check".into(),
                danger: false,
                checked: false,
                disabled: false,
                shortcut: None,
            }
        });
        assert!(matches!(actions.as_slice(), [ActionId::Complete, ActionId::DeleteBullet]));
        assert!(matches!(
            rows.as_slice(),
            [BarRow::Item { token: 0, .. }, BarRow::Separator, BarRow::Heading("More"), BarRow::Item { token: 1, .. }]
        ));
    }
}
