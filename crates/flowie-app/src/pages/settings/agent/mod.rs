//! Agent settings tab: access mode, follow-edits toggle, copyable MCP client configs.

#[cfg(all(not(target_family = "wasm"), not(target_os = "ios")))]
#[path = "native.rs"]
mod host;
#[cfg(any(target_family = "wasm", target_os = "ios"))]
#[path = "web.rs"]
mod host;
