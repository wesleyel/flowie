//! Inline and block formatting commands.

use crate::command_schema::{CommandCapability, CommandId, CommandUndoPolicy};
use crate::commands::{CommandOutput, CommandRegistry, CommandSpec, CommandState, PaletteRequest};

pub(super) fn register(reg: &mut CommandRegistry) {
    let edit_cap = CommandCapability::TREE_MUTATING | CommandCapability::SCRIPT_SAFE;
    let ui_cap = CommandCapability::UI_ONLY;

    page_cmd!(reg, "format.wrap", edit_cap, CommandUndoPolicy::SingleAction);
    page_cmd!(reg, "format.color_cycle", edit_cap, CommandUndoPolicy::SingleAction);
    page_cmd!(reg, "format.color", edit_cap, CommandUndoPolicy::SingleAction);
    page_cmd!(reg, "format.block_kind", edit_cap, CommandUndoPolicy::SingleAction);

    reg.register(CommandSpec {
        id: CommandId::new("format.link"),
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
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
        capability: edit_cap,
        undo: CommandUndoPolicy::SingleAction,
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
