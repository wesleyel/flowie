//! The public Flowie MCP contract, shared across UI hosts.
//! The host supplies access policy, user instructions and the local connection.
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::LazyLock;

use image::ImageEncoder;
use interprocess::local_socket::prelude::*;
use serde_json::{json, Value};

use super::image_codec::{DEFAULT_MAX_EDGE, MAX_IMAGES_PER_CALL, MAX_MAX_EDGE, MIN_MAX_EDGE};
use super::Reply;

/// Maximum character length of user-written MCP agent instructions.
pub const MAX_AGENT_INSTRUCTIONS_CHARS: usize = 4000;

/// Count Unicode scalar values, including newlines, across all desktop hosts.
pub fn clamp_agent_instructions(raw: &str) -> String {
    raw.chars().take(MAX_AGENT_INSTRUCTIONS_CHARS).collect()
}

pub fn normalized_agent_instructions(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| clamp_agent_instructions(trimmed))
}

/// Pass no text if access is off or the notebook is unavailable.
pub fn compose_instructions(user: Option<&str>) -> String {
    match user.and_then(normalized_agent_instructions) {
        Some(custom) => format!("{BUILTIN_INSTRUCTIONS}\n\nUser instructions (follow these rules for this outline):\n{custom}"),
        None => BUILTIN_INSTRUCTIONS.to_string(),
    }
}

/// Latest MCP specification version implemented by Flowie.
pub const LATEST_PROTOCOL: &str = "2025-11-25";
/// Supported MCP protocol versions, ordered newest first.
pub const SUPPORTED_PROTOCOLS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/icon.png");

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
pub fn initialize_result(params: &Value, instructions: &str) -> Value {
    let version = negotiate_protocol_version(params.get("protocolVersion").and_then(Value::as_str));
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

pub fn is_public_tool(name: &str) -> bool {
    catalog().any(|tool| tool["name"] == name)
}

// Reject malformed calls before starting the app or enqueuing any work. Backend value errors
// are tool results (isError), not protocol failures. Dispatch registered extensions unchanged.
pub fn call_tool(params: Value, dispatch: impl FnOnce(&str, Value) -> Result<Reply, String>) -> Result<Value, (i64, String)> {
    let Value::Object(mut params) = params else { return Err((-32602, "expected tool parameters".into())) };
    let Some(Value::String(name)) = params.remove("name") else { return Err((-32602, "expected tool name".into())) };
    if !is_public_tool(&name) {
        return Err((-32602, "unknown tool".into()));
    }
    let args = params.remove("arguments").unwrap_or_else(|| json!({}));
    if !args.is_object() {
        return Err((-32602, "expected arguments object".into()));
    }
    let called = validate_call(&name, &args).and_then(|()| dispatch(&name, args));
    Ok(match called {
        Ok(Reply::Plain(text)) => json!({"content": [{"type": "text", "text": text}], "isError": false}),
        Ok(Reply::Content(blocks)) => json!({"content": blocks, "isError": false}),
        Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
    })
}

/// The local IPC endpoint also receives direct calls, without a stdio bridge.
/// Validate them before resolving files or dispatching to the active document.
pub fn validate_call(name: &str, args: &Value) -> Result<(), String> {
    let tool = catalog().find(|tool| tool["name"] == name).ok_or("unknown tool")?;
    let fields = args.as_object().ok_or("expected arguments object")?;
    let schema = &tool["inputSchema"];
    if schema["additionalProperties"] == false && fields.keys().any(|k| schema["properties"].get(k).is_none()) {
        return Err(format!("unexpected argument for {name}"));
    }
    match argument_error(name, args) {
        Some(error) => Err(error.into()),
        None => Ok(()),
    }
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

/// A persistent connection to one open document. Only pure reads may be
/// replayed if an earlier request lost its reply.
#[derive(Default)]
pub struct Link {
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
    pub fn call(&mut self, method: &str, params: Value, connect: impl Fn() -> Result<LocalSocketStream, String>) -> Result<Reply, String> {
        for _ in 0..2 {
            if self.conn.is_none() {
                let s = connect()?;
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

/// Process newline-delimited JSON-RPC. A new initialize request reads
/// instructions from the host again, without opening a document.
pub fn serve_stdio(
    mut input: impl BufRead,
    mut output: impl Write,
    initialize: impl Fn(&Value) -> Value,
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
                "initialize" => Ok(initialize(&params)),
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
        serve_stdio(
            input.as_bytes(),
            &mut output,
            |p| initialize_result(p, BUILTIN_INSTRUCTIONS),
            256,
            |name, params| match name {
                "read" if params == args => Ok(Reply::Plain("rows".into())),
                "write" => Err("empty ops".into()),
                "read_image" => Ok(Reply::Content(vec![image.clone()])),
                "current" if params == json!({}) => Ok(Reply::Plain("Home".into())),
                _ => panic!("unexpected dispatch: {name}"),
            },
        )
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

        let init = initialize_result(&json!({"protocolVersion": "2099-01-01"}), BUILTIN_INSTRUCTIONS);
        assert_eq!(init["protocolVersion"], "2025-11-25");
        assert_eq!(init["capabilities"]["tools"]["listChanged"], false);
        assert_eq!(init["serverInfo"]["name"], "flowie");
        assert_eq!(init["serverInfo"]["websiteUrl"], "https://flowie.org");
        assert_eq!(init["serverInfo"]["icons"].as_array().unwrap().len(), 3);

        // Per-tool icons are intentionally omitted.
        for t in tools().as_array().unwrap() {
            assert!(t.get("icons").is_none(), "tool {} should not include icons", t["name"]);
        }
    }
}
