//! Transport-agnostic sync envelope and protocol message types.
//!
//! Backends move [`Envelope`]s opaquely without interpreting `payload`, allowing older
//! clients to preserve unknown fields or forward-compatible record kinds.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Envelope wire format version written by this crate.
pub const VERSION: u32 = 1;

/// Minimal interface an envelope type exposes to [`crate::engine`] and [`crate::memory`].
pub trait WireEnvelope: Clone {
    /// Record identifier.
    fn id(&self) -> &str;
    /// Backend optimistic-concurrency version tag, if known.
    fn etag(&self) -> Option<&str>;
    /// Updates the optimistic-concurrency version tag.
    fn set_etag(&mut self, etag: Option<String>);
}

/// One replicated record as carried by a sync backend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope<K = String> {
    /// Envelope schema version ([`VERSION`]).
    pub v: u32,
    /// Record kind discriminant (for example `"node"` or a user-defined enum).
    pub kind: K,
    /// Stable record identifier.
    pub id: String,
    /// Backend version tag from the last fetch or save (`None` when unseen).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    /// Reserved for end-to-end encryption metadata (`None` means plaintext payload).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enc: Option<Value>,
    /// Opaque JSON payload.
    pub payload: Value,
}

impl<K> Envelope<K> {
    /// Constructs a plaintext version-[`VERSION`] envelope.
    pub fn new(kind: K, id: impl Into<String>, etag: Option<String>, payload: Value) -> Self {
        Self { v: VERSION, kind, id: id.into(), etag, enc: None, payload }
    }

    /// Serializes `record` into an [`Envelope`].
    pub fn from_payload<T: Serialize>(kind: K, id: impl Into<String>, etag: Option<String>, record: &T) -> Result<Self, serde_json::Error> {
        Ok(Self::new(kind, id, etag, serde_json::to_value(record)?))
    }

    /// Decodes `payload` as `T` when the envelope is unencrypted (`enc.is_none()`).
    pub fn decode_payload<T: DeserializeOwned>(&self) -> Option<T> {
        self.enc.is_none().then(|| serde_json::from_value(self.payload.clone()).ok()).flatten()
    }
}

impl<K: Clone> WireEnvelope for Envelope<K> {
    #[inline]
    fn id(&self) -> &str {
        &self.id
    }

    #[inline]
    fn etag(&self) -> Option<&str> {
        self.etag.as_deref()
    }

    #[inline]
    fn set_etag(&mut self, etag: Option<String>) {
        self.etag = etag;
    }
}

/// Outcome of a conditional save operation on a backend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "lowercase")]
pub enum SaveResult<E = Envelope<String>> {
    /// Conditional save succeeded; `etag` is the backend's new version tag.
    Saved { id: String, etag: String },
    /// Backend rejected a stale `etag` and returned its current stored envelope.
    Conflict { server: E },
    /// Save failed for a transient or transport reason; retried later.
    Failed { id: String, error: String },
}

/// Ordered batch of changes fetched since a cursor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangeBatch<E = Envelope<String>> {
    pub records: Vec<E>,
    /// Opaque continuation cursor for subsequent pulls.
    pub cursor: String,
    /// Whether additional records are immediately available beyond this batch.
    pub more: bool,
}

impl<E> Default for ChangeBatch<E> {
    fn default() -> Self {
        Self { records: Vec::new(), cursor: String::new(), more: false }
    }
}

/// Batch conditional-save request payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModifyRequest<E = Envelope<String>> {
    pub saves: Vec<E>,
}

/// Batch conditional-save response payload, one result per save in request order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModifyResponse<E = Envelope<String>> {
    pub results: Vec<SaveResult<E>>,
}
