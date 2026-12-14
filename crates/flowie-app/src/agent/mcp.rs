//! `flowie mcp`: an MCP server over stdio (newline-delimited JSON-RPC 2.0)
//! that forwards tool calls to the running Flowie app's agent socket,
//! starting Flowie in the background if needed.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use image::ImageEncoder;
use interprocess::local_socket::prelude::*;
use serde_json::{json, Value};

use crate::config::{normalized_agent_instructions, AgentMode, AppConfig};

use super::image_codec::{DEFAULT_MAX_EDGE, MAX_IMAGES_PER_CALL, MAX_MAX_EDGE, MIN_MAX_EDGE};
use super::Reply;

/// Latest MCP specification version implemented by Flowie.
pub const LATEST_PROTOCOL: &str = "2025-11-25";
/// Supported MCP protocol versions, ordered newest first.
pub const SUPPORTED_PROTOCOLS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const APP_ICON_PNG: &[u8] = include_bytes!("../../../../assets/icon.png");

/// Negotiate the MCP protocol version per the lifecycle specification:
/// echo the client's requested version only when supported; otherwise return [`LATEST_PROTOCOL`].
pub fn negotiate_protocol_version(requested: Option<&str>) -> &'static str {
    requested.and_then(|v| SUPPORTED_PROTOCOLS.iter().copied().find(|&s| s == v)).unwrap_or(LATEST_PROTOCOL)
}

/// Built-in multi-size PNG icons for MCP `serverInfo.icons` (2025-11-25 / SEP-973).
pub fn server_icons() -> &'static [Value] {
    static ICONS: LazyLock<Vec<Value>> = LazyLock::new(|| build_server_icons(APP_ICON_PNG));
    &ICONS
}

fn build_server_icons(png_bytes: &[u8]) -> Vec<Value> {
    let mut icons = Vec::with_capacity(3);
    if let Ok(img) = image::load_from_memory(png_bytes) {
        for size in [48u32, 96, 128] {
            let resized = img.resize_exact(size, size, image::imageops::FilterType::Lanczos3).to_rgba8();
            let mut encoded = Vec::new();
            if image::codecs::png::PngEncoder::new(&mut encoded).write_image(&resized, size, size, image::ColorType::Rgba8.into()).is_ok() {
                icons.push(json!({
                    "src": format!("data:image/png;base64,{}", super::image_codec::base64_encode(&encoded)),
                    "mimeType": "image/png",
                    "sizes": [format!("{size}x{size}")]
                }));
            }
        }
    }
    icons
}

/// Build the MCP `initialize` result payload aligned with protocol `2025-11-25`.
pub fn initialize_result(params: &Value, db: &Path) -> Value {
    let version = negotiate_protocol_version(params.get("protocolVersion").and_then(Value::as_str));
    let cfg = load_config_for_db(db);
    let instructions = compose_instructions(cfg.agent, &cfg.agent_instructions);
    json!({
        "protocolVersion": version,
        "capabilities": {
            "tools": {"listChanged": false}
        },
        "serverInfo": {
            "name": "flowie",
            "title": "Flowie outliner",
            "version": env!("CARGO_PKG_VERSION"),
            "description": "Keyboard-first local outliner with Markdown editing, search, journal, and image attachments.",
            "websiteUrl": "https://flowie.org",
            "icons": server_icons()
        },
        "instructions": instructions
    })
}

/// Public view of the MCP tool catalog (`tools/list`).
pub fn list_tools() -> Value {
    tools()
}

/// Built-in server instructions returned on MCP `initialize`.
pub const BUILTIN_INSTRUCTIONS: &str = "\
Flowie is the user's outliner. Start with `current` to see the open page, focused/selected bullet(s), \
whether an image folder is set, and any user-configured instructions (pass `id: \"current\"` to read or \
write there). Use `read` (no id = Home; `ids` for several subtrees; `format: \"outline\"` for lossless \
round-trips), `search`, and `starred` to explore. Every bullet shows a short id like [id:3f9a1c] (any \
unique 4+ hex prefix works as `id`); link to a bullet with [label](flowie:3f9a1c). \
Images already inside the outline are marked `image` in `read`—inspect them with `read_image` (`id` or \
`ids`, works in read-only mode without an image folder). To add external images, use `attach_image` or \
`[image:…]` (requires an image folder configured in Settings → Agent, reported by `current`). \
Write with `create` (Outline MD: Markdown lists plus `[…]` tag blocks), `patch` (one atomic document \
editing many bullets), `update`, `move`, `complete`, `delete` (to Trash), and `journal`, and navigate \
the window with `open`. Each write call is one undo step for the user, so prefer a single `patch` or \
`batch` (all or nothing, one undo step) whenever a change touches more than one bullet; `read`, \
`read_image`, and `move` also accept `ids`. Writing requires Read & Write access in Flowie → Settings → Agent.";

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

static EXTRA_TOOLS: std::sync::OnceLock<fn() -> Vec<Value>> = std::sync::OnceLock::new();

/// Register additional MCP tools exposed by `flowie mcp` (used by `flowie-debug`).
pub fn register_extra_tools(f: fn() -> Vec<Value>) {
    let _ = EXTRA_TOOLS.set(f);
}

fn tools() -> Value {
    let id = json!({"type": "string", "description": "Bullet id as shown by read/search (any unique prefix of 4+ hex digits works), or \"home\" / \"current\" (the page open in Flowie) / \"today\" / a YYYY-MM-DD journal day"});
    let mut list = json!([
        {
            "name": "current",
            "description": "Report where the user currently is in Flowie: the zoomed page, any active search filter, the focused or selected bullet(s), whether an image folder is set (for attach_image and `[image:…]`), and any user instructions configured in Settings → Agent.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "search",
            "description": "Search all bullets. Words must all match; also supports \"phrases\", -exclude, #tag, @person, is:done, is:open, is:todo, is:heading, is:template, has:note, changed:7d, date:2026-11, before:YYYY-MM-DD, after:today. Returns each hit with its id and path.",
            "inputSchema": {"type": "object", "properties": {"query": {"type": "string"}, "limit": {"type": "integer", "default": 50}}, "required": ["query"]},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "read",
            "description": "Read an outline as Markdown with [id:…] after every bullet (a short id; any unique prefix of 4+ hex digits works as input). Without `id`, reads Home; pass `ids` to read several subtrees in one call. Deeper levels are summarized; read that id to expand. Image bullets are marked `image` (use `read_image` to inspect their pixels). `format: \"outline\"` emits Outline MD (`[…]` tag blocks with id, mirror, collapsed, star and image) that can be fed straight back to `create` or `patch`.",
            "inputSchema": {"type": "object", "properties": {"id": id, "ids": {"type": "array", "items": id}, "depth": {"type": "integer", "default": 3, "minimum": 1, "maximum": 20}, "format": {"type": "string", "enum": ["read", "outline"], "default": "read"}}},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "read_image",
            "description": "Read the image(s) attached to one or more image bullets (marked `image` in `read` or `search`). Pass `id` for one bullet or `ids` for up to 5 bullets. Returns MCP image content blocks (raster images downscaled and SVG images rasterized to PNG within `max_edge` px and byte limits; pass `include_source: true` to also return raw SVG XML text). Works in read-only mode and does not require an image folder.",
            "inputSchema": {"type": "object", "properties": {"id": id, "ids": {"type": "array", "items": id, "maxItems": MAX_IMAGES_PER_CALL}, "max_edge": {"type": "integer", "default": DEFAULT_MAX_EDGE, "minimum": MIN_MAX_EDGE, "maximum": MAX_MAX_EDGE, "description": "Maximum width or height in pixels; larger raster and SVG images are scaled proportionally."}, "include_source": {"type": "boolean", "default": false, "description": "When true, also include the raw UTF-8 XML source as a text block for SVG images (capped at 256 KB)."}}},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "starred",
            "description": "List the user's starred pages and saved searches.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "create",
            "description": "Insert bullets written as Outline MD: a Markdown list (nesting by 2-space indent; '- [ ] todo', '- # heading', '- > quote', notes as indented non-list lines, Flowie markup like **bold**, #tags, 2026-11-20 dates, $math$) where a bullet may end with a `[…]` tag block: `[id:q5]` names a new bullet for `$q5`, `[mirror:3f9a1c]` makes it a live mirror, plus `[star]`, `[collapsed]`, `[kind:h2]`, `[image:pic/x.png]` (read from the image folder). Anchor lines `[at:3f9a1c]` / `[after:778899]` only place their children, so one document can write in several places at once. Front matter `mode: patch` turns the document into an edit list. Place the rest under `parent` (default Home) at `index` (default end), or right after the bullet `after`. One undo step in Flowie.",
            "inputSchema": {"type": "object", "properties": {"markdown": {"type": "string"}, "parent": id, "index": {"type": "integer"}, "after": id}, "required": ["markdown"]}
        },
        {
            "name": "patch",
            "description": "Edit many bullets in one atomic step. The document starts with front matter (`---`, `outline-md: 1`, `mode: patch`, `---`) and every top-level bullet names its target with `at:`: `- [at:3f9a1c] new text` replaces the text, `- [at:3f9a1c, star, collapsed]` changes only those flags, `- [at:3f9a1c, delete]` trashes it, `- [at:3f9a1c, after:778899]` moves it, and `[mirror:…]`, `[unmirror]`, `[kind:…]`, `[done]`, `[open]` work the same way. An indented `> ` line replaces the note. Child bullets `find:` + `replace:` (with optional `all`, `field: note`) edit inside the text instead of replacing it. Every target resolves before anything changes: one bad id changes nothing. One undo step.",
            "inputSchema": {"type": "object", "properties": {"markdown": {"type": "string"}}, "required": ["markdown"]}
        },
        {
            "name": "update",
            "description": "Change a bullet's text, note, completed state, kind (bullet, paragraph, h1, h2, h3, todo, numbered, quote, code) or collapsed state. Only given fields change.",
            "inputSchema": {"type": "object", "properties": {"id": id, "text": {"type": "string"}, "note": {"type": "string"}, "completed": {"type": "boolean"}, "kind": {"type": "string"}, "collapsed": {"type": "boolean"}}, "required": ["id"]}
        },
        {
            "name": "complete",
            "description": "Mark a bullet completed (or reopen it with completed=false).",
            "inputSchema": {"type": "object", "properties": {"id": id, "completed": {"type": "boolean", "default": true}}, "required": ["id"]}
        },
        {
            "name": "move",
            "description": "Move a bullet (with its children), or every bullet in `ids` in that order, under `parent` at `index` (default end), or right after `after`.",
            "inputSchema": {"type": "object", "properties": {"id": id, "ids": {"type": "array", "items": id}, "parent": id, "index": {"type": "integer"}, "after": id}}
        },
        {
            "name": "delete",
            "description": "Delete bullets and their children. They go to Flowie's Trash and can be restored for 30 days.",
            "inputSchema": {"type": "object", "properties": {"ids": {"type": "array", "items": id}}, "required": ["ids"]},
            "annotations": {"destructiveHint": true}
        },
        {
            "name": "batch",
            "description": "Apply several writes in one call: an array of ops, each {\"op\": \"create\" | \"journal\" | \"update\" | \"complete\" | \"move\" | \"delete\", ...the same arguments as that tool}. All or nothing: if any op fails, nothing changes and the error names the op. The whole batch is one undo step for the user. A create or journal op may carry a `key`; later ops can then name its first new bullet as \"$key\" in id, ids, parent or after. Prefer one batch over many single calls whenever you change more than one bullet.",
            "inputSchema": {"type": "object", "properties": {"ops": {"type": "array", "maxItems": 500, "items": {"type": "object", "properties": {"op": {"type": "string", "enum": ["create", "patch", "journal", "update", "complete", "move", "delete"]}, "key": {"type": "string"}}, "required": ["op"]}}}, "required": ["ops"]}
        },
        {
            "name": "attach_image",
            "description": "Add an image bullet from a PNG, JPEG, GIF, WebP or SVG file at `path`, with an optional caption, under `parent` (default Home) at `index` (default end), or right after `after`. Flowie reads only files inside the image folder the user chose in Settings → Agent; if none is chosen, ask the user to choose one.",
            "inputSchema": {"type": "object", "properties": {"path": {"type": "string", "description": "image file inside the user's image folder: absolute, or relative to that folder"}, "caption": {"type": "string"}, "parent": id, "index": {"type": "integer"}, "after": id}, "required": ["path"]}
        },
        {
            "name": "journal",
            "description": "Append bullets (Markdown list) to the journal page of `date` (default today), creating the page if needed.",
            "inputSchema": {"type": "object", "properties": {"markdown": {"type": "string"}, "date": {"type": "string", "description": "YYYY-MM-DD"}}, "required": ["markdown"]}
        },
        {
            "name": "open",
            "description": "Show a bullet (zoomed in) in the Flowie window, e.g. after making changes the user should look at.",
            "inputSchema": {"type": "object", "properties": {"id": id}, "required": ["id"]}
        }
    ]);
    if let Some(extra) = EXTRA_TOOLS.get() {
        if let Some(arr) = list.as_array_mut() {
            arr.extend(extra());
        }
    }
    list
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

struct Link {
    db: PathBuf,
    conn: Option<BufReader<LocalSocketStream>>,
    next: u64,
}

fn parse_ipc_reply(resp: &Value) -> Result<Reply, String> {
    match (resp.get("result"), resp.get("error")) {
        (Some(Value::String(t)), _) => Ok(Reply::Plain(t.clone())),
        (Some(Value::Object(obj)), _) => match obj.get("content") {
            Some(Value::Array(blocks)) => Ok(Reply::Content(blocks.clone())),
            _ => Err("malformed reply from Flowie".into()),
        },
        (_, Some(Value::String(e))) => Err(e.clone()),
        _ => Err("malformed reply from Flowie".into()),
    }
}

impl Link {
    fn call(&mut self, method: &str, params: Value) -> Result<Reply, String> {
        for attempt in 0..2 {
            if self.conn.is_none() {
                let s = connect(&self.db)?;
                self.conn = Some(BufReader::new(s));
            }
            self.next += 1;
            let req = json!({"id": self.next, "method": method, "params": params});
            let r = self.conn.as_mut().unwrap();
            let mut w = r.get_ref();
            let mut line = String::new();
            let ok = writeln!(w, "{req}").is_ok() && w.flush().is_ok() && r.read_line(&mut line).map(|n| n > 0).unwrap_or(false);
            if !ok {
                // The app may have restarted; reconnect once.
                self.conn = None;
                if attempt == 0 {
                    continue;
                }
                return Err("lost connection to Flowie".into());
            }
            let resp: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            return parse_ipc_reply(&resp);
        }
        Err("lost connection to Flowie".into())
    }
}

pub fn run(db: &Path) {
    let mut link = Link { db: db.to_path_buf(), conn: None, next: 0 };
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            let _ = writeln!(stdout, "{}", json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}}));
            continue;
        };
        let Some(id) = msg.get("id").cloned() else { continue }; // notification
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let result: Result<Value, (i64, String)> = match method {
            "initialize" => Ok(initialize_result(&params, db)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tools()})),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                // `app.*` requests are the app's own (a second launch), not tools.
                let called = if name.starts_with("app.") { Err(format!("unknown tool {name}")) } else { link.call(&name, args) };
                match called {
                    Ok(Reply::Plain(text)) => Ok(json!({"content": [{"type": "text", "text": text}], "isError": false})),
                    Ok(Reply::Content(blocks)) => Ok(json!({"content": blocks, "isError": false})),
                    Err(e) => Ok(json!({"content": [{"type": "text", "text": e}], "isError": true})),
                }
            }
            _ => Err((-32601, format!("method not found: {method}"))),
        };
        let resp = match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err((code, message)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
        };
        if writeln!(stdout, "{resp}").is_err() {
            break;
        }
        let _ = stdout.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str) -> Value {
        let list = tools();
        let arr = list.as_array().expect("tool list is an array");
        arr.iter().find(|t| t["name"] == name).unwrap_or_else(|| panic!("tool {name} is listed")).clone()
    }

    #[test]
    fn outline_md_tools_and_schema_are_exposed() {
        for name in ["create", "patch", "read", "update", "batch"] {
            let t = tool(name);
            assert_eq!(t["inputSchema"]["type"], "object", "{name} has an object schema");
        }
        assert_eq!(tool("patch")["inputSchema"]["required"][0], "markdown");
        let formats = &tool("read")["inputSchema"]["properties"]["format"]["enum"];
        assert!(formats.as_array().is_some_and(|f| f.iter().any(|v| v == "outline")), "read has an outline format");
        let ops = &tool("batch")["inputSchema"]["properties"]["ops"]["items"]["properties"]["op"]["enum"];
        assert!(ops.as_array().is_some_and(|o| o.iter().any(|v| v == "patch")), "batch accepts a patch op");
        assert!(tool("create")["description"].as_str().unwrap().contains("[mirror:"));
    }

    #[test]
    fn read_image_tool_schema_and_ipc_reply_decoding() {
        let t = tool("read_image");
        assert_eq!(t["inputSchema"]["type"], "object");
        assert_eq!(t["annotations"]["readOnlyHint"], true);
        let props = &t["inputSchema"]["properties"];
        assert!(props.get("id").is_some());
        assert_eq!(props["ids"]["maxItems"], MAX_IMAGES_PER_CALL);
        assert_eq!(props["max_edge"]["default"], DEFAULT_MAX_EDGE);
        assert_eq!(props["max_edge"]["minimum"], MIN_MAX_EDGE);
        assert_eq!(props["max_edge"]["maximum"], MAX_MAX_EDGE);
        assert_eq!(props["include_source"]["type"], "boolean");
        assert_eq!(props["include_source"]["default"], false);

        assert_eq!(parse_ipc_reply(&json!({"id": 1, "result": "hello"})), Ok(Reply::Plain("hello".into())));
        let blocks = vec![json!({"type": "text", "text": "meta"}), json!({"type": "image", "data": "AA==", "mimeType": "image/png"})];
        assert_eq!(parse_ipc_reply(&json!({"id": 2, "result": {"content": blocks.clone()}})), Ok(Reply::Content(blocks)));
        assert_eq!(parse_ipc_reply(&json!({"id": 3, "error": "nope"})), Err("nope".into()));
    }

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

    #[test]
    fn protocol_version_negotiation_handles_supported_older_missing_and_unknown() {
        assert_eq!(negotiate_protocol_version(Some("2025-11-25")), "2025-11-25");
        assert_eq!(negotiate_protocol_version(Some("2025-06-18")), "2025-06-18");
        assert_eq!(negotiate_protocol_version(Some("2025-03-26")), "2025-03-26");
        assert_eq!(negotiate_protocol_version(Some("2024-11-05")), "2024-11-05");
        assert_eq!(negotiate_protocol_version(None), LATEST_PROTOCOL);
        assert_eq!(negotiate_protocol_version(Some("2099-01-01")), LATEST_PROTOCOL);
        assert_eq!(negotiate_protocol_version(Some("bogus")), LATEST_PROTOCOL);
    }

    #[test]
    fn server_icons_are_valid_multi_size_data_uri_pngs_and_tools_omit_icons() {
        let icons = server_icons();
        assert_eq!(icons.len(), 3, "expected 48x48, 96x96, and 128x128 icons");
        let mut sizes = Vec::new();
        for icon in icons {
            let src = icon["src"].as_str().expect("icon src is string");
            assert!(src.starts_with("data:image/png;base64,"), "icon src must be PNG data URI");
            assert_eq!(icon["mimeType"], "image/png");
            let sz = icon["sizes"].as_array().expect("sizes array");
            assert_eq!(sz.len(), 1);
            sizes.push(sz[0].as_str().unwrap().to_string());
        }
        assert_eq!(sizes, vec!["48x48", "96x96", "128x128"]);

        let dir = std::env::temp_dir().join(format!("flowie-mcp-init-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let init = initialize_result(&json!({"protocolVersion": "2099-01-01"}), &dir.join("flowie.sqlite"));
        assert_eq!(init["protocolVersion"], "2025-11-25");
        assert_eq!(init["capabilities"]["tools"]["listChanged"], false);
        assert_eq!(init["serverInfo"]["name"], "flowie");
        assert_eq!(init["serverInfo"]["websiteUrl"], "https://flowie.org");
        assert_eq!(init["serverInfo"]["icons"].as_array().unwrap().len(), 3);
        let _ = std::fs::remove_dir_all(&dir);

        // Per-tool icons are intentionally omitted.
        for t in tools().as_array().unwrap() {
            assert!(t.get("icons").is_none(), "tool {} should not include icons", t["name"]);
        }
    }
}
