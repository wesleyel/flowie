//! Navigation commands: zoom, history, jump, journal, pages and routes.

use flowie_core::ROOT;

use crate::command_schema::{CommandCapability, CommandId, CommandUndoPolicy};
use crate::commands::{
    ActiveRouteKind, CommandOutput, CommandRegistry, CommandSpec, CommandState, OverlayRequest, PaletteRequest, SettingsTabId, ShellRoute,
};
use flowie_ui::ui::theme::{CONTENT_SIZES, DEFAULT_CONTENT_SIZE};

#[derive(Clone, Copy)]
enum OutlineTextSize {
    Increase,
    Decrease,
    Reset,
}

impl OutlineTextSize {
    fn next(self, stored: u8) -> u8 {
        let (min, max) = (*CONTENT_SIZES.start(), *CONTENT_SIZES.end());
        let current = if stored == 0 { DEFAULT_CONTENT_SIZE as u8 } else { stored.clamp(min, max) };
        match self {
            Self::Increase if current < max => current + 1,
            Self::Decrease if current > min => current - 1,
            Self::Reset => 0,
            _ => stored,
        }
    }

    fn enabled(self, stored: u8) -> bool {
        self.next(stored) != stored
    }
}

pub(super) fn register(reg: &mut CommandRegistry) {
    let edit_cap = CommandCapability::TREE_MUTATING | CommandCapability::SCRIPT_SAFE;
    let nav_cap = CommandCapability::NAVIGATION | CommandCapability::READ_ONLY | CommandCapability::SCRIPT_SAFE;
    let ui_cap = CommandCapability::UI_ONLY;

    reg.register(CommandSpec {
        id: CommandId::new("nav.page_back"),
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        evaluate: |host, _, _| CommandState { enabled: host.can_go_back(), ..CommandState::default() },
        run: |host, _, window, cx| Ok(CommandOutput::Bool(host.go_back(window, cx))),
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.page_forward"),
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        evaluate: |host, _, _| CommandState { enabled: host.can_go_forward(), ..CommandState::default() },
        run: |host, _, window, cx| Ok(CommandOutput::Bool(host.go_forward(window, cx))),
    });

    page_cmd!(reg, "nav.zoom_in", nav_cap, CommandUndoPolicy::None);
    page_cmd!(reg, "nav.zoom_out", nav_cap, CommandUndoPolicy::None);
    page_cmd!(reg, "nav.mirror_source", nav_cap, CommandUndoPolicy::None);
    page_cmd!(reg, "nav.scroll_top", nav_cap, CommandUndoPolicy::None);
    page_cmd!(reg, "nav.scroll_bottom", nav_cap, CommandUndoPolicy::None);
    page_cmd!(reg, "nav.page_up", nav_cap, CommandUndoPolicy::None);
    page_cmd!(reg, "nav.page_down", nav_cap, CommandUndoPolicy::None);

    macro_rules! outline_text_command {
        ($id:literal, $direction:ident) => {
            reg.register(CommandSpec {
                id: CommandId::new($id),
                capability: ui_cap,
                undo: CommandUndoPolicy::None,
                evaluate: |host, _, cx| CommandState {
                    enabled: host.route_kind() == ActiveRouteKind::Node
                        && OutlineTextSize::$direction.enabled(host.config().read(cx).config().fonts.content_size),
                    ..CommandState::default()
                },
                run: |host, _, _, cx| {
                    let stored = host.config().read(cx).config().fonts.content_size;
                    if host.route_kind() != ActiveRouteKind::Node || !OutlineTextSize::$direction.enabled(stored) {
                        return Ok(CommandOutput::Bool(false));
                    }
                    let next = OutlineTextSize::$direction.next(stored);
                    host.config().update(cx, |store, cx| store.update_mut(cx, |config| config.fonts.content_size = next));
                    Ok(CommandOutput::Bool(true))
                },
            });
        };
    }
    outline_text_command!("view.outline_text_increase", Increase);
    outline_text_command!("view.outline_text_decrease", Decrease);
    outline_text_command!("view.outline_text_reset", Reset);

    reg.register(CommandSpec {
        id: CommandId::new("nav.zoom_home"),
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.navigate(ShellRoute::Node(ROOT), window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.new_page"),
        capability: edit_cap,
        undo: CommandUndoPolicy::None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.open_palette(PaletteRequest::NewPage, window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.jump"),
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.open_palette(PaletteRequest::Jump, window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.star"),
        capability: edit_cap,
        undo: CommandUndoPolicy::None,
        evaluate: |host, _, cx| {
            let zoom = host.current_zoom();
            let session = host.session().read(cx);
            let starred = zoom != ROOT && session.ws.tree.is_starred(zoom);
            CommandState { enabled: host.route_kind() == ActiveRouteKind::Node && zoom != ROOT, checked: starred, label_override: None }
        },
        run: |host, _, _, cx| {
            let zoom = host.current_zoom();
            if host.route_kind() != ActiveRouteKind::Node || zoom == ROOT {
                return Ok(CommandOutput::Bool(false));
            }
            let shortcut = crate::actions::keymap::shortcut_text("jump", host.config().read(cx).config()).unwrap_or_default();
            host.session().update(cx, |session, cx| {
                let next = !session.ws.tree.is_starred(zoom);
                session.set_starred(zoom, next, &shortcut, cx);
            });
            Ok(CommandOutput::Bool(true))
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.today"),
        capability: nav_cap | CommandCapability::TREE_MUTATING,
        undo: CommandUndoPolicy::SingleAction,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.open_today_journal(window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.calendar"),
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.open_overlay(OverlayRequest::Calendar, window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.toggle_sidebar"),
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        evaluate: |host, args, cx| match host.route_kind() {
            ActiveRouteKind::Settings => host.page_command_state(&CommandId::new("nav.toggle_sidebar"), args, cx),
            ActiveRouteKind::Node | ActiveRouteKind::Trash | ActiveRouteKind::WhatsNew => {
                CommandState { enabled: true, checked: host.config().read(cx).config().sidebar_open, label_override: None }
            }
        },
        run: |host, args, window, cx| {
            if host.route_kind() == ActiveRouteKind::Settings {
                let open = host.run_page_command(&CommandId::new("nav.toggle_sidebar"), args, window, cx)?;
                return Ok(CommandOutput::Bool(open));
            }
            let open = host.config().update(cx, |store, cx| store.toggle_sidebar(cx));
            Ok(CommandOutput::Bool(open))
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.trash"),
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        evaluate: |host, _, _| CommandState { enabled: true, checked: host.route_kind() == ActiveRouteKind::Trash, label_override: None },
        run: |host, _, window, cx| {
            if host.route_kind() == ActiveRouteKind::Trash {
                host.go_back(window, cx);
            } else {
                host.navigate(ShellRoute::Trash, window, cx);
            }
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.settings"),
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, args, window, cx| {
            let tab = args.get("tab").and_then(|v| v.as_str()).and_then(SettingsTabId::parse).unwrap_or_else(SettingsTabId::remembered);
            if host.route_kind() == ActiveRouteKind::Settings && args.is_null() {
                host.go_back(window, cx);
            } else {
                host.navigate(ShellRoute::Settings(tab), window, cx);
            }
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.whats_new"),
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        evaluate: |host, _, _| CommandState {
            enabled: true,
            checked: host.route_kind() == ActiveRouteKind::WhatsNew,
            label_override: None,
        },
        run: |host, _, window, cx| {
            host.navigate(ShellRoute::WhatsNew, window, cx);
            Ok(CommandOutput::Void)
        },
    });
}

#[cfg(test)]
mod tests {
    use super::OutlineTextSize::*;

    #[test]
    fn quick_outline_text_size_preserves_the_default_sentinel_and_bounds() {
        assert_eq!(Increase.next(0), 16);
        assert_eq!(Decrease.next(0), 14);
        assert!(!Increase.enabled(30));
        assert_eq!(Decrease.next(30), 23);
        assert_eq!(Increase.next(8), 13);
        assert!(!Decrease.enabled(8));
        assert_eq!(Decrease.next(16), 15);
        assert!(!Increase.enabled(24));
        assert!(!Decrease.enabled(12));
        assert!(!Reset.enabled(0));
        assert_eq!(Reset.next(24), 0);
    }
}
