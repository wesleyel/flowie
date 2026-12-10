//! The browser build's exports, called by `web/src/main.ts`. The desktop binary is `main.rs`.

#[cfg(target_family = "wasm")]
mod web {
    use wasm_bindgen::prelude::*;

    /// Post the database to the OPFS worker now, rather than once commits pause.
    #[wasm_bindgen]
    pub fn flush_flowie_db() {
        flowie_shell::shell::web_host::flush_db();
    }

    #[wasm_bindgen]
    pub fn start_flowie(boot_fonts: js_sys::Array, deferred_fonts: Option<js_sys::Promise>) {
        flowie_ui::build_info::set_commit(option_env!("FLOWIE_COMMIT").unwrap_or("dev"));
        flowie_shell::shell::web_host::start(boot_fonts, deferred_fonts);
    }
}
