//! Search and saved-search commands.

use crate::command_schema::{CommandCapability, CommandCategory, CommandId, CommandUndoPolicy};
use crate::commands::{CommandOutput, CommandRegistry, CommandSpec, CommandState};

pub(super) fn register(reg: &mut CommandRegistry) {
    let _edit_cap = CommandCapability::TREE_MUTATING | CommandCapability::SCRIPT_SAFE;
    let _nav_cap = CommandCapability::NAVIGATION | CommandCapability::READ_ONLY | CommandCapability::SCRIPT_SAFE;
    let ui_cap = CommandCapability::UI_ONLY;

    // ------------------------------------------------------------------ search
    page_cmd!(
        reg,
        "search.find",
        CommandCategory::Search,
        ui_cap,
        CommandUndoPolicy::None,
        "menu.edit.find",
        Some("Outline"),
        Some("search")
    );
    page_cmd!(
        reg,
        "search.next_match",
        CommandCategory::Search,
        ui_cap,
        CommandUndoPolicy::None,
        "menu.edit.find_next",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "search.prev_match",
        CommandCategory::Search,
        ui_cap,
        CommandUndoPolicy::None,
        "menu.edit.find_previous",
        Some("Outline"),
        None
    );

    reg.register(CommandSpec {
        id: CommandId::new("search.escape"),
        category: CommandCategory::Search,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "shortcut.escape",
        default_when: None,
        icon: None,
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
        category: CommandCategory::Search,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.edit.save_search",
        default_when: Some("Outline"),
        icon: Some("bookmark"),
        evaluate: |host, args, cx| host.page_command_state(&CommandId::new("search.save"), args, cx),
        run: |host, _, window, cx| {
            host.save_current_search(window, cx);
            Ok(CommandOutput::Void)
        },
    });
}
