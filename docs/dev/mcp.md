# MCP Server Design Notes

Internal design decisions for Flowie's local MCP server (`crates/flowie-app/src/agent/`, tool handlers in `crates/flowie-app/src/shell/agent_tools.rs`). Public user setup docs live at <https://flowie.org/guide/mcp/>.

## Transport & IPC boundary

`flowie mcp` runs as a stdio JSON-RPC 2.0 server (`agent/mcp.rs`) that bridges tool calls over the per-database local socket (`agent/ipc/`, `agent/runtime.rs`) into the running desktop app's UI thread (starting Flowie with `--background` on demand).

- **IPC reply format**: `agent::Reply` supports both plain `Plain(String)` (serialized as `"result": "..."`, backward-compatible with `app.*` handoff and `flowie-debug`) and structured `Content(Vec<Value>)` (serialized as `"result": {"content": [...]}`) for tools that emit mixed MCP `text` and `image` blocks.
- **Off-UI-thread preparation**: heavy I/O and image decode/resize work run in `agent::Prepare` on GPUI's background executor before the UI-thread handler returns, so large images never stall rendering.
- **Web & `flowie-server`**: neither the browser build (`gpui_web`) nor the self-hosted sync server (`flowie-server`) exposes local MCP; the desktop binary is the sole MCP transport today.
- **Compatibility**: tool schemas and `settings.json` changes are strictly additive.
- **Protocol & `serverInfo` (`2025-11-25`)**: `initialize` negotiates against supported versions (`2025-11-25`, `2025-06-18`, `2025-03-26`, `2024-11-05`)—echoing the client's requested version when supported and returning `2025-11-25` otherwise (never echoing unknown versions). `capabilities.tools` advertises `{"listChanged": false}`, and `serverInfo` includes `description`, `websiteUrl`, and multi-size (`48x48`, `96x96`, `128x128`) built-in `data:image/png;base64,…` `icons` generated from `assets/icon.png` (SEP-973, zero external hosting). Per-tool icons are intentionally omitted.

## Image Reading (`read_image`)

### Decisions

1. **Dedicated `read_image` tool instead of inlining pixels in `read`**:
   - Keeping `read` text-only preserves backward compatibility and avoids unexpected vision-token blowups when scanning pages containing many screenshots.
   - `read` marks image bullets with `[id:…, image W×H]` (and `[image:<name>]` in `format: "outline"`), so agents can inspect metadata first and selectively fetch pixels with `read_image`.
   - `read_image` accepts `id` (one bullet) or `ids` (up to 5 bullets per call), matching `read` and `move`. Mirrors resolve through `tree.source(id)`.
2. **Permissions & macOS App Store sandbox**:
   - `read_image` reads content-addressed blobs already stored beside the database (`<db>.images/<ab>/<sha256>.<ext>` inside Flowie's own container).
   - It is read-only (`AgentMode::ReadOnly` suffices; `AgentMode::Off` rejects it) and does **not** require `agent_image_folder` or any security-scoped bookmark (unlike `attach_image`, which reads external user files).
3. **Downscaling, transcoding, and byte caps** (`agent/image_codec.rs`):
   - Flowie stores images up to 50 MB, which would overwhelm local IPC and LLM vision limits if sent raw.
   - **Max edge**: default `1568` px (optimal for modern vision models), optional `max_edge` parameter clamped to `64..=2048`.
   - **Pass-through fast path**: raster images (`image/png`, `image/jpeg`, `image/gif`, `image/webp`) already within `max_edge` on both axes and `<= 1.5 MB` raw are base64-encoded without decoding or quality loss.
   - **Resize / re-encode**: larger images decode via `image` (already in GPUI's dependency graph) and resize proportionally with `CatmullRom`. Non-JPEG inputs try lossless PNG first (keeping UI screenshots and diagrams sharp); JPEG inputs or PNGs exceeding `1.5 MB` fall back to JPEG (flattening alpha onto white, quality `85 → 75 → 60`, shrinking the edge further only if still over cap).
   - **Per-call caps**: at most `5` images and `4 MB` total raw payload (`~5.3 MB` base64) per call.
4. **SVG handling**:
   - Most MCP vision clients reject `image/svg+xml` inside MCP `image` blocks, so by default `read_image` rasterizes SVGs to PNG off the UI thread via `resvg`/`usvg` (already in GPUI's dependency graph, loading system fonts lazily once per process and disabling external file-path `<image href>` resolution while preserving embedded `data:` URIs).
   - SVGs render onto an opaque white background (so dark-stroke/transparent-canvas diagrams remain legible to vision models), scale proportionally to fit `max_edge`, and pass through the same PNG-first / JPEG-fallback / byte-cap pipeline as raster images.
   - Callers that also want the vector markup can pass optional `include_source: true` to append the UTF-8 XML source as an additional `text` block (capped at `256 KB` with an explicit truncation notice, counted toward the per-call payload limit).
5. **Missing files**:
   - Missing local blobs (e.g. pending sync or deleted files) return an explicit, actionable error naming the bullet id rather than panicking or returning empty bytes.

## Default & Custom Instructions

### Decisions

1. **Two-layer instructions**:
   - **Built-in server instructions** (`mcp::BUILTIN_INSTRUCTIONS`): concise guidance on `current`, short bullet ids, `read`/`read_image`/`attach_image`, Outline MD (`create`/`patch`), atomic `batch` edits, and single-step undo.
   - **User custom instructions** (`AppConfig::agent_instructions` in `settings.json`): a plain-text multi-line field in **Settings → Agent** (`#[serde(default, skip_serializing_if = "String::is_empty")]`), trimmed and capped at `4000` characters. When blank, no extra section is emitted.
2. **Delivery & access control**:
   - **`initialize`**: `flowie mcp` reads `settings.json` beside the target database directly—without waking the GUI app or opening SQLite, keeping `initialize` fast and headless CI smoke tests (`cargo xtask smoke-mcp`) intact. When `agent == Off`, user instructions are omitted.
   - **`current`**: returns the live `User instructions:` section from in-memory `AppConfig` (when non-empty; already blocked in `Off` mode), so edits take effect immediately even in long-lived sessions or MCP clients that do not surface `initialize.instructions`.
3. **Why `settings.json` instead of an outline bullet**:
   - **Security isolation**: agents in `ReadWrite` mode can edit outline bullets, so storing instructions in a bullet would let a prompt-injected agent alter its own rules. `settings.json` is never writable by MCP tools.
   - **Lock-free `initialize`**: `flowie mcp` can compose instructions on startup without launching Flowie or competing for the SQLite database. Users who want per-project guides inside their outline can point to a bullet id from their custom instructions.

## HTTP Transport (Streamable HTTP & Legacy HTTP+SSE)

In addition to `flowie mcp` over `stdio` (unchanged), the desktop app embeds an optional HTTP transport (`agent/http_server.rs`) and a remote HTTP client (`agent/http_client.rs`), configured under `agent_http` and `agent_remote_servers` in `settings.json` and controlled from **Settings → Agent → HTTP transport**.

### Server Endpoints

- **Streamable HTTP (`2025-11-25` / `2025-06-18` / `2025-03-26`)**:
  - `POST /mcp`: JSON-RPC 2.0 requests (`initialize`, `ping`, `tools/list`, `tools/call`) and notifications (`202 Accepted`). Assigns `Mcp-Session-Id` and `MCP-Protocol-Version` on `initialize`; returns `application/json` (or `text/event-stream` when `Accept` requests SSE only) and records events in a bounded per-session ring buffer (`128` events).
  - `GET /mcp`: opens a server-to-client SSE stream for an existing `Mcp-Session-Id`, replaying buffered events newer than `Last-Event-ID` before streaming live events.
  - `DELETE /mcp`: terminates the session (`204 No Content`) and immediately closes its active SSE streams.
- **Legacy HTTP+SSE (`2024-11-05`)**:
  - `GET /sse`: creates a legacy session, immediately emits `event: endpoint` with `/messages?sessionId=<id>`, and streams JSON-RPC responses over SSE until disconnect or timeout.
  - `POST /messages?sessionId=<id>`: accepts JSON-RPC messages (`202 Accepted`) and delivers responses on the session's `/sse` stream.
- All tool calls dispatch through the same UI-thread `agent::Job` queue and off-UI-thread `Prepare` pipeline as `stdio`, preserving live updates and single-step undo.

### Remote HTTP Client (`agent/http_client.rs`)

- Connects to remote Streamable HTTP (`POST`/`GET`/`DELETE /mcp`) or legacy HTTP+SSE (`GET /sse` + `POST /messages`) servers using `flowie_sync::http::agent_no_redirects` (native platform TLS roots, redirects disabled).
- Tracks `Mcp-Session-Id`, `MCP-Protocol-Version`, and `Last-Event-ID`; automatically re-initializes once on `404` session expiry and retries; terminates sessions cleanly on `close()`/`Drop`.

### Mandatory Security Boundaries

1. **Loopback by default**: binds `127.0.0.1:<port>` (default `38123`, `1024..=65535`). External exposure (`0.0.0.0`) requires explicit `allow_remote: true` and refuses to start unless a non-empty Bearer token is set.
2. **Bearer token authentication**: 256-bit random hex token generated automatically when HTTP or remote access is enabled; verified with constant-time comparison (`constant_time_eq`) and rejected with `401 Unauthorized` + `WWW-Authenticate: Bearer`. Custom `Debug` implementations redact tokens so secrets are never written to logs.
3. **Origin & DNS-rebinding defense**: present `Origin` headers outside loopback (`localhost`, `127.0.0.1`, `[::1]`) and `allowed_origins` return `403 Forbidden`. In loopback mode, `Host` headers outside loopback also return `403 Forbidden`.
4. **Resource caps & clean shutdown**: body limit `10 MiB` (`413`), max `64` concurrent requests, max `16` concurrent SSE streams, max `64` sessions, and `300s` SSE idle timeout with `25s` keep-alives. Toggling off or quitting the app closes all SSE streams and clears every session.
5. **Client SSRF defense**: `McpHttpClient::connect_allowed` refuses any URL not explicitly enabled in the user's `agent_remote_servers` allowlist, rejects non-`http(s)` schemes or embedded credentials, disables HTTP redirects (`redirects(0)`), and rejects cross-origin legacy `endpoint` events.
