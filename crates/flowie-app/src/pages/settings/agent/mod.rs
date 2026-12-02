//! Agent settings tab: access mode, follow-edits toggle, copyable MCP client configs.

#[cfg(not(target_family = "wasm"))]
#[path = "native.rs"]
mod host;
#[cfg(target_family = "wasm")]
#[path = "web.rs"]
mod host;
