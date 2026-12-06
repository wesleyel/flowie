//! Editing commands: caret movement, typing edits, clipboard, undo and redo.

use crate::command_schema::{CommandCapability, CommandCategory, CommandId, CommandUndoPolicy};
use crate::commands::{CommandOutput, CommandRegistry, CommandSpec, CommandState};

pub(super) fn register(reg: &mut CommandRegistry) {
    let edit_cap = CommandCapability::TREE_MUTATING | CommandCapability::SCRIPT_SAFE;
    let _nav_cap = CommandCapability::NAVIGATION | CommandCapability::READ_ONLY | CommandCapability::SCRIPT_SAFE;
    let _ui_cap = CommandCapability::UI_ONLY;

    // ------------------------------------------------------------------ editing
    page_edit_cmds!(
        reg,
        edit_cap,
        CommandUndoPolicy::TypingCoalesced,
        [
            "edit.newline",
            "edit.line_break",
            "edit.note",
            "edit.indent",
            "edit.outdent",
            "edit.backspace",
            "edit.delete",
            "edit.delete_word",
            "edit.kill_line",
            "edit.yank",
            "edit.cut",
            "edit.paste",
        ]
    );

    page_edit_cmds!(
        reg,
        CommandCapability::READ_ONLY,
        CommandUndoPolicy::None,
        [
            "edit.left",
            "edit.right",
            "edit.up",
            "edit.down",
            "edit.word_left",
            "edit.word_right",
            "edit.select_left",
            "edit.select_right",
            "edit.select_word_left",
            "edit.select_word_right",
            "edit.select_up",
            "edit.select_down",
            "edit.select_page_up",
            "edit.select_page_down",
            "edit.home",
            "edit.end",
            "edit.select_home",
            "edit.select_end",
            "edit.select_all",
            "edit.copy",
            "edit.copy_plain",
        ]
    );

    reg.register(CommandSpec {
        id: CommandId::new("edit.undo"),
        category: CommandCategory::Editing,
        capability: CommandCapability::TREE_MUTATING,
        undo: CommandUndoPolicy::None,
        title_key: "menu.edit.undo",
        default_when: Some("Outline"),
        icon: Some("undo-2"),
        evaluate: |host, args, cx| CommandState {
            enabled: host.route_kind().is_outline()
                && host.page_command_state(&CommandId::new("edit.undo"), args, cx).enabled
                && host.active_session(cx).read(cx).ws.history.can_undo(),
            ..CommandState::default()
        },
        run: |host, args, window, cx| {
            if !host.page_command_state(&CommandId::new("edit.undo"), args, cx).enabled {
                return Ok(CommandOutput::Bool(false));
            }
            let handled = host.run_page_command(&CommandId::new("edit.undo"), args, window, cx)?;
            if !handled {
                let changed = host.active_session(cx).update(cx, |s, cx| s.undo(cx)).is_some();
                return Ok(CommandOutput::Bool(changed));
            }
            Ok(CommandOutput::Bool(true))
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("edit.redo"),
        category: CommandCategory::Editing,
        capability: CommandCapability::TREE_MUTATING,
        undo: CommandUndoPolicy::None,
        title_key: "menu.edit.redo",
        default_when: Some("Outline"),
        icon: Some("redo-2"),
        evaluate: |host, args, cx| CommandState {
            enabled: host.route_kind().is_outline()
                && host.page_command_state(&CommandId::new("edit.redo"), args, cx).enabled
                && host.active_session(cx).read(cx).ws.history.can_redo(),
            ..CommandState::default()
        },
        run: |host, args, window, cx| {
            if !host.page_command_state(&CommandId::new("edit.redo"), args, cx).enabled {
                return Ok(CommandOutput::Bool(false));
            }
            let handled = host.run_page_command(&CommandId::new("edit.redo"), args, window, cx)?;
            if !handled {
                let changed = host.active_session(cx).update(cx, |s, cx| s.redo(cx)).is_some();
                return Ok(CommandOutput::Bool(changed));
            }
            Ok(CommandOutput::Bool(true))
        },
    });
}
