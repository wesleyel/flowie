#[cfg(feature = "screenshots")]
mod dev;

// The lower layers live in `flowie-ui` and `flowie-services`; re-exported so `crate::ui::…` paths keep working.
pub use flowie_services as services;
pub(crate) use flowie_ui::image;
pub use flowie_ui::{command_schema, components, config, i18n, platform, text, ui};

mod agent;
pub mod commands;
#[cfg(test)]
mod i18n_check;
#[cfg(test)]
mod layering;
pub mod overlays;
pub mod pages;
pub mod share;
pub mod shell;
#[cfg(test)]
mod store_keys;
pub mod tutorial;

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

#[cfg(all(not(target_family = "wasm"), not(target_os = "ios")))]
pub use shell::desktop_host::{data_path, run_desktop};
#[cfg(target_os = "ios")]
pub use shell::ios_host::{data_path, run_ios};
#[cfg(target_family = "wasm")]
pub use shell::web_host::start_flowie;
