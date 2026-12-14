//! Objectified command architecture: metadata, capability gating, live state evaluation,
//! macro orchestration, keybindings, script seam, and unified dispatch.

pub mod builtin;
pub mod catalog;
pub mod dispatcher;
pub mod macro_runner;
pub mod script_seam;
pub mod tutorial;

use std::collections::HashMap;
use std::rc::Rc;

use flowie_core::{Caret, NodeId};
use gpui::{App, Entity, Global, Menu, Window};
use serde::{Deserialize, Serialize};

use crate::actions::keymap::{KeymapEngine, NativeMenuSignature};
pub use crate::command_schema::{BindingTarget, CommandArgs, CommandCapability, CommandId, CommandUndoPolicy, ContextSnapshot};
use crate::command_schema::{CommandState, SettingsTabId};
pub use crate::commands::dispatcher::CommandDispatcher;
pub(crate) use crate::page::{OverlayRequest, PaletteRequest};
use crate::services::config_store::ConfigStore;
use crate::services::file_service::FileService;
use crate::services::session::DocumentSession;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CommandOutput {
    Void,
    Bool(bool),
    Text(String),
    Node(NodeId),
    Json(serde_json::Value),
}

impl CommandOutput {
    pub fn as_json_value(&self) -> serde_json::Value {
        match self {
            Self::Void => serde_json::Value::Null,
            Self::Bool(b) => serde_json::Value::Bool(*b),
            Self::Text(s) => serde_json::Value::String(s.clone()),
            Self::Node(id) => serde_json::Value::String(id.to_string()),
            Self::Json(v) => v.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveRouteKind {
    Node,
    Trash,
    WhatsNew,
    Settings,
}

impl ActiveRouteKind {
    pub fn is_outline(self) -> bool {
        matches!(self, Self::Node | Self::WhatsNew)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellRoute {
    Node(NodeId),
    Trash,
    WhatsNew,
    Settings(SettingsTabId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportKind {
    Opml,
    Markdown,
    Text,
}

/// Abstract host passed to command `evaluate` and `run` callbacks so commands
/// remain decoupled from concrete `Page` / `AppShell` structs.
pub trait CommandHost {
    fn route_kind(&self) -> ActiveRouteKind;
    fn current_zoom(&self) -> NodeId;
    fn current_caret(&self, cx: &App) -> Option<Caret>;
    fn editing_node(&self, cx: &App) -> Option<NodeId>;
    fn context_snapshot(&self, window: &Window, cx: &App) -> ContextSnapshot;
    fn can_go_back(&self) -> bool;
    fn can_go_forward(&self) -> bool;

    fn page_command_state(&self, id: &CommandId, args: &CommandArgs, cx: &App) -> CommandState;
    fn run_page_command(&mut self, id: &CommandId, args: &CommandArgs, window: &mut Window, cx: &mut App) -> Result<bool, String>;

    fn navigate(&mut self, route: ShellRoute, window: &mut Window, cx: &mut App);
    fn go_back(&mut self, window: &mut Window, cx: &mut App) -> bool;
    fn go_forward(&mut self, window: &mut Window, cx: &mut App) -> bool;
    fn open_overlay(&mut self, overlay: OverlayRequest, window: &mut Window, cx: &mut App);
    fn open_palette(&mut self, request: PaletteRequest, window: &mut Window, cx: &mut App);
    fn close_overlays_or_escape(&mut self, window: &mut Window, cx: &mut App) -> bool;
    fn trigger_import(&mut self, window: &mut Window, cx: &mut App);
    fn trigger_insert_image(&mut self, window: &mut Window, cx: &mut App);
    fn trigger_export(&mut self, kind: ExportKind, window: &mut Window, cx: &mut App);
    fn trigger_export_package(&mut self, window: &mut Window, cx: &mut App);
    fn open_tutorial(&mut self, window: &mut Window, cx: &mut App);
    fn toggle_completed_visibility(&mut self, window: &mut Window, cx: &mut App);
    fn cycle_content_width(&mut self, window: &mut Window, cx: &mut App);
    fn toggle_typewriter_mode(&mut self, window: &mut Window, cx: &mut App);
    fn save_current_search(&mut self, window: &mut Window, cx: &mut App);
    fn open_today_journal(&mut self, window: &mut Window, cx: &mut App);
    fn toast(&mut self, msg: String, cx: &mut App);
    fn check_for_updates(&mut self, window: &mut Window, cx: &mut App);
    fn open_url(&self, url: &str, cx: &mut App);
    fn quit(&mut self, window: &mut Window, cx: &mut App);

    fn session(&self) -> &Entity<DocumentSession>;
    fn active_session(&self, _cx: &App) -> Entity<DocumentSession> {
        self.session().clone()
    }
    fn config(&self) -> &Entity<ConfigStore>;
    fn file_service(&self) -> &Entity<FileService>;
}

/// Definition of a built-in executable command primitive (Layer 1).
#[derive(Clone)]
pub struct CommandSpec {
    pub id: CommandId,
    pub capability: CommandCapability,
    pub undo: CommandUndoPolicy,
    pub evaluate: fn(&dyn CommandHost, &CommandArgs, &App) -> CommandState,
    pub run: fn(&mut dyn CommandHost, &CommandArgs, &mut Window, &mut App) -> Result<CommandOutput, String>,
}

/// Central catalog of commands registered at startup.
#[derive(Clone, Default)]
pub struct CommandRegistry {
    by_id: HashMap<CommandId, CommandSpec>,
    order: Vec<CommandId>,
}

impl CommandRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, spec: CommandSpec) {
        let id = spec.id.clone();
        if !self.by_id.contains_key(&id) {
            self.order.push(id.clone());
        }
        self.by_id.insert(id, spec);
    }

    pub fn get(&self, id: &CommandId) -> Option<&CommandSpec> {
        self.by_id.get(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &CommandSpec> {
        self.order.iter().filter_map(|id| self.by_id.get(id))
    }

    pub fn evaluate(&self, target: &BindingTarget, host: &dyn CommandHost, cx: &App) -> CommandState {
        match target {
            BindingTarget::Command { id, args } => match self.by_id.get(id) {
                Some(spec) => (spec.evaluate)(host, args, cx),
                None => CommandState { enabled: false, checked: false, label_override: None },
            },
            BindingTarget::Macro(macro_spec) => CommandState {
                enabled: macro_spec
                    .steps
                    .iter()
                    .all(|step| self.by_id.get(&step.id).is_some_and(|spec| (spec.evaluate)(host, &step.args, cx).enabled)),
                checked: false,
                label_override: macro_spec.name.clone(),
            },
            BindingTarget::Script(script) => {
                let engine = script_engine(cx);
                CommandState { enabled: engine.is_enabled(), checked: false, label_override: Some(script.script_id.clone()) }
            }
        }
    }
}

#[derive(Clone)]
pub struct GlobalCommands(pub Rc<CommandRegistry>);

impl Global for GlobalCommands {}

#[derive(Clone)]
pub struct GlobalScriptEngine(pub Rc<dyn script_seam::ScriptEngine>);

impl Global for GlobalScriptEngine {}

pub fn install_commands(registry: CommandRegistry, cx: &mut App) {
    cx.set_global(GlobalCommands(Rc::new(registry)));
    cx.set_global(GlobalScriptEngine(Rc::new(script_seam::DisabledScriptEngine)));
}

pub fn commands(cx: &App) -> Rc<CommandRegistry> {
    cx.global::<GlobalCommands>().0.clone()
}

pub fn script_engine(cx: &App) -> Rc<dyn script_seam::ScriptEngine> {
    cx.global::<GlobalScriptEngine>().0.clone()
}

pub fn build_native_menus(
    host_platform: &dyn flowie_ui::platform::PlatformHost,
    registry: &CommandRegistry,
    cmd_host: Option<&dyn CommandHost>,
    cx: &App,
) -> (Vec<Menu>, NativeMenuSignature) {
    KeymapEngine::build_native_menus_with(host_platform.capabilities().os, |bt| {
        cmd_host.map(|h| registry.evaluate(bt, h, cx)).unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::builtin::register_builtins;

    #[test]
    fn builtin_commands_cover_all_action_targets() {
        let mut reg = CommandRegistry::new();
        register_builtins(&mut reg);
        for spec in crate::actions::actions::ACTIONS {
            if let BindingTarget::Command { ref id, .. } = (spec.target)() {
                assert!(reg.get(id).is_some(), "{:?} targets unregistered command `{id}`", spec.id);
            }
        }
    }
}
