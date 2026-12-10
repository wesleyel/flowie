//! Standalone right-click text format menu driven by `ActionId` + `ConfigStore`.

use flowie_core::markup::COLORS;
use gpui::{div, prelude::*, Context, Entity, EventEmitter, FocusHandle, MouseDownEvent, Pixels, Point, Render, ScrollHandle, Window};

use flowie_commands::builtin::color_target;
use flowie_commands::{icons, keymap, ActionId};
use flowie_ui::command_schema::BindingTarget;
use flowie_ui::components::menu::{max_menu_height, place, ColorSwatch, MenuCard, MenuCell, MenuHeading, MenuItem, MenuSeparator};
use flowie_ui::components::VisualIconSlot;
use flowie_ui::config::ConfigStore;
use flowie_ui::i18n::t;
use flowie_ui::ui::icons::SM;
use flowie_ui::ui::theme::ActiveTheme;

#[derive(Clone, Debug)]
pub enum FormatMenuEvent {
    Run(BindingTarget),
    Close,
}

const CLIPBOARD: &[ActionId] = &[ActionId::Cut, ActionId::Copy, ActionId::CopyPlain, ActionId::Paste];

const STYLES: &[ActionId] =
    &[ActionId::Bold, ActionId::Italic, ActionId::Strikethrough, ActionId::Highlight, ActionId::InlineCode, ActionId::Math, ActionId::Link];

use flowie_ui::command_schema::FormatMenuAllowsFormatting;

pub struct FormatMenu {
    config: Entity<ConfigStore>,
    pub at: Point<Pixels>,
    pub has_selection: bool,
    pub allow_formatting: bool,
    scroll: ScrollHandle,
    focus: FocusHandle,
}

impl EventEmitter<FormatMenuEvent> for FormatMenu {}

impl FormatMenu {
    pub fn new(config: Entity<ConfigStore>, at: Point<Pixels>, has_selection: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let allow_formatting = cx.try_global::<FormatMenuAllowsFormatting>().is_none_or(|g| g.0);
        cx.set_global(FormatMenuAllowsFormatting(true));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self { config, at, has_selection, allow_formatting, scroll: ScrollHandle::new(), focus }
    }

    pub fn with_allow_formatting(mut self, allow: bool) -> Self {
        self.allow_formatting = allow;
        self
    }

    pub fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.focus, cx);
    }

    pub fn focus_handle(&self) -> gpui::FocusHandle {
        self.focus.clone()
    }
}

impl Render for FormatMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let cfg = self.config.read(cx).config();

        let clipboard =
            CLIPBOARD.iter().copied().enumerate().filter(|(_, act)| self.has_selection || *act == ActionId::Paste).map(|(i, act)| {
                let bt = act.target();
                MenuItem::new(("format-clip", i), act.icon(), act.label())
                    .shortcut(keymap::primary_key_for_action(act, cfg))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(FormatMenuEvent::Run(bt.clone()))))
            });

        let mut c = MenuCard::new("format-menu")
            .track_focus(&self.focus)
            .scrollable("menu-bar", &self.scroll, max_menu_height(window))
            .on_mouse_down_out(cx.listener(|_, _: &MouseDownEvent, _, cx| cx.emit(FormatMenuEvent::Close)))
            .on_key_down(cx.listener(|_, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    cx.emit(FormatMenuEvent::Close);
                }
            }))
            .children(clipboard);

        if self.has_selection && self.allow_formatting {
            let styles = STYLES.iter().copied().enumerate().map(|(i, act)| {
                let bt = act.target();
                MenuItem::new(("format-item", i), act.icon(), act.label())
                    .shortcut(keymap::primary_key_for_action(act, cfg))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(FormatMenuEvent::Run(bt.clone()))))
            });
            let swatches = COLORS.iter().enumerate().map(|(i, &name)| {
                ColorSwatch::new(("format-color", i), theme.colors.palette()[i]).on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(FormatMenuEvent::Run(color_target(name)));
                }))
            });
            let clear_color = MenuCell::new("format-color-none", false)
                .rounded_full()
                .child(VisualIconSlot::new(icons::color("none")).size(SM).color(theme.colors.muted))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(FormatMenuEvent::Run(color_target("none")));
                }));
            c = c
                .child(MenuSeparator::new())
                .children(styles)
                .child(MenuSeparator::new())
                .child(MenuHeading::new(t!("format_menu.color")))
                .child(div().flex().justify_between().px_1().py_1().children(swatches).child(clear_color));
        }

        place(self.at, c)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, px, TestAppContext};

    use super::*;
    use flowie_ui::config::AppConfig;

    struct Root;

    impl Render for Root {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            gpui::Empty
        }
    }

    /// The menu consumes `FormatMenuAllowsFormatting(false)` and resets the one-shot flag.
    #[gpui::test]
    fn menu_consumes_the_one_shot_allow_formatting_hint(cx: &mut TestAppContext) {
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let window = cx.add_window(|_, _| Root);
        window
            .update(cx, |_, window, cx| {
                cx.set_global(FormatMenuAllowsFormatting(false));
                let code_menu = cx.new(|cx| FormatMenu::new(config.clone(), point(px(0.), px(0.)), true, window, cx));
                assert!(!code_menu.read(cx).allow_formatting);
                let default_menu = cx.new(|cx| FormatMenu::new(config.clone(), point(px(0.), px(0.)), true, window, cx));
                assert!(default_menu.read(cx).allow_formatting);
            })
            .unwrap();
    }
}
