//! Remote MCP HTTP client supporting both:
//! - **Streamable HTTP** (`2025-11-25` / `2025-06-18` / `2025-03-26`): `POST` JSON-RPC (handling
//!   both `application/json` and `text/event-stream` responses), `GET` SSE stream with
//!   `Last-Event-ID` resumption, automatic re-initialization on `404` session expiry, and `DELETE`
//!   session teardown.
//! - **Legacy HTTP+SSE** (`2024-11-05`): `GET /sse` endpoint discovery + same-origin `POST /messages`
//!   with background SSE event reader and automatic reconnect.
//!
//! Security invariants:
//! - **SSRF protection**: only connects to endpoints explicitly enabled in the user's allowlist
//!   (`&[McpRemoteEndpoint]`), permits strictly `http://` or `https://`, disables HTTP redirects
//!   (`redirects(0)`), and rejects cross-origin legacy `endpoint` redirects.
//! - **No token logging**: `Debug` impl redacts `bearer_token`.
//! - **Clean teardown**: `close()` / `Drop` terminates sessions (`DELETE /mcp`) and stops SSE readers.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flowie_sync::http::ureq;
use serde_json::{json, Value};

use crate::config::McpRemoteEndpoint;

use super::mcp::LATEST_PROTOCOL;

const HEADER_SESSION_ID: &str = "Mcp-Session-Id";
const HEADER_PROTOCOL_VERSION: &str = "MCP-Protocol-Version";
const HEADER_LAST_EVENT_ID: &str = "Last-Event-ID";

/// Active transport mode negotiated by [`McpHttpClient`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientTransport {
    /// Streamable HTTP (`POST`/`GET`/`DELETE /mcp`).
    StreamableHttp,
    /// Legacy HTTP+SSE (`2024-11-05`, `GET /sse` + `POST /messages`).
    LegacySse,
}

/// One parsed Server-Sent Event frame (`id`, `event`, `data`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SseMessage {
    pub id: Option<String>,
    pub event: String,
    pub data: String,
}

/// Parse the next complete SSE frame from a buffered reader, or `None` on EOF.
pub fn read_sse_frame<R: BufRead>(reader: &mut R) -> std::io::Result<Option<SseMessage>> {
    let mut id: Option<String> = None;
    let mut event: Option<String> = None;
    let mut data_lines: Vec<String> = Vec::new();
    let mut saw_any = false;
    let mut line = String::new();

    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            if !saw_any || data_lines.is_empty() {
                return Ok(None);
            }
            return Ok(Some(SseMessage { id, event: event.unwrap_or_else(|| "message".into()), data: data_lines.join("\n") }));
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            if !data_lines.is_empty() {
                return Ok(Some(SseMessage { id, event: event.unwrap_or_else(|| "message".into()), data: data_lines.join("\n") }));
            }
            id = None;
            event = None;
            saw_any = false;
            continue;
        }
        if trimmed.starts_with(':') {
            // Comment / keep-alive line.
            continue;
        }
        saw_any = true;
        let (field, raw_val) = match trimmed.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (trimmed, ""),
        };
        match field {
            "id" => id = Some(raw_val.to_string()),
            "event" => event = Some(raw_val.to_string()),
            "data" => data_lines.push(raw_val.to_string()),
            _ => {}
        }
    }
}

/// Extract `(scheme, authority)` (`http://host:port`) for strict same-origin validation.
fn url_origin(url: &str) -> Option<(String, String)> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let scheme_low = scheme.to_ascii_lowercase();
    if scheme_low != "http" && scheme_low != "https" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || authority.bytes().any(|b| b.is_ascii_whitespace() || b.is_ascii_control()) {
        return None;
    }
    Some((scheme_low, authority.to_ascii_lowercase()))
}

/// Normalize an endpoint URL for allowlist matching (rejects non-HTTP(S) schemes and credentials).
pub fn validate_endpoint_url(url: &str) -> Result<String, String> {
    let trimmed = url.trim();
    let Some(_) = url_origin(trimmed) else {
        return Err("remote MCP endpoint must be a valid http:// or https:// URL without embedded credentials".into());
    };
    Ok(trimmed.to_string())
}

/// Resolve a legacy SSE `endpoint` event target strictly within the same origin as `sse_url` (SSRF guard).
fn resolve_same_origin_endpoint(sse_url: &str, data: &str) -> Result<String, String> {
    let (base_scheme, base_auth) = url_origin(sse_url).ok_or_else(|| "invalid base SSE URL".to_string())?;
    let target = data.trim();
    if target.is_empty() {
        return Err("legacy SSE server returned an empty endpoint".into());
    }
    if target.starts_with("http://") || target.starts_with("https://") {
        let (t_scheme, t_auth) = url_origin(target).ok_or_else(|| "legacy SSE server returned an invalid endpoint URL".to_string())?;
        if t_scheme != base_scheme || t_auth != base_auth {
            return Err("refusing cross-origin endpoint redirect from remote MCP server".into());
        }
        return Ok(target.to_string());
    }
    if target.starts_with("//") {
        return Err("refusing protocol-relative endpoint redirect from remote MCP server".into());
    }
    let path = if target.starts_with('/') { target.to_string() } else { format!("/{target}") };
    Ok(format!("{base_scheme}://{base_auth}{path}"))
}

/// Find an explicitly enabled allowlisted endpoint matching `url` (SSRF protection).
pub fn resolve_allowed_endpoint<'a>(allowlist: &'a [McpRemoteEndpoint], url: &str) -> Result<&'a McpRemoteEndpoint, String> {
    let normalized = validate_endpoint_url(url)?;
    allowlist
        .iter()
        .find(|ep| ep.enabled && validate_endpoint_url(&ep.url).ok().as_deref() == Some(normalized.as_str()))
        .ok_or_else(|| "refusing to connect to remote MCP endpoint not explicitly enabled by the user".to_string())
}

struct LegacyState {
    post_url: String,
    pending: Arc<Mutex<HashMap<u64, std::sync::mpsc::Sender<Value>>>>,
    stop: Arc<AtomicBool>,
    reader_thread: Option<std::thread::JoinHandle<()>>,
}

/// Blocking MCP client over Streamable HTTP or legacy HTTP+SSE with sessions and reconnect.
pub struct McpHttpClient {
    endpoint_url: String,
    bearer_token: String,
    transport: ClientTransport,
    agent: ureq::Agent,
    sse_agent: ureq::Agent,
    session_id: Option<String>,
    protocol_version: String,
    last_event_id: Option<String>,
    next_id: AtomicU64,
    legacy: Option<LegacyState>,
    closed: bool,
}

impl std::fmt::Debug for McpHttpClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpHttpClient")
            .field("endpoint_url", &self.endpoint_url)
            .field("bearer_token", if self.bearer_token.is_empty() { &"" } else { &"<redacted>" })
            .field("transport", &self.transport)
            .field("session_id", &self.session_id)
            .field("protocol_version", &self.protocol_version)
            .field("last_event_id", &self.last_event_id)
            .finish()
    }
}

impl McpHttpClient {
    /// Connect to a remote MCP endpoint ONLY if it is explicitly enabled in `allowlist` (prevents SSRF).
    pub fn connect_allowed(
        allowlist: &[McpRemoteEndpoint],
        endpoint_url: &str,
        transport: ClientTransport,
    ) -> Result<(Self, Value), String> {
        let ep = resolve_allowed_endpoint(allowlist, endpoint_url)?;
        let mut client = Self::new_from_endpoint(ep, transport)?;
        let init = client.initialize()?;
        Ok((client, init))
    }

    fn new_from_endpoint(ep: &McpRemoteEndpoint, transport: ClientTransport) -> Result<Self, String> {
        let url = validate_endpoint_url(&ep.url)?;
        // Use platform-native TLS roots and disable automatic HTTP redirects to defeat SSRF redirect chains.
        let agent = flowie_sync::http::agent_no_redirects(Duration::from_secs(10), Duration::from_secs(30));
        let sse_agent = flowie_sync::http::agent_no_redirects(Duration::from_secs(10), Duration::from_secs(30));
        Ok(Self {
            endpoint_url: url,
            bearer_token: ep.bearer_token.clone(),
            transport,
            agent,
            sse_agent,
            session_id: None,
            protocol_version: LATEST_PROTOCOL.to_string(),
            last_event_id: None,
            next_id: AtomicU64::new(1),
            legacy: None,
            closed: false,
        })
    }

    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    pub fn protocol_version(&self) -> &str {
        &self.protocol_version
    }

    pub fn last_event_id(&self) -> Option<&str> {
        self.last_event_id.as_deref()
    }

    fn apply_auth(&self, req: ureq::Request) -> ureq::Request {
        if self.bearer_token.trim().is_empty() {
            req
        } else {
            req.set("Authorization", &format!("Bearer {}", self.bearer_token.trim()))
        }
    }

    /// Perform the MCP `initialize` handshake + `notifications/initialized`.
    pub fn initialize(&mut self) -> Result<Value, String> {
        match self.transport {
            ClientTransport::StreamableHttp => self.initialize_streamable(),
            ClientTransport::LegacySse => self.initialize_legacy_sse(),
        }
    }

    fn initialize_streamable(&mut self) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let body = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "initialize",
            "params": {
                "protocolVersion": LATEST_PROTOCOL,
                "capabilities": {},
                "clientInfo": {"name": "flowie", "version": env!("CARGO_PKG_VERSION")}
            }
        });
        let req = self
            .apply_auth(self.agent.post(&self.endpoint_url))
            .set("Content-Type", "application/json")
            .set("Accept", "application/json, text/event-stream");
        let resp = req.send_string(&body.to_string()).map_err(describe_ureq_err)?;
        if let Some(sid) = resp.header(HEADER_SESSION_ID) {
            self.session_id = Some(sid.to_string());
        }
        let rpc = self.decode_streamable_response(resp)?;
        let result = extract_jsonrpc_result(rpc)?;
        if let Some(pv) = result.get("protocolVersion").and_then(Value::as_str) {
            self.protocol_version = pv.to_string();
        }
        // Send notifications/initialized (best-effort 202 Accepted).
        let mut notif = self
            .apply_auth(self.agent.post(&self.endpoint_url))
            .set("Content-Type", "application/json")
            .set("Accept", "application/json, text/event-stream")
            .set(HEADER_PROTOCOL_VERSION, &self.protocol_version);
        if let Some(sid) = &self.session_id {
            notif = notif.set(HEADER_SESSION_ID, sid);
        }
        let _ = notif.send_string(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string());
        Ok(result)
    }

    fn initialize_legacy_sse(&mut self) -> Result<Value, String> {
        self.stop_legacy_reader();
        let req = self.apply_auth(self.sse_agent.get(&self.endpoint_url)).set("Accept", "text/event-stream");
        let resp = req.call().map_err(describe_ureq_err)?;
        let mut reader = BufReader::new(resp.into_reader());
        let post_url = loop {
            let Some(frame) = read_sse_frame(&mut reader).map_err(|e| format!("SSE stream read failed: {e}"))? else {
                return Err("legacy SSE stream closed before sending endpoint event".into());
            };
            if frame.event == "endpoint" {
                break resolve_same_origin_endpoint(&self.endpoint_url, &frame.data)?;
            }
        };

        let pending: Arc<Mutex<HashMap<u64, std::sync::mpsc::Sender<Value>>>> = Arc::new(Mutex::new(HashMap::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let pending_bg = Arc::clone(&pending);
        let stop_bg = Arc::clone(&stop);
        let handle = std::thread::Builder::new()
            .name("flowie-mcp-sse-client".into())
            .spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    match read_sse_frame(&mut reader) {
                        Ok(Some(frame)) => {
                            if let Ok(val) = serde_json::from_str::<Value>(&frame.data) {
                                if let Some(id) = val.get("id").and_then(Value::as_u64) {
                                    if let Ok(mut map) = pending_bg.lock() {
                                        if let Some(tx) = map.remove(&id) {
                                            let _ = tx.send(val);
                                        }
                                    }
                                }
                            }
                        }
                        Ok(None) | Err(_) => break,
                    }
                }
            })
            .map_err(|e| format!("could not spawn SSE client thread: {e}"))?;

        self.legacy = Some(LegacyState { post_url, pending, stop, reader_thread: Some(handle) });
        let init = self.legacy_request(
            "initialize",
            &json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "flowie", "version": env!("CARGO_PKG_VERSION")}
            }),
        )?;
        let init = extract_jsonrpc_result(init)?;
        if let Some(pv) = init.get("protocolVersion").and_then(Value::as_str) {
            self.protocol_version = pv.to_string();
        }
        // Send notifications/initialized over legacy POST endpoint.
        if let Some(legacy) = &self.legacy {
            let _ = self
                .apply_auth(self.agent.post(&legacy.post_url))
                .set("Content-Type", "application/json")
                .send_string(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string());
        }
        Ok(init)
    }

    fn decode_streamable_response(&mut self, resp: ureq::Response) -> Result<Value, String> {
        let ct = resp.content_type().to_ascii_lowercase();
        if ct.contains("text/event-stream") {
            let mut reader = BufReader::new(resp.into_reader());
            while let Some(frame) = read_sse_frame(&mut reader).map_err(|e| format!("SSE read error: {e}"))? {
                if let Some(id) = frame.id {
                    self.last_event_id = Some(id);
                }
                if let Ok(val) = serde_json::from_str::<Value>(&frame.data) {
                    if val.get("result").is_some() || val.get("error").is_some() {
                        return Ok(val);
                    }
                }
            }
            Err("SSE response ended without a JSON-RPC reply".into())
        } else {
            let body = resp.into_string().map_err(|e| format!("failed to read HTTP body: {e}"))?;
            serde_json::from_str(&body).map_err(|e| format!("invalid JSON-RPC response: {e}"))
        }
    }

    /// Invoke a JSON-RPC method, automatically reconnecting once if the server expired the session (`404`).
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        match self.transport {
            ClientTransport::StreamableHttp => self.call_streamable_with_reconnect(method, params),
            ClientTransport::LegacySse => {
                // An arbitrary remote tool can have side effects, regardless of its name. Reconnect only
                // for safe protocol operations, and never retry a received JSON-RPC error.
                let rpc = match self.legacy_request(method, &params) {
                    Ok(rpc) => rpc,
                    Err(_) if method == "initialize" => return self.initialize_legacy_sse(),
                    Err(_) if matches!(method, "ping" | "tools/list") => {
                        self.initialize_legacy_sse()?;
                        self.legacy_request(method, &params)?
                    }
                    Err(e) => return Err(format!("{e}; outcome unknown, check before retrying")),
                };
                extract_jsonrpc_result(rpc)
            }
        }
    }

    fn call_streamable_with_reconnect(&mut self, method: &str, params: Value) -> Result<Value, String> {
        for attempt in 0..2 {
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            let body = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            let mut req = self
                .apply_auth(self.agent.post(&self.endpoint_url))
                .set("Content-Type", "application/json")
                .set("Accept", "application/json, text/event-stream")
                .set(HEADER_PROTOCOL_VERSION, &self.protocol_version);
            let session = self.session_id.as_deref().filter(|id| !id.is_empty());
            if let Some(sid) = session {
                req = req.set(HEADER_SESSION_ID, sid);
            }
            match req.send_string(&body.to_string()) {
                Ok(resp) => {
                    if let Some(sid) = resp.header(HEADER_SESSION_ID) {
                        self.session_id = Some(sid.to_string());
                    }
                    let rpc = self.decode_streamable_response(resp)?;
                    return extract_jsonrpc_result(rpc);
                }
                Err(ureq::Error::Status(404, _)) if attempt == 0 && session.is_some() => {
                    // A 404 signals session expiry only for a request that actually sent a session id.
                    self.session_id = None;
                    self.initialize_streamable()?;
                    continue;
                }
                Err(e) => return Err(describe_ureq_err(e)),
            }
        }
        Err("MCP HTTP request failed after reconnect".into())
    }

    fn legacy_request(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        let Some(legacy) = &self.legacy else {
            return Err("legacy SSE client is not connected".into());
        };
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = std::sync::mpsc::channel();
        if let Ok(mut map) = legacy.pending.lock() {
            map.insert(id, tx);
        }
        let body = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let post_res =
            self.apply_auth(self.agent.post(&legacy.post_url)).set("Content-Type", "application/json").send_string(&body.to_string());
        if let Err(e) = post_res {
            if let Ok(mut map) = legacy.pending.lock() {
                map.remove(&id);
            }
            return Err(describe_ureq_err(e));
        }
        rx.recv_timeout(Duration::from_secs(15)).map_err(|_| {
            if let Ok(mut map) = legacy.pending.lock() {
                map.remove(&id);
            }
            "timed out waiting for legacy SSE response".to_string()
        })
    }

    pub fn ping(&mut self) -> Result<Value, String> {
        self.call("ping", json!({}))
    }

    pub fn list_tools(&mut self) -> Result<Value, String> {
        self.call("tools/list", json!({}))
    }

    pub fn call_tool(&mut self, name: &str, arguments: Value) -> Result<Value, String> {
        self.call("tools/call", json!({"name": name, "arguments": arguments}))
    }

    /// Open `GET /mcp` (Streamable HTTP) with optional `Last-Event-ID` to receive up to `max_events`
    /// buffered/replayed SSE messages, updating [`Self::last_event_id`].
    pub fn fetch_sse_events(&mut self, last_event_id: Option<&str>, max_events: usize) -> Result<Vec<SseMessage>, String> {
        if self.transport != ClientTransport::StreamableHttp {
            return Err("GET /mcp SSE resume is only available for Streamable HTTP".into());
        }
        let mut req = self
            .apply_auth(self.sse_agent.get(&self.endpoint_url))
            .set("Accept", "text/event-stream")
            .set(HEADER_PROTOCOL_VERSION, &self.protocol_version);
        if let Some(sid) = &self.session_id {
            req = req.set(HEADER_SESSION_ID, sid);
        }
        if let Some(last_id) = last_event_id.or(self.last_event_id.as_deref()) {
            req = req.set(HEADER_LAST_EVENT_ID, last_id);
        }
        let resp = req.call().map_err(describe_ureq_err)?;
        let mut reader = BufReader::new(resp.into_reader());
        let mut out = Vec::with_capacity(max_events);
        while out.len() < max_events {
            match read_sse_frame(&mut reader) {
                Ok(Some(msg)) => {
                    if let Some(id) = &msg.id {
                        self.last_event_id = Some(id.clone());
                    }
                    out.push(msg);
                }
                Ok(None) => break,
                Err(_) => break,
            }
        }
        Ok(out)
    }

    fn stop_legacy_reader(&mut self) {
        if let Some(mut legacy) = self.legacy.take() {
            legacy.stop.store(true, Ordering::Relaxed);
            // Detach rather than blocking indefinitely on an open remote SSE socket.
            let _ = legacy.reader_thread.take();
        }
    }

    /// Cleanly terminate the remote MCP session (`DELETE /mcp` for Streamable HTTP) and release resources.
    pub fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.stop_legacy_reader();
        if self.transport == ClientTransport::StreamableHttp {
            if let Some(sid) = self.session_id.take() {
                let req = self
                    .apply_auth(self.agent.delete(&self.endpoint_url))
                    .set(HEADER_SESSION_ID, &sid)
                    .set(HEADER_PROTOCOL_VERSION, &self.protocol_version);
                let _ = req.call();
            }
        }
    }
}

impl Drop for McpHttpClient {
    fn drop(&mut self) {
        self.close();
    }
}

fn extract_jsonrpc_result(rpc: Value) -> Result<Value, String> {
    if let Some(err) = rpc.get("error") {
        let msg = err.get("message").and_then(Value::as_str).unwrap_or("JSON-RPC error");
        return Err(msg.to_string());
    }
    rpc.get("result").cloned().ok_or_else(|| "missing `result` in JSON-RPC reply".to_string())
}

fn describe_ureq_err(err: ureq::Error) -> String {
    match err {
        ureq::Error::Status(code, _) => format!("MCP HTTP server returned status {code}"),
        ureq::Error::Transport(t) => format!("MCP HTTP transport error: {t}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::http_server::{McpHttpLimits, McpHttpServer, ToolDispatch};
    use crate::agent::Reply;
    use crate::config::McpHttpConfig;

    fn start_test_server(cfg: McpHttpConfig, limits: McpHttpLimits) -> (McpHttpServer, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("flowie-mcp-http-e2e-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), r#"{"agent":"read-only"}"#).unwrap();
        let dispatch: ToolDispatch = Arc::new(|name, args| match name.as_str() {
            "current" => Ok(Reply::Plain("Page: Home".into())),
            "read" => Ok(Reply::Plain(args.to_string())),
            "write" => Err("read-only".into()),
            other => Err(format!("unknown tool {other}")),
        });
        let srv = McpHttpServer::start(dir.join("flowie.sqlite"), cfg, dispatch, limits, Some(0)).unwrap();
        (srv, dir)
    }

    fn check_tool_contract(client: &mut McpHttpClient, init: &Value) {
        assert!(init["instructions"].as_str().unwrap().contains("row.url"));
        let tools = client.list_tools().unwrap();
        let names = tools["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect::<Vec<_>>();
        assert_eq!(names, ["current", "read", "write", "open", "read_image", "attach_image"]);
        let args = json!({"ids": ["3f9a1", "2b567"], "fields": ["text", "url"], "expand": "none"});
        let res = client.call_tool("read", args.clone()).unwrap();
        assert_eq!(res["content"][0]["text"], args.to_string());
        assert_eq!(res["isError"], false);
        let next = client.next_id.load(Ordering::Relaxed);
        for name in ["search", "batch", "app.activate"] {
            assert_eq!(client.call_tool(name, json!({})).unwrap_err(), "unknown tool");
        }
        assert_eq!(client.call_tool("read", json!([])).unwrap_err(), "expected arguments object");
        assert_eq!(client.next_id.load(Ordering::Relaxed), next + 4, "never replay a JSON-RPC error");
        let write = json!({"ops": [{"op": "complete", "id": "3f9a1"}]});
        let refused = client.call_tool("write", write).unwrap();
        assert_eq!(refused["isError"], true);
        assert_eq!(refused["content"][0]["text"], "read-only");
        let res = client.call_tool("current", json!({})).unwrap();
        assert_eq!(res["content"][0]["text"], "Page: Home");
    }

    #[test]
    fn streamable_http_round_trip_last_event_id_resume_reconnect_and_shutdown_cleanup() {
        let token = crate::config::generate_mcp_http_token();
        let cfg = McpHttpConfig {
            enabled: true,
            port: 0,
            allow_remote: false,
            token: token.clone(),
            allowed_origins: vec!["https://claude.ai".into()],
        };
        let (mut srv, dir) = start_test_server(cfg, McpHttpLimits::default());
        let allowlist =
            vec![McpRemoteEndpoint { name: "Local Flowie".into(), url: srv.mcp_url(), bearer_token: token.clone(), enabled: true }];

        let (mut client, init) = McpHttpClient::connect_allowed(&allowlist, &srv.mcp_url(), ClientTransport::StreamableHttp).unwrap();
        assert_eq!(init["protocolVersion"], LATEST_PROTOCOL);
        assert_eq!(init["serverInfo"]["name"], "flowie");
        assert_eq!(init["serverInfo"]["icons"].as_array().unwrap().len(), 3);
        let first_sid = client.session_id().expect("session id assigned").to_string();
        assert_eq!(srv.session_count(), 1);
        assert!(!format!("{client:?}").contains(&token), "client Debug must redact token");

        assert_eq!(client.ping().unwrap(), json!({}));
        check_tool_contract(&mut client, &init);

        // Last-Event-ID replay over GET /mcp: push two server notifications and resume after the first.
        let id1 = srv
            .push_session_notification(&first_sid, &json!({"jsonrpc": "2.0", "method": "notifications/message", "params": {"n": 1}}))
            .unwrap();
        let _id2 = srv
            .push_session_notification(&first_sid, &json!({"jsonrpc": "2.0", "method": "notifications/message", "params": {"n": 2}}))
            .unwrap();
        let replayed = client.fetch_sse_events(Some(&id1.to_string()), 1).unwrap();
        assert_eq!(replayed.len(), 1);
        let payload: Value = serde_json::from_str(&replayed[0].data).unwrap();
        assert_eq!(payload["params"]["n"], 2);

        // Force-expire the session on the server; client sees 404, re-initializes automatically, and succeeds!
        assert!(srv.drop_session(&first_sid));
        let res_after_reconnect = client.call_tool("current", json!({})).unwrap();
        assert_eq!(res_after_reconnect["content"][0]["text"], "Page: Home");
        let second_sid = client.session_id().unwrap().to_string();
        assert_ne!(second_sid, first_sid);
        assert_eq!(srv.session_count(), 1);

        // A 404 on a stateless request does not mean the session expired. Never replay it.
        let endpoint = client.endpoint_url.clone();
        client.endpoint_url.push_str("/missing");
        let sid = client.session_id.take();
        let next = client.next_id.load(Ordering::Relaxed);
        let error = client.call_tool("write", json!({"ops": []})).unwrap_err();
        assert!(error.contains("404"));
        assert_eq!(client.next_id.load(Ordering::Relaxed), next + 1);
        client.endpoint_url = endpoint;
        client.session_id = sid;

        // Closing the client sends DELETE /mcp and removes the session cleanly.
        client.close();
        assert_eq!(srv.session_count(), 0);

        srv.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_http_sse_2024_11_05_round_trip() {
        let token = crate::config::generate_mcp_http_token();
        let cfg = McpHttpConfig { enabled: true, port: 0, allow_remote: false, token: token.clone(), allowed_origins: Vec::new() };
        let (mut srv, dir) = start_test_server(cfg, McpHttpLimits::default());
        let allowlist = vec![McpRemoteEndpoint { name: "Legacy".into(), url: srv.sse_url(), bearer_token: token, enabled: true }];

        let (mut client, init) = McpHttpClient::connect_allowed(&allowlist, &srv.sse_url(), ClientTransport::LegacySse).unwrap();
        assert_eq!(init["protocolVersion"], "2024-11-05");
        assert_eq!(init["serverInfo"]["name"], "flowie");
        check_tool_contract(&mut client, &init);

        // Simulate a stale POST endpoint. Even a remote tool named "read" is not known to be pure.
        client.legacy.as_mut().unwrap().post_url.push_str("-expired");
        let next = client.next_id.load(Ordering::Relaxed);
        let error = client.call_tool("read", json!({})).unwrap_err();
        assert!(error.contains("check before retrying"));
        assert_eq!(client.next_id.load(Ordering::Relaxed), next + 1);
        assert_eq!(client.ping().unwrap(), json!({}));

        client.close();
        srv.shutdown();
        assert_eq!(srv.session_count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn server_enforces_origin_403_host_403_auth_401_body_limit_and_client_ssrf_guard() {
        let token = crate::config::generate_mcp_http_token();
        let cfg = McpHttpConfig {
            enabled: true,
            port: 0,
            allow_remote: false,
            token: token.clone(),
            allowed_origins: vec!["https://claude.ai".into()],
        };
        let limits = McpHttpLimits { max_body_bytes: 1024, sse_idle_timeout: Duration::from_secs(2), ..McpHttpLimits::default() };
        let (mut srv, dir) = start_test_server(cfg, limits);
        let agent = ureq::AgentBuilder::new().redirects(0).build();
        let init_body = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":LATEST_PROTOCOL}}).to_string();

        // 1. Missing Bearer token -> 401
        let err = agent.post(&srv.mcp_url()).set("Content-Type", "application/json").send_string(&init_body).unwrap_err();
        assert!(matches!(err, ureq::Error::Status(401, _)), "expected 401, got {err}");

        // 2. Bad Origin -> 403
        let err = agent
            .post(&srv.mcp_url())
            .set("Content-Type", "application/json")
            .set("Authorization", &format!("Bearer {token}"))
            .set("Origin", "https://evil.example")
            .send_string(&init_body)
            .unwrap_err();
        assert!(matches!(err, ureq::Error::Status(403, _)), "expected 403 for bad Origin, got {err}");

        // 3. Allowlisted Origin -> 200
        let ok = agent
            .post(&srv.mcp_url())
            .set("Content-Type", "application/json")
            .set("Authorization", &format!("Bearer {token}"))
            .set("Origin", "https://claude.ai")
            .send_string(&init_body)
            .unwrap();
        assert_eq!(ok.status(), 200);

        // 4. DNS rebinding Host -> 403
        let err = agent
            .post(&srv.mcp_url())
            .set("Content-Type", "application/json")
            .set("Authorization", &format!("Bearer {token}"))
            .set("Host", "attacker.example")
            .send_string(&init_body)
            .unwrap_err();
        assert!(matches!(err, ureq::Error::Status(403, _)), "expected 403 for DNS rebinding Host, got {err}");

        // 5. Oversized body (> 1024 B) -> 413
        let huge = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"ping","params":{{"x":"{}"}}}}"#, "a".repeat(2048));
        let err = agent
            .post(&srv.mcp_url())
            .set("Content-Type", "application/json")
            .set("Authorization", &format!("Bearer {token}"))
            .send_string(&huge)
            .unwrap_err();
        assert!(matches!(err, ureq::Error::Status(413, _)), "expected 413 for oversized body, got {err}");

        // 6. Client SSRF protection: refuses unlisted, disabled, non-http, and cross-origin redirects.
        let allowlist = vec![McpRemoteEndpoint { name: "Disabled".into(), url: srv.mcp_url(), bearer_token: token, enabled: false }];
        assert!(McpHttpClient::connect_allowed(&allowlist, &srv.mcp_url(), ClientTransport::StreamableHttp).is_err());
        assert!(
            McpHttpClient::connect_allowed(&allowlist, "http://169.254.169.254/latest/meta-data", ClientTransport::StreamableHttp).is_err()
        );
        assert!(validate_endpoint_url("file:///etc/passwd").is_err());
        assert!(resolve_same_origin_endpoint("http://127.0.0.1:9000/sse", "http://169.254.169.254/messages").is_err());
        assert_eq!(
            resolve_same_origin_endpoint("http://127.0.0.1:9000/sse", "/messages?sessionId=abc").unwrap(),
            "http://127.0.0.1:9000/messages?sessionId=abc"
        );

        // 7. Shutdown clears all remaining sessions.
        assert!(srv.session_count() >= 1);
        srv.shutdown();
        assert_eq!(srv.session_count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
