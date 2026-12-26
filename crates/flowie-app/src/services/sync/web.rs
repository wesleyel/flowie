use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use flowie_core::images::BlobInfo;
use flowie_doc::sync_queue::{Answer, Call, SyncQueue, BATCH};
use flowie_doc::Workspace;
use flowie_sync::wire::{ModifyRequest, ModifyResponse};
use flowie_sync::{blob_name, ChangeBatch, Envelope, SaveResult};
use futures::AsyncReadExt as _;
use gpui::App;
use http_client::http::Request;
use http_client::{AsyncBody, HttpClient, Json};

use super::{DriverStatus, SyncBackend, SyncStatus};
use crate::config::SyncConfig;
use crate::services::session_images as images;

const LONG_POLL: Duration = Duration::from_secs(30);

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
    let mut url = format!("{base}/v1/zones/{zone}/changes?limit={BATCH}&wait={}", wait.as_secs());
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

struct WebSyncDriver {
    queue: SyncQueue,
    lane: Lane,
    answers: Rc<RefCell<VecDeque<Answer>>>,
}

/// What a request needs, which it keeps while it runs.
#[derive(Clone)]
struct Lane {
    base: Rc<str>,
    zone: Rc<str>,
    token: Rc<str>,
    http: Arc<dyn HttpClient>,
    executor: gpui::BackgroundExecutor,
    wake: Rc<dyn Fn()>,
    answers: Rc<RefCell<VecDeque<Answer>>>,
    uploaded: Rc<RefCell<HashSet<String>>>,
    /// Cleared when the driver is dropped: requests still running then answer nobody.
    alive: Rc<Cell<bool>>,
}

impl Lane {
    /// Make `call` after `delay`, then queue its answer and wake the app.
    async fn run(self, delay: Duration, call: Call) {
        if !delay.is_zero() {
            self.executor.timer(delay).await;
        }
        if !self.alive.get() {
            return;
        }
        let answer = match call {
            Call::Save(saves) => {
                let ids = saves.iter().map(|e| e.id.clone()).collect();
                Answer::Saved(self.save(saves).await, ids)
            }
            Call::Fetch { cursor, wait } => Answer::Fetched(self.fetch(cursor.as_deref(), wait).await),
        };
        if !self.alive.get() {
            return;
        }
        self.answers.borrow_mut().push_back(answer);
        (self.wake)();
    }

    async fn save(&self, saves: Vec<Envelope>) -> Result<Vec<SaveResult>, String> {
        let http = self.http.as_ref();
        for name in saves.iter().filter_map(Envelope::image) {
            let remote = blob_name(&name);
            if self.uploaded.borrow().contains(&remote) || !images::has_cached(&name) {
                continue;
            }
            if !http_has_blob(http, &self.base, &self.token, &remote).await? {
                if let Some(bytes) = images::read_cached(&name) {
                    http_put_blob(http, &self.base, &self.token, &remote, bytes).await?;
                }
            }
            self.uploaded.borrow_mut().insert(remote);
        }
        http_modify(http, &self.base, &self.zone, &self.token, saves).await
    }

    async fn fetch(&self, cursor: Option<&str>, wait: Duration) -> Result<(ChangeBatch, Vec<BlobInfo>), String> {
        let http = self.http.as_ref();
        let batch = http_changes(http, &self.base, &self.zone, &self.token, cursor, wait).await?;
        let mut got: Vec<BlobInfo> = Vec::new();
        for name in batch.records.iter().filter_map(Envelope::image) {
            if images::has_cached(&name) || got.iter().any(|b| b.name == name) {
                continue;
            }
            let remote = blob_name(&name);
            if let Some(bytes) = http_get_blob(http, &self.base, &self.token, &remote).await? {
                got.extend(images::keep_remote(&bytes, &remote));
            }
        }
        Ok((batch, got))
    }
}

impl Drop for WebSyncDriver {
    fn drop(&mut self) {
        self.lane.alive.set(false);
    }
}

impl WebSyncDriver {
    fn start(base: &str, zone: &str, token: &str, wake: impl Fn() + 'static, cx: &App) -> Self {
        let answers = Rc::new(RefCell::new(VecDeque::new()));
        WebSyncDriver {
            queue: SyncQueue::default(),
            lane: Lane {
                base: base.trim().trim_end_matches('/').into(),
                zone: zone.into(),
                token: token.into(),
                http: cx.http_client(),
                executor: cx.background_executor().clone(),
                wake: Rc::new(wake),
                answers: Rc::clone(&answers),
                uploaded: Rc::default(),
                alive: Rc::new(Cell::new(true)),
            },
            answers,
        }
    }
}

impl SyncBackend for WebSyncDriver {
    fn release_saves(&mut self) {
        self.queue.release_saves();
    }

    fn caught_up(&self) -> bool {
        self.queue.caught_up()
    }

    fn received(&self) -> usize {
        self.queue.received()
    }

    fn status(&self, ws: &Workspace, _through: &str) -> DriverStatus {
        DriverStatus { phase: self.queue.phase(ws), custom: None }
    }

    fn pump(&mut self, ws: &mut Workspace) -> bool {
        let answers = self.answers.take();
        let lane = &self.lane;
        self.queue.pump(ws, answers, LONG_POLL, |delay, call| {
            wasm_bindgen_futures::spawn_local(lane.clone().run(delay, call));
            true
        })
    }
}

pub fn precheck(_config: &SyncConfig) -> Result<(), SyncStatus> {
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn start_driver(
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
    if first {
        driver.queue.hold_saves();
    }
    Ok(Some(Box::new(driver)))
}
