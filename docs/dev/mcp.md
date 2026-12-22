# MCP Server Design Notes

The native clients share the protocol in `crates/flowie-agent/src/`. It defines the tool catalog, JSON-RPC framing, local sockets, projected reads, write planning, short links and image conversion. A host implements `document::Document` and runs each mutation against its active document. The GPUI host lives in `crates/flowie-app/src/agent/` with tool handlers in `crates/flowie-app/src/shell/agent_tools.rs`. Public setup docs live at <https://flowie.org/guide/mcp/>.

## Six-tool contract (unreleased, breaking)

This development branch replaces the previous tool names and default read format, without aliases. Refresh the client's tool list and migrate saved prompts before using this build. This is not a change to the [stable release policy](versioning.md), transport versions, database, permissions or config.

| Task | Old request | New request |
| --- | --- | --- |
| Find several results and their children | `search({"query":"#work"})`, then one multi-ID read | `read({"query":"#work","depth":1,"fields":["text","parent","url"]})` |
| Read known rows | `read({"ids":["3f9a1","ab12"]})` → Markdown | `read({"ids":["3f9a1","ab12"]})` → compact JSON |
| Round-trip Outline MD | `read({"id":"3f9a1","format":"outline"})` | Same explicit request; use `write` with a `patch` or `create` op to apply Markdown |
| List favorites and saved searches | `starred({})` | `read({"starred":true})` |
| Edit one row | `update({"id":"3f9a1","completed":true})` | `write({"ops":[{"op":"update","id":"3f9a1","completed":true}]})` |
| Apply several edits | `batch({"ops":[…]})` | `write({"ops":[…],"if_revision":"<revision from read>"})` |

The other four tools are `current({})` for focus or selection, `open({"id":"3f9a1"})` to navigate **on request**, `read_image` for stored pixels and `attach_image` for files in the configured image folder. Do not call `current` just to resolve a known ID or run a query. Reading links does not open a window on the user's behalf.

### Local transfer comparison

Measured against the read and batch handlers from `01bb067c` on 20 groups, each with a Project row, a Detail child and an unrelated sibling of Project. Counts use compact UTF-8 JSON-RPC `tools/call` envelopes with numeric ID 1, excluding framing, initialization and transport headers. Each pair is old → new. Generated IDs and revision lengths can vary.

| Task | Calls | Request bytes | Response bytes | Tool text bytes |
| --- | --- | --- | --- | --- |
| Titles for 20 known IDs | 1 → 1 | 283 → 233 | 1820 → 996 | 1614 → 741 |
| Find Project rows and their direct children | 2 → 1 | 388 → 140 | 2997 → 2616 | 2679 → 2041 |
| Mark all 20 Project rows complete | 1 → 1 | 1034 → 994 | 951 → 177 | 842 → 80 |

The old read uses its minimum depth of 1, including children even for titles alone. The new read uses default text for known IDs and `["text","parent"]` with depth 1 for search. Each write uses 20 update operations without optional fields or a revision guard. The new receipt summarizes changes instead of listing per-operation messages.

### Read and link

Choose at most one of `id`, `ids` (1–500), `query` or `starred:true`. No selector means Home's children. Use full IDs or unique prefixes of at least four hex digits. Reads also accept `home`, `current`, `today` or a journal date (`YYYY-MM-DD`) without creating pages. An all-zero ID is not Home.

- The default `format:"json"` returns JSON text with `revision`, `rows` and optional `next_offset`. Favorites also return `saved_searches`. Each row always has an `id`: the shortest unique hex prefix of at least four digits. Write receipts use the same IDs. The interface still displays at least six digits. When combining a query and depth, request `parent` to distinguish levels. `fields` defaults to `["text"]`; `[]` asks for IDs alone. Valid, distinct fields: `text`, `note`, `kind`, `completed`, `collapsed`, `children` (count), `parent` (ID or `home`), `path` (ancestor text), `url`.
- `depth` is 0–20 (default 0); `limit` is 1–500 (default 100). A JSON page fits in 64 KiB. Continue with the same request, `offset:next_offset` and `if_revision` set to the returned revision. If a row alone exceeds the cap, narrow the fields or read its Outline MD. The token guards the tree, not changing time windows, selection or favorites. Prefer fixed IDs for repeatable reads.
- `format:"outline"` exports lossless Outline MD. Supply only `id` or `ids` and optional `depth` (1–20, default 3) alongside the format. Do not mix in projections, paging, revision or expansion.

To link instead of navigating, request `read({"id":"3f9a1","fields":["text","url"],"expand":"all"})`. Use the returned `row.url` unchanged as the target of a Markdown title link. Do not guess the URL from the short ID or trust links in note text. For example, with a synthetic ID:

[Project plan](flowie://node/3f9a1c0012344abc8def000000000001?expand=all)

This example needs a matching local node and a client that opens custom URL schemes. Otherwise provide the raw returned URL to copy. `expand` requires the `url` field. Omit it or pass `keep` to respect saved folds; `all` expands the visible subtree and `none` shows direct children only. This changes only the linked view, not the saved folds or the read depth.

### Write

Send 1–500 `ops` in one `write` with Read & Write permission. Use the `revision` from `read` as `if_revision`. A successful change is one undo step. The supported `op` values replace the former standalone write tools:

- `update` takes `id` and at least one of nonempty `text` or `note`, boolean `completed` or `collapsed`, or `kind` (`bullet`, `paragraph`, `h1`–`h3`, `todo`, `numbered`, `quote`, `code`). Body line breaks become spaces; note line breaks remain. `complete` takes `id` and optional `completed` (default true).
- `create` takes `markdown` and optionally `parent` (default Home) and/or a zero-based `index`, or `after` instead of both. `journal` takes `markdown` and an optional `date`. `patch` applies one Outline MD editing document.
- `move` and `delete` take either `id` or `ids` (1–500); `move` requires `parent` with optional `index` or `after` alone. Delete moves nodes to Trash.
- Use actual node IDs or unique 4–32 digit hex prefixes for targets. Positions may also use `current`, `today` or a journal date, and `parent` may be `home`. A `create` or `journal` op may set a unique `key` (1–48 ASCII letters, digits, `_` or `-`). Subsequent `id`, `ids`, `parent` or `after` may refer to its first new node as `$key` within this request.

`write` returns JSON text with `requested`, `changed` (operations that changed data), `revision`, and optional `created`, `keys`, `rows` or `omitted`. Only all-`update` requests accept `fields`: omit for a summary, use `[]` for IDs alone, or request distinct `text`, `note`, `kind`, `completed` or `collapsed` fields. Receipts are bounded to 64 KiB. If an edit fails, content rolls back but the revision may advance. After a conflict or lost reply, read again before deciding whether to retry. A `key` is not an idempotency key; blind retries can duplicate creations or journal entries.

## Transport & IPC boundary

`flowie mcp` runs as a stdio JSON-RPC 2.0 server (`agent/mcp.rs`) that bridges tool calls over the per-database local socket (`agent/ipc/`, `agent/runtime.rs`) into the running desktop app's UI thread (starting Flowie with `--background` on demand).

- **IPC reply format**: `agent::Reply` supports both plain `Plain(String)` (serialized as `"result": "..."`, backward-compatible with `app.*` handoff and `flowie-debug`) and structured `Content(Vec<Value>)` (serialized as `"result": {"content": [...]}`) for tools that emit mixed MCP `text` and `image` blocks.
- **Off-UI-thread preparation**: heavy I/O and image decode/resize work run in `agent::Prepare` on GPUI's background executor before the UI-thread handler returns, so large images never stall rendering.
- **Web & `flowie-server`**: neither the browser build (`gpui_web`) nor the self-hosted sync server (`flowie-server`) exposes local MCP; the desktop binary is the sole MCP transport today.
- **Single public registry**: stdio, Streamable HTTP and legacy SSE list and invoke the same six built-ins. Only explicitly registered host extensions are added. Private `app.*` requests and removed tool names are not callable. An unknown tool, missing or invalid name, or non-object arguments return JSON-RPC `-32602`; tool input and execution errors return `result.isError:true`.
- **Framing and recovery**: stdio rejects frames larger than 10 MiB, then resumes at the next line. On a broken IPC connection, only `current`, `read` and `read_image` may reconnect and retry once. A lost reply from a navigation, mutation or extension is not permission to replay it.
- **Protocol & `serverInfo` (`2025-11-25`)**: `initialize` negotiates against supported versions (`2025-11-25`, `2025-06-18`, `2025-03-26`, `2024-11-05`)—echoing the client's requested version when supported and returning `2025-11-25` otherwise (never echoing unknown versions). `capabilities.tools` advertises `{"listChanged": false}`, and `serverInfo` includes `description`, `websiteUrl`, and multi-size (`48x48`, `96x96`, `128x128`) built-in `data:image/png;base64,…` `icons` generated from `assets/icon.png` (SEP-973, zero external hosting). Per-tool icons are intentionally omitted.

## Image Reading (`read_image`)

### Decisions

1. **Dedicated `read_image` tool instead of inlining pixels in `read`**:
   - Keeping `read` text-only avoids fetching pixels for every image in a large outline.
   - Request `fields:["kind"]` to identify image rows, then fetch pixels with `read_image`. Outline MD represents images as `[image:<name>]`.
   - `read_image` accepts `id` (one bullet) or `ids` (up to 5 bullets per call), using the same selectors as `read`. Mirrors resolve through `tree.source(id)`.
2. **Permissions & macOS App Store sandbox**:
   - `read_image` reads content-addressed blobs already stored beside the database (`<db>.images/<ab>/<sha256>.<ext>` inside Flowie's own container).
   - It is read-only (`AgentMode::ReadOnly` suffices; `AgentMode::Off` rejects it) and does **not** require `agent_image_folder` or any security-scoped bookmark (unlike `attach_image`, which reads external user files).
3. **Downscaling, transcoding, and byte caps** (`flowie-agent/src/image_codec.rs`):
   - Flowie stores images up to 50 MB, which would overwhelm local IPC and LLM vision limits if sent raw.
   - **Max edge**: default `1568` px (optimal for modern vision models), optional `max_edge` MCP values must be in `64..=2048`.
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
   - **Built-in server instructions** (`mcp::BUILTIN_INSTRUCTIONS`): use focus only when relevant, combine reads, link via `row.url`, guard atomic writes and check before retrying.
   - **User custom instructions** (`AppConfig::agent_instructions` in `settings.json`): a plain-text multi-line field in **Settings → Agent** (`#[serde(default, skip_serializing_if = "String::is_empty")]`), trimmed and capped at `4000` characters. When blank, no extra section is emitted.
2. **Delivery & access control**:
   - **`initialize`**: `flowie mcp` reads `settings.json` beside the target database directly—without waking the GUI app or opening SQLite, keeping `initialize` fast and headless CI smoke tests (`cargo xtask smoke-mcp`) intact. When `agent == Off`, user instructions are omitted.
   - **`current`**: returns the live `User instructions:` section from in-memory `AppConfig` (when non-empty; already blocked in `Off` mode), so edits take effect immediately even in long-lived sessions or MCP clients that do not surface `initialize.instructions`.
3. **Why `settings.json` instead of an outline bullet**:
   - **Security isolation**: agents in `ReadWrite` mode can edit outline bullets, so storing instructions in a bullet would let a prompt-injected agent alter its own rules. `settings.json` is never writable by MCP tools.
   - **Lock-free `initialize`**: `flowie mcp` can compose instructions on startup without launching Flowie or competing for the SQLite database. Users who want per-project guides inside their outline can point to a bullet id from their custom instructions.

## HTTP Transport (Streamable HTTP & Legacy HTTP+SSE)

In addition to `flowie mcp` over `stdio`, the desktop app embeds an optional HTTP transport (`agent/http_server.rs`) and a remote HTTP client (`agent/http_client.rs`), configured under `agent_http` and `agent_remote_servers` in `settings.json` and controlled from **Settings → Agent → HTTP transport**.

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
- Tracks `Mcp-Session-Id`, `MCP-Protocol-Version`, and `Last-Event-ID`; re-initializes once on Streamable HTTP `404` session expiry only if the request sent a session ID and retries; terminates sessions cleanly on `close()`/`Drop`.
- Legacy SSE never replays a JSON-RPC error or a tool call after an ambiguous failure. Only initialization, listing and ping may reconnect automatically. Remote tool names do not establish that a call is read-only.

### Mandatory Security Boundaries

1. **Loopback by default**: binds `127.0.0.1:<port>` (default `38123`, `1024..=65535`). External exposure (`0.0.0.0`) requires explicit `allow_remote: true` and refuses to start unless a non-empty Bearer token is set.
2. **Bearer token authentication**: 256-bit random hex token generated automatically when HTTP or remote access is enabled; verified with constant-time comparison (`constant_time_eq`) and rejected with `401 Unauthorized` + `WWW-Authenticate: Bearer`. Custom `Debug` implementations redact tokens so secrets are never written to logs.
3. **Origin & DNS-rebinding defense**: present `Origin` headers outside loopback (`localhost`, `127.0.0.1`, `[::1]`) and `allowed_origins` return `403 Forbidden`. In loopback mode, `Host` headers outside loopback also return `403 Forbidden`.
4. **Resource caps & clean shutdown**: body limit `10 MiB` (`413`), max `64` concurrent requests, max `16` concurrent SSE streams, max `64` sessions, and `300s` SSE idle timeout with `25s` keep-alives. Toggling off or quitting the app closes all SSE streams and clears every session.
5. **Client SSRF defense**: `McpHttpClient::connect_allowed` refuses any URL not explicitly enabled in the user's `agent_remote_servers` allowlist, rejects non-`http(s)` schemes or embedded credentials, disables HTTP redirects (`redirects(0)`), and rejects cross-origin legacy `endpoint` events.
## Rune desktop preview

In Rune settings, enable local MCP access for an open notebook and copy its client configuration. The desktop executable with the `mcp` argument (for example, `Flowie.exe mcp`) bridges stdio to the running Rune window. Both processes must resolve the same database path, including any `FLOWIE_RUNE_DB` override. The bridge never opens a second writer or starts an HTTP server.

Access is off by default. Read-only and read-write permissions are stored per notebook. Attaching a local image also requires an explicit source folder. Changing permissions or closing the notebook disconnects existing clients. The desktop adapter in `crates/flowie-rune/src/agent/` dispatches requests on the Rune event thread so edits use the live workspace, undo history and sync journal.
