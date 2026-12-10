//! Search and saved-search commands.

use crate::commands::{CommandOutput, CommandRegistry, CommandSpec, CommandState};
use flowie_ui::command_schema::{CommandCapability, CommandId, CommandUndoPolicy};

pub(super) fn register(reg: &mut CommandRegistry) {
    let ui_cap = CommandCapability::UI_ONLY;

    page_cmd!(reg, "search.find", ui_cap, CommandUndoPolicy::None);
    page_cmd!(reg, "search.next_match", ui_cap, CommandUndoPolicy::None);
    page_cmd!(reg, "search.prev_match", ui_cap, CommandUndoPolicy::None);

    reg.register(CommandSpec {
        id: CommandId::new("search.escape"),
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, args, window, cx| {
            if host.close_overlays_or_escape(window, cx) {
                return Ok(CommandOutput::Bool(true));
            }
            let handled = host.run_page_command(&CommandId::new("search.escape"), args, window, cx)?;
            Ok(CommandOutput::Bool(handled))
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("search.save"),
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        evaluate: |host, args, cx| host.page_command_state(&CommandId::new("search.save"), args, cx),
        run: |host, _, window, cx| {
            host.save_current_search(window, cx);
            Ok(CommandOutput::Void)
        },
    });
}
