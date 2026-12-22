//! Native MCP protocol and local transport shared by the desktop hosts.
//! UI dispatch, consent and opening or mutating a document belong to the host.
#![cfg(not(target_family = "wasm"))]

use serde_json::Value;

pub mod document;
pub mod folder;
pub mod image_codec;
pub mod ipc;
pub mod mcp;
pub mod selection;
pub mod write;

/// Result of an agent request over the local IPC socket.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// Plain text reply (serialized as `"result": "..."` for backward compatibility).
    Plain(String),
    /// Structured MCP `content` blocks (serialized as `"result": {"content": [...]}`).
    Content(Vec<Value>),
}

impl Reply {
    pub fn into_text(self) -> Result<String, String> {
        match self {
            Reply::Plain(text) => Ok(text),
            Reply::Content(_) => Err("expected text reply, got structured content".into()),
        }
    }
}
