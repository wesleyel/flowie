//! Built-in execution primitives, argument constructors, capability gating,
//! live `evaluate` state predicates, and `run` handlers.

macro_rules! page_cmd {
    ($reg:expr, $id:literal, $cap:expr, $undo:expr) => {
        $reg.register(CommandSpec {
            id: CommandId::new($id),
            capability: $cap,
            undo: $undo,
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
            page_cmd!($reg, $id, $cap, $undo);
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
