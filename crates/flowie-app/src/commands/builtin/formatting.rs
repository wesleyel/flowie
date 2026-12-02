//! Inline and block formatting commands.

use crate::command_schema::{CommandCapability, CommandCategory, CommandId, CommandUndoPolicy};
use crate::commands::{CommandOutput, CommandRegistry, CommandSpec, CommandState, PaletteRequest};

pub(super) fn register(reg: &mut CommandRegistry) {
    let edit_cap = CommandCapability::TREE_MUTATING | CommandCapability::SCRIPT_SAFE;
    let _nav_cap = CommandCapability::NAVIGATION | CommandCapability::READ_ONLY | CommandCapability::SCRIPT_SAFE;
    let ui_cap = CommandCapability::UI_ONLY;

    // ------------------------------------------------------------------ formatting
    page_cmd!(
        reg,
        "format.wrap",
        CommandCategory::Formatting,
        edit_cap,
        CommandUndoPolicy::SingleAction,
        "menu.format.title",
        Some("editing"),
        None
    );
    page_cmd!(
        reg,
        "format.color_cycle",
        CommandCategory::Formatting,
        edit_cap,
        CommandUndoPolicy::SingleAction,
        "menu.format.color_cycle",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "format.color",
        CommandCategory::Formatting,
        edit_cap,
        CommandUndoPolicy::SingleAction,
        "menu.format.title",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "format.block_kind",
        CommandCategory::Formatting,
        edit_cap,
        CommandUndoPolicy::SingleAction,
        "menu.format.title",
        Some("Outline"),
        None
    );

    reg.register(CommandSpec {
        id: CommandId::new("format.link"),
        category: CommandCategory::Formatting,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.format.link",
        default_when: Some("editing"),
        icon: Some("link"),
        evaluate: |host, _, cx| CommandState {
            enabled: host.route_kind().is_outline() && host.editing_node(cx).is_some(),
            ..CommandState::default()
        },
        run: |host, _, window, cx| {
            let editing = host.editing_node(cx);
            if editing.is_none() {
                return Ok(CommandOutput::Bool(false));
            }
            host.open_palette(PaletteRequest::Link { editing_node: editing }, window, cx);
            Ok(CommandOutput::Bool(true))
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("format.link_to_bullet"),
        category: CommandCategory::Formatting,
        capability: edit_cap,
        undo: CommandUndoPolicy::SingleAction,
        title_key: "menu.format.link_to_bullet",
        default_when: Some("editing"),
        icon: Some("link"),
        evaluate: |host, _, cx| CommandState {
            enabled: host.route_kind().is_outline() && host.editing_node(cx).is_some(),
            ..CommandState::default()
        },
        run: |host, _, window, cx| {
            if host.editing_node(cx).is_none() {
                return Ok(CommandOutput::Bool(false));
            }
            host.open_palette(PaletteRequest::LinkToBullet, window, cx);
            Ok(CommandOutput::Bool(true))
        },
    });
}
