//! Agent interface. The running app listens on a local IPC socket (Unix
//! domain socket on Unix, named pipe on Windows) for newline-delimited JSON
//! requests `{"id", "method", "params"}` and answers `{"id", "result"}` or
//! `{"id", "error"}`. Requests run on the UI thread through the same code
//! paths as keyboard edits, so changes show up live, persist normally, and
//! each request is a single undo step.
//! `ipc.rs` owns the socket, which also keeps Flowie to one instance per
//! database; `flowie mcp` (see `mcp.rs`) bridges it to MCP over stdio.

#[cfg(not(target_family = "wasm"))]
pub(crate) mod ipc;
#[cfg(not(target_family = "wasm"))]
pub mod mcp;
#[cfg(not(target_family = "wasm"))]
mod runtime;

#[cfg(all(not(target_family = "wasm"), feature = "debug-api"))]
pub(crate) use runtime::start_sync;
#[cfg(not(target_family = "wasm"))]
pub use runtime::{claim, hand_off, start, Claim, FileRead, Listener, Prepare, Request, APP_ACTIVATE, APP_CAPTURE, APP_OPEN};
