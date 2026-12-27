//! Inline and block formatting commands.

use flowie_core::BlockKind;
use gpui::App;

use crate::command_schema::{CommandCapability, CommandId, CommandUndoPolicy};
use crate::commands::{CommandHost, CommandOutput, CommandRegistry, CommandSpec, CommandState, PaletteRequest};

fn can_insert_link(host: &dyn CommandHost, cx: &App) -> bool {
    if !host.route_kind().is_outline() {
        return false;
    }
    let Some(caret) = host.current_caret(cx) else {
        return false;
    };
    if caret.in_note {
        return true;
    }
    let sess = host.active_session(cx);
    let tree = &sess.read(cx).ws.tree;
    !tree.contains(caret.node) || tree.kind(caret.node) != BlockKind::Code
}

pub(super) fn register(reg: &mut CommandRegistry) {
    let edit_cap = CommandCapability::TREE_MUTATING | CommandCapability::SCRIPT_SAFE;
    let ui_cap = CommandCapability::UI_ONLY;

    page_cmd!(reg, "format.wrap", edit_cap, CommandUndoPolicy::SingleAction);
    page_cmd!(reg, "format.color_cycle", edit_cap, CommandUndoPolicy::SingleAction);
    page_cmd!(reg, "format.color", edit_cap, CommandUndoPolicy::SingleAction);
    page_cmd!(reg, "format.block_kind", edit_cap, CommandUndoPolicy::SingleAction);

    page_cmd!(reg, "format.bar", ui_cap, CommandUndoPolicy::None);

    reg.register(CommandSpec {
        id: CommandId::new("format.link"),
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        evaluate: |host, _, cx| CommandState { enabled: can_insert_link(host, cx), ..CommandState::default() },
        run: |host, _, window, cx| {
            if !can_insert_link(host, cx) {
                return Ok(CommandOutput::Bool(false));
            }
            let editing = host.editing_node(cx);
            host.open_palette(PaletteRequest::Link { editing_node: editing }, window, cx);
            Ok(CommandOutput::Bool(true))
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("format.link_to_bullet"),
        capability: edit_cap,
        undo: CommandUndoPolicy::SingleAction,
        evaluate: |host, _, cx| CommandState { enabled: can_insert_link(host, cx), ..CommandState::default() },
        run: |host, _, window, cx| {
            if !can_insert_link(host, cx) {
                return Ok(CommandOutput::Bool(false));
            }
            host.open_palette(PaletteRequest::LinkToBullet, window, cx);
            Ok(CommandOutput::Bool(true))
        },
    });
}
