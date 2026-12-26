//! Pure GPUI command dispatch action and UI-facing binding target (`CommandId`,
//! `BindingTarget`, `DispatchTarget`). App-only command, macro, script, keybinding,
//! context-expression, and settings-tab schemas live in `flowie-app`.

use gpui::{Action, Result as GpuiResult};
use serde::{Deserialize, Serialize};

/// Stable identifier of a command in the host's command registry.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CommandId(pub String);

impl CommandId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for CommandId {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl std::fmt::Display for CommandId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// UI-facing target carried by [`DispatchTarget`] actions across GPUI keybindings,
/// menus, and widget handlers.
///
/// Built-in UI widgets (`TextField`, `SelectableText`, window chrome) match on
/// [`BindingTarget::Command`]; non-command app targets (macros, scripts) travel
/// opaquely via [`BindingTarget::Custom`] and are decoded in `flowie-app`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingTarget {
    Command { id: CommandId, args: serde_json::Value },
    Custom(serde_json::Value),
}

impl BindingTarget {
    pub fn command(id: impl Into<String>, args: serde_json::Value) -> Self {
        Self::Command { id: CommandId::new(id), args }
    }

    pub fn simple(id: impl Into<String>) -> Self {
        Self::command(id, serde_json::Value::Null)
    }

    pub fn command_id(&self) -> Option<&CommandId> {
        match self {
            Self::Command { id, .. } => Some(id),
            Self::Custom(_) => None,
        }
    }

    pub fn simple_command_id(&self) -> Option<&str> {
        match self {
            Self::Command { id, args } if args.is_null() => Some(id.as_str()),
            _ => None,
        }
    }

    fn from_json_value(value: serde_json::Value) -> Result<Self, serde_json::Error> {
        if value.get("kind").and_then(|k| k.as_str()) == Some("command") {
            #[derive(Deserialize)]
            struct CmdPayload {
                id: CommandId,
                #[serde(default)]
                args: serde_json::Value,
            }
            let payload: CmdPayload = serde_json::from_value(value)?;
            Ok(Self::Command { id: payload.id, args: payload.args })
        } else {
            Ok(Self::Custom(value))
        }
    }
}

/// Single GPUI Action wrapping any [`BindingTarget`] so menus, keybindings, and buttons
/// dispatch through one unified pipeline instead of 100+ zero-sized action structs.
#[derive(Clone, PartialEq, Eq)]
pub struct DispatchTarget {
    pub target: BindingTarget,
}

impl DispatchTarget {
    pub fn new(target: BindingTarget) -> Self {
        Self { target }
    }

    pub fn simple(id: impl Into<String>) -> Self {
        Self { target: BindingTarget::simple(id) }
    }

    pub fn command(id: impl Into<String>, args: serde_json::Value) -> Self {
        Self { target: BindingTarget::command(id, args) }
    }

    pub fn custom(value: serde_json::Value) -> Self {
        Self { target: BindingTarget::Custom(value) }
    }
}

impl Action for DispatchTarget {
    fn boxed_clone(&self) -> Box<dyn Action> {
        Box::new(self.clone())
    }

    fn partial_eq(&self, action: &dyn Action) -> bool {
        action.as_any().downcast_ref::<Self>().is_some_and(|other| self == other)
    }

    fn name(&self) -> &'static str {
        "flowie::DispatchTarget"
    }

    fn name_for_type() -> &'static str {
        "flowie::DispatchTarget"
    }

    fn build(value: serde_json::Value) -> GpuiResult<Box<dyn Action>> {
        let target = BindingTarget::from_json_value(value)?;
        Ok(Box::new(Self { target }))
    }
}
