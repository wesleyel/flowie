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
    pub fn js_save_db(bytes: &[u8]);
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieStorage"], js_name = "saveSnapshot")]
    pub fn js_save_snapshot(name: &str, bytes: &[u8]);
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieStorage"], js_name = "saveImage")]
    pub fn js_save_image(name: &str, bytes: &[u8]);
    #[wasm_bindgen(js_namespace = ["globalThis", "__flowieStorage"], js_name = "clearImages")]
    pub fn js_clear_images();
}

thread_local! {
    static DB_FLUSH_QUEUED: Cell<bool> = const { Cell::new(false) };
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

pub fn schedule_db_flush() {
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
            window.queue_microtask(cb.as_ref().unchecked_ref());
        }
    });
}

pub fn install_commit_hook(writer: Option<&Writer>) {
    if let Some(w) = writer {
        w.set_commit_hook(schedule_db_flush);
    }
}
