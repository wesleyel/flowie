//! Flowie in the browser: GPUI Canvas rendering (`gpui_web`), SQLite `memvfs` backed by OPFS
//! via `storage-worker.ts`, `FetchHttpClient` sync, `localStorage` config, and browser
//! clipboard / file / drop bridges.

#![cfg(target_family = "wasm")]

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use flowie_core::images::{self, BlobInfo, ImageDir, ImageError};
use flowie_core::store::Writer;
use flowie_core::{BlockKind, NodeId, Tree, ROOT};
use flowie_doc::Workspace;
use flowie_sync::wire::{ModifyRequest, ModifyResponse};
use flowie_sync::{blob_name, ChangeBatch, Engine, Envelope, RecordStore, SaveResult};
use futures::AsyncReadExt as _;
use gpui::{App, AppContext, AsyncApp, Context, ImageFormat, WeakEntity, WindowOptions};
use gpui_web::{CanvasFontFallback, WebBackendPreference, WebPlatform};
use http_client::http::Request;
use http_client::{AsyncBody, HttpClient, Json};
use serde::Serialize;
use sqlite_wasm_rs::vfs::memvfs::MemVfsUtil;
use sqlite_wasm_rs::vfs::transfer::DbTransfer;
use sqlite_wasm_rs::vfs::VfsFilesManager;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::app::{i18n, keymap};
use crate::image::is_image_path;
use crate::outline::{Outline, Target};
use crate::settings::Config;
use crate::{share, ui, Assets};

const DB_NAME: &str = "flowie.sqlite";
const CONFIG_STORAGE_KEY: &str = "flowie.config";
const LEGACY_SYNC_STORAGE_KEY: &str = "flowie.sync";
const SYNC_BATCH: usize = 200;
const MAX_BACKOFF: Duration = Duration::from_secs(60);
const LONG_POLL: Duration = Duration::from_secs(30);

const WEB_FONTS: &[&[u8]] = &[
    include_bytes!("../assets/web-fonts/IBMPlexSans-Regular.otf"),
    include_bytes!("../assets/web-fonts/IBMPlexSans-Medium.otf"),
    include_bytes!("../assets/web-fonts/IBMPlexSans-SemiBold.otf"),
    include_bytes!("../assets/web-fonts/IBMPlexSans-Bold.otf"),
    include_bytes!("../assets/web-fonts/IBMPlexSans-Italic.otf"),
    include_bytes!("../assets/web-fonts/IBMPlexSans-BoldItalic.otf"),
    include_bytes!("../assets/web-fonts/LiberationMono-Regular.ttf"),
    include_bytes!("../assets/web-fonts/LiberationMono-Bold.ttf"),
    include_bytes!("../assets/web-fonts/FlowieSymbols.ttf"),
];

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieStorage"], js_name = "hasOpfs")]
    fn js_has_opfs() -> bool;
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieStorage"], js_name = "takeDb")]
    fn js_take_db() -> JsValue;
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieStorage"], js_name = "takeImages")]
    fn js_take_images() -> js_sys::Array;
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieStorage"], js_name = "saveDb")]
    fn js_save_db(bytes: &[u8]);
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieStorage"], js_name = "saveSnapshot")]
    fn js_save_snapshot(name: &str, bytes: &[u8]);
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieStorage"], js_name = "saveImage")]
    fn js_save_image(name: &str, bytes: &[u8]);
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieStorage"], js_name = "clearImages")]
    fn js_clear_images();
}

thread_local! {
    static IMAGES: RefCell<HashMap<String, (Vec<u8>, Arc<gpui::Image>)>> = RefCell::new(HashMap::new());
    static DB_FLUSH_QUEUED: Cell<bool> = const { Cell::new(false) };
    static FLUSH_CLOSURE: RefCell<Option<Closure<dyn FnMut()>>> = const { RefCell::new(None) };
    static SAVE_ERR_TX: RefCell<Option<futures::channel::mpsc::UnboundedSender<Option<String>>>> = const { RefCell::new(None) };
    static GITHUB_STARS: Cell<Option<u64>> = const { Cell::new(None) };
}

const GITHUB_API_URL: &str = "https://api.github.com/repos/wesleyel/flowie";
const STARS_STORAGE_KEY: &str = "flowie.stars";
const STARS_FRESH_MS: f64 = 6.0 * 60.0 * 60.0 * 1000.0;

#[derive(serde::Serialize, serde::Deserialize)]
struct KeptStars {
    stars: u64,
    at: f64,
}

fn read_kept_stars() -> Option<KeptStars> {
    let storage = web_sys::window()?.local_storage().ok().flatten()?;
    let raw = storage.get_item(STARS_STORAGE_KEY).ok().flatten()?;
    serde_json::from_str::<KeptStars>(&raw).ok()
}

/// Formatted GitHub star count (`"1.2k"` or `"123"`), if loaded or cached in `localStorage`.
pub fn github_stars_text() -> Option<String> {
    let count = GITHUB_STARS.with(|cell| {
        if cell.get().is_none() {
            if let Some(kept) = read_kept_stars() {
                cell.set(Some(kept.stars));
            }
        }
        cell.get()
    })?;
    if count >= 10_000 {
        Some(format!("{}k", (count as f64 / 1000.0).round() as u64))
    } else if count >= 1000 {
        let s = format!("{:.1}", count as f64 / 1000.0);
        Some(format!("{}k", s.strip_suffix(".0").unwrap_or(&s)))
    } else {
        Some(count.to_string())
    }
}

fn start_stars_fetch(outline: WeakEntity<Outline>, mut cx: AsyncApp, http: Arc<dyn HttpClient>) {
    let now = js_sys::Date::now();
    if let Some(kept) = read_kept_stars() {
        GITHUB_STARS.with(|cell| cell.set(Some(kept.stars)));
        if kept.at > now - STARS_FRESH_MS {
            return;
        }
    }
    wasm_bindgen_futures::spawn_local(async move {
        let Ok(req) = Request::get(GITHUB_API_URL).header("Accept", "application/vnd.github+json").body(AsyncBody::empty()) else {
            return;
        };
        let Ok(resp) = http.send(req).await else { return };
        if !(200..300).contains(&resp.status().as_u16()) {
            return;
        }
        let Ok(bytes) = read_response_bytes(resp.into_body()).await else { return };
        #[derive(serde::Deserialize)]
        struct Repo {
            stargazers_count: Option<u64>,
        }
        let Ok(repo) = serde_json::from_slice::<Repo>(&bytes) else { return };
        let Some(stars) = repo.stargazers_count else { return };
        GITHUB_STARS.with(|cell| cell.set(Some(stars)));
        if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
            if let Ok(json) = serde_json::to_string(&KeptStars { stars, at: js_sys::Date::now() }) {
                let _ = storage.set_item(STARS_STORAGE_KEY, &json);
            }
        }
        let _ = outline.update(&mut cx, |_, cx| cx.notify());
    });
}

/// Whether persistent OPFS storage is active for this session.
pub fn has_opfs() -> bool {
    js_has_opfs()
}

fn image_format(mime: &str) -> ImageFormat {
    match mime {
        "image/jpeg" => ImageFormat::Jpeg,
        "image/gif" => ImageFormat::Gif,
        "image/webp" => ImageFormat::Webp,
        _ => ImageFormat::Png,
    }
}

fn insert_image_cache(info: &BlobInfo, bytes: Vec<u8>) {
    let gpui_img = Arc::new(gpui::Image::from_bytes(image_format(&info.mime), bytes.clone()));
    IMAGES.with(|map| {
        map.borrow_mut().entry(info.name.clone()).or_insert((bytes, gpui_img));
    });
}

/// Validate and store an image in memory and persist it asynchronously via OPFS.
pub fn store_image(bytes: &[u8]) -> Result<BlobInfo, ImageError> {
    let info = images::info(bytes)?;
    let is_new = IMAGES.with(|map| !map.borrow().contains_key(&info.name));
    if is_new {
        insert_image_cache(&info, bytes.to_vec());
        js_save_image(&info.name, bytes);
    }
    Ok(info)
}

pub fn has_image(name: &str) -> bool {
    IMAGES.with(|map| map.borrow().contains_key(name))
}

pub fn read_image(name: &str) -> Option<Vec<u8>> {
    IMAGES.with(|map| map.borrow().get(name).map(|(b, _)| b.clone()))
}

pub fn gpui_image(name: &str) -> Option<Arc<gpui::Image>> {
    IMAGES.with(|map| map.borrow().get(name).map(|(_, img)| Arc::clone(img)))
}

fn keep_image(bytes: &[u8], remote: &str) -> Option<BlobInfo> {
    match images::info(bytes) {
        Ok(info) if blob_name(&info.name) == remote => store_image(bytes).ok(),
        _ => None,
    }
}

fn preload_images() {
    let entries = js_take_images();
    for entry in entries.iter() {
        let Ok(name_val) = js_sys::Reflect::get(&entry, &"name".into()) else { continue };
        let Some(name) = name_val.as_string() else { continue };
        let Ok(bytes_val) = js_sys::Reflect::get(&entry, &"bytes".into()) else { continue };
        let bytes = js_sys::Uint8Array::new(&bytes_val).to_vec();
        if let Ok(info) = images::info(&bytes) {
            if info.name == name {
                insert_image_cache(&info, bytes);
            }
        }
    }
}

fn mem_vfs() -> Result<MemVfsUtil, String> {
    // SAFETY: Flowie runs single-threaded on the browser main thread after `sqlite3_initialize()`.
    unsafe { MemVfsUtil::get() }.map_err(|e| e.to_string())
}

/// Export the in-memory SQLite database and post it to the OPFS worker immediately.
pub fn flush_db_to_opfs() {
    DB_FLUSH_QUEUED.with(|q| q.set(false));
    if !js_has_opfs() {
        return;
    }
    let Ok(util) = mem_vfs() else { return };
    if let Ok(bytes) = util.export_db(DB_NAME) {
        js_save_db(&bytes);
    }
}

fn schedule_db_flush() {
    if !js_has_opfs() {
        return;
    }
    let already = DB_FLUSH_QUEUED.with(|q| {
        let was = q.get();
        q.set(true);
        was
    });
    if already {
        return;
    }
    FLUSH_CLOSURE.with(|cell| {
        let mut slot = cell.borrow_mut();
        let cb = slot.get_or_insert_with(|| Closure::new(flush_db_to_opfs));
        if let Some(window) = web_sys::window() {
            let _ = window.queue_microtask(cb.as_ref().unchecked_ref());
        }
    });
}

fn install_commit_hook(writer: Option<&Writer>) {
    if let Some(w) = writer {
        w.set_commit_hook(schedule_db_flush);
    }
}

pub fn snapshot_outline() -> Result<(), String> {
    if !js_has_opfs() {
        return Ok(());
    }
    let util = mem_vfs()?;
    let bytes = util.export_db(DB_NAME).map_err(|e| e.to_string())?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    js_save_snapshot(&format!("{DB_NAME}.before-sync-{stamp}"), &bytes);
    Ok(())
}

pub fn start_over_outline(outline: &mut Outline) -> Result<(), String> {
    drop(std::mem::replace(&mut outline.ws, Workspace::new(Tree::new())));
    let util = mem_vfs()?;
    if js_has_opfs() {
        if let Ok(old_bytes) = util.export_db(DB_NAME) {
            let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
            js_save_snapshot(&format!("{DB_NAME}.replaced-{stamp}"), &old_bytes);
        }
    }
    let _ = util.remove(DB_NAME);
    IMAGES.with(|map| map.borrow_mut().clear());
    if js_has_opfs() {
        js_clear_images();
    }
    let err_tx = SAVE_ERR_TX.with(|cell| cell.borrow().clone());
    let (mut ws, _meta) = Workspace::open(Path::new(DB_NAME), ImageDir::new(PathBuf::from("images")), move |status| {
        if let Some(tx) = &err_tx {
            let _ = tx.unbounded_send(status);
        }
    })
    .map_err(|e| e.to_string())?;
    ws.image_dir = None;
    install_commit_hook(ws.writer.as_ref());
    outline.ws = ws;
    flush_db_to_opfs();
    Ok(())
}

pub fn load_config() -> Config {
    let storage = web_sys::window().and_then(|w| w.local_storage().ok().flatten());
    let Some(storage) = storage else {
        return Config::default();
    };
    let mut config: Config =
        storage.get_item(CONFIG_STORAGE_KEY).ok().flatten().and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
    // Migrate legacy `flowie.sync` localStorage seed if `flowie.config` didn't set sync yet.
    if !config.sync.enabled && config.sync.server.is_empty() {
        if let Ok(Some(raw)) = storage.get_item(LEGACY_SYNC_STORAGE_KEY) {
            if let Ok(sync) = serde_json::from_str(&raw) {
                config.sync = sync;
            }
        }
    }
    config
}

pub fn save_config(config: &Config) {
    let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) else {
        return;
    };
    if let Ok(json) = serde_json::to_string_pretty(config) {
        let _ = storage.set_item(CONFIG_STORAGE_KEY, &json);
    }
}

/// Prompt the user for files via a temporary `<input type="file">`.
pub fn pick_files<F>(accept: &str, multiple: bool, cx: &mut Context<Outline>, on_pick: F)
where
    F: FnOnce(Vec<(String, Vec<u8>)>, WeakEntity<Outline>, &mut AsyncApp) + 'static,
{
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Ok(el) = doc.create_element("input") else { return };
    let Ok(input) = el.dyn_into::<web_sys::HtmlInputElement>() else { return };
    input.set_type("file");
    input.set_accept(accept);
    input.set_multiple(multiple);

    let (tx, rx) = futures::channel::oneshot::channel::<Vec<(String, Vec<u8>)>>();
    let tx = Rc::new(RefCell::new(Some(tx)));

    let input_for_change = input.clone();
    let tx_change = Rc::clone(&tx);
    let on_change = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
        let Some(files) = input_for_change.files() else {
            if let Some(tx) = tx_change.borrow_mut().take() {
                let _ = tx.send(Vec::new());
            }
            return;
        };
        let mut selected = Vec::new();
        for i in 0..files.length() {
            if let Some(f) = files.item(i) {
                selected.push(f);
            }
        }
        let tx_inner = Rc::clone(&tx_change);
        wasm_bindgen_futures::spawn_local(async move {
            let mut out = Vec::with_capacity(selected.len());
            for file in selected {
                if let Ok(buf) = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
                    let bytes = js_sys::Uint8Array::new(&buf).to_vec();
                    out.push((file.name(), bytes));
                }
            }
            if let Some(tx) = tx_inner.borrow_mut().take() {
                let _ = tx.send(out);
            }
        });
    });

    let tx_cancel = Rc::clone(&tx);
    let on_cancel = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
        if let Some(tx) = tx_cancel.borrow_mut().take() {
            let _ = tx.send(Vec::new());
        }
    });

    let _ = input.add_event_listener_with_callback("change", on_change.as_ref().unchecked_ref());
    let _ = input.add_event_listener_with_callback("cancel", on_cancel.as_ref().unchecked_ref());
    input.click();

    cx.spawn(async move |this, cx| {
        let _keep = (on_change, on_cancel, input);
        if let Ok(files) = rx.await {
            if !files.is_empty() {
                on_pick(files, this, cx);
            }
        }
    })
    .detach();
}

/// Trigger a browser download for `bytes`.
pub fn download_bytes(filename: &str, bytes: &[u8], mime: &str) -> Result<(), String> {
    let window = web_sys::window().ok_or("no window")?;
    let doc = window.document().ok_or("no document")?;
    let array = js_sys::Array::new();
    let uint8 = js_sys::Uint8Array::from(bytes);
    array.push(&uint8.buffer());
    let props = web_sys::BlobPropertyBag::new();
    props.set_type(mime);
    let blob = web_sys::Blob::new_with_buffer_source_sequence_and_options(&array, &props).map_err(|e| format!("{e:?}"))?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(|e| format!("{e:?}"))?;
    let anchor: web_sys::HtmlAnchorElement =
        doc.create_element("a").map_err(|e| format!("{e:?}"))?.dyn_into().map_err(|e| format!("{e:?}"))?;
    anchor.set_href(&url);
    anchor.set_download(filename);
    anchor.click();
    let url_to_revoke = url.clone();
    let revoke = Closure::once(move || {
        let _ = web_sys::Url::revoke_object_url(&url_to_revoke);
    });
    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(revoke.as_ref().unchecked_ref(), 1000);
    revoke.forget();
    Ok(())
}

/// Where sync stands on the web (matching `flowie_doc::SyncPhase`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncPhase {
    Syncing,
    Synced,
    Offline(String),
}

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
pub struct WebSyncDriver {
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
    pub fn start(base: &str, zone: &str, token: &str, wake: impl Fn() + 'static, cx: &App) -> Self {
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

    pub fn hold_saves(&mut self) {
        self.holding = true;
    }

    pub fn release_saves(&mut self) {
        self.holding = false;
    }

    pub fn caught_up(&self) -> bool {
        self.caught_up
    }

    pub fn received(&self) -> usize {
        self.received
    }

    pub fn phase(&self, ws: &Workspace) -> SyncPhase {
        match &self.error {
            Some(error) => SyncPhase::Offline(error.clone()),
            None if self.saving || self.holding || !self.caught_up || ws.sync.has_unsent() => SyncPhase::Syncing,
            None => SyncPhase::Synced,
        }
    }

    pub fn pump(&mut self, ws: &mut Workspace) -> bool {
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
                            if uploaded.borrow().contains(&remote) || !has_image(&name) {
                                continue;
                            }
                            if !http_has_blob(http.as_ref(), &base, &token, &remote).await? {
                                if let Some(bytes) = read_image(&name) {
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
                        if has_image(&name) || got.iter().any(|b: &BlobInfo| b.name == name) {
                            continue;
                        }
                        let remote = blob_name(&name);
                        if let Some(bytes) = http_get_blob(http.as_ref(), &base, &token, &remote).await? {
                            got.extend(keep_image(&bytes, &remote));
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

fn web_error(msg: &str) {
    web_sys::console::error_1(&JsValue::from_str(msg));
}

fn load_web_fonts(cx: &App) {
    let fonts = WEB_FONTS.iter().map(|b| Cow::Borrowed(*b)).collect();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        web_error(&format!("flowie: failed to load bundled web fonts: {err}"));
    }
}

fn zoom_from_location_hash() -> Option<NodeId> {
    let hash = web_sys::window()?.location().hash().ok()?;
    let raw = hash.strip_prefix('#').unwrap_or(&hash).trim();
    if raw.is_empty() {
        return Some(ROOT);
    }
    raw.parse::<NodeId>().ok()
}

fn attach_browser_listeners(outline: WeakEntity<Outline>, cx: AsyncApp) {
    let Some(window) = web_sys::window() else { return };
    let Some(doc) = window.document() else { return };

    // External drag & drop of images / packages / documents onto the canvas.
    let dragover = Closure::<dyn FnMut(web_sys::DragEvent)>::new(|ev: web_sys::DragEvent| {
        if ev.data_transfer().is_some_and(|dt| dt.types().includes(&"Files".into(), 0)) {
            ev.prevent_default();
        }
    });
    let outline_drop = outline.clone();
    let cx_drop = cx.clone();
    let drop = Closure::<dyn FnMut(web_sys::DragEvent)>::new(move |ev: web_sys::DragEvent| {
        let Some(files) = ev.data_transfer().and_then(|dt| dt.files()) else { return };
        if files.length() == 0 {
            return;
        }
        ev.prevent_default();
        let mut list = Vec::with_capacity(files.length() as usize);
        for i in 0..files.length() {
            if let Some(f) = files.item(i) {
                list.push(f);
            }
        }
        let outline_inner = outline_drop.clone();
        let mut cx_inner = cx_drop.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let mut items = Vec::with_capacity(list.len());
            for f in list {
                if let Ok(buf) = wasm_bindgen_futures::JsFuture::from(f.array_buffer()).await {
                    items.push((f.name(), js_sys::Uint8Array::new(&buf).to_vec()));
                }
            }
            if items.is_empty() {
                return;
            }
            let _ = outline_inner.update(&mut cx_inner, |o, cx| {
                if items.iter().all(|(n, _)| is_image_path(Path::new(n))) {
                    let bytes: Vec<Vec<u8>> = items.into_iter().map(|(_, b)| b).collect();
                    o.insert_images(bytes, None, cx);
                } else if items.len() == 1 && share::is_package(Path::new(&items[0].0)) {
                    let (name, bytes) = &items[0];
                    o.open_package_bytes(bytes, name, cx);
                } else {
                    let docs: Vec<Vec<flowie_core::Item>> =
                        items.into_iter().filter_map(|(_, b)| String::from_utf8(b).ok()).map(|s| flowie_core::io::parse_any(&s)).collect();
                    let count: usize = docs.iter().map(|d| flowie_core::Item::count(d)).sum();
                    if count > 0 {
                        let (parent, index) = match o.editing_node().filter(|id| *id != o.zoom) {
                            Some(id) => (o.ws.tree.parent(id), o.ws.tree.index_in_parent(id) + 1),
                            None => (o.zoom, o.ws.tree.children(o.zoom).len()),
                        };
                        let mut top = Vec::new();
                        for d in docs {
                            top.extend(o.ws.tree.insert_items(parent, index + top.len(), &d));
                        }
                        o.commit_structure(None, cx);
                    }
                }
            });
        });
    });

    // Hash deep links (#<node-id>).
    let outline_hash = outline.clone();
    let mut cx_hash = cx.clone();
    let hashchange = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
        if let Some(id) = zoom_from_location_hash() {
            let _ = outline_hash.update(&mut cx_hash, |o, cx| {
                o.zoom_to(id, cx);
            });
        }
    });

    // Flush SQLite + OPFS before tab hide or unload.
    let outline_hide = outline.clone();
    let mut cx_hide = cx.clone();
    let pagehide = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
        let _ = outline_hide.update(&mut cx_hide, |o, _| {
            let _ = o.flush();
        });
        flush_db_to_opfs();
    });

    let outline_vis = outline.clone();
    let mut cx_vis = cx.clone();
    let doc_vis = doc.clone();
    let vischange = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
        if doc_vis.hidden() {
            let _ = outline_vis.update(&mut cx_vis, |o, _| {
                let _ = o.flush();
            });
            flush_db_to_opfs();
        }
    });

    let _ = doc.add_event_listener_with_callback("dragover", dragover.as_ref().unchecked_ref());
    let _ = doc.add_event_listener_with_callback("drop", drop.as_ref().unchecked_ref());
    let _ = window.add_event_listener_with_callback("hashchange", hashchange.as_ref().unchecked_ref());
    let _ = window.add_event_listener_with_callback("pagehide", pagehide.as_ref().unchecked_ref());
    let _ = doc.add_event_listener_with_callback("visibilitychange", vischange.as_ref().unchecked_ref());

    dragover.forget();
    drop.forget();
    hashchange.forget();
    pagehide.forget();
    vischange.forget();

    // Read-only inspector for Playwright E2E tests (no runtime cost until invoked).
    let inspect = Closure::<dyn Fn() -> String>::new(move || {
        #[derive(Serialize)]
        struct InspectRow {
            id: String,
            text: String,
            depth: usize,
            completed: bool,
            kind: &'static str,
        }
        #[derive(Serialize)]
        struct InspectState {
            #[serde(rename = "hasOpfs")]
            has_opfs: bool,
            #[serde(rename = "macLike")]
            mac_like: bool,
            #[serde(rename = "nodeCount")]
            node_count: usize,
            #[serde(rename = "zoomId")]
            zoom_id: String,
            #[serde(rename = "syncTitle")]
            sync_title: String,
            #[serde(rename = "tutorialCount")]
            tutorial_count: usize,
            #[serde(rename = "editTarget")]
            edit_target: Option<String>,
            #[serde(rename = "editText")]
            edit_text: Option<String>,
            rows: Vec<InspectRow>,
        }
        outline
            .read_with(&cx, |o, _| {
                let flat = flowie_core::flatten(&o.ws.tree, o.zoom, &o.view_options());
                let tutorial_count =
                    o.ws.tree
                        .children(ROOT)
                        .iter()
                        .filter(|&&id| {
                            let t = o.ws.tree.get(id).map_or("", |n| n.text.as_str());
                            t.contains("Flowie tutorial") || t.contains("Flowie 教程")
                        })
                        .count();
                let edit_target = o.edit.as_ref().map(|e| match e.target {
                    Target::Text(id) => format!("text:{id}"),
                    Target::Note(id) => format!("note:{id}"),
                    Target::Search => "search".into(),
                    Target::Palette => "palette".into(),
                    Target::Field(_) => "field".into(),
                });
                let edit_text = o.edit.as_ref().map(|e| match e.target {
                    Target::Text(id) => o.ws.tree.get(id).map(|n| n.text.clone()).unwrap_or_default(),
                    Target::Note(id) => o.ws.tree.get(id).map(|n| n.note.clone()).unwrap_or_default(),
                    _ => String::new(),
                });
                let rows = flat
                    .into_iter()
                    .filter_map(|r| {
                        let n = o.ws.tree.get(o.ws.tree.source(r.id))?;
                        let kind = match n.kind {
                            BlockKind::Bullet => "bullet",
                            BlockKind::H1 => "h1",
                            BlockKind::H2 => "h2",
                            BlockKind::H3 => "h3",
                            BlockKind::Paragraph => "paragraph",
                            BlockKind::Todo => "todo",
                            BlockKind::Numbered => "numbered",
                            BlockKind::Quote => "quote",
                            BlockKind::Code => "code",
                            BlockKind::Image => "image",
                        };
                        Some(InspectRow {
                            id: r.id.to_string(),
                            text: n.text.clone(),
                            depth: r.depth as usize,
                            completed: n.completed,
                            kind,
                        })
                    })
                    .collect();
                let state = InspectState {
                    has_opfs: js_has_opfs(),
                    mac_like: crate::app::platform::is_mac_like(),
                    node_count: o.ws.tree.len(),
                    zoom_id: o.zoom.to_string(),
                    sync_title: o.sync_status().title,
                    tutorial_count,
                    edit_target,
                    edit_text,
                    rows,
                };
                serde_json::to_string(&state).unwrap_or_default()
            })
            .unwrap_or_default()
    });
    let _ = js_sys::Reflect::set(&window, &"__flowieInspect".into(), inspect.as_ref().unchecked_ref());
    inspect.forget();
}

/// Start the GPUI Canvas browser application. Called by `web/src/main.ts` after OPFS preload.
#[wasm_bindgen]
pub fn start_flowie() {
    gpui_platform::web_init();

    // Initialize SQLite's `memvfs` before importing any persisted database bytes.
    unsafe {
        let rc = sqlite_wasm_rs::sqlite3_initialize();
        if rc != sqlite_wasm_rs::SQLITE_OK {
            web_error(&format!("flowie: sqlite3_initialize returned {rc}"));
        }
    }

    let initial_db = js_take_db();
    if !initial_db.is_null() && !initial_db.is_undefined() {
        let bytes = js_sys::Uint8Array::new(&initial_db).to_vec();
        if !bytes.is_empty() {
            if let Ok(util) = mem_vfs() {
                let _ = util.remove(DB_NAME);
                if let Err(err) = util.import_db_unchecked(DB_NAME, &bytes) {
                    web_error(&format!("flowie: failed to import OPFS database into memvfs: {err}"));
                }
            }
        }
    }
    preload_images();

    let (save_err_tx, mut save_err_rx) = futures::channel::mpsc::unbounded::<Option<String>>();
    SAVE_ERR_TX.with(|cell| *cell.borrow_mut() = Some(save_err_tx.clone()));
    let mut load_error = None;
    let err_tx = save_err_tx.clone();
    let (ws, db_path, meta) = match Workspace::open(Path::new(DB_NAME), ImageDir::new(PathBuf::from("images")), move |status| {
        let _ = err_tx.unbounded_send(status);
    }) {
        Ok((mut ws, meta)) => {
            ws.image_dir = None;
            install_commit_hook(ws.writer.as_ref());
            (ws, Some(PathBuf::from(DB_NAME)), meta)
        }
        Err(err) => {
            web_error(&format!("flowie: could not load web database: {err}"));
            load_error = Some(err);
            (Workspace::new(Tree::new()), None, Vec::new())
        }
    };

    let config = load_config();
    i18n::set(&config.language);
    let load_error = load_error.map(|e| {
        if e.is_too_new() {
            crate::app::i18n::t!("outline.db_too_new").to_string()
        } else {
            crate::app::i18n::t!("outline.load_error", error = e)
        }
    });
    let keys = config.keys.clone();

    let platform = WebPlatform::new_with_backend_and_font_fallback(false, WebBackendPreference::Auto, CanvasFontFallback::EmojiAndCjk);
    let http_client: Arc<dyn HttpClient> = Arc::new(platform.fetch_http_client());
    let app = gpui::Application::with_platform(Rc::new(platform)).with_http_client(http_client).with_assets(Assets);

    app.run(move |cx: &mut App| {
        load_web_fonts(cx);
        flowie_math::load_fonts(cx);
        keymap::install(cx, &keys);
        ui::prompt::install(cx);

        let outline = cx.new(|cx| Outline::new(ws, db_path, meta, config, cx));
        outline.update(cx, |o, cx| {
            o.load_error = load_error;
            o.sync.set_save_status(save_err_tx);
            o.whats_new_on_launch(false, cx);
            if let Some(id) = zoom_from_location_hash() {
                if id != o.zoom {
                    o.zoom_to(id, cx);
                }
            }
        });
        flush_db_to_opfs();

        let outline_for_win = outline.clone();
        if let Ok(handle) = cx.open_window(WindowOptions::default(), move |_, _| outline_for_win) {
            let _ = handle.update(cx, |o, window, cx| {
                o.attach_window(window, cx);
            });
        }

        let outline_save = outline.clone();
        cx.spawn(async move |cx| {
            use futures::StreamExt;
            while let Some(status) = save_err_rx.next().await {
                outline_save.update(cx, |o, cx| {
                    o.save_error = status;
                    cx.notify();
                });
            }
        })
        .detach();

        attach_browser_listeners(outline.downgrade(), cx.to_async());
        start_stars_fetch(outline.downgrade(), cx.to_async(), cx.http_client());
    });
}
