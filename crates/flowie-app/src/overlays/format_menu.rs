//! Standalone right-click text format menu driven directly by `BindingTarget` + `ConfigStore`.

use flowie_core::markup::COLORS;
use gpui::{div, prelude::*, Context, Entity, EventEmitter, FocusHandle, MouseDownEvent, Pixels, Point, Render, ScrollHandle, Window};

use crate::command_schema::BindingTarget;
use crate::commands::builtin::wrap_target;
use crate::commands::keymap;
use crate::components::menu::{max_menu_height, place, ColorSwatch, MenuCard, MenuHeading, MenuItem, MenuSeparator};
use crate::config::ConfigStore;
use crate::i18n::{t, text};
use crate::ui::theme::ActiveTheme;

#[derive(Clone, Debug)]
pub enum FormatMenuEvent {
    Run(BindingTarget),
    Close,
}

const CLIPBOARD: &[(&str, &str, &str, &str)] = &[
    ("shortcut.cut", "scissors", "cut", "edit.cut"),
    ("shortcut.copy", "copy", "copy", "edit.copy"),
    ("shortcut.copy-plain", "pilcrow", "copy-plain", "edit.copy_plain"),
    ("shortcut.paste", "corner-down-left", "paste", "edit.paste"),
];

const STYLES: &[(&str, &str, Option<&str>, fn() -> BindingTarget)] = &[
    ("slash.bold", "bold", Some("bold"), || wrap_target("**", "**")),
    ("slash.italic", "italic", Some("italic"), || wrap_target("*", "*")),
    ("slash.strikethrough", "strikethrough", None, || wrap_target("~~", "~~")),
    ("slash.highlight", "highlighter", Some("highlight"), || wrap_target("==", "==")),
    ("slash.inline_code", "code", Some("code"), || wrap_target("`", "`")),
    ("slash.math", "sigma", Some("math"), || wrap_target("$", "$")),
    ("shortcut.link", "link", Some("link"), || BindingTarget::simple("format.link")),
];

pub struct FormatMenu {
    config: Entity<ConfigStore>,
    pub at: Point<Pixels>,
    pub has_selection: bool,
    scroll: ScrollHandle,
    focus: FocusHandle,
}

impl EventEmitter<FormatMenuEvent> for FormatMenu {}

impl FormatMenu {
    pub fn new(config: Entity<ConfigStore>, at: Point<Pixels>, has_selection: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self { config, at, has_selection, scroll: ScrollHandle::new(), focus }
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
        let chip = |id: &str| keymap::keys_for(id, cfg).into_iter().next();

        let clipboard = CLIPBOARD.iter().enumerate().filter(|(_, c)| self.has_selection || c.3 == "edit.paste").map(
            |(i, &(label, icon, key_id, cmd_id))| {
                MenuItem::new(("format-clip", i), icon, text(label))
                    .shortcut(chip(key_id))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(FormatMenuEvent::Run(BindingTarget::simple(cmd_id)))))
            },
        );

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

        if self.has_selection {
            let styles = STYLES.iter().enumerate().map(|(i, &(label, icon, key_id, make_target))| {
                MenuItem::new(("format-item", i), icon, text(label))
                    .shortcut(key_id.and_then(chip))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(FormatMenuEvent::Run(make_target()))))
            });
            let swatches = COLORS.iter().enumerate().map(|(i, &name)| {
                let open = format!("{{{name}}}");
                ColorSwatch::new(("format-color", i), theme.colors.palette()[i]).on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(FormatMenuEvent::Run(wrap_target(&open, "{/}")));
                }))
            });
            c = c
                .child(MenuSeparator::new())
                .children(styles)
                .child(MenuSeparator::new())
                .child(MenuHeading::new(t!("format_menu.color")))
                .child(div().flex().justify_between().px_1().py_1().children(swatches));
        }

        place(self.at, c)
    }
}
