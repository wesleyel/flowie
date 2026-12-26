//! Outline structure commands: indent, move, fold, complete, mirror and similar.

use crate::command_schema::{CommandCapability, CommandId, CommandUndoPolicy};
use crate::commands::{CommandOutput, CommandRegistry, CommandSpec, CommandState, OverlayRequest, PaletteRequest};

use super::eval_node_only;

pub(super) fn register(reg: &mut CommandRegistry) {
    let edit_cap = CommandCapability::TREE_MUTATING | CommandCapability::SCRIPT_SAFE;
    let ui_cap = CommandCapability::UI_ONLY;

    page_cmd!(reg, "outline.complete", edit_cap, CommandUndoPolicy::SingleAction);
    page_cmd!(reg, "outline.collapse", edit_cap, CommandUndoPolicy::None);
    page_cmd!(reg, "outline.expand", edit_cap, CommandUndoPolicy::None);
    page_cmd!(reg, "outline.expand_all", edit_cap, CommandUndoPolicy::None);
    page_cmd!(reg, "outline.expand_level", edit_cap, CommandUndoPolicy::None);
    page_cmd!(reg, "outline.expand_one_level", edit_cap, CommandUndoPolicy::None);
    page_cmd!(reg, "outline.collapse_one_level", edit_cap, CommandUndoPolicy::None);
    page_cmd!(reg, "outline.move_up", edit_cap, CommandUndoPolicy::SingleAction);
    page_cmd!(reg, "outline.move_down", edit_cap, CommandUndoPolicy::SingleAction);
    page_cmd!(reg, "outline.delete", edit_cap, CommandUndoPolicy::SingleAction);
    page_cmd!(reg, "outline.duplicate", edit_cap, CommandUndoPolicy::SingleAction);
    page_cmd!(reg, "outline.toggle_template", edit_cap, CommandUndoPolicy::None);

    reg.register(CommandSpec {
        id: CommandId::new("outline.manage_templates"),
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.open_overlay(OverlayRequest::Templates(None), window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("outline.move_to"),
        capability: edit_cap,
        undo: CommandUndoPolicy::SingleAction,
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
        capability: edit_cap,
        undo: CommandUndoPolicy::SingleAction,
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
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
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
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.cycle_content_width(window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("outline.typewriter_mode"),
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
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

    page_cmd!(reg, "outline.reading_mode", ui_cap, CommandUndoPolicy::None);
}
