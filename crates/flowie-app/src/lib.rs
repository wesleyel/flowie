#[cfg(feature = "screenshots")]
mod dev;

mod agent;
pub mod command_schema;
pub mod commands;
pub mod components;
pub mod config;
pub mod i18n;
mod image;
#[cfg(test)]
mod layering;
pub mod overlays;
pub mod pages;
pub mod platform;
pub mod services;
pub mod share;
pub mod shell;
pub mod text;
pub mod tutorial;
pub mod ui;

use std::borrow::Cow;

use gpui::{AssetSource, SharedString};

pub(crate) struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(ui::icons::ICONS.iter().find(|(p, _)| *p == path).map(|(_, b)| Cow::Borrowed(*b)))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(ui::icons::ICONS.iter().filter(|(p, _)| p.starts_with(path)).map(|(p, _)| SharedString::from(*p)).collect())
    }
}

#[cfg(not(target_family = "wasm"))]
pub use shell::desktop_host::{data_path, run_desktop};
#[cfg(target_family = "wasm")]
pub use shell::web_host::start_flowie;
