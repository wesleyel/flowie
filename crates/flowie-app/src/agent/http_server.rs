//! Built-in MCP HTTP server:
//! - **Streamable HTTP** (`2025-11-25` / `2025-06-18` / `2025-03-26`) at `POST`/`GET`/`DELETE /mcp`,
//!   supporting JSON responses, optional SSE streams, and `Last-Event-ID` event replay.
//! - **Legacy HTTP+SSE** (`2024-11-05`) compatibility at `GET /sse` + `POST /messages?sessionId=…`.
//!
//! Security invariants:
//! - Binds `127.0.0.1` by default; `0.0.0.0` requires explicit `allow_remote: true` AND a non-empty Bearer token.
//! - Bearer tokens are checked with constant-time comparison and never logged.
//! - Non-loopback, non-allowlisted `Origin` headers are rejected with `403 Forbidden`.
//! - `Host` headers are validated against loopback in local mode (DNS rebinding protection).
//! - Request body size (`10 MiB`), concurrent requests (`64`), concurrent SSE streams (`16`),
//!   active sessions (`64`), and SSE idle timeout (`300s`) are strictly bounded.
//! - Shutdown closes all SSE streams and removes all sessions.

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use futures::stream::Stream;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::{broadcast, watch, Semaphore};

use crate::config::{AgentMode, McpHttpConfig};

use super::mcp::{initialize_result, list_tools, LATEST_PROTOCOL, SUPPORTED_PROTOCOLS};
use super::{Job, Reply, Request};

/// Maximum HTTP request body size (10 MiB — covers base64 image calls while preventing OOM).
pub const MAX_HTTP_BODY_BYTES: usize = 10 * 1024 * 1024;
/// Maximum concurrent in-flight HTTP JSON-RPC requests.
pub const MAX_CONCURRENT_REQUESTS: usize = 64;
/// Maximum concurrent open SSE streams across `/mcp` and `/sse`.
pub const MAX_SSE_STREAMS: usize = 16;
/// Maximum simultaneous MCP HTTP sessions.
pub const MAX_SESSIONS: usize = 64;
/// Maximum events retained per session for `Last-Event-ID` replay.
pub const MAX_REPLAY_EVENTS: usize = 128;
/// Default SSE idle timeout before closing an inactive stream.
pub const DEFAULT_SSE_IDLE_TIMEOUT: Duration = Duration::from_secs(300);
/// Default interval between SSE keep-alive comments.
pub const DEFAULT_SSE_KEEPALIVE: Duration = Duration::from_secs(25);

const HEADER_SESSION_ID: &str = "mcp-session-id";
const HEADER_PROTOCOL_VERSION: &str = "mcp-protocol-version";
const HEADER_LAST_EVENT_ID: &str = "last-event-id";

/// Constant-time byte-slice comparison (prevents timing leaks on Bearer tokens).
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let max_len = a.len().max(b.len());
    let mut diff = a.len() ^ b.len();
    for i in 0..max_len {
        let ab = *a.get(i).unwrap_or(&0);
        let bb = *b.get(i).unwrap_or(&0);
        diff |= (ab ^ bb) as usize;
    }
    std::hint::black_box(diff) == 0
}

/// Extract the hostname from an HTTP `Host` header (stripping optional `:port` and IPv6 brackets).
fn parse_host_header(raw: &str) -> Option<&str> {
    let s = raw.trim();
    if s.is_empty() || s.bytes().any(|b| b.is_ascii_control() || b.is_ascii_whitespace() || b == b'/' || b == b'\\') {
        return None;
    }
    if let Some(rest) = s.strip_prefix('[') {
        let close = rest.find(']')?;
        let host = &rest[..close];
        let after = &rest[close + 1..];
        if !after.is_empty() {
            let port = after.strip_prefix(':')?;
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
        }
        return (!host.is_empty()).then_some(host);
    }
    match s.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => {
            if host.is_empty() || port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Some(host)
        }
        Some(_) => None, // bare IPv6 without brackets is invalid in Host
        None => Some(s),
    }
}

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

/// Validate the HTTP `Host` header to defeat DNS rebinding attacks.
pub fn validate_host(headers: &HeaderMap, allow_remote: bool) -> Result<(), StatusCode> {
    let Some(raw) = headers.get(header::HOST) else {
        // HTTP/1.1 requires Host; reject missing Host in local loopback mode.
        return if allow_remote { Ok(()) } else { Err(StatusCode::FORBIDDEN) };
    };
    let Ok(val) = raw.to_str() else {
        return Err(StatusCode::FORBIDDEN);
    };
    let Some(host) = parse_host_header(val) else {
        return Err(StatusCode::FORBIDDEN);
    };
    if !allow_remote && !is_loopback_host(host) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(())
}

/// Normalize an HTTP origin (`scheme://host[:port]`) to lowercase scheme+host+optional port.
fn normalize_origin(raw: &str) -> Option<(String, String, Option<u16>)> {
    let s = raw.trim().trim_end_matches('/');
    let (scheme, rest) = s.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    if rest.is_empty() || rest.contains('/') || rest.contains('?') || rest.contains('#') || rest.contains('@') {
        return None;
    }
    let host = parse_host_header(rest)?;
    let port = if let Some(after_bracket) = rest.strip_prefix('[') {
        let close = after_bracket.find(']')?;
        after_bracket[close + 1..].strip_prefix(':').and_then(|p| p.parse::<u16>().ok())
    } else {
        rest.rsplit_once(':').and_then(|(_, p)| p.parse::<u16>().ok())
    };
    Some((scheme.to_ascii_lowercase(), host.to_ascii_lowercase(), port))
}

/// Validate the `Origin` header per MCP Streamable HTTP security guidelines.
///
/// Missing `Origin` is allowed (non-browser MCP clients). Present `Origin` MUST be a loopback
/// origin (`localhost` / `127.0.0.1` / `[::1]`) or explicitly listed in `allowed_origins`,
/// otherwise returns `403 Forbidden`.
pub fn validate_origin(headers: &HeaderMap, allowed_origins: &[String]) -> Result<(), StatusCode> {
    let Some(raw) = headers.get(header::ORIGIN) else {
        return Ok(());
    };
    let Ok(val) = raw.to_str() else {
        return Err(StatusCode::FORBIDDEN);
    };
    let Some((scheme, host, port)) = normalize_origin(val) else {
        return Err(StatusCode::FORBIDDEN);
    };
    if is_loopback_host(&host) {
        return Ok(());
    }
    for allowed in allowed_origins {
        if let Some((as_, ah, ap)) = normalize_origin(allowed) {
            if scheme == as_ && host == ah && port == ap {
                return Ok(());
            }
        }
    }
    Err(StatusCode::FORBIDDEN)
}

/// Verify Bearer token authentication using constant-time comparison.
///
/// - When `allow_remote` is true, a non-empty `expected_token` is mandatory and every request
///   MUST provide a matching `Authorization: Bearer <token>`.
/// - When `allow_remote` is false and `expected_token` is non-empty, requests MUST provide it.
/// - Never logs or echoes any token value.
pub fn validate_bearer_auth(headers: &HeaderMap, expected_token: &str, allow_remote: bool) -> Result<(), StatusCode> {
    let token = expected_token.trim();
    if token.is_empty() {
        return if allow_remote { Err(StatusCode::UNAUTHORIZED) } else { Ok(()) };
    }
    let Some(raw) = headers.get(header::AUTHORIZATION) else {
        return Err(StatusCode::UNAUTHORIZED);
    };
    let Ok(val) = raw.to_str() else {
        return Err(StatusCode::UNAUTHORIZED);
    };
    let Some((scheme, provided)) = val.split_once(' ') else {
        return Err(StatusCode::UNAUTHORIZED);
    };
    if !scheme.eq_ignore_ascii_case("bearer") {
        return Err(StatusCode::UNAUTHORIZED);
    }
    if constant_time_eq(provided.trim().as_bytes(), token.as_bytes()) {
        Ok(())
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

/// Pluggable tool dispatcher so the HTTP server drives either the live `AppShell` job queue
/// or a deterministic in-memory handler in tests.
pub type ToolDispatch = Arc<dyn Fn(String, Value) -> Result<Reply, String> + Send + Sync>;

/// Create a [`ToolDispatch`] backed by Flowie's live UI-thread agent job queue.
pub fn dispatch_via_agent_queue(tx: futures::channel::mpsc::UnboundedSender<Job>) -> ToolDispatch {
    Arc::new(move |method: String, params: Value| {
        if method.starts_with("app.") {
            return Err(format!("unknown tool {method}"));
        }
        let req = Request { id: json!(0), method, params, file: None, prepared_reply: None };
        let (rtx, rrx) = std::sync::mpsc::channel();
        if tx.unbounded_send((req, rtx)).is_err() {
            return Err("Flowie is not running".into());
        }
        match rrx.recv_timeout(Duration::from_secs(20)) {
            Ok(res) => res,
            Err(_) => Err("Flowie did not answer in time".into()),
        }
    })
}

/// Resource limits and timeouts for [`McpHttpServer`] (configurable for fast deterministic tests).
#[derive(Clone, Copy, Debug)]
pub struct McpHttpLimits {
    pub max_body_bytes: usize,
    pub max_concurrent_requests: usize,
    pub max_sse_streams: usize,
    pub max_sessions: usize,
    pub sse_idle_timeout: Duration,
    pub sse_keepalive: Duration,
}

impl Default for McpHttpLimits {
    fn default() -> Self {
        Self {
            max_body_bytes: MAX_HTTP_BODY_BYTES,
            max_concurrent_requests: MAX_CONCURRENT_REQUESTS,
            max_sse_streams: MAX_SSE_STREAMS,
            max_sessions: MAX_SESSIONS,
            sse_idle_timeout: DEFAULT_SSE_IDLE_TIMEOUT,
            sse_keepalive: DEFAULT_SSE_KEEPALIVE,
        }
    }
}

#[derive(Clone, Debug)]
struct SessionEvent {
    id: u64,
    payload: String,
}

struct Session {
    protocol_version: String,
    legacy_sse: bool,
    last_active: Instant,
    next_event_id: AtomicU64,
    replay: Mutex<VecDeque<SessionEvent>>,
    events_tx: broadcast::Sender<SessionEvent>,
    close_tx: watch::Sender<bool>,
}

impl Session {
    fn new(protocol_version: String, legacy_sse: bool) -> Self {
        let (events_tx, _) = broadcast::channel(MAX_REPLAY_EVENTS);
        let (close_tx, _) = watch::channel(false);
        Self {
            protocol_version,
            legacy_sse,
            last_active: Instant::now(),
            next_event_id: AtomicU64::new(1),
            replay: Mutex::new(VecDeque::with_capacity(MAX_REPLAY_EVENTS)),
            events_tx,
            close_tx,
        }
    }

    /// Record a JSON-RPC payload in the session's replay buffer and notify live SSE listeners.
    fn push_event(&self, payload: String) -> u64 {
        let id = self.next_event_id.fetch_add(1, Ordering::Relaxed);
        let ev = SessionEvent { id, payload };
        if let Ok(mut buf) = self.replay.lock() {
            if buf.len() >= MAX_REPLAY_EVENTS {
                buf.pop_front();
            }
            buf.push_back(ev.clone());
        }
        let _ = self.events_tx.send(ev);
        id
    }

    fn events_after(&self, last_id: u64) -> Vec<SessionEvent> {
        self.replay.lock().map(|buf| buf.iter().filter(|ev| ev.id > last_id).cloned().collect()).unwrap_or_default()
    }

    fn close(&self) {
        let _ = self.close_tx.send(true);
    }
}

struct ServerState {
    db_path: PathBuf,
    config: McpHttpConfig,
    limits: McpHttpLimits,
    dispatch: ToolDispatch,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    request_sem: Arc<Semaphore>,
    sse_sem: Arc<Semaphore>,
    shutdown_rx: watch::Receiver<bool>,
}

impl ServerState {
    fn create_session(&self, protocol_version: String, legacy_sse: bool) -> Result<(String, Arc<Session>), StatusCode> {
        let mut sessions = self.sessions.lock().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        if sessions.len() >= self.limits.max_sessions {
            // Evict the oldest inactive session if over capacity.
            if let Some(oldest_id) = sessions.iter().min_by_key(|(_, s)| s.last_active).map(|(k, _)| k.clone()) {
                if let Some(old) = sessions.remove(&oldest_id) {
                    old.close();
                }
            }
        }
        let id = uuid::Uuid::new_v4().to_string();
        let session = Arc::new(Session::new(protocol_version, legacy_sse));
        sessions.insert(id.clone(), Arc::clone(&session));
        Ok((id, session))
    }

    fn get_session(&self, id: &str) -> Option<Arc<Session>> {
        let mut sessions = self.sessions.lock().ok()?;
        let sess = sessions.get_mut(id)?;
        if let Some(s) = Arc::get_mut(sess) {
            s.last_active = Instant::now();
        }
        Some(Arc::clone(sess))
    }

    fn remove_session(&self, id: &str) -> bool {
        if let Ok(mut sessions) = self.sessions.lock() {
            if let Some(sess) = sessions.remove(id) {
                sess.close();
                return true;
            }
        }
        false
    }

    fn clear_all_sessions(&self) {
        if let Ok(mut sessions) = self.sessions.lock() {
            for (_, sess) in sessions.drain() {
                sess.close();
            }
        }
    }

    fn session_count(&self) -> usize {
        self.sessions.lock().map(|s| s.len()).unwrap_or(0)
    }

    fn check_security(&self, headers: &HeaderMap) -> Result<(), Response> {
        if let Err(code) = validate_host(headers, self.config.allow_remote) {
            return Err((code, "invalid Host header").into_response());
        }
        if let Err(code) = validate_origin(headers, &self.config.allowed_origins) {
            return Err((code, "origin not allowed").into_response());
        }
        if let Err(code) = validate_bearer_auth(headers, &self.config.token, self.config.allow_remote) {
            let mut resp = (code, "unauthorized").into_response();
            resp.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer realm=\"flowie-mcp\""));
            return Err(resp);
        }
        Ok(())
    }
}

fn accepts_event_stream_only(headers: &HeaderMap) -> bool {
    let Some(accept) = headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let lower = accept.to_ascii_lowercase();
    lower.contains("text/event-stream") && !lower.contains("application/json") && !lower.contains("*/*")
}

fn accepts_event_stream(headers: &HeaderMap) -> bool {
    let Some(accept) = headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()) else {
        return true;
    };
    let lower = accept.to_ascii_lowercase();
    lower.contains("text/event-stream") || lower.contains("*/*")
}

fn json_rpc_error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message.into()}})
}

fn execute_jsonrpc(state: &ServerState, msg: &Value) -> Option<(Value, Option<String>)> {
    let id = msg.get("id").cloned()?; // Notifications have no id and produce no JSON-RPC response.
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    match method {
        "initialize" => {
            let init = initialize_result(&params, &state.db_path);
            let negotiated = init.get("protocolVersion").and_then(Value::as_str).unwrap_or(LATEST_PROTOCOL).to_string();
            Some((json!({"jsonrpc": "2.0", "id": id, "result": init}), Some(negotiated)))
        }
        "ping" => Some((json!({"jsonrpc": "2.0", "id": id, "result": {}}), None)),
        "tools/list" => Some((json!({"jsonrpc": "2.0", "id": id, "result": {"tools": list_tools()}}), None)),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let res = match (state.dispatch)(name, args) {
                Ok(Reply::Plain(text)) => json!({"content": [{"type": "text", "text": text}], "isError": false}),
                Ok(Reply::Content(blocks)) => json!({"content": blocks, "isError": false}),
                Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
            };
            Some((json!({"jsonrpc": "2.0", "id": id, "result": res}), None))
        }
        _ => Some((json_rpc_error(id, -32601, format!("method not found: {method}")), None)),
    }
}

async fn handle_mcp_post(State(state): State<Arc<ServerState>>, headers: HeaderMap, body: Bytes) -> Response {
    if let Err(resp) = state.check_security(&headers) {
        return resp;
    }
    let Ok(_permit) = state.request_sem.clone().try_acquire_owned() else {
        return (StatusCode::TOO_MANY_REQUESTS, "too many concurrent requests").into_response();
    };
    if let Some(proto) = headers.get(HEADER_PROTOCOL_VERSION).and_then(|v| v.to_str().ok()) {
        if !SUPPORTED_PROTOCOLS.contains(&proto) {
            return (StatusCode::BAD_REQUEST, format!("unsupported MCP-Protocol-Version: {proto}")).into_response();
        }
    }
    let msg: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => {
            let err = json_rpc_error(Value::Null, -32700, "parse error");
            return (StatusCode::BAD_REQUEST, [(header::CONTENT_TYPE, "application/json")], err.to_string()).into_response();
        }
    };

    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let incoming_session_id = headers.get(HEADER_SESSION_ID).and_then(|v| v.to_str().ok()).map(str::to_string);

    // Handle notifications (no `id`) cleanly with 202 Accepted.
    if msg.get("id").is_none() {
        if let Some(sid) = incoming_session_id.as_deref() {
            if state.get_session(sid).is_none() {
                return (StatusCode::NOT_FOUND, "unknown MCP session").into_response();
            }
        }
        return StatusCode::ACCEPTED.into_response();
    }

    let (session_id, session, resp_json) = if method == "initialize" {
        let state_bg = Arc::clone(&state);
        let msg_bg = msg.clone();
        let Some((resp, negotiated)) = tokio::task::spawn_blocking(move || execute_jsonrpc(&state_bg, &msg_bg)).await.ok().flatten() else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        let proto = negotiated.unwrap_or_else(|| LATEST_PROTOCOL.to_string());
        let (sid, sess) = match state.create_session(proto, false) {
            Ok(pair) => pair,
            Err(code) => return code.into_response(),
        };
        (sid, sess, resp)
    } else {
        let Some(sid) = incoming_session_id else {
            return (StatusCode::BAD_REQUEST, "missing Mcp-Session-Id header").into_response();
        };
        let Some(sess) = state.get_session(&sid) else {
            return (StatusCode::NOT_FOUND, "unknown or expired MCP session").into_response();
        };
        let state_bg = Arc::clone(&state);
        let msg_bg = msg.clone();
        let Some((resp, _)) = tokio::task::spawn_blocking(move || execute_jsonrpc(&state_bg, &msg_bg)).await.ok().flatten() else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        (sid, sess, resp)
    };

    let payload = resp_json.to_string();
    let event_id = session.push_event(payload.clone());

    let mut response = if accepts_event_stream_only(&headers) {
        let sse_body = format!("id: {event_id}\nevent: message\ndata: {payload}\n\n");
        (StatusCode::OK, [(header::CONTENT_TYPE, "text/event-stream"), (header::CACHE_CONTROL, "no-cache")], sse_body).into_response()
    } else {
        (StatusCode::OK, [(header::CONTENT_TYPE, "application/json")], payload).into_response()
    };

    if let Ok(hv) = HeaderValue::from_str(&session_id) {
        response.headers_mut().insert(HEADER_SESSION_ID, hv);
    }
    if let Ok(hv) = HeaderValue::from_str(&session.protocol_version) {
        response.headers_mut().insert(HEADER_PROTOCOL_VERSION, hv);
    }
    response
}

async fn handle_mcp_get(State(state): State<Arc<ServerState>>, headers: HeaderMap) -> Response {
    if let Err(resp) = state.check_security(&headers) {
        return resp;
    }
    if !accepts_event_stream(&headers) {
        return (StatusCode::NOT_ACCEPTABLE, "Accept must allow text/event-stream").into_response();
    }
    let Some(sid) = headers.get(HEADER_SESSION_ID).and_then(|v| v.to_str().ok()).map(str::to_string) else {
        return (StatusCode::BAD_REQUEST, "missing Mcp-Session-Id header").into_response();
    };
    let Some(session) = state.get_session(&sid) else {
        return (StatusCode::NOT_FOUND, "unknown or expired MCP session").into_response();
    };
    let Ok(sse_permit) = state.sse_sem.clone().try_acquire_owned() else {
        return (StatusCode::TOO_MANY_REQUESTS, "too many active SSE streams").into_response();
    };

    let replay = headers
        .get(HEADER_LAST_EVENT_ID)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|last_id| session.events_after(last_id))
        .unwrap_or_default();

    let rx = session.events_tx.subscribe();
    let close_rx = session.close_tx.subscribe();
    let shutdown_rx = state.shutdown_rx.clone();
    let idle_timeout = state.limits.sse_idle_timeout;
    let keepalive = state.limits.sse_keepalive;

    let stream = build_sse_stream(None, replay, rx, close_rx, shutdown_rx, idle_timeout, sse_permit, None);
    let mut response = Sse::new(stream).keep_alive(KeepAlive::new().interval(keepalive).text("keep-alive")).into_response();
    if let Ok(hv) = HeaderValue::from_str(&sid) {
        response.headers_mut().insert(HEADER_SESSION_ID, hv);
    }
    response
}

async fn handle_mcp_delete(State(state): State<Arc<ServerState>>, headers: HeaderMap) -> Response {
    if let Err(resp) = state.check_security(&headers) {
        return resp;
    }
    let Some(sid) = headers.get(HEADER_SESSION_ID).and_then(|v| v.to_str().ok()) else {
        return (StatusCode::BAD_REQUEST, "missing Mcp-Session-Id header").into_response();
    };
    if state.remove_session(sid) {
        StatusCode::NO_CONTENT.into_response()
    } else {
        (StatusCode::NOT_FOUND, "unknown MCP session").into_response()
    }
}

async fn handle_legacy_sse(State(state): State<Arc<ServerState>>, headers: HeaderMap) -> Response {
    if let Err(resp) = state.check_security(&headers) {
        return resp;
    }
    let Ok(sse_permit) = state.sse_sem.clone().try_acquire_owned() else {
        return (StatusCode::TOO_MANY_REQUESTS, "too many active SSE streams").into_response();
    };
    let (sid, session) = match state.create_session("2024-11-05".to_string(), true) {
        Ok(pair) => pair,
        Err(code) => return code.into_response(),
    };
    let endpoint_event = Event::default().event("endpoint").data(format!("/messages?sessionId={sid}"));
    let rx = session.events_tx.subscribe();
    let close_rx = session.close_tx.subscribe();
    let shutdown_rx = state.shutdown_rx.clone();
    let idle_timeout = state.limits.sse_idle_timeout;
    let keepalive = state.limits.sse_keepalive;

    let cleanup = Some((Arc::clone(&state), sid));
    let stream = build_sse_stream(Some(endpoint_event), Vec::new(), rx, close_rx, shutdown_rx, idle_timeout, sse_permit, cleanup);
    Sse::new(stream).keep_alive(KeepAlive::new().interval(keepalive).text("keep-alive")).into_response()
}

#[derive(Deserialize)]
struct LegacyQuery {
    #[serde(rename = "sessionId")]
    session_id: String,
}

async fn handle_legacy_messages(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
    Query(query): Query<LegacyQuery>,
    body: Bytes,
) -> Response {
    if let Err(resp) = state.check_security(&headers) {
        return resp;
    }
    let Ok(_permit) = state.request_sem.clone().try_acquire_owned() else {
        return (StatusCode::TOO_MANY_REQUESTS, "too many concurrent requests").into_response();
    };
    let Some(session) = state.get_session(&query.session_id) else {
        return (StatusCode::NOT_FOUND, "unknown legacy SSE session").into_response();
    };
    if !session.legacy_sse {
        return (StatusCode::BAD_REQUEST, "session is not a legacy SSE session").into_response();
    }
    let msg: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => {
            let err = json_rpc_error(Value::Null, -32700, "parse error");
            return (StatusCode::BAD_REQUEST, [(header::CONTENT_TYPE, "application/json")], err.to_string()).into_response();
        }
    };
    if msg.get("id").is_none() {
        return StatusCode::ACCEPTED.into_response();
    }

    let state_bg = Arc::clone(&state);
    let msg_bg = msg.clone();
    if let Ok(Some((resp, _))) = tokio::task::spawn_blocking(move || execute_jsonrpc(&state_bg, &msg_bg)).await {
        session.push_event(resp.to_string());
    }
    StatusCode::ACCEPTED.into_response()
}

struct LegacySessionDropGuard {
    cleanup: Option<(Arc<ServerState>, String)>,
}

impl Drop for LegacySessionDropGuard {
    fn drop(&mut self) {
        if let Some((state, sid)) = self.cleanup.take() {
            state.remove_session(&sid);
        }
    }
}

fn build_sse_stream(
    initial: Option<Event>,
    replay: Vec<SessionEvent>,
    mut rx: broadcast::Receiver<SessionEvent>,
    mut close_rx: watch::Receiver<bool>,
    mut shutdown_rx: watch::Receiver<bool>,
    idle_timeout: Duration,
    permit: tokio::sync::OwnedSemaphorePermit,
    legacy_cleanup: Option<(Arc<ServerState>, String)>,
) -> impl Stream<Item = Result<Event, Infallible>> + Send + 'static {
    let (tx, stream_rx) = tokio::sync::mpsc::channel::<Result<Event, Infallible>>(64);
    tokio::spawn(async move {
        let _permit = permit;
        let _cleanup_guard = LegacySessionDropGuard { cleanup: legacy_cleanup };

        if let Some(ev) = initial {
            if tx.send(Ok(ev)).await.is_err() {
                return;
            }
        }
        for ev in replay {
            let item = Event::default().id(ev.id.to_string()).event("message").data(ev.payload);
            if tx.send(Ok(item)).await.is_err() {
                return;
            }
        }

        let sleep = tokio::time::sleep(idle_timeout);
        tokio::pin!(sleep);

        loop {
            if *close_rx.borrow() || *shutdown_rx.borrow() {
                break;
            }
            tokio::select! {
                _ = &mut sleep => break,
                _ = close_rx.changed() => {
                    if *close_rx.borrow() {
                        break;
                    }
                }
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
                recv = rx.recv() => {
                    match recv {
                        Ok(ev) => {
                            sleep.as_mut().reset(tokio::time::Instant::now() + idle_timeout);
                            let item = Event::default().id(ev.id.to_string()).event("message").data(ev.payload);
                            if tx.send(Ok(item)).await.is_err() {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
    });

    futures::stream::unfold(stream_rx, |mut rx| async move { rx.recv().await.map(|item| (item, rx)) })
}

/// Running MCP HTTP server handle. Dropping or calling [`Self::shutdown`] stops the listener,
/// closes all SSE streams, and clears all active sessions.
pub struct McpHttpServer {
    addr: SocketAddr,
    state: Arc<ServerState>,
    shutdown_tx: watch::Sender<bool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl McpHttpServer {
    /// Start the MCP HTTP server on `config.bind_host():port` (pass `port_override = Some(0)` in tests).
    pub fn start(
        db_path: PathBuf,
        config: McpHttpConfig,
        dispatch: ToolDispatch,
        limits: McpHttpLimits,
        port_override: Option<u16>,
    ) -> Result<Self, String> {
        if config.allow_remote && config.token.trim().is_empty() {
            return Err("refusing to bind MCP HTTP server externally (0.0.0.0) without a Bearer token".into());
        }
        let port = port_override.unwrap_or_else(|| config.effective_port());
        let bind_addr: SocketAddr =
            format!("{}:{port}", config.bind_host()).parse().map_err(|e| format!("invalid MCP HTTP bind address: {e}"))?;

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let state = Arc::new(ServerState {
            db_path,
            config,
            limits,
            dispatch,
            sessions: Mutex::new(HashMap::new()),
            request_sem: Arc::new(Semaphore::new(limits.max_concurrent_requests)),
            sse_sem: Arc::new(Semaphore::new(limits.max_sse_streams)),
            shutdown_rx: shutdown_rx.clone(),
        });

        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<SocketAddr, String>>();
        let state_thread = Arc::clone(&state);
        let mut shutdown_wait = shutdown_rx;

        let thread = std::thread::Builder::new()
            .name("flowie-mcp-http".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("could not start HTTP runtime: {e}")));
                        return;
                    }
                };
                rt.block_on(async move {
                    let listener = match tokio::net::TcpListener::bind(bind_addr).await {
                        Ok(l) => l,
                        Err(e) => {
                            let _ = ready_tx.send(Err(format!("could not bind {bind_addr}: {e}")));
                            return;
                        }
                    };
                    let local_addr = match listener.local_addr() {
                        Ok(a) => a,
                        Err(e) => {
                            let _ = ready_tx.send(Err(format!("could not inspect bound address: {e}")));
                            return;
                        }
                    };
                    let _ = ready_tx.send(Ok(local_addr));

                    let app = Router::new()
                        .route("/mcp", post(handle_mcp_post).get(handle_mcp_get).delete(handle_mcp_delete))
                        .route("/sse", get(handle_legacy_sse))
                        .route("/messages", post(handle_legacy_messages))
                        .layer(DefaultBodyLimit::max(state_thread.limits.max_body_bytes))
                        .with_state(Arc::clone(&state_thread));

                    let _ = axum::serve(listener, app)
                        .with_graceful_shutdown(async move {
                            while !*shutdown_wait.borrow() {
                                if shutdown_wait.changed().await.is_err() {
                                    break;
                                }
                            }
                        })
                        .await;
                    state_thread.clear_all_sessions();
                });
            })
            .map_err(|e| format!("could not spawn MCP HTTP thread: {e}"))?;

        let addr = ready_rx.recv().map_err(|_| "MCP HTTP server exited before binding".to_string())??;
        Ok(Self { addr, state, shutdown_tx, thread: Some(thread) })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn mcp_url(&self) -> String {
        format!("http://{}/mcp", self.addr)
    }

    pub fn sse_url(&self) -> String {
        format!("http://{}/sse", self.addr)
    }

    pub fn session_count(&self) -> usize {
        self.state.session_count()
    }

    /// Force-expire one session (useful for testing client reconnect behavior).
    pub fn drop_session(&self, session_id: &str) -> bool {
        self.state.remove_session(session_id)
    }

    /// Push a synthetic JSON-RPC notification into a session (useful for testing SSE delivery & resume).
    pub fn push_session_notification(&self, session_id: &str, notification: &Value) -> Option<u64> {
        self.state.get_session(session_id).map(|s| s.push_event(notification.to_string()))
    }

    pub fn shutdown(&mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        let _ = self.shutdown_tx.send(true);
        self.state.clear_all_sessions();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for McpHttpServer {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

/// Live runtime status of the desktop app's built-in MCP HTTP server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpHttpStatus {
    Stopped,
    Listening { addr: SocketAddr },
    Error(String),
}

struct ManagedInner {
    active_cfg: Option<McpHttpConfig>,
    server: Option<McpHttpServer>,
    status: McpHttpStatus,
}

/// Manages the lifecycle of Flowie's built-in MCP HTTP server as settings change.
#[derive(Clone)]
pub struct McpHttpController {
    db_path: PathBuf,
    dispatch: ToolDispatch,
    inner: Arc<Mutex<ManagedInner>>,
}

impl McpHttpController {
    pub fn new(db_path: PathBuf, dispatch: ToolDispatch) -> Self {
        Self {
            db_path,
            dispatch,
            inner: Arc::new(Mutex::new(ManagedInner { active_cfg: None, server: None, status: McpHttpStatus::Stopped })),
        }
    }

    /// Reconcile the running HTTP server with the current agent mode and HTTP config.
    pub fn apply(&self, mode: AgentMode, cfg: &McpHttpConfig) {
        let should_run = mode != AgentMode::Off && cfg.enabled;
        let Ok(mut guard) = self.inner.lock() else { return };
        if !should_run {
            if let Some(mut srv) = guard.server.take() {
                srv.shutdown();
            }
            guard.active_cfg = None;
            guard.status = McpHttpStatus::Stopped;
            return;
        }
        if guard.active_cfg.as_ref() == Some(cfg) && guard.server.is_some() {
            return;
        }
        if let Some(mut srv) = guard.server.take() {
            srv.shutdown();
        }
        match McpHttpServer::start(self.db_path.clone(), cfg.clone(), Arc::clone(&self.dispatch), McpHttpLimits::default(), None) {
            Ok(srv) => {
                let addr = srv.addr();
                guard.active_cfg = Some(cfg.clone());
                guard.server = Some(srv);
                guard.status = McpHttpStatus::Listening { addr };
            }
            Err(err) => {
                guard.active_cfg = None;
                guard.server = None;
                guard.status = McpHttpStatus::Error(err);
            }
        }
    }

    pub fn status(&self) -> McpHttpStatus {
        self.inner.lock().map(|g| g.status.clone()).unwrap_or(McpHttpStatus::Stopped)
    }

    pub fn shutdown(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(mut srv) = guard.server.take() {
                srv.shutdown();
            }
            guard.active_cfg = None;
            guard.status = McpHttpStatus::Stopped;
        }
    }
}

static LIVE_HTTP_STATUS: std::sync::OnceLock<Arc<Mutex<Option<McpHttpController>>>> = std::sync::OnceLock::new();

pub fn register_live_controller(ctrl: McpHttpController) {
    let slot = LIVE_HTTP_STATUS.get_or_init(|| Arc::new(Mutex::new(None)));
    if let Ok(mut g) = slot.lock() {
        *g = Some(ctrl);
    }
}

pub fn live_http_status() -> McpHttpStatus {
    LIVE_HTTP_STATUS
        .get()
        .and_then(|slot| slot.lock().ok())
        .and_then(|g| g.as_ref().map(McpHttpController::status))
        .unwrap_or(McpHttpStatus::Stopped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_eq_checks_content_and_length() {
        assert!(constant_time_eq(b"secret-token-123", b"secret-token-123"));
        assert!(!constant_time_eq(b"secret-token-123", b"secret-token-124"));
        assert!(!constant_time_eq(b"short", b"longer"));
        assert!(constant_time_eq(b"", b""));
    }

    #[test]
    fn host_and_origin_validation_block_dns_rebinding_and_foreign_origins() {
        let mut h = HeaderMap::new();
        // Missing Host rejected in local mode.
        assert_eq!(validate_host(&h, false), Err(StatusCode::FORBIDDEN));

        for ok_host in ["localhost", "localhost:38123", "127.0.0.1", "127.0.0.1:38123", "[::1]", "[::1]:38123"] {
            h.insert(header::HOST, HeaderValue::from_str(ok_host).unwrap());
            assert_eq!(validate_host(&h, false), Ok(()), "expected local Host {ok_host} allowed");
        }
        for bad_host in ["evil.com", "evil.com:38123", "127.0.0.1.evil.com", "localhost.attacker.test", "bad/host"] {
            h.insert(header::HOST, HeaderValue::from_str(bad_host).unwrap());
            assert_eq!(validate_host(&h, false), Err(StatusCode::FORBIDDEN), "expected Host {bad_host} rejected");
        }
        // Remote mode accepts legitimate non-loopback Host headers but still rejects malformed ones.
        h.insert(header::HOST, HeaderValue::from_static("mcp.myhost.example:443"));
        assert_eq!(validate_host(&h, true), Ok(()));
        h.insert(header::HOST, HeaderValue::from_static("bad/host"));
        assert_eq!(validate_host(&h, true), Err(StatusCode::FORBIDDEN));

        // Origin checks.
        let allowed = vec!["https://claude.ai".to_string()];
        let mut o = HeaderMap::new();
        assert_eq!(validate_origin(&o, &allowed), Ok(())); // absent Origin ok
        for ok_origin in ["http://localhost:3000", "http://127.0.0.1:8080", "http://[::1]:5173", "https://claude.ai"] {
            o.insert(header::ORIGIN, HeaderValue::from_str(ok_origin).unwrap());
            assert_eq!(validate_origin(&o, &allowed), Ok(()), "expected Origin {ok_origin} allowed");
        }
        for bad_origin in ["https://evil.example", "null", "file:///etc/passwd", "https://claude.ai.evil.com"] {
            o.insert(header::ORIGIN, HeaderValue::from_str(bad_origin).unwrap());
            assert_eq!(validate_origin(&o, &allowed), Err(StatusCode::FORBIDDEN), "expected Origin {bad_origin} rejected");
        }
    }

    #[test]
    fn remote_binding_requires_non_empty_token_and_bearer_auth_enforces_token() {
        let dir = std::env::temp_dir().join(format!("flowie-http-sec-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let dispatch: ToolDispatch = Arc::new(|_, _| Ok(Reply::Plain("ok".into())));
        let cfg = McpHttpConfig { enabled: true, port: 0, allow_remote: true, token: String::new(), allowed_origins: Vec::new() };
        let err = McpHttpServer::start(dir.join("db.sqlite"), cfg, dispatch, McpHttpLimits::default(), Some(0))
            .err()
            .expect("allow_remote without token must fail");
        assert!(err.contains("Bearer token"), "{err}");

        let mut h = HeaderMap::new();
        assert_eq!(validate_bearer_auth(&h, "tok123", true), Err(StatusCode::UNAUTHORIZED));
        assert_eq!(validate_bearer_auth(&h, "tok123", false), Err(StatusCode::UNAUTHORIZED));
        h.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer wrong"));
        assert_eq!(validate_bearer_auth(&h, "tok123", true), Err(StatusCode::UNAUTHORIZED));
        h.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer tok123"));
        assert_eq!(validate_bearer_auth(&h, "tok123", true), Ok(()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
