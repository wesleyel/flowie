#[cfg(feature = "screenshots")]
mod dev;

mod agent;
mod app;
mod image;
mod outline;
mod overlays;
mod pages;
mod settings;
mod share;
mod text;
mod ui;

use std::borrow::Cow;
use std::path::PathBuf;

use flowie_doc::Workspace;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender};
use gpui::{App, AppContext, AssetSource, Entity, SharedString};

use crate::app::keymap;
use crate::outline::Outline;

pub(crate) struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(ui::icons::ICONS.iter().find(|(p, _)| *p == path).map(|(_, b)| Cow::Borrowed(*b)))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(ui::icons::ICONS.iter().filter(|(p, _)| p.starts_with(path)).map(|(p, _)| SharedString::from(*p)).collect())
    }
}

/// Shared GPUI initialization of the `Outline` entity across desktop and web hosts.
pub(crate) fn init_outline(
    ws: Workspace,
    db_path: Option<PathBuf>,
    meta: Vec<(String, String)>,
    config: settings::Config,
    load_error: Option<String>,
    save_err_tx: UnboundedSender<Option<String>>,
    mut save_err_rx: UnboundedReceiver<Option<String>>,
    background: bool,
    cx: &mut App,
) -> Entity<Outline> {
    let keys = config.keys.clone();
    flowie_math::load_fonts(cx);
    keymap::install(cx, &keys);

    let outline = cx.new(|cx| Outline::new(ws, db_path, meta, config, cx));
    outline.update(cx, |o, cx| {
        o.load_error = load_error;
        o.sync.set_save_status(save_err_tx);
        o.whats_new_on_launch(background, cx);
    });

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

    outline
}

#[cfg(not(target_family = "wasm"))]
pub use app::host::desktop::{data_path, run_desktop};
#[cfg(target_family = "wasm")]
pub use app::host::web::start_flowie;
