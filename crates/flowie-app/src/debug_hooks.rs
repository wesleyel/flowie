//! Where `flowie-debug` plugs into the shell. `flowie-app` does not depend on `flowie-debug`;
//! the `flowie-debug` binary installs these hooks at startup before calling `run_desktop()`,
//! and the shell calls them where a screenshot session needs a say.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::agent::Listener;
use flowie_doc::Workspace;
use flowie_ui::config::AppConfig;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender};
use gpui::{App, Context, Entity};
use serde_json::Value;

use crate::shell::app_shell::AppShell;

/// An opened outline the headless daemon (`flowie --headless`) runs instead of a window.
pub struct HeadlessStart {
    pub ws: Workspace,
    pub db_path: Option<PathBuf>,
    pub meta: Vec<(String, String)>,
    pub config_path: PathBuf,
    pub config: AppConfig,
    pub load_error: Option<String>,
    pub save_err_tx: UnboundedSender<Option<String>>,
    pub save_err_rx: UnboundedReceiver<Option<String>>,
    pub listener: Option<Listener>,
}

pub struct DebugHooks {
    /// `--help` text installed by the `flowie-debug` binary.
    pub cli_usage: &'static str,
    /// True while an automated screenshot session runs (headless, or driven over
    /// `FLOWIE_SHOT_SOCKET`): the window ignores its saved bounds and platform details that
    /// would differ between machines are hidden.
    pub is_shot_session: fn() -> bool,
    /// `flowie shot ARGS…` against the outline at the path.
    pub cmd_shot: fn(&[String], &Path) -> Result<(), String>,
    /// `flowie bench-ui ARGS…`.
    pub cmd_bench_ui: fn(&[String]) -> Result<(), String>,
    /// `flowie --headless`: serve the outline without a window.
    pub run_headless: fn(HeadlessStart),
    /// Before the window opens: apply the appearance a screenshot asked for.
    pub apply_appearance: fn(),
    /// An agent request that needs the whole window (a live capture), answered before the
    /// shell sees it; `None` passes it on.
    pub live_rpc: fn(&Entity<AppShell>, &str, &Value, &mut App) -> Option<Result<String, String>>,
    /// A `shot.*` request (without its prefix), run on the shell.
    pub handle_shot: fn(&mut AppShell, &str, &Value, &mut Context<AppShell>) -> Result<String, String>,
}

static HOOKS: OnceLock<DebugHooks> = OnceLock::new();

/// Installs the debug API; the first call wins.
pub fn install(hooks: DebugHooks) {
    let _ = HOOKS.set(hooks);
}

/// The installed debug API, if this build has one.
pub fn hooks() -> Option<&'static DebugHooks> {
    HOOKS.get()
}

/// True while an automated screenshot session runs.
pub fn is_shot_session() -> bool {
    hooks().is_some_and(|h| (h.is_shot_session)())
}
