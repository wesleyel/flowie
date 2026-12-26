//! Flowie desktop application library (`flowie` binary and browser wasm `cdylib` exports).

pub mod actions;
pub mod agent;
pub mod command_schema;
pub mod commands;
pub mod config;
#[cfg(not(target_family = "wasm"))]
pub mod debug_hooks;
pub mod outline;
pub mod overlays;
pub mod page;
pub mod services;
pub mod settings;
pub mod share;
pub mod shell;

use std::borrow::Cow;

use gpui::{AssetSource, SharedString};

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(flowie_ui::ui::icons::ICONS.iter().find(|(p, _)| *p == path).map(|(_, b)| Cow::Borrowed(*b)))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(flowie_ui::ui::icons::ICONS.iter().filter(|(p, _)| p.starts_with(path)).map(|(p, _)| SharedString::from(*p)).collect())
    }
}

#[cfg(target_family = "wasm")]
mod web {
    use wasm_bindgen::prelude::*;

    /// Post the database to the OPFS worker now, rather than once commits pause.
    #[wasm_bindgen]
    pub fn flush_flowie_db() {
        crate::shell::web_host::flush_db();
    }

    #[wasm_bindgen]
    pub async fn start_flowie(boot_fonts: js_sys::Array, deferred_fonts: Option<js_sys::Promise>) -> Result<(), JsValue> {
        flowie_ui::build_info::set_commit(option_env!("FLOWIE_COMMIT").unwrap_or("dev"));
        crate::shell::web_host::start(boot_fonts, deferred_fonts).await
    }
}
