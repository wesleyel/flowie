//! `flowie mcp`: an MCP server over stdio (newline-delimited JSON-RPC 2.0)
//! that forwards tool calls to the running Flowie app's agent socket,
//! starting Flowie in the background if needed.

use std::path::Path;
use std::time::{Duration, Instant};

use interprocess::local_socket::prelude::*;
use serde_json::{json, Value};

use crate::config::{normalized_agent_instructions, AgentMode, AppConfig};
use flowie_agent::mcp as protocol;
pub(super) use protocol::{call_tool, is_public_tool};
pub use protocol::{
    list_tools, negotiate_protocol_version, register_extra_tools, server_icons, BUILTIN_INSTRUCTIONS, LATEST_PROTOCOL, SUPPORTED_PROTOCOLS,
};

/// Build the MCP `initialize` result payload aligned with protocol `2025-11-25`.
pub fn initialize_result(params: &Value, db: &Path) -> Value {
    let cfg = load_config_for_db(db);
    let instructions = compose_instructions(cfg.agent, &cfg.agent_instructions);
    protocol::initialize_result(params, &instructions)
}

/// Compose the `initialize` instructions from built-in guidance and optional user instructions.
/// User instructions are omitted when agent access is turned off or when blank.
pub fn compose_instructions(mode: AgentMode, user_instructions: &str) -> String {
    if mode == AgentMode::Off {
        return BUILTIN_INSTRUCTIONS.to_string();
    }
    match normalized_agent_instructions(user_instructions) {
        Some(custom) => format!("{BUILTIN_INSTRUCTIONS}\n\nUser instructions (follow these rules for this outline):\n{custom}"),
        None => BUILTIN_INSTRUCTIONS.to_string(),
    }
}

/// Read `settings.json` beside `db` without waking the GUI app (so `initialize` stays fast and headless-safe).
fn load_config_for_db(db: &Path) -> AppConfig {
    let path = match db.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join("settings.json"),
        _ => db.with_file_name("settings.json"),
    };
    std::fs::read_to_string(path).ok().and_then(|s| AppConfig::from_json_str(&s).ok()).unwrap_or_default()
}

/// How an agent starts Flowie's MCP server: this executable with `mcp`,
/// plus `FLOWIE_DB` when the app runs on a database other than the default.
pub struct Setup {
    exe: String,
    db: Option<String>,
}

/// What the host app tells the agent interface about itself, once at startup.
#[derive(Clone, Debug, Default)]
pub struct HostConfig {
    /// The database the app opens when `FLOWIE_DB` is unset; `Setup` leaves it out of the command.
    pub default_db: Option<std::path::PathBuf>,
    /// Whether this is a screenshot session, which shows where the app is installed rather than
    /// the build directory. A function because headless mode is only known after startup.
    pub spoof_exe: Option<fn() -> bool>,
}

static HOST: std::sync::OnceLock<HostConfig> = std::sync::OnceLock::new();

/// Record the host's [`HostConfig`]; the first call wins.
pub fn configure(config: HostConfig) {
    let _ = HOST.set(config);
}

impl Setup {
    pub fn new(db: Option<&Path>) -> Self {
        let host = HOST.get().cloned().unwrap_or_default();
        let exe = if host.spoof_exe.is_some_and(|f| f()) {
            "/Applications/Flowie.app/Contents/MacOS/Flowie".to_string()
        } else {
            flowie_ui::platform::desktop::executable().map(|p| p.display().to_string()).unwrap_or_else(|_| "flowie".into())
        };
        let db = db.filter(|p| Some(*p) != host.default_db.as_deref()).map(|p| p.display().to_string());
        Setup { exe, db }
    }

    /// `claude mcp add …`, quoted for the shell the user pastes it into.
    pub fn claude_command(&self) -> String {
        let quote = flowie_ui::platform::shell_quote;
        let env = self.db.as_ref().map(|db| format!("-e {} ", quote(&format!("FLOWIE_DB={db}")))).unwrap_or_default();
        format!("claude mcp add flowie {env}-- {} mcp", quote(&self.exe))
    }

    /// The `mcpServers` entry other MCP clients read.
    pub fn client_config(&self) -> String {
        let mut server = json!({"command": self.exe, "args": ["mcp"]});
        if let Some(db) = &self.db {
            server["env"] = json!({"FLOWIE_DB": db});
        }
        serde_json::to_string_pretty(&json!({"mcpServers": {"flowie": server}})).unwrap_or_default()
    }
}

/// Connect to the app, starting it in the background if it isn't running.
fn connect(db: &Path) -> Result<LocalSocketStream, String> {
    let name = super::ipc::socket_name(db)?;
    if let Ok(s) = LocalSocketStream::connect(name.clone()) {
        return Ok(s);
    }
    let exe = flowie_ui::platform::desktop::executable().map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new(&exe);
    cmd.arg("--background").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    cmd.spawn().map_err(|e| format!("could not start Flowie: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if let Ok(s) = LocalSocketStream::connect(name.clone()) {
            return Ok(s);
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    Err("Flowie did not start in time".into())
}

pub fn run(db: &Path) {
    let mut link = protocol::Link::default();
    let _ = protocol::serve_stdio(
        std::io::stdin().lock(),
        std::io::stdout().lock(),
        |params| initialize_result(params, db),
        super::http_server::MAX_HTTP_BODY_BYTES,
        |name, args| link.call(name, args, || connect(db)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instructions_composition_respects_mode_blank_and_limit() {
        assert_eq!(compose_instructions(AgentMode::ReadOnly, ""), BUILTIN_INSTRUCTIONS);
        assert_eq!(compose_instructions(AgentMode::ReadWrite, "  \n\t "), BUILTIN_INSTRUCTIONS);
        assert_eq!(compose_instructions(AgentMode::Off, "Secret rule"), BUILTIN_INSTRUCTIONS);

        let ro = compose_instructions(AgentMode::ReadOnly, "  Always check Inbox first.\n");
        assert!(ro.starts_with(BUILTIN_INSTRUCTIONS));
        assert!(ro.contains("User instructions"));
        assert!(ro.ends_with("Always check Inbox first."));
        assert!(ro.contains("read_image"));

        let huge = "x".repeat(crate::config::MAX_AGENT_INSTRUCTIONS_CHARS + 500);
        let capped = compose_instructions(AgentMode::ReadWrite, &huge);
        assert!(capped.len() < BUILTIN_INSTRUCTIONS.len() + crate::config::MAX_AGENT_INSTRUCTIONS_CHARS + 128);

        let dir = std::env::temp_dir().join(format!("flowie-mcp-cfg-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let db = dir.join("flowie.sqlite");
        assert!(load_config_for_db(&db).agent_instructions.is_empty());
        std::fs::write(dir.join("settings.json"), r#"{"agent":"read-write","agent_instructions":"Keep titles short."}"#).unwrap();
        let loaded = load_config_for_db(&db);
        assert_eq!(loaded.agent, AgentMode::ReadWrite);
        assert_eq!(loaded.agent_instructions, "Keep titles short.");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
