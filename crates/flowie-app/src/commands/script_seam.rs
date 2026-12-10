//! Scripting extension seam: read-only outline snapshot contract, capability
//! gating (`SCRIPT_SAFE`), and a disabled default engine implementation.

use flowie_core::{BlockKind, NodeId, Tree, ROOT};
use serde::{Deserialize, Serialize};

use crate::commands::CommandOutput;
use flowie_ui::command_schema::{CommandCapability, ScriptInvocation};

/// Read-only outline summary exposed to sandboxed script engines.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutlineReadSnapshot {
    pub zoom: NodeId,
    pub node_count: usize,
    pub visible_roots: Vec<NodeSummary>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeSummary {
    pub id: NodeId,
    pub text: String,
    pub completed: bool,
    pub kind: BlockKind,
    pub child_count: usize,
}

impl OutlineReadSnapshot {
    pub fn capture(tree: &Tree, zoom: NodeId) -> Self {
        let root = if tree.contains(zoom) { zoom } else { ROOT };
        let visible_roots = tree
            .children(root)
            .iter()
            .filter_map(|&id| {
                let node = tree.get(id)?;
                Some(NodeSummary {
                    id,
                    text: node.text.clone(),
                    completed: node.completed,
                    kind: node.kind,
                    child_count: tree.children(id).len(),
                })
            })
            .collect();
        Self { zoom: root, node_count: tree.len(), visible_roots }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScriptResult {
    Completed(CommandOutput),
    Disabled(String),
}

pub trait ScriptEngine: 'static {
    fn is_enabled(&self) -> bool;

    fn execute(&self, invocation: &ScriptInvocation, snapshot: &OutlineReadSnapshot) -> Result<ScriptResult, String>;
}

/// Checks whether a command capability bitmask permits invocation from a script host.
pub fn is_script_allowed(capability: CommandCapability) -> bool {
    capability.contains(CommandCapability::SCRIPT_SAFE)
}

#[derive(Default)]
pub struct DisabledScriptEngine;

impl ScriptEngine for DisabledScriptEngine {
    fn is_enabled(&self) -> bool {
        false
    }

    fn execute(&self, invocation: &ScriptInvocation, _snapshot: &OutlineReadSnapshot) -> Result<ScriptResult, String> {
        Ok(ScriptResult::Disabled(format!("script `{}` skipped: scripting runtime is disabled", invocation.script_id)))
    }
}
