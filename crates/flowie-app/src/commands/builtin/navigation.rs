//! Navigation commands: zoom, history, jump, journal, pages and routes.

use flowie_core::ROOT;

use crate::command_schema::{CommandCapability, CommandCategory, CommandId, CommandUndoPolicy};
use crate::commands::{
    ActiveRouteKind, CommandOutput, CommandRegistry, CommandSpec, CommandState, OverlayRequest, PaletteRequest, SettingsTabId, ShellRoute,
};

pub(super) fn register(reg: &mut CommandRegistry) {
    let edit_cap = CommandCapability::TREE_MUTATING | CommandCapability::SCRIPT_SAFE;
    let nav_cap = CommandCapability::NAVIGATION | CommandCapability::READ_ONLY | CommandCapability::SCRIPT_SAFE;
    let ui_cap = CommandCapability::UI_ONLY;

    // ------------------------------------------------------------------ navigation
    reg.register(CommandSpec {
        id: CommandId::new("nav.page_back"),
        category: CommandCategory::Navigation,
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        title_key: "shortcut.page-back",
        default_when: None,
        icon: Some("chevron-left"),
        evaluate: |host, _, _| CommandState { enabled: host.can_go_back(), ..CommandState::default() },
        run: |host, _, window, cx| Ok(CommandOutput::Bool(host.go_back(window, cx))),
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.page_forward"),
        category: CommandCategory::Navigation,
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        title_key: "shortcut.page-forward",
        default_when: None,
        icon: Some("chevron-right"),
        evaluate: |host, _, _| CommandState { enabled: host.can_go_forward(), ..CommandState::default() },
        run: |host, _, window, cx| Ok(CommandOutput::Bool(host.go_forward(window, cx))),
    });

    page_cmd!(
        reg,
        "nav.zoom_in",
        CommandCategory::Navigation,
        nav_cap,
        CommandUndoPolicy::None,
        "menu.outline.zoom_in",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "nav.zoom_out",
        CommandCategory::Navigation,
        nav_cap,
        CommandUndoPolicy::None,
        "menu.outline.zoom_out",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "nav.scroll_top",
        CommandCategory::Navigation,
        nav_cap,
        CommandUndoPolicy::None,
        "menu.outline.scroll_top",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "nav.scroll_bottom",
        CommandCategory::Navigation,
        nav_cap,
        CommandUndoPolicy::None,
        "menu.outline.scroll_bottom",
        Some("Outline"),
        None
    );
    page_cmd!(reg, "nav.page_up", CommandCategory::Navigation, nav_cap, CommandUndoPolicy::None, "shortcut.page-up", Some("Outline"), None);
    page_cmd!(
        reg,
        "nav.page_down",
        CommandCategory::Navigation,
        nav_cap,
        CommandUndoPolicy::None,
        "shortcut.page-down",
        Some("Outline"),
        None
    );

    reg.register(CommandSpec {
        id: CommandId::new("nav.zoom_home"),
        category: CommandCategory::Navigation,
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.outline.home",
        default_when: None,
        icon: Some("house"),
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.navigate(ShellRoute::Node(ROOT), window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.jump"),
        category: CommandCategory::Navigation,
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.outline.jump",
        default_when: None,
        icon: Some("search"),
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.open_palette(PaletteRequest::Jump, window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.star"),
        category: CommandCategory::Navigation,
        capability: edit_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.outline.star",
        default_when: Some("Outline"),
        icon: Some("star"),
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
            let shortcut = crate::commands::keymap::hint("jump", host.config().read(cx).config());
            host.session().update(cx, |session, cx| {
                let next = !session.ws.tree.is_starred(zoom);
                session.set_starred(zoom, next, &shortcut, cx);
            });
            Ok(CommandOutput::Bool(true))
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.today"),
        category: CommandCategory::Navigation,
        capability: nav_cap | CommandCapability::TREE_MUTATING,
        undo: CommandUndoPolicy::SingleAction,
        title_key: "menu.outline.today",
        default_when: None,
        icon: Some("calendar-days"),
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.open_today_journal(window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.calendar"),
        category: CommandCategory::Navigation,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.outline.calendar",
        default_when: None,
        icon: Some("calendar"),
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.open_overlay(OverlayRequest::Calendar, window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.toggle_sidebar"),
        category: CommandCategory::Navigation,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.outline.sidebar",
        default_when: Some("Outline"),
        icon: Some("panel-left"),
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
        category: CommandCategory::Navigation,
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.file.trash",
        default_when: None,
        icon: Some("trash-2"),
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
        category: CommandCategory::App,
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.app.settings",
        default_when: None,
        icon: Some("settings"),
        evaluate: |_, _, _| CommandState::default(),
        run: |host, args, window, cx| {
            // Without a tab, reopen the one last shown.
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
        category: CommandCategory::App,
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.help.whats_new",
        default_when: None,
        icon: Some("info"),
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
