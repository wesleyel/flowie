//! iOS (`gpui_ios`) application host.
//! Owns SQLite workspace opening, lifecycle flush (background/quit), status bar style, and window setup.

use std::path::PathBuf;

use flowie_core::{images::ImageDir, Tree};
use flowie_doc::Workspace;
use gpui::{App, AppContext, AppLifecyclePhase, WindowOptions};
use gpui_ios::StatusBarContentStyle;

use crate::commands::keymap::KeymapEngine;
use crate::commands::{builtin::register_builtins, install_commands, CommandRegistry};
use crate::i18n::{self, t};
use crate::platform::{self, ios};
use crate::services::file_service::FileService;
use crate::shell::app_shell::AppShell;
use crate::Assets;

/// The outline database: `FLOWIE_DB`, or `flowie.sqlite` in the iOS container's Application Support folder.
pub fn data_path() -> PathBuf {
    ios::data_path()
}

pub fn set_status_bar_dark_background(dark: bool) {
    gpui_ios::ios::set_status_bar_style(if dark { StatusBarContentStyle::Light } else { StatusBarContentStyle::Dark });
}

pub fn run_ios() {
    let (save_err_tx, save_err_rx) = futures::channel::mpsc::unbounded::<Option<String>>();
    let mut load_error = None;
    let err_tx = save_err_tx.clone();
    let path = data_path();
    let (ws, db_path, meta) = match Workspace::open(&path, ImageDir::beside(&path), move |status| {
        let _ = err_tx.unbounded_send(status);
    }) {
        Ok((ws, meta)) => (ws, Some(path), meta),
        Err(e) => {
            eprintln!("flowie: could not load {}: {e}", path.display());
            load_error = Some(e);
            (Workspace::new(Tree::new()), None, Vec::new())
        }
    };

    let host_platform = platform::create_host();
    let config_path = host_platform.config_path(db_path.as_deref());
    let config = FileService::load_config_sync(&config_path);
    i18n::set(&config.language);

    let load_error =
        load_error.map(|e| if e.is_too_new() { t!("outline.db_too_new").to_string() } else { t!("outline.load_error", error = e) });

    let app = gpui_platform::application().with_assets(Assets);
    app.run(move |cx: &mut App| {
        platform::install_platform(host_platform.clone(), cx);
        let mut reg = CommandRegistry::new();
        register_builtins(&mut reg);
        install_commands(reg, cx);
        flowie_math::load_fonts(cx);
        KeymapEngine::install(&config, host_platform.as_ref(), cx);

        let shell =
            cx.new(|cx| AppShell::new(ws, db_path, meta, config_path, config, load_error, Some(save_err_tx), save_err_rx, false, cx));

        if let Ok(handle) = cx.open_window(WindowOptions::default(), {
            let shell = shell.clone();
            move |_, _| shell
        }) {
            let _ = handle.update(cx, |s, window, cx| {
                s.attach_window(window, cx);
            });
        }

        let shell_lifecycle = shell.clone();
        cx.on_app_lifecycle(move |phase, cx| {
            if matches!(phase, AppLifecyclePhase::Inactive | AppLifecyclePhase::Background) {
                let _ = shell_lifecycle.update(cx, |s, cx| {
                    let _ = s.flush(cx);
                });
            }
        })
        .detach();

        cx.on_app_quit(move |cx| {
            shell.update(cx, |s, cx| {
                let _ = s.flush(cx);
            });
            async {}
        })
        .detach();

        cx.activate(true);
    });
}
