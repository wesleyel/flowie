#[cfg(feature = "debug-api")]
pub mod debug_api;

// The lower layers live in `flowie-ui` and `flowie-services`; re-exported so `crate::ui::…` paths keep working.
pub use flowie_services as services;
pub(crate) use flowie_ui::image;
pub use flowie_ui::{command_schema, components, config, i18n, platform, text, ui};

// Layer 4 lives in `flowie-commands` (commands, keymap, tutorial) and `flowie-agent` (IPC and MCP);
// re-exported so `crate::commands::…`, `crate::tutorial::…` and `crate::agent::…` paths keep working.
#[cfg(not(target_family = "wasm"))]
pub(crate) use flowie_agent as agent;
pub use flowie_commands as commands;
pub use flowie_commands::tutorial;

pub mod overlays;
pub mod pages;
pub(crate) use flowie_outline::search_work;
pub mod share;
pub mod shell;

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
