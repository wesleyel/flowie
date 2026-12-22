//! The browser runs the same queue as the native sync worker. Only the
//! transport runs asynchronously. Answers always return to the Rune event loop.
use flowie_core::images::{BlobInfo, MAX_BYTES};
use flowie_doc::{
    SyncPhase, Workspace,
    sync_queue::{Answer, BATCH, Call, SyncQueue},
};
use flowie_sync::{
    ChangeBatch, Envelope, SaveResult, blob_name,
    wire::{ModifyRequest, ModifyResponse},
};
use js_sys::{Promise, Uint8Array};
use rune::AppHandle;
use std::{
    cell::RefCell,
    collections::HashSet,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use wasm_bindgen::{JsCast, prelude::*};
use wasm_bindgen_futures::{JsFuture, spawn_local};

use super::{State, ZONE};
use crate::web::images;

#[wasm_bindgen(module = "/web/sync.js")]
extern "C" {
    type Transport;
    #[wasm_bindgen(constructor)]
    fn new(base: &str, token: &str) -> Transport;
    #[wasm_bindgen(method)]
    fn stop(this: &Transport);
    #[wasm_bindgen(catch, method)]
    fn delay(this: &Transport, ms: u32) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch, method)]
    fn request(this: &Transport, method: &str, path: &str, body: JsValue, limit: u32) -> Result<Promise, JsValue>;
}

const FAILED: &str = "Sync request failed";
// Same payload ceiling as flowie-server. Limit individual image transfers
// further to the exact size accepted by the document.
const JSON_LIMIT: usize = 64 * 1024 * 1024;
const LONG_POLL: Duration = Duration::from_secs(30);

struct Client {
    transport: Transport,
    live: Arc<AtomicBool>,
    uploaded: RefCell<HashSet<String>>,
}

impl Client {
    fn check(&self) -> Result<(), String> {
        if self.live.load(Ordering::Acquire) { Ok(()) } else { Err(FAILED.into()) }
    }

    async fn request(&self, method: &str, path: &str, body: Option<&[u8]>, limit: usize) -> Result<Option<Vec<u8>>, String> {
        self.check()?;
        // A growing Wasm memory can detach a view while fetch is reading it.
        let data = body.map_or(JsValue::NULL, |bytes| Uint8Array::from(bytes).into());
        let promise = self.transport.request(method, path, data, limit as u32).map_err(|_| FAILED)?;
        let value = JsFuture::from(promise).await.map_err(|_| FAILED)?;
        self.check()?;
        if value.is_null() {
            return Ok(None);
        }
        let bytes = value.dyn_into::<Uint8Array>().map_err(|_| FAILED)?;
        if bytes.length() as usize > limit {
            return Err(FAILED.into());
        }
        Ok(Some(bytes.to_vec()))
    }

    async fn save(&self, saves: Vec<Envelope>) -> Result<Vec<SaveResult>, String> {
        for name in saves.iter().filter_map(Envelope::image) {
            self.check()?;
            let remote = blob_name(&name);
            if self.uploaded.borrow().contains(&remote) {
                continue;
            }
            let Some(bytes) = images::read(&name).await.map_err(|_| FAILED)? else { continue };
            let path = format!("/v1/blobs/{remote}");
            if self.request("HEAD", &path, None, 0).await?.is_none() {
                self.request("PUT", &path, Some(&bytes), 0).await?;
            }
            self.uploaded.borrow_mut().insert(remote);
        }
        let path = format!("/v1/zones/{ZONE}/modify");
        let request = ModifyRequest { saves };
        let body = serde_json::to_vec(&request).map_err(|_| FAILED)?;
        let bytes = self.request("POST", &path, Some(&body), JSON_LIMIT).await?.ok_or(FAILED)?;
        let mut reply: ModifyResponse = serde_json::from_slice(&bytes).map_err(|_| FAILED)?;
        // Every attempted ID needs exactly one acknowledgement. Never leave
        // records pending in the engine because the server truncated a reply.
        super::check_results(&request.saves, &mut reply.results)?;
        Ok(reply.results)
    }

    async fn fetch(&self, cursor: Option<String>, wait: Duration) -> Result<(ChangeBatch, Vec<BlobInfo>), String> {
        let path = super::changes_path(cursor.as_deref(), BATCH, wait);
        let bytes = self.request("GET", &path, None, JSON_LIMIT).await?.ok_or(FAILED)?;
        let batch: ChangeBatch = serde_json::from_slice(&bytes).map_err(|_| FAILED)?;
        if batch.more && (batch.records.is_empty() || Some(&batch.cursor) == cursor.as_ref()) {
            return Err(FAILED.into());
        }
        let mut blobs = Vec::new();
        let mut seen = HashSet::new();
        for name in batch.records.iter().filter_map(Envelope::image) {
            self.check()?;
            if !seen.insert(name.clone()) {
                continue;
            }
            // A previous pass may have persisted the bytes and then stopped
            // before this batch was acknowledged by the document.
            if let Some(info) = images::stored(&name).await.map_err(|_| FAILED)? {
                blobs.push(info);
                continue;
            }
            let remote = blob_name(&name);
            let path = format!("/v1/blobs/{remote}");
            if let Some(bytes) = self.request("GET", &path, None, MAX_BYTES).await? {
                // Wait for the IndexedDB commit before advancing the cursor.
                let info = images::keep_remote(&bytes, &remote).await.map_err(|_| FAILED)?.ok_or(FAILED)?;
                blobs.push(info);
                self.check()?;
            }
        }
        Ok((batch, blobs))
    }

    async fn run(&self, delay: Duration, call: Call) -> Answer {
        let ready = async {
            if !delay.is_zero() {
                let promise = self.transport.delay(delay.as_millis() as u32).map_err(|_| FAILED)?;
                JsFuture::from(promise).await.map_err(|_| FAILED)?;
            }
            self.check()
        }
        .await;
        match call {
            Call::Save(saves) => {
                let ids = saves.iter().map(|e| e.id.clone()).collect();
                Answer::Saved(
                    async {
                        ready?;
                        self.save(saves).await
                    }
                    .await,
                    ids,
                )
            }
            Call::Fetch { cursor, wait } => Answer::Fetched(
                async {
                    ready?;
                    self.fetch(cursor, wait).await
                }
                .await,
            ),
        }
    }
}

pub(super) struct SyncDriver {
    queue: SyncQueue,
    answers: Vec<Answer>,
    client: Rc<Client>,
    handle: AppHandle<State>,
}

impl Drop for SyncDriver {
    fn drop(&mut self) {
        self.client.live.store(false, Ordering::Release);
        self.client.transport.stop();
    }
}

impl SyncDriver {
    pub(super) fn start(base: &str, token: &str, live: Arc<AtomicBool>, handle: AppHandle<State>) -> Self {
        let client = Rc::new(Client { transport: Transport::new(base, token), live, uploaded: RefCell::default() });
        Self { queue: SyncQueue::default(), answers: Vec::new(), client, handle }
    }

    pub(super) fn phase(&self, ws: &Workspace) -> SyncPhase {
        self.queue.phase(ws)
    }

    pub(super) fn hold_saves(&mut self) {
        self.queue.hold_saves()
    }

    pub(super) fn release_saves(&mut self) {
        self.queue.release_saves()
    }

    pub(super) fn caught_up(&self) -> bool {
        self.queue.caught_up()
    }

    pub(super) fn received(&self) -> usize {
        self.queue.received()
    }

    pub(super) fn pump(&mut self, ws: &mut Workspace) -> bool {
        self.queue.pump(ws, self.answers.drain(..), LONG_POLL, |delay, call| {
            let client = Rc::clone(&self.client);
            let handle = self.handle.clone();
            spawn_local(async move {
                let answer = client.run(delay, call).await;
                let live = client.live.clone();
                if !live.load(Ordering::Acquire) {
                    return;
                }
                handle.update(move |state, _| {
                    let Some(session) = &mut state.sync.session else { return };
                    if !Arc::ptr_eq(&session.live, &live) || !live.load(Ordering::Acquire) {
                        return;
                    }
                    session.driver.answers.push(answer);
                    // The same IME and unfinished tutorial guards apply to both platforms.
                    super::pump(state);
                });
            });
            true
        })
    }
}
