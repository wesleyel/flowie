use std::cell::{Cell, RefCell};

use flowie_core::store::Writer;
use sqlite_wasm_rs::vfs::memvfs::MemVfsUtil;
use sqlite_wasm_rs::vfs::transfer::DbTransfer;
use sqlite_wasm_rs::vfs::VfsFilesManager;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

pub const DB_NAME: &str = "flowie.sqlite";

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieStorage"], js_name = "hasOpfs")]
    pub fn js_has_opfs() -> bool;
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieStorage"], js_name = "takeDb")]
    pub fn js_take_db() -> JsValue;
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieStorage"], js_name = "takeImages")]
    pub fn js_take_images() -> js_sys::Array;
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieStorage"], js_name = "saveDb")]
    fn js_save_db(bytes: &[u8]) -> bool;
    #[wasm_bindgen(catch, js_namespace = ["globalThis", "__flowieStorage"], js_name = "flushOnLeave")]
    fn js_flush_on_leave() -> Result<bool, JsValue>;
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieStorage"], js_name = "saveSnapshot")]
    pub fn js_save_snapshot(name: &str, bytes: &[u8]);
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieStorage"], js_name = "saveImage")]
    pub fn js_save_image(name: &str, bytes: &[u8]);
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieStorage"], js_name = "clearImages")]
    pub fn js_clear_images();
}

/// Commits within this long of each other share one export of the database to OPFS.
const FLUSH_IDLE_MS: i32 = 300;
/// The longest a commit waits for its export while commits keep coming.
const FLUSH_MAX_WAIT_MS: f64 = 2000.;

/// Limit the one-shot comparison to small exports. Larger outlines still save twice.
const MAX_LEAVE_COPY: usize = 4 * 1024 * 1024;

thread_local! {
    static LEAVE_COPY: Cell<Option<Vec<u8>>> = const { Cell::new(None) };
    /// The pending export's timer, and when the first commit it covers happened.
    static DB_FLUSH_TIMER: Cell<Option<(i32, f64)>> = const { Cell::new(None) };
    static FLUSH_CLOSURE: RefCell<Option<Closure<dyn FnMut()>>> = const { RefCell::new(None) };
}

pub fn web_error(msg: &str) {
    web_sys::console::error_1(&JsValue::from_str(msg));
}

pub fn mem_vfs() -> Result<MemVfsUtil, String> {
    // SAFETY: Flowie runs single-threaded on the browser main thread after `sqlite3_initialize()`.
    unsafe { MemVfsUtil::get() }.map_err(|e| e.to_string())
}

pub fn init_sqlite_and_import_db() {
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
}

pub enum FlushReason {
    Immediate,
    VisiblePageHide,
    Hidden,
}

/// A restored page must not match a snapshot from an earlier navigation.
pub fn clear_leave_copy() {
    LEAVE_COPY.set(None);
}

/// Export the in-memory SQLite database and post it to the OPFS worker immediately.
pub fn flush_db_to_opfs() {
    flush_for(FlushReason::Immediate);
}

pub fn flush_for(reason: FlushReason) {
    // Every export, including an explicit flush or a failed attempt, consumes the pair.
    let previous = LEAVE_COPY.take().filter(|_| matches!(reason, FlushReason::Hidden));
    if let Some((timer, _)) = DB_FLUSH_TIMER.with(|t| t.take()) {
        if let Some(window) = web_sys::window() {
            window.clear_timeout_with_handle(timer);
        }
    }
    if !js_has_opfs() {
        return;
    }
    let Ok(util) = mem_vfs() else { return };
    if let Ok(bytes) = util.export_db(DB_NAME) {
        // Chromium can report pagehide while still visible, then hidden. Always
        // export again: even scroll and zoom can change between the two events.
        // Only an exact match may use a FIFO flush behind the already queued save.
        if previous.as_deref() == Some(bytes.as_slice()) && matches!(js_flush_on_leave(), Ok(true)) {
            return;
        }
        let posted = js_save_db(&bytes);
        if posted && matches!(reason, FlushReason::VisiblePageHide) && bytes.capacity() <= MAX_LEAVE_COPY {
            LEAVE_COPY.set(Some(bytes));
        }
    }
}

/// Export the database once commits pause, rather than after each one: every export copies
/// the whole database, and typing commits on every keystroke. Leaving or hiding the page
/// exports at once (`flush_db_to_opfs`).
pub fn schedule_db_flush() {
    if !js_has_opfs() {
        return;
    }
    let Some(window) = web_sys::window() else { return };
    let now = js_sys::Date::now();
    let first = match DB_FLUSH_TIMER.with(|t| t.take()) {
        Some((timer, first)) => {
            window.clear_timeout_with_handle(timer);
            first
        }
        None => now,
    };
    let wait = if now - first >= FLUSH_MAX_WAIT_MS { 0 } else { FLUSH_IDLE_MS };
    FLUSH_CLOSURE.with(|cell| {
        let mut slot = cell.borrow_mut();
        let cb = slot.get_or_insert_with(|| Closure::new(flush_db_to_opfs));
        if let Ok(timer) = window.set_timeout_with_callback_and_timeout_and_arguments_0(cb.as_ref().unchecked_ref(), wait) {
            DB_FLUSH_TIMER.with(|t| t.set(Some((timer, first))));
        }
    });
}

pub fn install_commit_hook(writer: Option<&Writer>) {
    if let Some(w) = writer {
        w.set_commit_hook(schedule_db_flush);
    }
}
