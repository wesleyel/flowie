use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use flowie_core::images::BlobInfo;
use flowie_doc::{SyncPhase, Workspace};
use flowie_sync::wire::{ModifyRequest, ModifyResponse};
use flowie_sync::{blob_name, ChangeBatch, Engine, Envelope, RecordStore, SaveResult};
use futures::AsyncReadExt as _;
use gpui::App;
use http_client::http::Request;
use http_client::{AsyncBody, HttpClient, Json};

use super::{DriverStatus, SyncBackend, SyncConfig, SyncStatus};
use crate::app::host::web::images;

const SYNC_BATCH: usize = 200;
const MAX_BACKOFF: Duration = Duration::from_secs(60);
const LONG_POLL: Duration = Duration::from_secs(30);

enum Answer {
    Saved(Result<Vec<SaveResult>, String>, Vec<String>),
    Fetched(Result<(ChangeBatch, Vec<BlobInfo>), String>),
}

fn backoff(failures: u32) -> Duration {
    match failures {
        0 => Duration::ZERO,
        n => Duration::from_secs(1 << (n - 1).min(6)).min(MAX_BACKOFF),
    }
}

fn encode_query_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

async fn read_response_bytes(mut body: AsyncBody) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    body.read_to_end(&mut out).await.map_err(|e| e.to_string())?;
    Ok(out)
}

async fn http_has_blob(http: &dyn HttpClient, base: &str, token: &str, remote: &str) -> Result<bool, String> {
    let req = Request::head(format!("{base}/v1/blobs/{remote}"))
        .header("Authorization", format!("Bearer {token}"))
        .body(AsyncBody::empty())
        .map_err(|e| e.to_string())?;
    let resp = http.send(req).await.map_err(|e| format!("couldn't reach the server: {e}"))?;
    let status = resp.status().as_u16();
    if status == 404 {
        Ok(false)
    } else if (200..300).contains(&status) {
        Ok(true)
    } else {
        let body = String::from_utf8_lossy(&read_response_bytes(resp.into_body()).await.unwrap_or_default()).into_owned();
        Err(format!("the server answered {status}: {}", body.trim()))
    }
}

async fn http_put_blob(http: &dyn HttpClient, base: &str, token: &str, remote: &str, bytes: Vec<u8>) -> Result<(), String> {
    let req = Request::put(format!("{base}/v1/blobs/{remote}"))
        .header("Authorization", format!("Bearer {token}"))
        .body(AsyncBody::from(bytes))
        .map_err(|e| e.to_string())?;
    let resp = http.send(req).await.map_err(|e| format!("couldn't reach the server: {e}"))?;
    let status = resp.status().as_u16();
    if (200..300).contains(&status) {
        Ok(())
    } else {
        let body = String::from_utf8_lossy(&read_response_bytes(resp.into_body()).await.unwrap_or_default()).into_owned();
        Err(format!("the server answered {status}: {}", body.trim()))
    }
}

async fn http_get_blob(http: &dyn HttpClient, base: &str, token: &str, remote: &str) -> Result<Option<Vec<u8>>, String> {
    let req = Request::get(format!("{base}/v1/blobs/{remote}"))
        .header("Authorization", format!("Bearer {token}"))
        .body(AsyncBody::empty())
        .map_err(|e| e.to_string())?;
    let resp = http.send(req).await.map_err(|e| format!("couldn't reach the server: {e}"))?;
    let status = resp.status().as_u16();
    if status == 404 {
        Ok(None)
    } else if (200..300).contains(&status) {
        Ok(Some(read_response_bytes(resp.into_body()).await?))
    } else {
        let body = String::from_utf8_lossy(&read_response_bytes(resp.into_body()).await.unwrap_or_default()).into_owned();
        Err(format!("the server answered {status}: {}", body.trim()))
    }
}

async fn http_modify(http: &dyn HttpClient, base: &str, zone: &str, token: &str, saves: Vec<Envelope>) -> Result<Vec<SaveResult>, String> {
    let req = Request::post(format!("{base}/v1/zones/{zone}/modify"))
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .body(AsyncBody::from(Json(ModifyRequest { saves })))
        .map_err(|e| e.to_string())?;
    let resp = http.send(req).await.map_err(|e| format!("couldn't reach the server: {e}"))?;
    let status = resp.status().as_u16();
    let bytes = read_response_bytes(resp.into_body()).await?;
    if !(200..300).contains(&status) {
        return Err(format!("the server answered {status}: {}", String::from_utf8_lossy(&bytes).trim()));
    }
    let parsed: ModifyResponse = serde_json::from_slice(&bytes).map_err(|e| format!("the server's answer didn't parse: {e}"))?;
    Ok(parsed.results)
}

async fn http_changes(
    http: &dyn HttpClient,
    base: &str,
    zone: &str,
    token: &str,
    cursor: Option<&str>,
    wait: Duration,
) -> Result<ChangeBatch, String> {
    let mut url = format!("{base}/v1/zones/{zone}/changes?limit={SYNC_BATCH}&wait={}", wait.as_secs());
    if let Some(cursor) = cursor {
        url.push_str("&since=");
        url.push_str(&encode_query_component(cursor));
    }
    let req = Request::get(url).header("Authorization", format!("Bearer {token}")).body(AsyncBody::empty()).map_err(|e| e.to_string())?;
    let resp = http.send(req).await.map_err(|e| format!("couldn't reach the server: {e}"))?;
    let status = resp.status().as_u16();
    let bytes = read_response_bytes(resp.into_body()).await?;
    if !(200..300).contains(&status) {
        return Err(format!("the server answered {status}: {}", String::from_utf8_lossy(&bytes).trim()));
    }
    serde_json::from_slice(&bytes).map_err(|e| format!("the server's answer didn't parse: {e}"))
}

/// Async browser sync driver using `gpui_web::FetchHttpClient`.
struct WebSyncDriver {
    engine: Engine,
    base: String,
    zone: String,
    token: String,
    http: Arc<dyn HttpClient>,
    executor: gpui::BackgroundExecutor,
    wake: Rc<dyn Fn()>,
    answers: Rc<RefCell<VecDeque<Answer>>>,
    uploaded: Rc<RefCell<HashSet<String>>>,
    alive: Rc<Cell<bool>>,
    saving: bool,
    fetching: bool,
    caught_up: bool,
    save_failures: u32,
    fetch_failures: u32,
    error: Option<String>,
    holding: bool,
    received: usize,
}

impl Drop for WebSyncDriver {
    fn drop(&mut self) {
        self.alive.set(false);
    }
}

impl WebSyncDriver {
    fn start(base: &str, zone: &str, token: &str, wake: impl Fn() + 'static, cx: &App) -> Self {
        WebSyncDriver {
            engine: Engine::new(),
            base: base.trim().trim_end_matches('/').to_string(),
            zone: zone.to_string(),
            token: token.to_string(),
            http: cx.http_client(),
            executor: cx.background_executor().clone(),
            wake: Rc::new(wake),
            answers: Rc::new(RefCell::new(VecDeque::new())),
            uploaded: Rc::new(RefCell::new(HashSet::new())),
            alive: Rc::new(Cell::new(true)),
            saving: false,
            fetching: false,
            caught_up: false,
            save_failures: 0,
            fetch_failures: 0,
            error: None,
            holding: false,
            received: 0,
        }
    }
}

impl SyncBackend for WebSyncDriver {
    fn release_saves(&mut self) {
        self.holding = false;
    }

    fn caught_up(&self) -> bool {
        self.caught_up
    }

    fn received(&self) -> usize {
        self.received
    }

    fn status(&self, ws: &Workspace, _through: &str) -> DriverStatus {
        let phase = match &self.error {
            Some(error) => SyncPhase::Offline(error.clone()),
            None if self.saving || self.holding || !self.caught_up || ws.sync.has_unsent() => SyncPhase::Syncing,
            None => SyncPhase::Synced,
        };
        DriverStatus { phase, custom: None }
    }

    fn pump(&mut self, ws: &mut Workspace) -> bool {
        let revision = ws.tree.revision();
        let mut images = false;
        while let Some(answer) = self.answers.borrow_mut().pop_front() {
            match answer {
                Answer::Saved(Ok(results), _) => {
                    self.saving = false;
                    self.save_failures = 0;
                    self.engine.on_saved(ws, results);
                }
                Answer::Saved(Err(error), ids) => {
                    self.saving = false;
                    self.save_failures += 1;
                    let failed = ids.into_iter().map(|id| SaveResult::Failed { id, error: error.clone() }).collect();
                    self.engine.on_saved(ws, failed);
                    self.error = Some(error);
                }
                Answer::Fetched(Ok((batch, blobs))) => {
                    self.fetching = false;
                    self.fetch_failures = 0;
                    self.caught_up = !batch.more;
                    self.received += batch.records.len();
                    images |= !blobs.is_empty();
                    for blob in blobs {
                        ws.record_blob(blob);
                    }
                    self.engine.on_fetched(ws, batch);
                }
                Answer::Fetched(Err(error)) => {
                    self.fetching = false;
                    self.fetch_failures += 1;
                    self.error = Some(error);
                }
            }
        }
        if self.save_failures == 0 && self.fetch_failures == 0 {
            self.error = None;
        }
        if !self.saving && !self.holding {
            let saves = self.engine.next_saves(ws, SYNC_BATCH);
            if !saves.is_empty() {
                self.saving = true;
                let delay = backoff(self.save_failures);
                let http = Arc::clone(&self.http);
                let executor = self.executor.clone();
                let base = self.base.clone();
                let zone = self.zone.clone();
                let token = self.token.clone();
                let uploaded = Rc::clone(&self.uploaded);
                let answers = Rc::clone(&self.answers);
                let wake = Rc::clone(&self.wake);
                let alive = Rc::clone(&self.alive);
                wasm_bindgen_futures::spawn_local(async move {
                    if !delay.is_zero() {
                        executor.timer(delay).await;
                    }
                    if !alive.get() {
                        return;
                    }
                    let ids: Vec<String> = saves.iter().map(|e| e.id.clone()).collect();
                    let result = async {
                        for name in saves.iter().filter_map(Envelope::image) {
                            let remote = blob_name(&name);
                            if uploaded.borrow().contains(&remote) || !images::has_cached(&name) {
                                continue;
                            }
                            if !http_has_blob(http.as_ref(), &base, &token, &remote).await? {
                                if let Some(bytes) = images::read_cached(&name) {
                                    http_put_blob(http.as_ref(), &base, &token, &remote, bytes).await?;
                                }
                            }
                            uploaded.borrow_mut().insert(remote);
                        }
                        http_modify(http.as_ref(), &base, &zone, &token, saves).await
                    }
                    .await;
                    if !alive.get() {
                        return;
                    }
                    answers.borrow_mut().push_back(Answer::Saved(result, ids));
                    wake();
                });
            }
        }
        if !self.fetching {
            self.fetching = true;
            let delay = backoff(self.fetch_failures);
            let wait = if self.caught_up { LONG_POLL } else { Duration::ZERO };
            let cursor = ws.cursor();
            let http = Arc::clone(&self.http);
            let executor = self.executor.clone();
            let base = self.base.clone();
            let zone = self.zone.clone();
            let token = self.token.clone();
            let answers = Rc::clone(&self.answers);
            let wake = Rc::clone(&self.wake);
            let alive = Rc::clone(&self.alive);
            wasm_bindgen_futures::spawn_local(async move {
                if !delay.is_zero() {
                    executor.timer(delay).await;
                }
                if !alive.get() {
                    return;
                }
                let result = async {
                    let batch = http_changes(http.as_ref(), &base, &zone, &token, cursor.as_deref(), wait).await?;
                    let mut got = Vec::new();
                    for name in batch.records.iter().filter_map(Envelope::image) {
                        if images::has_cached(&name) || got.iter().any(|b: &BlobInfo| b.name == name) {
                            continue;
                        }
                        let remote = blob_name(&name);
                        if let Some(bytes) = http_get_blob(http.as_ref(), &base, &token, &remote).await? {
                            got.extend(images::keep_remote(&bytes, &remote));
                        }
                    }
                    Ok((batch, got))
                }
                .await;
                if !alive.get() {
                    return;
                }
                answers.borrow_mut().push_back(Answer::Fetched(result));
                wake();
            });
        }
        images || ws.tree.revision() != revision
    }
}

pub(super) fn precheck(_config: &SyncConfig) -> Result<(), SyncStatus> {
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn start_driver(
    config: &SyncConfig,
    _ws: &Workspace,
    _db_path: Option<&Path>,
    zone: &str,
    _fresh: bool,
    first: bool,
    wake: impl Fn() + 'static,
    cx: &App,
) -> Result<Option<Box<dyn SyncBackend>>, SyncStatus> {
    let (server, token) = (config.server.trim(), config.token.trim());
    let mut driver = WebSyncDriver::start(server, zone, token, wake, cx);
    driver.holding = first;
    Ok(Some(Box::new(driver)))
}
