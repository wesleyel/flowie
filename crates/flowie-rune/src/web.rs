//! Browser host. The loader acquires the workspace lock and reads IndexedDB before
//! wasm-bindgen starts Rune, so `open` can use the same synchronous API as native.

use std::{cell::Cell, path::Path};

use flowie_doc::api::Outline;
use sqlite_wasm_rs::vfs::{memvfs::MemVfsUtil, transfer::DbTransfer};
use wasm_bindgen::{JsCast, prelude::*};

pub(crate) mod images;

const DB: &str = "flowie-rune.sqlite";
const PREFS: &str = "flowie-rune:prefs:v1";

thread_local! {
    // Never replace a damaged or incompatible snapshot with a fresh database.
    static OPEN: Cell<bool> = const { Cell::new(false) };
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch, js_namespace = ["globalThis", "__flowieRune"], js_name = takeDatabase)]
    fn take_database() -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieRune"], js_name = changed)]
    fn changed();
    #[wasm_bindgen(catch, js_namespace = ["globalThis", "__flowieRune"], js_name = persist)]
    fn request_save() -> Result<(), JsValue>;
}

pub(super) fn message(err: JsValue) -> String {
    err.as_string().unwrap_or_else(|| format!("{err:?}"))
}

fn vfs() -> Result<MemVfsUtil, String> {
    // SAFETY: SQLite is initialized once and used exclusively on the browser main thread.
    unsafe { MemVfsUtil::get() }.map_err(|e| e.to_string())
}

pub(crate) fn open() -> Result<Outline, String> {
    // SAFETY: SQLite's initialization is serialized before the first VFS access.
    let result = unsafe { sqlite_wasm_rs::sqlite3_initialize() };
    if result != sqlite_wasm_rs::SQLITE_OK {
        return Err(format!("sqlite3_initialize: {result}"));
    }
    let util = vfs()?;
    let source = take_database().map_err(message)?;
    if !source.is_null() {
        let bytes = source.dyn_into::<js_sys::Uint8Array>().map_err(|_| "Invalid SQLite snapshot")?;
        util.import_db(DB, &bytes.to_vec()).map_err(|e| e.to_string())?;
    }
    let doc = Outline::open(Path::new(DB)).map_err(|e| e.to_string())?;
    let writer = doc.ws.writer.as_ref().ok_or("SQLite writer unavailable")?;
    writer.set_commit_hook(changed);
    OPEN.set(true);
    // Includes schema creation, migration and recovery of a staged page-hide save.
    changed();
    Ok(doc)
}

pub(crate) fn persist() -> Result<(), String> {
    request_save().map_err(message)
}

/// The JS host coalesces commits while typing. A synchronous export is also
/// available to pagehide, without waiting for a timer or another animation frame.
#[wasm_bindgen(js_name = flowieSnapshot)]
pub fn snapshot() -> Result<Vec<u8>, JsValue> {
    if !OPEN.get() {
        return Err(JsValue::from_str("SQLite is not open"));
    }
    // The inline writer has committed before the hook runs. memvfs has no WAL
    // and no other thread can write while the image is copied.
    vfs()?.export_db(DB).map_err(|e| JsValue::from_str(&e.to_string()))
}

pub(super) fn preferences() -> Result<web_sys::Storage, String> {
    web_sys::window().ok_or("No browser window")?.local_storage().map_err(message)?.ok_or_else(|| "Browser storage unavailable".to_owned())
}

pub(crate) fn load_prefs() -> Option<String> {
    preferences().ok()?.get_item(PREFS).ok().flatten()
}

pub(crate) fn save_prefs(json: &str) -> Result<(), String> {
    preferences()?.set_item(PREFS, json).map_err(message)
}

pub(crate) fn chinese() -> bool {
    web_sys::window().and_then(|w| w.navigator().language()).is_some_and(|lang| lang.to_ascii_lowercase().starts_with("zh"))
}

#[wasm_bindgen(start)]
pub fn start() {
    // Rune embeds a first-paint Inter subset and Plex Mono. It fetches the
    // larger Inter files beside flowie.js on demand. CJK uses browser faces.
    crate::app().font_url("fonts/FlowieSymbols.ttf").run();
}
