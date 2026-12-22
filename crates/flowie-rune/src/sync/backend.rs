//! Stop new requests on both worker lanes, including image transfers and delayed retries.
//! Keep response bodies and transport diagnostics out of the UI and the document engine.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use flowie_sync::{Backend, ChangeBatch, Envelope, SaveResult};

pub(super) struct Guarded<B> {
    backend: B,
    live: Arc<AtomicBool>,
}

impl<B: Backend> Guarded<B> {
    pub(super) fn new(backend: B, live: Arc<AtomicBool>) -> Self {
        Self { backend, live }
    }

    fn request<T>(&mut self, call: impl FnOnce(&mut B) -> Result<T, String>) -> Result<T, String> {
        if !self.live.load(Ordering::Acquire) {
            return Err("Sync stopped".into());
        }
        let result = call(&mut self.backend);
        // Stop can race an already running fetch. Discard its bytes before the
        // driver can stage images in the old workspace's attachment directory.
        if !self.live.load(Ordering::Acquire) {
            return Err("Sync stopped".into());
        }
        result.map_err(|_| "Sync request failed".into())
    }
}

impl<B: Backend> Backend for Guarded<B> {
    fn set_wait(&mut self, wait: Duration) {
        self.backend.set_wait(wait);
    }

    fn modify(&mut self, saves: Vec<Envelope>) -> Result<Vec<SaveResult>, String> {
        let mut results = self.request(|backend| backend.modify(saves))?;
        for result in &mut results {
            if let SaveResult::Failed { error, .. } = result {
                *error = "Sync request failed".into();
            }
        }
        Ok(results)
    }

    fn changes(&mut self, cursor: Option<&str>, limit: usize) -> Result<ChangeBatch, String> {
        self.request(|backend| backend.changes(cursor, limit))
    }

    fn has_blob(&mut self, name: &str) -> Result<bool, String> {
        self.request(|backend| backend.has_blob(name))
    }

    fn put_blob(&mut self, name: &str, bytes: Vec<u8>) -> Result<(), String> {
        self.request(|backend| backend.put_blob(name, bytes))
    }

    fn get_blob(&mut self, name: &str) -> Result<Option<Vec<u8>>, String> {
        self.request(|backend| backend.get_blob(name))
    }
}
