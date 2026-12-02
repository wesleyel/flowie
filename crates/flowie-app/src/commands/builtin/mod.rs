//! Built-in commands, shared metadata specs (block kinds, colors, slash items),
//! capability gating, live `evaluate` state predicates, and execution handlers.

macro_rules! page_cmd {
    ($reg:expr, $id:literal, $cat:expr, $cap:expr, $undo:expr, $title:literal, $when:expr, $icon:expr) => {
        $reg.register(CommandSpec {
            id: CommandId::new($id),
            category: $cat,
            capability: $cap,
            undo: $undo,
            title_key: $title,
            default_when: $when,
            icon: $icon,
            evaluate: |host, args, cx| host.page_command_state(&CommandId::new($id), args, cx),
            run: |host, args, window, cx| {
                let handled = host.run_page_command(&CommandId::new($id), args, window, cx)?;
                Ok(CommandOutput::Bool(handled))
            },
        });
    };
}

macro_rules! page_edit_cmds {
    ($reg:expr, $cap:expr, $undo:expr, [$($id:literal),* $(,)?]) => {
        $(
            page_cmd!(
                $reg,
                $id,
                CommandCategory::Editing,
                $cap,
                $undo,
                "menu.edit.title",
                Some("Outline"),
                None
            );
        )*
    };
}

mod app;
mod editing;
mod formatting;
mod meta;
mod navigation;
mod outline;
mod search;

use gpui::App;

use crate::command_schema::CommandArgs;
use crate::commands::{CommandHost, CommandRegistry, CommandState};

pub use meta::*;

fn eval_node_only(host: &dyn CommandHost, _: &CommandArgs, _: &App) -> CommandState {
    CommandState { enabled: host.route_kind().is_outline(), ..CommandState::default() }
}

pub fn register_builtins(reg: &mut CommandRegistry) {
    editing::register(reg);
    formatting::register(reg);
    outline::register(reg);
    navigation::register(reg);
    search::register(reg);
    app::register(reg);
}
