//! Unified command dispatcher routing [`BindingTarget`] values across
//! built-in commands, composable macros, and the script extension seam.

use std::cell::Cell;

use gpui::{App, Window};

use crate::commands::macro_runner::{MacroRunner, MAX_DISPATCH_DEPTH};
use crate::commands::script_seam::{OutlineReadSnapshot, ScriptResult};
use crate::commands::{commands, script_engine, CommandHost, CommandOutput};
use flowie_ui::command_schema::BindingTarget;
use flowie_ui::i18n::t;

thread_local! {
    static DISPATCH_DEPTH: Cell<usize> = const { Cell::new(0) };
}

struct DepthGuard;

impl Drop for DepthGuard {
    fn drop(&mut self) {
        DISPATCH_DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
    }
}

pub struct CommandDispatcher;

impl CommandDispatcher {
    pub fn dispatch(
        target: &BindingTarget,
        host: &mut dyn CommandHost,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<CommandOutput, String> {
        let depth = DISPATCH_DEPTH.with(|d| {
            let cur = d.get();
            d.set(cur + 1);
            cur
        });
        let _guard = DepthGuard;
        if depth >= MAX_DISPATCH_DEPTH {
            return Err(format!("dispatch recursion limit ({MAX_DISPATCH_DEPTH}) exceeded"));
        }

        let registry = commands(cx);
        match target {
            BindingTarget::Command { id, args } => {
                let Some(spec) = registry.get(id) else {
                    return Err(format!("unknown command `{id}`"));
                };
                let state = (spec.evaluate)(host, args, cx);
                if !state.enabled {
                    return Ok(CommandOutput::Bool(false));
                }
                (spec.run)(host, args, window, cx)
            }
            BindingTarget::Macro(macro_spec) => MacroRunner::run(macro_spec, &registry, host, window, cx, depth),
            BindingTarget::Script(invocation) => {
                let engine = script_engine(cx);
                let zoom = host.current_zoom();
                let snapshot = host.active_session(cx).read(cx).ws.tree.pipe_snapshot(zoom);
                match engine.execute(invocation, &snapshot)? {
                    ScriptResult::Completed(out) => Ok(out),
                    ScriptResult::Disabled(_) => {
                        host.toast(t!("command.script_disabled").to_string(), cx);
                        Ok(CommandOutput::Void)
                    }
                }
            }
        }
    }
}

trait TreeSnapshotExt {
    fn pipe_snapshot(&self, zoom: flowie_core::NodeId) -> OutlineReadSnapshot;
}

impl TreeSnapshotExt for flowie_core::Tree {
    fn pipe_snapshot(&self, zoom: flowie_core::NodeId) -> OutlineReadSnapshot {
        OutlineReadSnapshot::capture(self, zoom)
    }
}
