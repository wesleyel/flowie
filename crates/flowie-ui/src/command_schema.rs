//! Pure serializable schemas for commands, binding targets, macros, script seams,
//! and keybinding rules. A bottom-layer module with no crate dependencies: `config`,
//! `components`, `text`, `platform` and `commands` all build on it (see
//! `docs/dev/workspace.md`, "Module layering").

use std::collections::BTreeMap;

use flowie_core::NodeId;
use gpui::{Action, Global, NavigationDirection, Result as GpuiResult};
use serde::{Deserialize, Serialize};

/// Stable identifier of a command in `CommandRegistry` (flowie-app's `commands`).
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

/// Optional JSON arguments passed to a command invocation.
pub type CommandArgs = serde_json::Value;

/// Capability flags used for permission gating and macro/script safety checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CommandCapability(u8);

impl CommandCapability {
    pub const READ: Self = Self(1 << 0);
    pub const READ_ONLY: Self = Self::READ;
    pub const MUTATE_OUTLINE: Self = Self(1 << 1);
    pub const TREE_MUTATING: Self = Self::MUTATE_OUTLINE;
    pub const NAVIGATE: Self = Self(1 << 2);
    pub const NAVIGATION: Self = Self::NAVIGATE;
    pub const FILE_IO: Self = Self(1 << 3);
    pub const SCRIPT_SAFE: Self = Self(1 << 4);
    pub const UI_ONLY: Self = Self::empty();

    pub const fn empty() -> Self {
        Self(0)
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }
}

impl std::ops::BitOr for CommandCapability {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

/// How a command participates in Undo/Redo history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandUndoPolicy {
    /// Navigation, UI toggles, or meta prefs that do not enter the Undo stack.
    NonUndoable,
    /// Typing edits inside the active node, coalesced within the typing window.
    Typing,
    /// Structural or bulk edits committed as one transactional Undo step.
    Transactional,
}

#[allow(non_upper_case_globals)]
impl CommandUndoPolicy {
    pub const None: Self = Self::NonUndoable;
    pub const TypingCoalesced: Self = Self::Typing;
    pub const SingleAction: Self = Self::Transactional;
}

/// What happens if a step inside a [`MacroSpec`] fails or its `when`/enabled predicate is false.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MacroErrorPolicy {
    /// Roll back all tree mutations made by earlier steps in this macro.
    #[default]
    RollbackAll,
    /// Stop executing subsequent steps while keeping earlier committed changes.
    StopKeepCommitted,
    /// Record failure, continue running subsequent steps, and report failure at the end.
    Continue,
}

/// How steps of a [`MacroSpec`] are grouped on the Undo stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UndoGroupPolicy {
    /// Collapse all steps into a single Undo/Redo transaction (default).
    #[default]
    SingleStep,
    /// Each step commits its own Undo entry.
    PerStep,
}

/// One step inside a [`MacroSpec`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroStep {
    pub id: CommandId,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub args: CommandArgs,
    /// Optional variable name to bind this step's output (`$var` in later steps' `args`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind_output: Option<String>,
}

/// Composable sequence of commands executed through `commands::macro_runner` in flowie-app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub steps: Vec<MacroStep>,
    #[serde(default)]
    pub on_error: MacroErrorPolicy,
    #[serde(default)]
    pub undo_group: UndoGroupPolicy,
}

/// Future script entrypoint invocation (contract reserved, runtime disabled by default).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptInvocation {
    pub script_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entrypoint: Option<String>,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub args: serde_json::Value,
}

/// Unified target bound to shortcuts, buttons, menu items, and future automation triggers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BindingTarget {
    Command {
        id: CommandId,
        #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
        args: CommandArgs,
    },
    Macro(MacroSpec),
    Script(ScriptInvocation),
}

impl BindingTarget {
    pub fn command(id: impl Into<String>, args: CommandArgs) -> Self {
        Self::Command { id: CommandId::new(id), args }
    }

    pub fn simple(id: impl Into<String>) -> Self {
        Self::command(id, CommandArgs::Null)
    }

    pub fn simple_command_id(&self) -> Option<&str> {
        match self {
            Self::Command { id, args } if args.is_null() => Some(id.as_str()),
            _ => None,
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

    pub fn command(id: impl Into<String>, args: CommandArgs) -> Self {
        Self { target: BindingTarget::command(id, args) }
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
        let target: BindingTarget = serde_json::from_value(value)?;
        Ok(Box::new(Self { target }))
    }
}

/// Trigger for a [`KeybindingRule`]: either one or more keystrokes (chord/sequence) or a mouse side button.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TriggerChord {
    MouseNav(MouseNavButton),
    /// Space-separated keystrokes in canonical form (e.g. `"cmd-b"`, `"ctrl-k ctrl-c"`).
    Keys(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MouseNavButton {
    MouseBack,
    MouseForward,
}

impl From<NavigationDirection> for MouseNavButton {
    fn from(dir: NavigationDirection) -> Self {
        match dir {
            NavigationDirection::Back => Self::MouseBack,
            NavigationDirection::Forward => Self::MouseForward,
        }
    }
}

const CANONICAL_MODS: [&str; 5] = ["cmd", "ctrl", "alt", "shift", "fn"];

fn canonicalize_stroke(stroke: &str) -> String {
    let (mods, key) = match stroke.strip_suffix('-').filter(|m| m.is_empty() || m.ends_with('-')) {
        Some(mods) => (mods, "-"),
        None => stroke.rsplit_once('-').unwrap_or(("", stroke)),
    };
    if mods.is_empty() {
        return key.to_string();
    }
    let mut mapped: Vec<&str> = Vec::new();
    let mut extras: Vec<&str> = Vec::new();
    for raw in mods.split('-').filter(|m| !m.is_empty()) {
        let norm = match raw {
            "super" | "win" | "platform" => "cmd",
            m => m,
        };
        if CANONICAL_MODS.contains(&norm) {
            if !mapped.contains(&norm) {
                mapped.push(norm);
            }
        } else if !extras.contains(&norm) {
            extras.push(norm);
        }
    }
    let mut out: Vec<&str> = CANONICAL_MODS.into_iter().filter(|m| mapped.contains(m)).collect();
    out.extend(extras);
    out.push(key);
    out.join("-")
}

impl TriggerChord {
    pub fn parse_str(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        match trimmed {
            "mouse-back" => Some(Self::MouseNav(MouseNavButton::MouseBack)),
            "mouse-forward" => Some(Self::MouseNav(MouseNavButton::MouseForward)),
            _ => Some(Self::Keys(trimmed.split_whitespace().map(canonicalize_stroke).collect::<Vec<_>>().join(" "))),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::MouseNav(MouseNavButton::MouseBack) => "mouse-back",
            Self::MouseNav(MouseNavButton::MouseForward) => "mouse-forward",
            Self::Keys(s) => s.as_str(),
        }
    }

    pub fn is_mouse(&self) -> bool {
        matches!(self, Self::MouseNav(_))
    }
}

/// Priority layers of the focus/keymap context stack (higher wins on tie).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContextLayer {
    Shell = 0,
    Page = 1,
    PageMode = 2,
    Editor = 3,
    InlinePopup = 4,
    Modal = 5,
}

/// Declarative context expression evaluated against active keymap contexts and compiled to GPUI predicates.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WhenExpr(pub String);

impl WhenExpr {
    pub const fn new_static(expr: &'static str) -> &'static str {
        expr
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("empty when expression".into());
        }
        gpui::KeyBindingContextPredicate::parse(trimmed).map_err(|e| e.to_string())?;
        Ok(Self(trimmed.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Approximate highest priority layer referenced by this `when` clause.
    pub fn layer(&self) -> ContextLayer {
        let s = self.0.as_str();
        if s.contains("Modal") || s.contains("ShortcutRecorder") {
            ContextLayer::Modal
        } else if s.contains("InlinePopup") {
            ContextLayer::InlinePopup
        } else if s.contains("editing") || s.contains("Editor") || s.contains("TextField") {
            ContextLayer::Editor
        } else if s.contains("selecting") {
            ContextLayer::PageMode
        } else if s.contains("Page") || s.contains("Outline") {
            ContextLayer::Page
        } else {
            ContextLayer::Shell
        }
    }
}

/// A configurable keybinding rule mapping a trigger + optional context condition to a [`BindingTarget`].
/// `target: None` explicitly unbinds a lower-priority default shortcut.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeybindingRule {
    /// Optional shortcut id this rule overrides or belongs to (used by Settings UI & tutorials).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcut_id: Option<String>,
    pub chord: TriggerChord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<WhenExpr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<BindingTarget>,
}

/// Resolved context snapshot for evaluating `WhenExpr` outside GPUI's dispatch tree (e.g. mouse shortcuts).
#[derive(Debug, Clone, Default)]
pub struct ContextSnapshot {
    pub flags: Vec<&'static str>,
    pub vars: BTreeMap<&'static str, &'static str>,
}

impl ContextSnapshot {
    pub fn matches(&self, expr: Option<&WhenExpr>) -> bool {
        let Some(expr) = expr else { return true };
        eval_when_expr(expr.as_str(), self)
    }
}

fn eval_when_expr(src: &str, ctx: &ContextSnapshot) -> bool {
    let parts: Vec<&str> = src.split("||").collect();
    parts.into_iter().any(|or_branch| {
        or_branch.split("&&").all(|raw_term| {
            let mut term = raw_term.trim();
            let mut negate = false;
            while let Some(rest) = term.strip_prefix('!') {
                negate = !negate;
                term = rest.trim();
            }
            let matched = if let Some((k, v)) = term.split_once("==") {
                ctx.vars.get(k.trim()).is_some_and(|actual| *actual == v.trim())
            } else if let Some((k, v)) = term.split_once("!=") {
                ctx.vars.get(k.trim()).is_none_or(|actual| *actual != v.trim())
            } else {
                ctx.flags.contains(&term)
            };
            if negate {
                !matched
            } else {
                matched
            }
        })
    })
}

/// Live enabled/checked/label evaluation of a command or action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandState {
    pub enabled: bool,
    pub checked: bool,
    pub label_override: Option<String>,
}

impl Default for CommandState {
    fn default() -> Self {
        Self { enabled: true, checked: false, label_override: None }
    }
}

/// Identifies a Settings tab across commands, icons, routing, and the Settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsTabId {
    General,
    Editor,
    Shortcuts,
    Appearance,
    Agent,
    Sync,
    About,
}

thread_local! {
    /// The Settings tab last shown in this run (not saved between runs).
    static LAST_SETTINGS_TAB: std::cell::Cell<Option<SettingsTabId>> = const { std::cell::Cell::new(None) };
}

impl SettingsTabId {
    /// The first tab in the Settings sidebar, where Settings opens the first time.
    pub const FIRST: SettingsTabId = SettingsTabId::About;

    /// Where Settings opens when no tab is asked for: the tab last shown in this
    /// run, or [`Self::FIRST`].
    pub fn remembered() -> SettingsTabId {
        LAST_SETTINGS_TAB.with(|t| t.get()).unwrap_or(Self::FIRST)
    }

    /// Note the tab Settings is showing, for [`Self::remembered`].
    pub fn remember(self) {
        LAST_SETTINGS_TAB.with(|t| t.set(Some(self)));
    }

    pub const ALL: [SettingsTabId; 7] = [
        SettingsTabId::General,
        SettingsTabId::Editor,
        SettingsTabId::Shortcuts,
        SettingsTabId::Appearance,
        SettingsTabId::Agent,
        SettingsTabId::Sync,
        SettingsTabId::About,
    ];

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "general" => Some(Self::General),
            "editor" => Some(Self::Editor),
            "shortcuts" => Some(Self::Shortcuts),
            "appearance" => Some(Self::Appearance),
            "agent" => Some(Self::Agent),
            "sync" => Some(Self::Sync),
            "about" => Some(Self::About),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Editor => "editor",
            Self::Shortcuts => "shortcuts",
            Self::Appearance => "appearance",
            Self::Agent => "agent",
            Self::Sync => "sync",
            Self::About => "about",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayRequest {
    Calendar,
    ExportPackage,
    Templates(Option<NodeId>),
    QuickCapture,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteRequest {
    Jump,
    Commands,
    Link { editing_node: Option<NodeId> },
    Mirror,
    Move,
    LinkToBullet,
}

/// One-shot hint from the outline to the Format menu: when `false`, the next menu opens with
/// rich-text formatting disabled (the selection is inside a code span or block).
pub struct FormatMenuAllowsFormatting(pub bool);

impl Global for FormatMenuAllowsFormatting {}

#[cfg(test)]
mod tests {
    use super::SettingsTabId;

    #[test]
    fn settings_reopen_on_the_last_tab_shown() {
        // Each test runs on its own thread, so this starts with nothing remembered.
        assert_eq!(SettingsTabId::remembered(), SettingsTabId::FIRST);
        SettingsTabId::Shortcuts.remember();
        assert_eq!(SettingsTabId::remembered(), SettingsTabId::Shortcuts);
        SettingsTabId::Sync.remember();
        assert_eq!(SettingsTabId::remembered(), SettingsTabId::Sync);
    }
}
