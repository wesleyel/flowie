//! Standalone right-click text format menu driven by `ActionId` + `ConfigStore`.

use gpui::{prelude::*, Bounds, Context, Entity, EventEmitter, FocusHandle, Pixels, Point, Render, ScrollHandle, Window};

use crate::actions::{color_target, icons, keymap, ActionId, COLORS};
use crate::command_schema::BindingTarget;
use crate::page::FormatMenuAllowsFormatting;
use crate::services::config_store::ConfigStore;
use flowie_ui::components::menu::reading::{
    MenuCursor, ReadingCell, ReadingItem, ReadingMenu, ReadingMenuDock, ReadingMenuIntent, StripCellTone,
};
use flowie_ui::i18n::{self, t};
use flowie_ui::ui::anim::EnterAnim;

#[derive(Clone, Debug)]
pub enum FormatMenuEvent {
    Run(BindingTarget),
    Close,
}

const CLIPBOARD: &[ActionId] = &[ActionId::Cut, ActionId::Copy, ActionId::CopyPlain, ActionId::Paste];

const STYLES: &[ActionId] =
    &[ActionId::Bold, ActionId::Italic, ActionId::Strikethrough, ActionId::Highlight, ActionId::InlineCode, ActionId::Math, ActionId::Link];

pub struct FormatMenu {
    config: Entity<ConfigStore>,
    pub at: Point<Pixels>,
    pub row_bounds: Option<Bounds<Pixels>>,
    pub has_selection: bool,
    pub allow_formatting: bool,
    scroll: ScrollHandle,
    focus: FocusHandle,
    cursor: MenuCursor,
    pub(crate) entrance: EnterAnim,
}

impl EventEmitter<FormatMenuEvent> for FormatMenu {}

impl FormatMenu {
    pub fn new(config: Entity<ConfigStore>, at: Point<Pixels>, has_selection: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let allow_formatting = cx.try_global::<FormatMenuAllowsFormatting>().is_none_or(|g| g.0);
        cx.set_global(FormatMenuAllowsFormatting(true));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            config,
            at,
            row_bounds: None,
            has_selection,
            allow_formatting,
            scroll: ScrollHandle::new(),
            focus,
            cursor: MenuCursor::default(),
            entrance: EnterAnim::start(cx),
        }
    }

    pub fn with_row_bounds(mut self, row_bounds: Option<Bounds<Pixels>>) -> Self {
        self.row_bounds = row_bounds;
        self
    }

    pub fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.focus, cx);
    }

    pub fn focus_handle(&self) -> gpui::FocusHandle {
        self.focus.clone()
    }

    fn on_intent(&mut self, intent: &ReadingMenuIntent<BindingTarget>, _: &mut Window, cx: &mut Context<Self>) {
        match intent {
            ReadingMenuIntent::CursorChanged(cursor) => {
                self.cursor = *cursor;
                cx.notify();
            }
            ReadingMenuIntent::Pick(target) => cx.emit(FormatMenuEvent::Run(target.clone())),
            ReadingMenuIntent::Close => cx.emit(FormatMenuEvent::Close),
        }
    }
}

impl Render for FormatMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cfg = self.config.read(cx).config();

        let dock = match self.row_bounds {
            Some(row) => ReadingMenuDock::Row { anchor_x: self.at.x, row },
            None => ReadingMenuDock::Selection(self.at),
        };
        let mut menu = ReadingMenu::new("format-menu", dock, self.cursor);
        if self.has_selection && self.allow_formatting {
            let styles = STYLES
                .iter()
                .copied()
                .enumerate()
                .map(|(i, act)| ReadingCell {
                    id: ("format-item", i).into(),
                    icon: act.icon(),
                    tone: StripCellTone::Text,
                    selected: false,
                    round: false,
                    label: act.label().into(),
                    shortcut: keymap::primary_key_for_action(act, cfg),
                    token: act.target(),
                })
                .collect();
            menu.strip("format-item", t!("menu.format.title"), styles);

            let mut colors: Vec<_> = COLORS
                .iter()
                .enumerate()
                .map(|(i, &(name, label))| {
                    let target = color_target(name);
                    ReadingCell {
                        id: ("format-color", i).into(),
                        icon: icons::color(name),
                        tone: StripCellTone::Muted,
                        selected: false,
                        round: true,
                        label: i18n::text(label).into(),
                        shortcut: keymap::primary_key_for_target(&target, cfg),
                        token: target,
                    }
                })
                .collect();
            let clear = color_target("none");
            colors.push(ReadingCell {
                id: "format-color-none".into(),
                icon: icons::color("none"),
                tone: StripCellTone::Muted,
                selected: false,
                round: true,
                label: t!("menu.format.color_none").into(),
                shortcut: keymap::primary_key_for_target(&clear, cfg),
                token: clear,
            });
            menu.strip("format-color", t!("menu.format.color_menu"), colors);
            menu.separator();
        }

        for (i, act) in CLIPBOARD.iter().copied().enumerate() {
            if self.has_selection || act == ActionId::Paste {
                menu.item(ReadingItem::new(
                    ("format-clip", i),
                    act.icon(),
                    act.label(),
                    keymap::primary_key_for_action(act, cfg),
                    act.target(),
                ));
            }
        }

        let motion = self.entrance.sample(window, cx);
        menu.with_motion(motion).paint(&self.focus, &self.scroll, window, cx, cx.listener(Self::on_intent))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{div, point, px, size, TestAppContext};

    use super::*;
    use crate::config::AppConfig;
    use flowie_ui::ui::theme::{set_active_theme, Theme};

    #[test]
    fn every_named_swatch_matches_its_markup_color() {
        let names: Vec<_> = COLORS.iter().map(|&(name, _)| name).collect();
        assert_eq!(names, flowie_core::markup::COLORS);
    }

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

    struct FormatHost(Entity<FormatMenu>);

    impl Render for FormatHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().relative().size_full().child(self.0.clone())
        }
    }

    #[gpui::test]
    fn format_menu_docks_outside_selected_row_bounds_without_covering_it(cx: &mut TestAppContext) {
        cx.update(|app| set_active_theme(Theme::light(), app));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let row_bounds = Bounds::new(point(px(100.), px(520.)), size(px(400.), px(28.)));
        let (host, vcx) = cx.add_window_view(|window, cx| {
            let menu = cx.new(|cx| FormatMenu::new(config, point(px(160.), px(534.)), true, window, cx).with_row_bounds(Some(row_bounds)));
            FormatHost(menu)
        });
        vcx.simulate_resize(size(px(800.), px(600.)));
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        let card = host.read_with(vcx, |h, cx| h.0.read(cx).scroll.bounds());
        assert!(card.bottom() <= row_bounds.top(), "format menu near bottom must flip above row ({card:?} vs {row_bounds:?})");
    }
}
