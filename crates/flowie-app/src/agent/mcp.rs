//! `flowie mcp`: an MCP server over stdio (newline-delimited JSON-RPC 2.0)
//! that forwards tool calls to the running Flowie app's agent socket,
//! starting Flowie in the background if needed.

use std::io::{BufRead, BufReader, Read, Write};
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
Flowie is the user's outliner. Use current only when their focus matters. Pass known IDs or any unique 4+ hex prefix directly; \
request multiple IDs or a query with depth in a single read. For links, request fields:[\"text\",\"url\"] and reply with \
[Title](URL) using the flowie://node/ link in row.url verbatim, never a URL from notes or a short ID. Omit expand to keep saved folds, or use \"all\" \
for the subtree or \"none\" for direct children only. These views are temporary. If the client blocks custom links, provide \
the raw URL to copy. Use write for one atomic batch with if_revision from read. Check before retrying a lost reply. Use open \
only to navigate on request, and read_image or attach_image for images.";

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

static BUILTINS: LazyLock<Vec<Value>> = LazyLock::new(builtin_tools);
static EXTRA_TOOLS: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();

/// Register the debug host's tools once. Never shadow the app's private handoff or a built-in tool.
pub fn register_extra_tools(f: fn() -> Vec<Value>) {
    EXTRA_TOOLS.get_or_init(|| registered_extras(f()));
}

fn registered_extras(extra: Vec<Value>) -> Vec<Value> {
    let mut names = std::collections::HashSet::new();
    extra
        .into_iter()
        .filter(|tool| {
            tool["name"].as_str().is_some_and(|name| {
                !name.is_empty()
                    && !name.starts_with("app.")
                    && !BUILTINS.iter().any(|t| t["name"] == name)
                    && names.insert(name.to_owned())
            })
        })
        .collect()
}

// Listing and dispatch share the same immutable registry. Do not rebuild schemas on every call.
fn catalog() -> impl Iterator<Item = &'static Value> {
    BUILTINS.iter().chain(EXTRA_TOOLS.get().into_iter().flatten())
}

fn tools() -> Value {
    Value::Array(catalog().cloned().collect())
}

fn write_ops() -> Value {
    let id = json!({"type": "string", "minLength": 1});
    let ids = json!({"type": "array", "items": id, "minItems": 1, "maxItems": 500});
    let index = json!({"type": "integer", "minimum": 0});
    let key = json!({"type": "string", "pattern": "^[A-Za-z0-9_-]{1,48}$"});
    let boolean = json!({"type": "boolean"});
    let kind = json!({"type": "string", "enum": ["bullet", "paragraph", "h1", "h2", "h3", "todo", "numbered", "quote", "code"]});
    let markdown = json!({"type": "string", "minLength": 1});
    let op = |name: &str, mut properties: Value, required: &[&str]| {
        properties["op"] = json!({"type": "string", "const": name});
        json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false})
    };
    let mut update = op(
        "update",
        json!({"id": id, "text": markdown, "note": markdown, "kind": kind, "completed": boolean, "collapsed": boolean}),
        &["op", "id"],
    );
    update["minProperties"] = json!(3);
    let complete = op("complete", json!({"id": id, "completed": {"type": "boolean", "default": true}}), &["op", "id"]);
    let mut create =
        op("create", json!({"markdown": markdown, "parent": id, "index": index, "after": id, "key": key}), &["op", "markdown"]);
    create["not"] = conflicting_position();
    let date = json!({"type": "string", "format": "date"});
    let journal = op("journal", json!({"markdown": markdown, "date": date, "key": key}), &["op", "markdown"]);
    let patch = op("patch", json!({"markdown": markdown}), &["op", "markdown"]);
    let mut relocate = op("move", json!({"id": id, "ids": ids, "parent": id, "index": index, "after": id}), &["op"]);
    let mut delete = op("delete", json!({"id": id, "ids": ids}), &["op"]);
    let target = json!([{"required": ["id"]}, {"required": ["ids"]}]);
    delete["oneOf"] = target.clone();
    relocate["oneOf"] = target;
    relocate["anyOf"] = json!([{"required": ["parent"]}, {"required": ["after"]}]);
    relocate["not"] = conflicting_position();
    json!({"oneOf": [update, complete, create, journal, patch, relocate, delete]})
}

fn conflicting_position() -> Value {
    json!({"required": ["after"], "anyOf": [{"required": ["parent"]}, {"required": ["index"]}]})
}

fn builtin_tools() -> Vec<Value> {
    let id = json!({"type": "string", "minLength": 1});
    let revision = json!({"type": "string", "minLength": 1});
    let index = json!({"type": "integer", "minimum": 0});
    let fields = |names: &[&str]| json!({"type": "array", "uniqueItems": true, "items": {"type": "string", "enum": names}});
    let read_fields = fields(&["text", "note", "kind", "completed", "collapsed", "children", "parent", "path", "url"]);
    let write_fields = fields(&["text", "note", "kind", "completed", "collapsed"]);
    vec![
        json!({
            "name": "current",
            "description": "Get the open page, filter, focus or selection, image-folder status and user instructions.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "annotations": {"readOnlyHint": true}
        }),
        json!({
            "name": "read",
            "description": "Choose id, ids, query or starred:true; omit for Home's children. IDs also accept current, home, today or YYYY-MM-DD. Query supports phrases, -exclude, #tag, is:open, has:note and changed:7d. JSON returns revision, rows (shortest unique id, at least 4 hex digits, plus text by default; fields:[] for id only) and optional next_offset. With query and depth, include parent to distinguish levels. Pass the same if_revision when paging. Use expand only with the url field. For lossless Outline MD use format:outline with only id or ids and optional depth (1–20, default 3).",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "properties": {
                    "id": id, "ids": {"type": "array", "items": id, "minItems": 1, "maxItems": 500},
                    "query": {"type": "string", "minLength": 1}, "starred": {"type": "boolean", "const": true},
                    "fields": read_fields, "expand": {"type": "string", "enum": ["keep", "all", "none"]},
                    "format": {"type": "string", "enum": ["json", "outline"], "default": "json"},
                    "depth": {"type": "integer", "minimum": 0, "maximum": 20, "description": "Extra levels; default 0 in JSON."},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 100},
                    "offset": index, "if_revision": revision
                }
            },
            "annotations": {"readOnlyHint": true}
        }),
        json!({
            "name": "write",
            "description": "One atomic edit batch, one undo. Use if_revision from read. Supply Outline MD for create, journal or patch. A create or journal key lets later ops refer to its first new row as $key, not an idempotency key. Check with read before retrying. Returns counts and revision. Optional fields require only update ops; [] returns ids. Requires Read & Write.",
            "inputSchema": {
                "type": "object", "required": ["ops"], "additionalProperties": false,
                "properties": {
                    "ops": {"type": "array", "minItems": 1, "maxItems": 500, "items": write_ops()},
                    "if_revision": revision, "fields": write_fields
                }
            },
            "annotations": {"destructiveHint": true, "idempotentHint": false}
        }),
        json!({
            "name": "open",
            "description": "Show an existing node in the Flowie window. To share a link without navigating, use read with the url field.",
            "inputSchema": {"type": "object", "properties": {"id": id}, "required": ["id"], "additionalProperties": false}
        }),
        json!({
            "name": "read_image",
            "description": "Read stored image nodes as image blocks. SVGs are rasterized to PNG; include_source adds SVG text. No image folder required.",
            "inputSchema": {
                "type": "object", "additionalProperties": false, "oneOf": [{"required": ["id"]}, {"required": ["ids"]}],
                "properties": {
                    "id": id, "ids": {"type": "array", "items": id, "minItems": 1, "maxItems": MAX_IMAGES_PER_CALL},
                    "max_edge": {"type": "integer", "default": DEFAULT_MAX_EDGE, "minimum": MIN_MAX_EDGE, "maximum": MAX_MAX_EDGE},
                    "include_source": {"type": "boolean", "default": false}
                }
            },
            "annotations": {"readOnlyHint": true}
        }),
        json!({
            "name": "attach_image",
            "description": "Add a PNG, JPEG, GIF, WebP or SVG from the image folder chosen in Settings → Agent. Place under parent (default Home) at index (default end) or after another node. Requires Read & Write.",
            "inputSchema": {
                "type": "object", "required": ["path"], "additionalProperties": false, "not": conflicting_position(),
                "properties": {
                    "path": {"type": "string", "minLength": 1}, "caption": {"type": "string"},
                    "parent": id, "index": index, "after": id
                }
            },
            "annotations": {"destructiveHint": false, "idempotentHint": false}
        }),
    ]
}

pub(super) fn is_public_tool(name: &str) -> bool {
    catalog().any(|tool| tool["name"] == name)
}

// Reject malformed calls before starting the app or enqueuing any work. Backend value errors
// are tool results (isError), not protocol failures. Dispatch registered extensions unchanged.
pub(super) fn call_tool(params: Value, dispatch: impl FnOnce(&str, Value) -> Result<Reply, String>) -> Result<Value, (i64, String)> {
    let Value::Object(mut params) = params else { return Err((-32602, "expected tool parameters".into())) };
    let Some(Value::String(name)) = params.remove("name") else { return Err((-32602, "expected tool name".into())) };
    let Some(tool) = catalog().find(|tool| tool["name"] == name) else { return Err((-32602, "unknown tool".into())) };
    let args = params.remove("arguments").unwrap_or_else(|| json!({}));
    let Some(fields) = args.as_object() else { return Err((-32602, "expected arguments object".into())) };
    let schema = &tool["inputSchema"];
    let called = if schema["additionalProperties"] == false && fields.keys().any(|k| schema["properties"].get(k).is_none()) {
        Err(format!("unexpected argument for {name}"))
    } else if let Some(error) = argument_error(&name, &args) {
        Err(error.to_string())
    } else {
        dispatch(&name, args)
    };
    Ok(match called {
        Ok(Reply::Plain(text)) => json!({"content": [{"type": "text", "text": text}], "isError": false}),
        Ok(Reply::Content(blocks)) => json!({"content": blocks, "isError": false}),
        Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
    })
}

// read/write have their own strict decoders. Validate simple actions before file preparation,
// especially optional fields the app would otherwise default on a type mismatch.
fn argument_error(name: &str, args: &Value) -> Option<&'static str> {
    let nonempty = |v: &Value| v.as_str().is_some_and(|s| !s.trim().is_empty());
    let has = |k: &str| args.get(k).is_some();
    match name {
        "open" if !nonempty(&args["id"]) => Some("expected an id"),
        "read_image" => {
            if has("id") == has("ids") || (has("id") && !nonempty(&args["id"])) {
                return Some("provide one id or a list of ids");
            }
            if has("ids")
                && !args["ids"].as_array().is_some_and(|ids| (1..=MAX_IMAGES_PER_CALL).contains(&ids.len()) && ids.iter().all(nonempty))
            {
                return Some("expected 1 to 5 image ids");
            }
            if has("max_edge")
                && !args["max_edge"].as_u64().is_some_and(|n| (u64::from(MIN_MAX_EDGE)..=u64::from(MAX_MAX_EDGE)).contains(&n))
            {
                return Some("invalid max_edge");
            }
            if has("include_source") && !args["include_source"].is_boolean() {
                return Some("include_source must be a boolean");
            }
            None
        }
        "attach_image" => {
            if !nonempty(&args["path"]) || (has("caption") && !args["caption"].is_string()) {
                return Some("expected image path and optional caption");
            }
            if (has("after") && (has("parent") || has("index") || !nonempty(&args["after"])))
                || (has("parent") && !nonempty(&args["parent"]))
                || (has("index") && !args["index"].is_u64())
            {
                return Some("provide parent and/or index, or after");
            }
            None
        }
        _ => None,
    }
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

// A connection may die after the app has applied a change. Only known pure reads are replayable.
fn can_retry_ipc(method: &str) -> bool {
    matches!(method, "current" | "read" | "read_image")
}

fn read_ipc_frame(mut input: impl BufRead, expected: u64) -> Option<Value> {
    let mut line = String::new();
    input.read_line(&mut line).ok()?;
    let response: Value = serde_json::from_str(line.strip_suffix('\n')?).ok()?;
    (response["id"] == expected).then_some(response)
}

impl Link {
    fn call(&mut self, method: &str, params: Value) -> Result<Reply, String> {
        for _ in 0..2 {
            if self.conn.is_none() {
                let s = connect(&self.db)?;
                self.conn = Some(BufReader::new(s));
            }
            self.next += 1;
            let req = json!({"id": self.next, "method": method, "params": params});
            let r = self.conn.as_mut().unwrap();
            let mut w = r.get_ref();
            let sent = writeln!(w, "{req}").and_then(|()| w.flush());
            if let Some(resp) = sent.ok().and_then(|()| read_ipc_frame(r, self.next)) {
                return parse_ipc_reply(&resp);
            }
            // Never leave a truncated, malformed or mismatched frame's connection for the next call.
            self.conn = None;
            if !can_retry_ipc(method) {
                return Err("lost connection to Flowie; outcome unknown, check before retrying".into());
            }
        }
        Err("lost connection to Flowie".into())
    }
}

pub fn run(db: &Path) {
    let mut link = Link { db: db.to_path_buf(), conn: None, next: 0 };
    let limit = super::http_server::MAX_HTTP_BODY_BYTES;
    let _ = serve_stdio(std::io::stdin().lock(), std::io::stdout().lock(), db, limit, |name, args| link.call(name, args));
}

fn serve_stdio(
    mut input: impl BufRead,
    mut output: impl Write,
    db: &Path,
    limit: usize,
    mut dispatch: impl FnMut(&str, Value) -> Result<Reply, String>,
) -> std::io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        // Bound allocation even for a missing newline. Drain an oversized frame, not the next request.
        if input.by_ref().take((limit + 2) as u64).read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        let terminated = line.last() == Some(&b'\n');
        if terminated {
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
        }
        let response = if line.len() > limit {
            if !terminated {
                input.skip_until(b'\n')?;
            }
            json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32600, "message": "request too large"}})
        } else if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        } else if let Ok(mut msg) = serde_json::from_slice::<Value>(&line) {
            let Some(id) = msg.get_mut("id").map(Value::take) else { continue }; // notification
            let params = msg.get_mut("params").map(Value::take).unwrap_or_default();
            let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
            let result = match method {
                "initialize" => Ok(initialize_result(&params, db)),
                "ping" => Ok(json!({})),
                "tools/list" => Ok(json!({"tools": tools()})),
                "tools/call" => call_tool(params, &mut dispatch),
                _ => Err((-32601, format!("method not found: {method}"))),
            };
            match result {
                Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
                Err((code, message)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
            }
        } else {
            json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}})
        };
        writeln!(output, "{response}")?;
        output.flush()?;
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
    fn six_tools_describe_compact_reads_and_atomic_writes() {
        let names = catalog().map(|t| t["name"].as_str().unwrap()).collect::<Vec<_>>();
        assert_eq!(names, ["current", "read", "write", "open", "read_image", "attach_image"]);
        for name in names {
            let schema = &tool(name)["inputSchema"];
            assert_eq!(schema["type"], "object");
            assert_eq!(schema["additionalProperties"], false);
        }
        let read = &tool("read")["inputSchema"]["properties"];
        assert_eq!(read["format"]["enum"], json!(["json", "outline"]));
        assert_eq!(read["expand"]["enum"], json!(["keep", "all", "none"]));
        assert_eq!(read["ids"]["maxItems"], 500);
        assert_eq!(read["limit"]["default"], 100);
        assert_eq!(read["if_revision"]["type"], "string");
        assert!(read["fields"]["items"]["enum"].as_array().unwrap().iter().any(|v| v == "url"));
        let write = &tool("write")["inputSchema"]["properties"];
        assert_eq!(write["ops"]["minItems"], 1);
        assert_eq!(write["ops"]["maxItems"], 500);
        let ops = write["ops"]["items"]["oneOf"].as_array().unwrap();
        let names = ops.iter().map(|op| op["properties"]["op"]["const"].as_str().unwrap()).collect::<Vec<_>>();
        assert_eq!(names, ["update", "complete", "create", "journal", "patch", "move", "delete"]);
        assert!(ops.iter().all(|op| op["additionalProperties"] == false));
        assert_eq!(write["fields"]["items"]["enum"], json!(["text", "note", "kind", "completed", "collapsed"]));
        assert_eq!(write["if_revision"]["type"], "string");
    }

    #[test]
    fn extensions_are_explicit_and_cannot_shadow_builtins_or_private_handoffs() {
        let extras = ["flowie_debug_perf", "read", "app.activate", "", "flowie_debug_perf"];
        let registered = registered_extras(extras.map(|name| json!({"name": name})).into());
        assert_eq!(registered, [json!({"name": "flowie_debug_perf"})]);
        for name in ["current", "read", "read_image"] {
            assert!(can_retry_ipc(name));
        }
        for name in ["write", "attach_image", "open", "flowie_debug_perf"] {
            assert!(!can_retry_ipc(name));
        }
    }

    #[test]
    fn ipc_only_accepts_complete_matching_reply_frames() {
        let mut input = b"{\"id\":1,\"result\":\"ok\"}\n{\"id\":2,\"error\":\"read-only\"}\n".as_slice();
        assert_eq!(parse_ipc_reply(&read_ipc_frame(&mut input, 1).unwrap()), Ok(Reply::Plain("ok".into())));
        assert_eq!(parse_ipc_reply(&read_ipc_frame(&mut input, 2).unwrap()), Err("read-only".into()));
        for bad in ["", "{\"id\":1", "{\"id\":1,\"result\":\"ok\"}", "broken\n", "{\"id\":2,\"result\":\"ok\"}\n"] {
            assert_eq!(read_ipc_frame(bad.as_bytes(), 1), None);
        }
    }

    #[test]
    fn invalid_tool_calls_never_reach_the_app() {
        for name in ["search", "starred", "batch", "create", "update", "complete", "journal", "delete", "patch", "move", "app.open"] {
            assert!(!is_public_tool(name));
            let error = call_tool(json!({"name": name}), |_, _| panic!("dispatched {name}")).unwrap_err();
            assert_eq!(error.0, -32602);
        }
        for params in [json!({}), json!({"name": 5}), json!({"name": "read", "arguments": null})] {
            assert_eq!(call_tool(params, |_, _| unreachable!()).unwrap_err().0, -32602);
        }
        for params in [
            json!({"name": "current", "arguments": {"unknown": true}}),
            json!({"name": "open", "arguments": {}}),
            json!({"name": "read_image", "arguments": {"ids": []}}),
            json!({"name": "read_image", "arguments": {"id": "3f9a1", "ids": ["3f9a1"]}}),
            json!({"name": "read_image", "arguments": {"id": "3f9a1", "max_edge": -5}}),
            json!({"name": "attach_image", "arguments": {"path": "a.png", "after": "3f9a1", "index": 0}}),
        ] {
            assert_eq!(call_tool(params, |_, _| unreachable!()).unwrap()["isError"], true);
        }
    }

    #[test]
    fn stdio_uses_the_public_contract_and_recovers_at_the_next_frame() {
        let db = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()).join("flowie.sqlite");
        let mut input = format!("not-json\n{}\n", "x".repeat(300));
        let args = json!({"id": "3f9a1", "fields": ["text", "url"], "expand": "all"});
        let requests = [
            json!({"id": 1, "method": "initialize"}),
            json!({"method": "notifications/initialized"}),
            json!({"id": 2, "method": "tools/list"}),
            json!({"id": 3, "method": "tools/call", "params": {"name": "read", "arguments": args}}),
            json!({"id": 4, "method": "tools/call", "params": {"name": "search"}}),
            json!({"id": 5, "method": "tools/call", "params": {"name": "app.open"}}),
            json!({"id": 6, "method": "tools/call", "params": {"name": "current", "arguments": []}}),
            json!({"id": 7, "method": "tools/call", "params": {"name": "write", "arguments": {"ops": []}}}),
            json!({"id": 8, "method": "tools/call", "params": {"name": "read_image", "arguments": {"id": "3f9a1"}}}),
            json!({"id": 9, "method": "tools/call", "params": {"name": "current"}}),
        ];
        for mut msg in requests {
            msg["jsonrpc"] = json!("2.0");
            input.push_str(&msg.to_string());
            input.push_str("\r\n");
        }
        let mut output = Vec::new();
        let image = json!({"type": "image", "mimeType": "image/png", "data": "AA=="});
        serve_stdio(input.as_bytes(), &mut output, &db, 256, |name, params| match name {
            "read" if params == args => Ok(Reply::Plain("rows".into())),
            "write" => Err("empty ops".into()),
            "read_image" => Ok(Reply::Content(vec![image.clone()])),
            "current" if params == json!({}) => Ok(Reply::Plain("Home".into())),
            _ => panic!("unexpected dispatch: {name}"),
        })
        .unwrap();
        let replies: Vec<Value> = std::str::from_utf8(&output).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(replies.len(), 11);
        assert_eq!(replies[0]["error"]["code"], -32700);
        assert_eq!(replies[1]["error"]["code"], -32600);
        assert_eq!(replies[2]["result"]["instructions"], BUILTIN_INSTRUCTIONS);
        assert!(BUILTIN_INSTRUCTIONS.contains("row.url"));
        assert_eq!(replies[3]["result"]["tools"], list_tools());
        assert_eq!(replies[4]["result"]["content"][0]["text"], "rows");
        for reply in &replies[5..8] {
            assert_eq!(reply["error"]["code"], -32602);
        }
        assert_eq!(replies[8]["result"]["isError"], true);
        assert_eq!(replies[9]["result"]["content"][0], image);
        assert_eq!(replies[10]["result"]["content"][0]["text"], "Home");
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
