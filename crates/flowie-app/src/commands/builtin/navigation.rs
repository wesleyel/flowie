//! Navigation commands: zoom, history, jump, journal, pages and routes.

use flowie_core::ROOT;

use crate::commands::{
    ActiveRouteKind, CommandOutput, CommandRegistry, CommandSpec, CommandState, OverlayRequest, PaletteRequest, SettingsTabId, ShellRoute,
};
use flowie_ui::command_schema::{CommandCapability, CommandId, CommandUndoPolicy};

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
    page_cmd!(reg, "nav.scroll_top", nav_cap, CommandUndoPolicy::None);
    page_cmd!(reg, "nav.scroll_bottom", nav_cap, CommandUndoPolicy::None);
    page_cmd!(reg, "nav.page_up", nav_cap, CommandUndoPolicy::None);
    page_cmd!(reg, "nav.page_down", nav_cap, CommandUndoPolicy::None);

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
        evaluate: |host, _, cx| CommandState {
            enabled: host.route_kind() == ActiveRouteKind::Node,
            checked: host.config().read(cx).config().sidebar_open,
            label_override: None,
        },
        run: |host, _, _, cx| {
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
