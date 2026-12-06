//! Outline structure commands: indent, move, fold, complete, mirror and similar.

use crate::command_schema::{CommandCapability, CommandCategory, CommandId, CommandUndoPolicy};
use crate::commands::{CommandOutput, CommandRegistry, CommandSpec, CommandState, PaletteRequest};

use super::eval_node_only;

pub(super) fn register(reg: &mut CommandRegistry) {
    let edit_cap = CommandCapability::TREE_MUTATING | CommandCapability::SCRIPT_SAFE;
    let _nav_cap = CommandCapability::NAVIGATION | CommandCapability::READ_ONLY | CommandCapability::SCRIPT_SAFE;
    let ui_cap = CommandCapability::UI_ONLY;

    // ------------------------------------------------------------------ outline
    page_cmd!(
        reg,
        "outline.complete",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::SingleAction,
        "menu.outline.complete",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "outline.collapse",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::None,
        "menu.outline.collapse",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "outline.expand",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::None,
        "menu.outline.expand",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "outline.expand_all",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::None,
        "menu.outline.expand_all",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "outline.expand_level",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::None,
        "menu.outline.expand_all",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "outline.move_up",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::SingleAction,
        "menu.outline.move_up",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "outline.move_down",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::SingleAction,
        "menu.outline.move_down",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "outline.delete",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::SingleAction,
        "menu.outline.delete",
        Some("Outline"),
        Some("trash-2")
    );
    page_cmd!(
        reg,
        "outline.duplicate",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::SingleAction,
        "menu.outline.duplicate",
        Some("Outline"),
        Some("plus")
    );
    page_cmd!(
        reg,
        "outline.toggle_template",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::None,
        "bullet_menu.save_template",
        Some("Outline"),
        Some("notebook-pen")
    );

    reg.register(CommandSpec {
        id: CommandId::new("outline.move_to"),
        category: CommandCategory::Outline,
        capability: edit_cap,
        undo: CommandUndoPolicy::SingleAction,
        title_key: "menu.outline.move_to",
        default_when: Some("Outline"),
        icon: Some("corner-down-right"),
        evaluate: |host, args, cx| {
            let base = eval_node_only(host, args, cx);
            let page = host.page_command_state(&CommandId::new("outline.move_to"), args, cx);
            CommandState { enabled: base.enabled && page.enabled, ..CommandState::default() }
        },
        run: |host, args, window, cx| {
            if !host.page_command_state(&CommandId::new("outline.move_to"), args, cx).enabled {
                return Ok(CommandOutput::Bool(false));
            }
            host.open_palette(PaletteRequest::Move, window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("outline.mirror"),
        category: CommandCategory::Outline,
        capability: edit_cap,
        undo: CommandUndoPolicy::SingleAction,
        title_key: "menu.outline.mirror",
        default_when: Some("Outline"),
        icon: Some("copy"),
        evaluate: |host, args, cx| {
            let base = eval_node_only(host, args, cx);
            let page = host.page_command_state(&CommandId::new("outline.mirror"), args, cx);
            CommandState { enabled: base.enabled && page.enabled, ..CommandState::default() }
        },
        run: |host, args, window, cx| {
            if !host.page_command_state(&CommandId::new("outline.mirror"), args, cx).enabled {
                return Ok(CommandOutput::Bool(false));
            }
            host.open_palette(PaletteRequest::Mirror, window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("outline.toggle_completed"),
        category: CommandCategory::Outline,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.outline.toggle_completed",
        default_when: Some("Outline"),
        icon: None,
        evaluate: |host, _, cx| CommandState {
            enabled: true,
            checked: host.active_session(cx).read(cx).hide_completed,
            label_override: None,
        },
        run: |host, _, window, cx| {
            host.toggle_completed_visibility(window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("outline.content_width"),
        category: CommandCategory::Outline,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.outline.content_width",
        default_when: Some("Outline"),
        icon: None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.cycle_content_width(window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("outline.typewriter_mode"),
        category: CommandCategory::Outline,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.outline.typewriter_mode",
        default_when: Some("Outline"),
        icon: None,
        evaluate: |host, _, cx| CommandState {
            enabled: true,
            checked: host.config().read(cx).config().typewriter_mode,
            label_override: None,
        },
        run: |host, _, window, cx| {
            host.toggle_typewriter_mode(window, cx);
            Ok(CommandOutput::Void)
        },
    });

    page_cmd!(
        reg,
        "outline.reading_mode",
        CommandCategory::Outline,
        ui_cap,
        CommandUndoPolicy::None,
        "menu.outline.reading_mode",
        Some("Outline"),
        Some("book-open")
    );
}
