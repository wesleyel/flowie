//! Desktop application host (`macOS`, `Windows`, `Linux`).
//! Owns the window lifecycle, single-instance lock, desktop system tray, URL opening, and shutdown flush.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use flowie_core::{images::ImageDir, Tree, ROOT};
use flowie_doc::Workspace;
use gpui::{px, size, App, AppContext, Bounds, Entity, Pixels, QuitMode, Size, TitlebarOptions, WindowBounds, WindowHandle, WindowOptions};

use crate::command_schema::DispatchTarget;
use crate::commands::keymap::KeymapEngine;
use crate::commands::{builtin::register_builtins, install_commands, CommandRegistry};
use crate::components;
#[cfg(feature = "debug-api")]
use crate::debug_api::shots;
use crate::i18n::{self, t};
use crate::platform::desktop::tray::{Tray, TrayEvent, TrayLabels};
use crate::platform::{self, desktop, Os};
use crate::services::file_service::FileService;
use crate::share::{is_package, path_from_url};
use crate::shell::agent_tools::start_agent;
use crate::shell::app_shell::AppShell;
use crate::{agent, Assets};

/// The outline database: `FLOWIE_DB`, or `flowie.sqlite` in the platform's data folder.
pub fn data_path() -> PathBuf {
    match std::env::var_os("FLOWIE_DB") {
        Some(p) => PathBuf::from(p),
        None => desktop::data_dir().join("flowie.sqlite"),
    }
}

#[derive(Clone)]
struct WindowHost {
    shell: Entity<AppShell>,
    window: Rc<RefCell<Option<WindowHandle<AppShell>>>>,
    default_size: Size<Pixels>,
    min_size: Size<Pixels>,
}

impl WindowHost {
    fn open(&self, focus: bool, cx: &mut App) -> Option<WindowHandle<AppShell>> {
        if let Some(existing) = *self.window.borrow() {
            if existing
                .update(cx, |_, window, cx| {
                    if focus {
                        cx.activate(true);
                        window.activate_window();
                    }
                })
                .is_ok()
            {
                return Some(existing);
            }
            *self.window.borrow_mut() = None;
        }
        #[cfg(feature = "debug-api")]
        let ignore_saved_bounds = crate::debug_api::is_shot_session() || std::env::var_os("FLOWIE_WINDOW_SIZE").is_some();
        #[cfg(not(feature = "debug-api"))]
        let ignore_saved_bounds = false;
        let saved = if ignore_saved_bounds {
            None
        } else {
            self.shell.read(cx).window_state.place().and_then(|place| place.open_at(self.min_size, cx))
        };
        let (display_id, window_bounds) =
            saved.map_or_else(|| (None, WindowBounds::Windowed(Bounds::centered(None, self.default_size, cx))), |(d, b)| (Some(d), b));
        let shell = self.shell.clone();
        let handle = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(window_bounds),
                    display_id,
                    titlebar: Some(TitlebarOptions { title: Some("Flowie".into()), ..Default::default() }),
                    window_min_size: Some(self.min_size),
                    app_id: Some("flowie.spokey.cn".into()),
                    window_decorations: Some(gpui::WindowDecorations::Server),
                    focus,
                    ..Default::default()
                },
                move |_, _| shell,
            )
            .ok()?;
        *self.window.borrow_mut() = Some(handle);
        let window_slot = Rc::clone(&self.window);
        handle
            .update(cx, |s, window, cx| {
                s.attach_window(window, cx);
                let weak = cx.weak_entity();
                window.on_window_should_close(cx, move |window, cx| {
                    let close = weak.update(cx, |s, cx| s.handle_window_close(window, cx)).unwrap_or(true);
                    if close {
                        *window_slot.borrow_mut() = None;
                    }
                    close
                });
            })
            .ok();
        if focus {
            cx.activate(true);
        }
        Some(handle)
    }

    fn close_window(&self, cx: &mut App) {
        let Some(handle) = *self.window.borrow() else { return };
        let window_slot = Rc::clone(&self.window);
        let _ = handle.update(cx, |shell, window, cx| {
            if shell.handle_window_close(window, cx) {
                *window_slot.borrow_mut() = None;
                window.remove_window();
            }
        });
    }

    fn quit(&self, cx: &mut App) {
        if let Some(handle) = *self.window.borrow() {
            let window_slot = Rc::clone(&self.window);
            if handle
                .update(cx, |shell, window, cx| {
                    if shell.request_quit(window, cx) {
                        *window_slot.borrow_mut() = None;
                        if platform::OS == Os::Mac {
                            window.remove_window();
                        } else {
                            cx.quit();
                        }
                    }
                })
                .is_ok()
            {
                return;
            }
            *self.window.borrow_mut() = None;
        }
        if self.shell.update(cx, |shell, cx| shell.flush(cx)).is_ok() {
            cx.quit();
        } else if let Some(handle) = self.open(true, cx) {
            let _ = handle.update(cx, |shell, window, cx| {
                if shell.request_quit(window, cx) {
                    cx.quit();
                }
            });
        }
    }
}

fn stress_tree(n: usize) -> Tree {
    let mut t = Tree::new();
    let words = ["alpha", "beta", "gamma", "delta", "研究", "笔记", "#todo", "@sam", "$x^2$", "**bold**"];
    let mut parents = vec![ROOT];
    for i in 0..n {
        let depth_parent = parents[(i * 7) % parents.len()];
        let text = format!("Item {i} {} {} {}", words[i % 10], words[(i / 10) % 10], words[(i / 100) % 10]);
        let idx = t.children(depth_parent).len();
        let id = t.create_at(depth_parent, idx, &text);
        if i % 5 == 0 && parents.len() < 2000 {
            parents.push(id);
        }
    }
    t.take_journal();
    t.take_dirty();
    t
}

pub fn run_desktop() {
    let t0 = Instant::now();
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("mcp") {
        agent::mcp::run(&data_path());
        return;
    }
    #[cfg(feature = "debug-api")]
    match args.get(1).map(String::as_str) {
        Some("shot") => {
            if let Err(e) = crate::debug_api::cmd_shot(&args[2..], &data_path()) {
                eprintln!("flowie shot: {e}");
                std::process::exit(1);
            }
            return;
        }
        Some("bench-ui") => {
            if let Err(e) = crate::debug_api::cmd_bench_ui(&args[2..]) {
                eprintln!("flowie bench-ui: {e}");
                std::process::exit(1);
            }
            return;
        }
        _ => {}
    }
    let background = args.iter().any(|a| a == "--background");
    let open_path = args.iter().skip(1).map(PathBuf::from).find(|p| is_package(p)).map(|p| std::path::absolute(&p).unwrap_or(p));
    let stress = args.iter().position(|a| a == "--stress").and_then(|i| args.get(i + 1)).and_then(|n| n.parse::<usize>().ok());

    let listener = match stress {
        Some(_) => None,
        None => match agent::claim(&data_path()) {
            agent::Claim::Owner(listener) => Some(listener),
            agent::Claim::Running(running) => {
                agent::hand_off(running, background, open_path.as_deref());
                return;
            }
            agent::Claim::Unresponsive => {
                eprintln!("flowie: another Flowie has {} open but isn't responding", data_path().display());
                std::process::exit(1);
            }
            agent::Claim::Unavailable(e) => {
                eprintln!("flowie: agent socket unavailable, running without it: {e}");
                None
            }
        },
    };

    let (save_err_tx, save_err_rx) = futures::channel::mpsc::unbounded::<Option<String>>();
    let mut load_error = None;
    let err_tx = save_err_tx.clone();
    let (ws, db_path, meta) = match stress {
        Some(n) => (Workspace::new(stress_tree(n)), None, Vec::new()),
        None => {
            let path = data_path();
            let opened = Workspace::open(&path, ImageDir::beside(&path), move |status| {
                let _ = err_tx.unbounded_send(status);
            });
            match opened {
                Ok((ws, meta)) => (ws, Some(path), meta),
                Err(e) => {
                    eprintln!("flowie: could not load {}: {e}", path.display());
                    load_error = Some(e);
                    (Workspace::new(Tree::new()), None, Vec::new())
                }
            }
        }
    };
    let n = ws.tree.len();

    let host_platform = platform::create_host();
    let config_path = host_platform.config_path(db_path.as_deref());
    let config = FileService::load_config_sync(&config_path);
    i18n::set(&config.language);

    let load_error =
        load_error.map(|e| if e.is_too_new() { t!("outline.db_too_new").to_string() } else { t!("outline.load_error", error = e) });
    let listener = listener.filter(|_| db_path.is_some());

    #[cfg(feature = "debug-api")]
    if args.iter().any(|a| a == "--headless") || std::env::var_os("FLOWIE_HEADLESS").is_some_and(|v| v != "0" && !v.is_empty()) {
        crate::debug_api::run_headless(ws, db_path, meta, config_path, config, load_error, save_err_tx, save_err_rx, listener);
        return;
    }

    if stress.is_some() {
        let t = Instant::now();
        let rows = flowie_core::flatten(&ws.tree, ROOT, &Default::default());
        let flat = t.elapsed();
        let t = Instant::now();
        let opts = flowie_core::ViewOptions { query: Some(flowie_core::Query::parse("gamma 笔记")), ..Default::default() };
        let hits = flowie_core::flatten(&ws.tree, ROOT, &opts);
        let search = t.elapsed();
        eprintln!(
            "flowie: flatten {} rows in {:.2} ms; search -> {} rows in {:.2} ms",
            rows.len(),
            flat.as_secs_f64() * 1e3,
            hits.len(),
            search.as_secs_f64() * 1e3
        );
    }
    let loaded_at = t0.elapsed();

    let (open_tx, mut open_rx) = futures::channel::mpsc::unbounded::<PathBuf>();
    if let Some(p) = open_path {
        let _ = open_tx.unbounded_send(p);
    }
    let app = desktop::choose_display(gpui_platform::application()).with_assets(Assets);
    let url_tx = open_tx.clone();
    app.on_open_urls(move |urls| {
        for p in urls.iter().filter_map(|u| path_from_url(u)).filter(|p| is_package(p)) {
            let _ = url_tx.unbounded_send(p);
        }
    });

    app.run(move |cx: &mut App| {
        cx.set_quit_mode(if platform::OS == Os::Mac { QuitMode::LastWindowClosed } else { QuitMode::Explicit });
        if platform::OS == Os::Linux {
            components::prompt::install(cx);
        }

        #[cfg(feature = "debug-api")]
        shots::apply_appearance();
        #[cfg(feature = "debug-api")]
        let window_size = std::env::var("FLOWIE_WINDOW_SIZE")
            .ok()
            .and_then(|v| v.split_once('x').and_then(|(w, h)| Some(size(px(w.parse().ok()?), px(h.parse().ok()?)))))
            .unwrap_or(size(px(920.), px(760.)));
        #[cfg(not(feature = "debug-api"))]
        let window_size = size(px(920.), px(760.));
        let min_size = size(px(420.), px(300.));

        platform::install_platform(host_platform.clone(), cx);
        let mut reg = CommandRegistry::new();
        register_builtins(&mut reg);
        install_commands(reg, cx);
        mathglyph::load_fonts(cx);
        KeymapEngine::install(&config, host_platform.as_ref(), cx);

        let (tray_tx, mut tray_rx) = futures::channel::mpsc::unbounded::<TrayEvent>();
        let tray_handle = Tray::start(TrayLabels::current(), tray_tx).map(Rc::new);

        let shell =
            cx.new(|cx| AppShell::new(ws, db_path, meta, config_path, config, load_error, Some(save_err_tx), save_err_rx, background, cx));
        shell.update(cx, |s, cx| {
            s.window_state.tray.set(tray_handle);
            let avail = s.window_state.tray_available();
            s.set_tray_available(avail, cx);
        });

        let host = WindowHost { shell: shell.clone(), window: Rc::new(RefCell::new(None)), default_size: window_size, min_size };
        host.open(!background, cx).expect("open window");

        {
            let host = host.clone();
            cx.on_action(move |act: &DispatchTarget, cx| match act.target.simple_command_id() {
                Some("window.close") => {
                    let host = host.clone();
                    cx.defer(move |cx| host.close_window(cx));
                }
                Some("app.quit") => {
                    let host = host.clone();
                    cx.defer(move |cx| host.quit(cx));
                }
                _ => {}
            });
        }

        if let Some(listener) = listener {
            let show_host = host.clone();
            start_agent(
                listener,
                shell.clone(),
                Rc::new(move |cx| {
                    let _ = show_host.open(true, cx);
                }),
                cx,
            );
        }

        {
            let host = host.clone();
            cx.spawn(async move |cx| {
                use futures::StreamExt;
                while let Some(event) = tray_rx.next().await {
                    cx.update(|cx| match event {
                        TrayEvent::Show => {
                            let _ = host.open(true, cx);
                        }
                        TrayEvent::Quit => host.quit(cx),
                    });
                }
            })
            .detach();
        }

        {
            let host = host.clone();
            cx.spawn(async move |cx| {
                use futures::StreamExt;
                while let Some(path) = open_rx.next().await {
                    cx.update(|cx| {
                        let _ = host.open(true, cx);
                        host.shell.update(cx, |s, cx| s.open_package_file(&path, cx));
                    });
                }
            })
            .detach();
        }
        drop(open_tx);

        cx.on_app_quit(move |cx| {
            shell.update(cx, |s, cx| {
                s.window_state.tray.clear();
                if let Err(error) = s.flush(cx) {
                    eprintln!("flowie: could not save before application shutdown: {error}");
                }
            });
            async {}
        })
        .detach();

        eprintln!(
            "flowie: {n} nodes loaded in {:.1} ms, window at {:.1} ms",
            loaded_at.as_secs_f64() * 1e3,
            t0.elapsed().as_secs_f64() * 1e3
        );
    });
}
