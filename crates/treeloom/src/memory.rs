//! In-memory backend for deterministic multi-replica testing and headless syncing.
//!
//! Follows the same conditional-save and ordered-change-feed semantics as real backends:
//! stale `etag`s return [`SaveResult::Conflict`] with the server's current envelope, and
//! [`MemoryServer::changes`] yields envelopes strictly after `cursor` in save order.

use std::collections::HashMap;

use crate::engine::Backend;
use crate::wire::{ChangeBatch, Envelope, SaveResult, WireEnvelope};

/// In-memory conditional-save and change-feed backend.
#[derive(Debug)]
pub struct MemoryServer<E = Envelope<String>> {
    records: HashMap<String, (E, u64)>,
    seq: u64,
    /// Binary blobs stored by name.
    pub blobs: HashMap<String, Vec<u8>>,
}

impl<E> Default for MemoryServer<E> {
    fn default() -> Self {
        Self { records: HashMap::new(), seq: 0, blobs: HashMap::new() }
    }
}

impl<E: WireEnvelope> MemoryServer<E> {
    /// Creates an empty in-memory backend.
    pub fn new() -> Self {
        Self::default()
    }

    /// Conditionally saves envelopes against their `etag` (`None` for unseen records).
    pub fn modify(&mut self, saves: Vec<E>) -> Vec<SaveResult<E>> {
        saves
            .into_iter()
            .map(|mut save| {
                let stored = self.records.get(save.id());
                let current = stored.map(|(e, _)| e.etag().unwrap_or_default().to_string());
                if save.etag().map(str::to_string) != current {
                    return match stored {
                        Some((server, _)) => SaveResult::Conflict { server: server.clone() },
                        // Client carried an etag for a record the server doesn't have: accept as new.
                        None => self.store(save),
                    };
                }
                save.set_etag(None);
                self.store(save)
            })
            .collect()
    }

    fn store(&mut self, mut save: E) -> SaveResult<E> {
        self.seq += 1;
        let etag = self.seq.to_string();
        save.set_etag(Some(etag.clone()));
        let id = save.id().to_string();
        self.records.insert(id.clone(), (save, self.seq));
        SaveResult::Saved { id, etag }
    }

    /// Returns records saved strictly after `cursor`, oldest first, at most `limit`.
    pub fn changes(&self, cursor: Option<&str>, limit: usize) -> ChangeBatch<E> {
        let since: u64 = cursor.and_then(|c| c.parse().ok()).unwrap_or(0);
        let mut newer: Vec<&(E, u64)> = self.records.values().filter(|(_, seq)| *seq > since).collect();
        newer.sort_by_key(|(_, seq)| *seq);
        let more = newer.len() > limit;
        newer.truncate(limit);
        let cursor = newer.last().map_or(since, |(_, seq)| *seq).to_string();
        ChangeBatch { records: newer.into_iter().map(|(e, _)| e.clone()).collect(), cursor, more }
    }

    /// Number of stored records.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Returns `true` if no records are stored.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

impl<E: WireEnvelope> Backend<E> for MemoryServer<E> {
    fn modify(&mut self, saves: Vec<E>) -> Result<Vec<SaveResult<E>>, String> {
        Ok(MemoryServer::modify(self, saves))
    }

    fn changes(&mut self, cursor: Option<&str>, limit: usize) -> Result<ChangeBatch<E>, String> {
        Ok(MemoryServer::changes(self, cursor, limit))
    }

    fn has_blob(&mut self, name: &str) -> Result<bool, String> {
        Ok(self.blobs.contains_key(name))
    }

    fn put_blob(&mut self, name: &str, bytes: Vec<u8>) -> Result<(), String> {
        self.blobs.insert(name.to_string(), bytes);
        Ok(())
    }

    fn get_blob(&mut self, name: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.blobs.get(name).cloned())
    }
}
