//! Desktop application host (`macOS`, `Windows`, `Linux`).
//! Owns the window lifecycle, single-instance lock, desktop system tray, URL opening, and shutdown flush.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use flowie_core::{images::ImageDir, NodeId, Tree, ROOT};
use flowie_doc::Workspace;
use gpui::{
    point, px, size, App, AppContext, Bounds, Entity, Pixels, QuitMode, Size, Subscription, TitlebarOptions, WindowBackgroundAppearance,
    WindowBounds, WindowDecorations, WindowHandle, WindowKind, WindowOptions,
};

use crate::actions::keymap::KeymapEngine;
use crate::agent;
use crate::commands::{builtin::register_builtins, install_commands, CommandRegistry};
use crate::debug_hooks::{self, HeadlessStart};
use crate::overlays::quick_capture::{QuickCaptureEvent, QuickCapturePanel, PANEL_H, PANEL_INSET, PANEL_W};
use crate::page::NodeLinkExpansion;
use crate::services::config_store::ConfigEvent;
use crate::services::file_service::FileService;
use crate::share::{is_package, path_from_url};
use crate::shell::agent_tools::start_agent;
use crate::shell::app_shell::AppShell;
use crate::Assets;
use flowie_ui::command_schema::DispatchTarget;
use flowie_ui::components;
use flowie_ui::i18n::{self, t};
use flowie_ui::platform::desktop::hotkey::{active_display_id, CaptureOrigin, GlobalHotkey, HotkeyEvent};
use flowie_ui::platform::desktop::tray::{Tray, TrayEvent, TrayLabels};
use flowie_ui::platform::{self, desktop, Os};
use flowie_ui::ui::theme::ActiveTheme;

#[derive(Debug, PartialEq, Eq)]
enum OpenRequest {
    Package(PathBuf),
    Node(NodeId, NodeLinkExpansion),
}

impl OpenRequest {
    fn from_url(url: &str) -> Option<Self> {
        if let Some(path) = path_from_url(url) {
            return is_package(&path).then_some(Self::Package(path));
        }
        let (scheme, rest) = url.split_once(':')?;
        if !scheme.eq_ignore_ascii_case("flowie") {
            return None;
        }

        // Match the complete spelling before any decoding or path normalization.
        let (raw, expand) = if let Some(authority) = rest.strip_prefix("//") {
            let (host, path) = authority.split_once('/')?;
            if !host.eq_ignore_ascii_case("node") {
                return None;
            }
            match path.split_once('?') {
                None => (path, NodeLinkExpansion::Keep),
                Some((id, "expand=keep")) => (id, NodeLinkExpansion::Keep),
                Some((id, "expand=all")) => (id, NodeLinkExpansion::All),
                Some((id, "expand=none")) => (id, NodeLinkExpansion::None),
                _ => return None,
            }
        } else {
            // Existing internal links use flowie:<full id> without parameters.
            (rest, NodeLinkExpansion::Keep)
        };

        // NodeId::from_str strips arbitrary hyphens. Accept only standard UUID positions here.
        let dashed = raw.len() == 36 && [8, 13, 18, 23].iter().all(|&i| raw.as_bytes()[i] == b'-');
        if raw.len() != 32 && !dashed {
            return None;
        }
        let id: NodeId = raw.parse().ok()?;
        (id != ROOT && !id.is_virtual()).then_some(Self::Node(id, expand))
    }
}

type OpenWaiter = Box<dyn FnOnce(Option<WindowHandle<AppShell>>, &mut App)>;

struct PendingOpen {
    focus: bool,
    waiters: Vec<OpenWaiter>,
}

#[derive(Clone)]
struct WindowHost {
    shell: Entity<AppShell>,
    window: Rc<RefCell<Option<WindowHandle<AppShell>>>>,
    opening: Rc<RefCell<Option<PendingOpen>>>,
    quitting: Rc<Cell<bool>>,
    default_size: Size<Pixels>,
    min_size: Size<Pixels>,
}

impl WindowHost {
    fn new(shell: Entity<AppShell>, default_size: Size<Pixels>, min_size: Size<Pixels>) -> Self {
        Self {
            shell,
            window: Rc::new(RefCell::new(None)),
            opening: Rc::new(RefCell::new(None)),
            quitting: Rc::new(Cell::new(false)),
            default_size,
            min_size,
        }
    }

    fn is_open(&self, cx: &App) -> bool {
        self.window.borrow().is_some_and(|h| h.read(cx).is_ok())
    }

    fn is_active(&self, cx: &mut App) -> bool {
        let handle = *self.window.borrow();
        handle.and_then(|h| h.update(cx, |_, w, _| w.is_window_active()).ok()).unwrap_or(false)
    }

    fn open(&self, focus: bool, cx: &mut App) {
        self.open_then(focus, cx, |_, _| {});
    }

    fn open_request(&self, request: OpenRequest, cx: &mut App) {
        match request {
            OpenRequest::Package(path) => self.open_package(path, cx),
            OpenRequest::Node(id, expand) => self.open_then(true, cx, move |handle, cx| {
                if let Some(handle) = handle {
                    let _ = handle.update(cx, |shell, window, cx| shell.open_node_link(id, expand, window, cx));
                }
            }),
        }
    }

    fn open_package(&self, path: PathBuf, cx: &mut App) {
        let shell = self.shell.clone();
        self.open_then(true, cx, move |handle, cx| {
            if handle.is_some() {
                shell.update(cx, |s, cx| s.open_package_file(&path, cx));
            }
        });
    }

    fn open_then(&self, focus: bool, cx: &mut App, on_ready: impl FnOnce(Option<WindowHandle<AppShell>>, &mut App) + 'static) {
        let existing = *self.window.borrow();
        if let Some(existing) = existing {
            if existing
                .update(cx, |_, window, cx| {
                    if focus {
                        cx.activate(true);
                        window.activate_window();
                    }
                })
                .is_ok()
            {
                on_ready(Some(existing), cx);
                return;
            }
            *self.window.borrow_mut() = None;
        }
        {
            let mut opening = self.opening.borrow_mut();
            if let Some(pending) = opening.as_mut() {
                pending.focus |= focus;
                pending.waiters.push(Box::new(on_ready));
                return;
            }
            *opening = Some(PendingOpen { focus, waiters: vec![Box::new(on_ready)] });
        }

        let ignore_saved_bounds =
            debug_hooks::is_shot_session() || (debug_hooks::hooks().is_some() && std::env::var_os("FLOWIE_WINDOW_SIZE").is_some());
        let saved = if ignore_saved_bounds {
            None
        } else {
            self.shell.read(cx).window_state.place().and_then(|place| place.open_at(self.min_size, cx))
        };
        let (display_id, window_bounds) =
            saved.map_or_else(|| (None, WindowBounds::Windowed(Bounds::centered(None, self.default_size, cx))), |(d, b)| (Some(d), b));
        let shell = self.shell.clone();
        let task = cx.open_window(
            WindowOptions {
                window_bounds: Some(window_bounds),
                display_id,
                titlebar: Some(TitlebarOptions {
                    title: Some("Flowie".into()),
                    appears_transparent: platform::OS == Os::Mac,
                    traffic_light_position: (platform::OS == Os::Mac).then(|| point(px(14.), px(12.))),
                }),
                window_min_size: Some(self.min_size),
                app_id: Some("flowie.spokey.cn".into()),
                window_decorations: Some(gpui::WindowDecorations::Server),
                focus,
                ..Default::default()
            },
            move |_, _| shell,
        );
        let this = self.clone();
        cx.spawn(async move |cx| {
            let result = task.await;
            cx.update(|cx| {
                let pending = this.opening.borrow_mut().take();
                let want_focus = pending.as_ref().map_or(focus, |p| p.focus);
                let handle = match result {
                    Ok(handle) => {
                        *this.window.borrow_mut() = Some(handle);
                        let window_slot = Rc::clone(&this.window);
                        let attached = handle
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
                                if want_focus {
                                    cx.activate(true);
                                    window.activate_window();
                                }
                            })
                            .is_ok();
                        if attached {
                            Some(handle)
                        } else {
                            *this.window.borrow_mut() = None;
                            None
                        }
                    }
                    Err(err) => {
                        eprintln!("flowie: failed to open window: {err:#}");
                        None
                    }
                };
                if let Some(pending) = pending {
                    for waiter in pending.waiters {
                        waiter(handle, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn close_window(&self, capture: &CaptureWindowHost, cx: &mut App) {
        let cap = *capture.window.borrow();
        if let Some(cap) = cap {
            let active = cap.update(cx, |_, w, _| w.is_window_active()).unwrap_or(false);
            if active {
                capture.dismiss(true, cx);
                return;
            }
        }
        let Some(handle) = *self.window.borrow() else { return };
        let window_slot = Rc::clone(&self.window);
        let _ = handle.update(cx, |shell, window, cx| {
            if shell.handle_window_close(window, cx) {
                *window_slot.borrow_mut() = None;
                window.remove_window();
            }
        });
    }

    fn quit(&self, capture: &CaptureWindowHost, cx: &mut App) {
        if self.quitting.get() {
            return;
        }
        capture.close_without_restore(cx);
        let handle = *self.window.borrow();
        if let Some(handle) = handle {
            let window_slot = Rc::clone(&self.window);
            let quitting = Rc::clone(&self.quitting);
            if handle
                .update(cx, |shell, window, cx| {
                    if shell.request_quit(window, cx) {
                        quitting.set(true);
                        *window_slot.borrow_mut() = None;
                        cx.quit();
                    } else {
                        cx.notify();
                    }
                })
                .is_ok()
            {
                return;
            }
            *self.window.borrow_mut() = None;
        }
        if self.shell.update(cx, |shell, cx| shell.flush_for_quit(cx)).is_ok() {
            self.quitting.set(true);
            cx.quit();
        } else {
            let window_slot = Rc::clone(&self.window);
            let quitting = Rc::clone(&self.quitting);
            self.open_then(true, cx, move |handle, cx| {
                let Some(handle) = handle else { return };
                let _ = handle.update(cx, |shell, window, cx| {
                    if shell.request_quit(window, cx) {
                        quitting.set(true);
                        *window_slot.borrow_mut() = None;
                        cx.quit();
                    } else {
                        cx.notify();
                    }
                });
            });
        }
    }
}

#[derive(Clone)]
struct CaptureWindowHost {
    shell: Entity<AppShell>,
    main_host: WindowHost,
    window: Rc<RefCell<Option<WindowHandle<QuickCapturePanel>>>>,
    opening: Rc<Cell<bool>>,
    open_seq: Rc<Cell<u64>>,
    origin: Rc<RefCell<CaptureOrigin>>,
    panel_subs: Rc<RefCell<Vec<Subscription>>>,
}

impl CaptureWindowHost {
    fn new(shell: Entity<AppShell>, main_host: WindowHost) -> Self {
        Self {
            shell,
            main_host,
            window: Rc::new(RefCell::new(None)),
            opening: Rc::new(Cell::new(false)),
            open_seq: Rc::new(Cell::new(0)),
            origin: Rc::new(RefCell::new(CaptureOrigin::None)),
            panel_subs: Rc::new(RefCell::new(Vec::new())),
        }
    }

    fn is_open(&self, cx: &App) -> bool {
        self.window.borrow().is_some_and(|h| h.read(cx).is_ok())
    }

    fn toggle(&self, cx: &mut App) {
        if self.opening.get() {
            return;
        }
        let existing = *self.window.borrow();
        if let Some(existing) = existing {
            match existing.update(cx, |_, w, _| w.is_window_active()) {
                Ok(true) => {
                    self.dismiss(true, cx);
                    return;
                }
                Ok(false) => {
                    let _ = existing.update(cx, |panel, window, cx| {
                        cx.activate(true);
                        window.activate_window();
                        panel.focus_initial(window, cx);
                    });
                    return;
                }
                Err(_) => {
                    *self.window.borrow_mut() = None;
                }
            }
        }
        self.open(cx);
    }

    fn open(&self, cx: &mut App) {
        if self.opening.get() {
            return;
        }
        if self.is_open(cx) {
            self.toggle(cx);
            return;
        }
        let main_active = self.main_host.is_active(cx);
        *self.origin.borrow_mut() = CaptureOrigin::snapshot(main_active);

        let k = cx.theme().ui_scale;
        let inset = match platform::OS {
            Os::Linux | Os::Windows => PANEL_INSET * 2.,
            _ => 0.,
        };
        let win_size = size(px((PANEL_W * k).round() + inset), px((PANEL_H * k).round() + inset));
        let display_id = active_display_id(cx);
        let display = display_id.and_then(|id| cx.find_display(id)).or_else(|| cx.primary_display());
        let bounds = match display {
            Some(d) => {
                let vis = d.visible_bounds();
                let w = win_size.width.min(vis.size.width);
                let h = win_size.height.min(vis.size.height);
                let x = vis.origin.x + ((vis.size.width - w) * 0.5).max(px(0.));
                let top_offset = (vis.size.height * 0.24).min(px(220.)).max(px(24.));
                let y = (vis.origin.y + top_offset).min((vis.origin.y + vis.size.height - h).max(vis.origin.y));
                Bounds::new(point(x, y), size(w, h))
            }
            None => Bounds::centered(None, win_size, cx),
        };

        let (session, config, draft, load_error) = {
            let s = self.shell.read(cx);
            (s.session.clone(), s.config.clone(), s.quick_capture_draft.clone(), s.load_error.clone())
        };
        let kind = if platform::OS == Os::Linux { WindowKind::Floating } else { WindowKind::PopUp };
        let window_decorations = if platform::OS == Os::Linux { Some(WindowDecorations::Client) } else { None };

        let seq = self.open_seq.get().wrapping_add(1);
        self.open_seq.set(seq);
        self.opening.set(true);

        let task = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                display_id,
                titlebar: None,
                window_background: WindowBackgroundAppearance::Transparent,
                focus: true,
                show: true,
                kind,
                is_movable: true,
                is_resizable: false,
                is_minimizable: false,
                app_id: Some("flowie.spokey.cn".into()),
                window_decorations,
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| QuickCapturePanel::new(session, Some(config), draft, load_error, true, window, cx)),
        );

        let this = self.clone();
        cx.spawn(async move |cx| {
            let result = task.await;
            cx.update(|cx| {
                if this.open_seq.get() != seq {
                    if let Ok(handle) = result {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                    return;
                }
                this.opening.set(false);
                let handle = match result {
                    Ok(handle) => handle,
                    Err(err) => {
                        eprintln!("flowie: failed to open quick capture window: {err:#}");
                        *this.origin.borrow_mut() = CaptureOrigin::None;
                        return;
                    }
                };

                *this.window.borrow_mut() = Some(handle);
                this.panel_subs.borrow_mut().clear();

                let cap_for_events = this.clone();
                let cap_for_close = this.clone();
                let window_slot = Rc::clone(&this.window);
                let origin_slot = Rc::clone(&this.origin);
                let subs_slot = Rc::clone(&this.panel_subs);

                let _ = handle.update(cx, |panel, window, cx| {
                    desktop::window_frame::hide_popup_border(window);
                    let entity = cx.entity();
                    let sub_ev = cx.subscribe(&entity, move |_, _, ev: &QuickCaptureEvent, cx| {
                        cap_for_events.handle_panel_event(ev.clone(), cx);
                    });
                    let panel_for_close = entity.clone();
                    let seen_active = Cell::new(window.is_window_active());
                    let sub_act = cx.observe_window_activation(window, move |panel, window, cx| {
                        if window.is_window_active() {
                            seen_active.set(true);
                        } else if seen_active.get() {
                            panel.cancel_composition(Some(window), cx);
                            *origin_slot.borrow_mut() = CaptureOrigin::None;
                            *window_slot.borrow_mut() = None;
                            window.remove_window();
                        }
                    });
                    subs_slot.borrow_mut().extend([sub_ev, sub_act]);

                    window.on_window_should_close(cx, move |window, cx| {
                        panel_for_close.update(cx, |panel, cx| panel.cancel_composition(Some(window), cx));
                        *cap_for_close.window.borrow_mut() = None;
                        *cap_for_close.origin.borrow_mut() = CaptureOrigin::None;
                        true
                    });
                    panel.focus_initial(window, cx);
                });
                cx.activate(true);
                let _ = handle.update(cx, |panel, window, cx| {
                    window.activate_window();
                    panel.focus_initial(window, cx);
                });
            });
        })
        .detach();
    }

    fn handle_panel_event(&self, event: QuickCaptureEvent, cx: &mut App) {
        match event {
            QuickCaptureEvent::Saved { toast, .. } => {
                if let Some(msg) = toast {
                    self.shell.update(cx, |s, cx| s.show_toast(msg, cx));
                }
                let this = self.clone();
                cx.defer(move |cx| this.dismiss(true, cx));
            }
            QuickCaptureEvent::SaveAndOpen { outcome, toast } => {
                let this = self.clone();
                cx.defer(move |cx| {
                    this.close_without_restore(cx);
                    let shell = this.shell.clone();
                    this.main_host.open_then(true, cx, move |_, cx| {
                        shell.update(cx, |s, cx| {
                            if let Some(msg) = toast {
                                s.show_toast(msg, cx);
                            }
                            s.reveal_captured_node(outcome.parent, outcome.first, cx);
                        });
                    });
                });
            }
            QuickCaptureEvent::OpenMainWindow => {
                let this = self.clone();
                cx.defer(move |cx| {
                    this.close_without_restore(cx);
                    this.main_host.open(true, cx);
                });
            }
            QuickCaptureEvent::Dismiss => {
                let this = self.clone();
                cx.defer(move |cx| this.dismiss(true, cx));
            }
        }
    }

    fn close_without_restore(&self, cx: &mut App) {
        self.open_seq.set(self.open_seq.get().wrapping_add(1));
        self.opening.set(false);
        *self.origin.borrow_mut() = CaptureOrigin::None;
        self.panel_subs.borrow_mut().clear();
        let handle = self.window.borrow_mut().take();
        if let Some(handle) = handle {
            let _ = handle.update(cx, |panel, window, cx| {
                panel.cancel_composition(Some(window), cx);
                window.remove_window();
            });
        }
    }

    fn dismiss(&self, restore_focus: bool, cx: &mut App) {
        self.open_seq.set(self.open_seq.get().wrapping_add(1));
        self.opening.set(false);
        let origin = std::mem::replace(&mut *self.origin.borrow_mut(), CaptureOrigin::None);
        self.panel_subs.borrow_mut().clear();
        let handle = self.window.borrow_mut().take();
        if let Some(handle) = handle {
            let _ = handle.update(cx, |panel, window, cx| {
                panel.cancel_composition(Some(window), cx);
                window.remove_window();
            });
        }
        if !restore_focus {
            return;
        }
        let main_visible = self.main_host.is_open(cx);
        if origin.restore_external(main_visible, cx) {
            let main = *self.main_host.window.borrow();
            if let Some(main) = main {
                let _ = main.update(cx, |_, window, _| window.activate_window());
            }
        }
    }
}

/// Installs weak host callbacks on `shell` so `AppShell` can trigger Quick Capture and
/// explicit app quit without creating an `AppShell -> WindowHost -> Entity<AppShell>` cycle.
/// Both defer onto `cx` because `CommandHost` invocations run while `AppShell` is being updated
/// (e.g., `AppShell::render` flushing `PendingWindowOp`s or `on_dispatch_action`), whereas
/// `CaptureWindowHost` and `WindowHost` read or update `Entity<AppShell>` directly.
fn wire_shell_host_callbacks(shell: &mut AppShell, host: &Rc<WindowHost>, capture_host: &Rc<CaptureWindowHost>) {
    let weak_cap = Rc::downgrade(capture_host);
    shell.external_quick_capture = Some(Rc::new(move |cx| {
        let weak_cap = weak_cap.clone();
        cx.defer(move |cx| {
            if let Some(cap) = weak_cap.upgrade() {
                cap.toggle(cx);
            }
        });
    }));
    let weak_host = Rc::downgrade(host);
    let weak_cap = Rc::downgrade(capture_host);
    shell.external_quit = Some(Rc::new(move |cx| {
        let weak_host = weak_host.clone();
        let weak_cap = weak_cap.clone();
        cx.defer(move |cx| {
            if let (Some(host), Some(cap)) = (weak_host.upgrade(), weak_cap.upgrade()) {
                host.quit(&cap, cx);
            }
        });
    }));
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

const CLI_USAGE: &str = r#"Usage: flowie [OPTIONS] [PACKAGE.flowie]
       flowie <COMMAND>

Commands:
  mcp           Run the MCP stdio server against the local outline database

Options:
  -h, --help        Print help and exit
  -V, --version     Print version and exit
      --background  Start in the background without focusing the window
      --capture     Open the Quick Capture panel on launch
      --stress <N>  Launch with an in-memory stress-test outline of N bullets"#;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct LaunchOptions {
    background: bool,
    capture: bool,
    open_path: Option<PathBuf>,
    stress: Option<usize>,
    headless: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CliAction {
    Help,
    Version,
    Mcp,
    Shot(Vec<String>),
    BenchUi(Vec<String>),
    Launch(LaunchOptions),
}

fn parse_cli_args(args: &[String]) -> Result<CliAction, String> {
    match args.get(1).map(String::as_str) {
        Some("mcp") => return Ok(CliAction::Mcp),
        Some("shot") => return Ok(CliAction::Shot(args[2..].to_vec())),
        Some("bench-ui") => return Ok(CliAction::BenchUi(args[2..].to_vec())),
        _ => {}
    }

    let mut opts = LaunchOptions::default();
    let rest = args.get(1..).unwrap_or(&[]);
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].as_str();
        match arg {
            "-h" | "--help" => return Ok(CliAction::Help),
            "-V" | "--version" => return Ok(CliAction::Version),
            "--background" => opts.background = true,
            "--capture" => opts.capture = true,
            "--headless" => opts.headless = true,
            "--stress" => {
                i += 1;
                let raw = rest.get(i).ok_or_else(|| "missing value after `--stress`".to_string())?;
                let n = raw.parse::<usize>().map_err(|_| format!("invalid value for `--stress`: `{raw}`"))?;
                opts.stress = Some(n);
            }
            _ if arg.starts_with("--stress=") => {
                let raw = &arg["--stress=".len()..];
                let n = raw.parse::<usize>().map_err(|_| format!("invalid value for `--stress`: `{raw}`"))?;
                opts.stress = Some(n);
            }
            #[cfg(target_os = "macos")]
            _ if arg.starts_with("-psn_") => {}
            #[cfg(target_os = "macos")]
            _ if arg.starts_with("-NS") || arg.starts_with("-Apple") => {
                if rest.get(i + 1).is_some_and(|next| !next.starts_with('-')) {
                    i += 1;
                }
            }
            _ if arg.starts_with('-') => {
                return Err(format!("unknown option `{arg}`"));
            }
            _ => {
                let path = PathBuf::from(arg);
                if is_package(&path) {
                    if opts.open_path.is_some() {
                        return Err(format!("unexpected extra package `{arg}`"));
                    }
                    opts.open_path = Some(path);
                } else {
                    return Err(format!("unknown argument `{arg}`"));
                }
            }
        }
        i += 1;
    }

    Ok(CliAction::Launch(opts))
}

pub fn run_desktop() {
    let t0 = Instant::now();
    let default_db = FileService::default_data_path();
    agent::mcp::configure(agent::mcp::HostConfig {
        default_db: Some(default_db.clone()),
        spoof_exe: debug_hooks::hooks().map(|_| debug_hooks::is_shot_session as fn() -> bool),
    });
    let args: Vec<String> = std::env::args().collect();
    let opts = match parse_cli_args(&args) {
        Ok(CliAction::Help) => {
            println!("{}", debug_hooks::hooks().map_or(CLI_USAGE, |h| h.cli_usage));
            std::process::exit(0);
        }
        Ok(CliAction::Version) => {
            println!("flowie {}", env!("CARGO_PKG_VERSION"));
            std::process::exit(0);
        }
        Ok(CliAction::Mcp) => {
            agent::mcp::run(&default_db);
            return;
        }
        Ok(CliAction::Shot(sub_args)) => {
            let shot =
                debug_hooks::hooks().map_or(Err("this build has no debug API".to_string()), |h| (h.cmd_shot)(&sub_args, &default_db));
            if let Err(e) = shot {
                eprintln!("flowie shot: {e}");
                std::process::exit(1);
            }
            return;
        }
        Ok(CliAction::BenchUi(sub_args)) => {
            let bench = debug_hooks::hooks().map_or(Err("this build has no debug API".to_string()), |h| (h.cmd_bench_ui)(&sub_args));
            if let Err(e) = bench {
                eprintln!("flowie bench-ui: {e}");
                std::process::exit(1);
            }
            return;
        }
        Ok(CliAction::Launch(opts)) => opts,
        Err(e) => {
            eprintln!("flowie: {e}\nTry `flowie --help` for usage.");
            std::process::exit(2);
        }
    };
    let background = opts.background;
    let capture = opts.capture;
    let open_path = opts.open_path.map(|p| std::path::absolute(&p).unwrap_or(p));
    let stress = opts.stress;

    let listener = match stress {
        Some(_) => None,
        None => match agent::claim(&default_db) {
            agent::Claim::Owner(listener) => Some(listener),
            agent::Claim::Running(running) => {
                agent::hand_off(running, background, capture, open_path.as_deref());
                return;
            }
            agent::Claim::Unresponsive => {
                eprintln!("flowie: another Flowie has {} open but isn't responding", default_db.display());
                std::process::exit(1);
            }
            agent::Claim::Unavailable(e) => {
                eprintln!("flowie: agent socket unavailable, running without it: {e}");
                None
            }
        },
    };

    #[cfg(target_os = "windows")]
    desktop::hold_running_mutex();

    let (save_err_tx, save_err_rx) = futures::channel::mpsc::unbounded::<Option<String>>();
    let err_tx = save_err_tx.clone();
    // Read the outline on its own thread while the app, its fonts and the platform start up;
    // the window waits for it only when it needs the outline.
    let opening = match stress {
        Some(n) => Opening::Ready(Workspace::new(stress_tree(n))),
        None => {
            let path = default_db;
            let reading = path.clone();
            let thread = std::thread::Builder::new()
                .name("flowie-open".into())
                .spawn(move || {
                    Workspace::open(&reading, ImageDir::beside(&reading), move |status| {
                        let _ = err_tx.unbounded_send(status);
                    })
                })
                .expect("start the thread that opens the outline");
            Opening::Reading(path, thread)
        }
    };

    let host_platform = platform::create_host();
    // The outline's own settings, as long as it opens.
    let config_path = FileService::config_path_for(opening.path());
    let config = FileService::load_config_sync(&config_path);
    i18n::set(&config.language);

    if opts.headless || std::env::var_os("FLOWIE_HEADLESS").is_some_and(|v| v != "0" && !v.is_empty()) {
        let Some(hooks) = debug_hooks::hooks() else {
            eprintln!("flowie: --headless requires the flowie-debug binary");
            std::process::exit(1);
        };
        let opened = opening.join(config_path, config);
        let listener = listener.filter(|_| opened.db_path.is_some());
        let Opened { ws, db_path, meta, config_path, config, load_error } = opened;
        (hooks.run_headless)(HeadlessStart { ws, db_path, meta, config_path, config, load_error, save_err_tx, save_err_rx, listener });
        return;
    }

    if let Opening::Ready(ws) = &opening {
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

    let has_initial_open_path = open_path.is_some();
    let (open_tx, mut open_rx) = futures::channel::mpsc::unbounded::<OpenRequest>();
    if let Some(p) = open_path {
        let _ = open_tx.unbounded_send(OpenRequest::Package(p));
    }
    let app = desktop::choose_display(gpui_platform::application()).with_assets(Assets);
    let url_tx = open_tx.clone();
    app.on_open_urls(move |urls| {
        for request in urls.iter().filter_map(|url| OpenRequest::from_url(url)) {
            let _ = url_tx.unbounded_send(request);
        }
    });
    let reopen_slot: Rc<RefCell<Option<WindowHost>>> = Rc::new(RefCell::new(None));
    {
        let reopen_slot = Rc::clone(&reopen_slot);
        app.on_reopen(move |cx| {
            let host = reopen_slot.borrow().clone();
            if let Some(h) = host {
                h.open(true, cx);
            }
        });
    }

    app.run(move |cx: &mut App| {
        cx.set_quit_mode(QuitMode::Explicit);
        if platform::OS == Os::Linux {
            components::prompt::install(cx);
        }

        if let Some(h) = debug_hooks::hooks() {
            (h.apply_appearance)();
        }
        let window_size = if debug_hooks::hooks().is_some() {
            std::env::var("FLOWIE_WINDOW_SIZE")
                .ok()
                .and_then(|v| v.split_once('x').and_then(|(w, h)| Some(size(px(w.parse().ok()?), px(h.parse().ok()?)))))
                .unwrap_or(size(px(920.), px(760.)))
        } else {
            size(px(920.), px(760.))
        };
        let min_size = size(px(420.), px(300.));

        platform::install_platform(host_platform.clone(), cx);
        let mut reg = CommandRegistry::new();
        register_builtins(&mut reg);
        install_commands(reg, cx);
        mathglyph::load_fonts(cx);
        KeymapEngine::install(&config, host_platform.as_ref(), cx);

        let (tray_tx, mut tray_rx) = futures::channel::mpsc::unbounded::<TrayEvent>();
        let tray_handle = Tray::start(TrayLabels::current(), tray_tx).map(Rc::new);

        let (hotkey_tx, mut hotkey_rx) = futures::channel::mpsc::unbounded::<HotkeyEvent>();
        let global_hotkey = Rc::new(RefCell::new(GlobalHotkey::new(hotkey_tx)));
        let initial_stroke = config.effective_quick_capture_hotkey(platform::OS);
        let initial_hk_err = global_hotkey.borrow_mut().set_shortcut(initial_stroke.as_deref()).err();
        platform::set_global_hotkey_error(initial_hk_err, cx);
        let mac_keep_alive = platform::OS == Os::Mac && global_hotkey.borrow().current_shortcut().is_some();

        let Opened { ws, db_path, meta, config_path, config, load_error } = opening.join(config_path, config);
        let n = ws.tree.len();
        let loaded_at = t0.elapsed();
        let listener = listener.filter(|_| db_path.is_some());
        let shell =
            cx.new(|cx| AppShell::new(ws, db_path, meta, config_path, config, load_error, Some(save_err_tx), save_err_rx, background, cx));
        let host = Rc::new(WindowHost::new(shell.clone(), window_size, min_size));
        *reopen_slot.borrow_mut() = Some((*host).clone());
        let capture_host = Rc::new(CaptureWindowHost::new(shell.clone(), (*host).clone()));

        shell.update(cx, |s, cx| {
            s.window_state.tray.set(tray_handle);
            let avail = s.window_state.tray_available();
            s.set_tray_available(avail, cx);
            s.keep_alive_on_close = mac_keep_alive;
            wire_shell_host_callbacks(s, &host, &capture_host);
        });

        {
            let cfg_entity = shell.read(cx).config.clone();
            let hk = Rc::clone(&global_hotkey);
            let shell_weak = shell.downgrade();
            cx.subscribe(&cfg_entity, move |cfg_store, ev: &ConfigEvent, cx| {
                let rebind = match ev {
                    ConfigEvent::Changed { global_hotkey, .. } => *global_hotkey,
                    ConfigEvent::ReloadedFromDisk => true,
                };
                if rebind {
                    let next_stroke = cfg_store.read(cx).config().effective_quick_capture_hotkey(platform::OS);
                    let err = hk.borrow_mut().set_shortcut(next_stroke.as_deref()).err();
                    platform::set_global_hotkey_error(err, cx);
                    if platform::OS == Os::Mac {
                        let keep = hk.borrow().current_shortcut().is_some();
                        let _ = shell_weak.update(cx, |s, _| s.keep_alive_on_close = keep);
                    }
                }
            })
            .detach();
        }

        if capture && !background && !has_initial_open_path {
            capture_host.open(cx);
        } else if !background {
            host.open_then(true, cx, |handle, cx| {
                if handle.is_none() {
                    cx.quit();
                }
            });
        } else if platform::OS != Os::Mac || debug_hooks::is_shot_session() {
            host.open_then(false, cx, |handle, cx| {
                if handle.is_none() {
                    cx.quit();
                }
            });
        }

        {
            let host = host.clone();
            let capture_host = capture_host.clone();
            cx.on_action(move |act: &DispatchTarget, cx| match act.target.simple_command_id() {
                Some("window.close") => {
                    let host = host.clone();
                    let cap = capture_host.clone();
                    cx.defer(move |cx| host.close_window(&cap, cx));
                }
                Some("app.quit") => {
                    let host = host.clone();
                    let cap = capture_host.clone();
                    cx.defer(move |cx| host.quit(&cap, cx));
                }
                Some("app.quick_capture") => {
                    let cap = capture_host.clone();
                    cx.defer(move |cx| cap.toggle(cx));
                }
                _ => {}
            });
        }

        if let Some(listener) = listener {
            let show_host = host.clone();
            let cap_host = capture_host.clone();
            start_agent(
                listener,
                shell.clone(),
                Rc::new(move |path, cx| match path {
                    Some(path) => show_host.open_package(path, cx),
                    None => show_host.open(true, cx),
                }),
                Rc::new(move |cx| {
                    cap_host.toggle(cx);
                }),
                cx,
            );
        }

        {
            let cap = capture_host.clone();
            cx.spawn(async move |cx| {
                use futures::StreamExt;
                while let Some(HotkeyEvent::Triggered) = hotkey_rx.next().await {
                    cx.update(|cx| cap.toggle(cx));
                }
            })
            .detach();
        }

        {
            let host = host.clone();
            let cap = capture_host.clone();
            cx.spawn(async move |cx| {
                use futures::StreamExt;
                while let Some(event) = tray_rx.next().await {
                    cx.update(|cx| match event {
                        TrayEvent::Show => host.open(true, cx),
                        TrayEvent::QuickCapture => cap.toggle(cx),
                        TrayEvent::Quit => host.quit(&cap, cx),
                    });
                }
            })
            .detach();
        }

        {
            let host = host.clone();
            cx.spawn(async move |cx| {
                use futures::StreamExt;
                while let Some(request) = open_rx.next().await {
                    cx.update(|cx| host.open_request(request, cx));
                }
            })
            .detach();
        }
        drop(open_tx);

        cx.on_app_quit(move |cx| {
            let _ = global_hotkey.borrow_mut().set_shortcut(None);
            let _host = &host;
            capture_host.close_without_restore(cx);
            shell.update(cx, |s, cx| {
                s.external_quick_capture = None;
                s.external_quit = None;
                s.window_state.tray.clear();
                if let Err(error) = s.flush_on_app_quit(cx) {
                    eprintln!("flowie: could not save before application shutdown: {error}");
                }
            });
            async {}
        })
        .detach();

        eprintln!(
            "flowie: {n} nodes ready at {:.1} ms, window at {:.1} ms",
            loaded_at.as_secs_f64() * 1e3,
            t0.elapsed().as_secs_f64() * 1e3
        );
    });
}

/// The outline the window opens: being read on its own thread, or built in memory.
enum Opening {
    Reading(PathBuf, std::thread::JoinHandle<Result<(Workspace, Vec<(String, String)>), flowie_core::store::OpenError>>),
    Ready(Workspace),
}

/// What [`Opening::join`] gives the shell.
struct Opened {
    ws: Workspace,
    db_path: Option<PathBuf>,
    meta: Vec<(String, String)>,
    config_path: PathBuf,
    config: crate::config::AppConfig,
    load_error: Option<String>,
}

impl Opening {
    /// The database it reads, if any.
    fn path(&self) -> Option<&Path> {
        match self {
            Opening::Reading(path, _) => Some(path),
            Opening::Ready(_) => None,
        }
    }

    /// Wait for the outline. One that fails to open leaves an empty outline, and settings
    /// read from where they are kept without a database.
    fn join(self, config_path: PathBuf, config: crate::config::AppConfig) -> Opened {
        let (path, opened) = match self {
            Opening::Ready(ws) => return Opened { ws, db_path: None, meta: Vec::new(), config_path, config, load_error: None },
            Opening::Reading(path, thread) => {
                let opened = thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic));
                (path, opened)
            }
        };
        match opened {
            Ok((ws, meta)) => Opened { ws, db_path: Some(path), meta, config_path, config, load_error: None },
            Err(e) => {
                eprintln!("flowie: could not load {}: {e}", path.display());
                let load_error =
                    Some(if e.is_too_new() { t!("outline.db_too_new").to_string() } else { t!("outline.load_error", error = e) });
                let config_path = FileService::config_path_for(None);
                let config = FileService::load_config_sync(&config_path);
                Opened { ws: Workspace::new(Tree::new()), db_path: None, meta: Vec::new(), config_path, config, load_error }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn node_urls_accept_only_full_ids_and_known_expansion_modes() {
        let id: NodeId = "c239e043175d4aa28788a118eaf4eb92".parse().unwrap();
        let dashed = "C239E043-175D-4AA2-8788-A118EAF4EB92";
        for (url, expand) in [
            (format!("flowie://node/{id}"), NodeLinkExpansion::Keep),
            (format!("flowie://node/{id}?expand=keep"), NodeLinkExpansion::Keep),
            (format!("FLOWIE://NODE/{dashed}?expand=all"), NodeLinkExpansion::All),
            (format!("flowie://node/{id}?expand=none"), NodeLinkExpansion::None),
            (format!("flowie:{id}"), NodeLinkExpansion::Keep),
            (format!("flowie:{dashed}"), NodeLinkExpansion::Keep),
        ] {
            assert_eq!(OpenRequest::from_url(&url), Some(OpenRequest::Node(id, expand)));
        }
        for url in [
            "flowie://node/1234",
            "flowie:1234",
            "flowie://node/00000000000000000000000000000000",
            "flowie://node/c239e043175d8aa28788a118eaf4eb92",
            "flowie://node/c239e043175d4aa28788a118eaf4eb9z",
            "flowie://node/c239-e043175d-4aa2-8788-a118eaf4eb92",
            "flowie://node/file.flowie",
            "flowie://file/notes.flowie",
        ] {
            assert_eq!(OpenRequest::from_url(url), None, "{url}");
        }
        for url in [
            format!("other://node/{id}"),
            format!("flowie://user@node/{id}"),
            format!("flowie://node:80/{id}"),
            format!("flowie://node/../{id}"),
            format!("flowie://node/{id}/"),
            format!("flowie://node/{id}%2F"),
            format!("flowie://node/{id}#fragment"),
            format!("flowie://node/{id}?"),
            format!("flowie://node/{id}?expand=unknown"),
            format!("flowie://node/{id}?expand=all&expand=none"),
            format!("flowie://node/{id}?expand=keep#x"),
            format!("flowie://node/{id}?action=delete"),
            format!("flowie:{id}?action=delete"),
        ] {
            assert_eq!(OpenRequest::from_url(&url), None, "{url}");
        }
    }

    #[test]
    fn node_urls_leave_file_imports_in_order() {
        let urls = [
            "file://localhost/tmp/A%20B.flowie",
            "file:///tmp/text.txt",
            "flowie:bad",
            "flowie://node/00000000000000000000000000000001",
            "file:///tmp/C.FLOWIE",
        ];
        let requests: Vec<_> = urls.into_iter().filter_map(OpenRequest::from_url).collect();
        assert_eq!(
            requests,
            [
                OpenRequest::Package("/tmp/A B.flowie".into()),
                OpenRequest::Node(NodeId(1), NodeLinkExpansion::Keep),
                OpenRequest::Package("/tmp/C.FLOWIE".into()),
            ]
        );
    }

    #[gpui::test]
    fn node_urls_wait_for_attach_then_reuse_the_main_window(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });
        let dir = tempfile::tempdir().unwrap();
        let mut tree = Tree::new();
        let first = tree.create_at(ROOT, 0, "First");
        let second = tree.create_at(ROOT, 1, "Second");
        tree.create_at(first, 0, "One");
        tree.create_at(second, 0, "Two");
        tree.take_journal();
        let revision = tree.revision();
        let mut config = crate::config::AppConfig::default();
        config.seen_version = Some(flowie_ui::build_info::running_version().to_string());
        config.auto_check_updates = false;
        let path = dir.path().join("settings.json");
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let shell = cx.new(|cx| AppShell::new(Workspace::new(tree), None, Vec::new(), path, config, None, Some(tx), rx, false, cx));
        let host = WindowHost::new(shell.clone(), size(px(920.), px(760.)), size(px(420.), px(300.)));

        let queued = OpenRequest::from_url(&format!("flowie://node/{first}?expand=all")).unwrap();
        cx.update(|cx| {
            host.open(false, cx);
            host.open_request(queued, cx);
        });
        cx.run_until_parked();
        let attached = shell.read_with(cx, |s, cx| {
            assert_eq!(s.page_host.read(cx).active_zoom(cx), first);
            s.window_handle.expect("the main window must be attached")
        });

        let warm = OpenRequest::from_url(&format!("flowie:{second}")).unwrap();
        cx.update(|cx| host.open_request(warm, cx));
        cx.run_until_parked();
        shell.read_with(cx, |s, cx| {
            assert_eq!(s.window_handle, Some(attached));
            assert_eq!(s.page_host.read(cx).active_zoom(cx), second);
            let ws = &s.session.read(cx).ws;
            assert_eq!(ws.tree.revision(), revision);
            assert!(!ws.history.can_undo() && !ws.history.can_redo());
        });
    }

    #[test]
    fn cli_help_and_version_flags() {
        assert_eq!(parse_cli_args(&argv(&["flowie", "-h"])), Ok(CliAction::Help));
        assert_eq!(parse_cli_args(&argv(&["flowie", "--help"])), Ok(CliAction::Help));
        assert_eq!(parse_cli_args(&argv(&["flowie", "-V"])), Ok(CliAction::Version));
        assert_eq!(parse_cli_args(&argv(&["flowie", "--version"])), Ok(CliAction::Version));

        assert!(CLI_USAGE.contains("--help"));
        assert!(CLI_USAGE.contains("--version"));
        assert!(CLI_USAGE.contains("mcp"));
        assert!(!CLI_USAGE.contains("--headless"));
        assert!(!CLI_USAGE.contains("bench-ui"));
    }

    #[test]
    fn cli_subcommands_delegate_cleanly() {
        assert_eq!(parse_cli_args(&argv(&["flowie", "mcp"])), Ok(CliAction::Mcp));
        assert_eq!(
            parse_cli_args(&argv(&["flowie", "shot", "--theme", "dark", "out.png"])),
            Ok(CliAction::Shot(argv(&["--theme", "dark", "out.png"])))
        );
        assert_eq!(parse_cli_args(&argv(&["flowie", "bench-ui", "--nodes", "1000"])), Ok(CliAction::BenchUi(argv(&["--nodes", "1000"]))));
    }

    #[test]
    fn cli_launch_flags_and_package_path() {
        assert_eq!(parse_cli_args(&argv(&["flowie"])), Ok(CliAction::Launch(LaunchOptions::default())));
        assert_eq!(
            parse_cli_args(&argv(&["flowie", "--background", "--capture", "--stress", "500", "notes.flowie"])),
            Ok(CliAction::Launch(LaunchOptions {
                background: true,
                capture: true,
                open_path: Some(PathBuf::from("notes.flowie")),
                stress: Some(500),
                headless: false,
            }))
        );
        assert_eq!(
            parse_cli_args(&argv(&["flowie", "--stress=1200"])),
            Ok(CliAction::Launch(LaunchOptions { stress: Some(1200), ..Default::default() }))
        );
        assert_eq!(
            parse_cli_args(&argv(&["flowie", "--headless"])),
            Ok(CliAction::Launch(LaunchOptions { headless: true, ..Default::default() }))
        );
    }

    #[test]
    fn cli_rejects_unknown_flags_and_bad_arguments() {
        assert!(parse_cli_args(&argv(&["flowie", "--headles"])).unwrap_err().contains("--headles"));
        assert!(parse_cli_args(&argv(&["flowie", "-x"])).unwrap_err().contains("-x"));
        assert!(parse_cli_args(&argv(&["flowie", "unknown-cmd"])).unwrap_err().contains("unknown-cmd"));
        assert!(parse_cli_args(&argv(&["flowie", "a.flowie", "b.flowie"])).unwrap_err().contains("b.flowie"));
        assert!(parse_cli_args(&argv(&["flowie", "--stress"])).unwrap_err().contains("missing value"));
        assert!(parse_cli_args(&argv(&["flowie", "--stress", "abc"])).unwrap_err().contains("invalid value"));
        assert!(parse_cli_args(&argv(&["flowie", "--stress=abc"])).unwrap_err().contains("invalid value"));
        assert!(parse_cli_args(&argv(&["flowie", "--stress="])).unwrap_err().contains("invalid value"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn cli_ignores_macos_launchservices_and_cocoa_defaults_args() {
        let parsed = parse_cli_args(&argv(&[
            "flowie",
            "-psn_0_123456",
            "-NSDocumentRevisionsDebugMode",
            "YES",
            "-AppleLanguages",
            "(en)",
            "--background",
            "deck.flowie",
        ]));
        assert_eq!(
            parsed,
            Ok(CliAction::Launch(LaunchOptions {
                background: true,
                capture: false,
                open_path: Some(PathBuf::from("deck.flowie")),
                stress: None,
                headless: false,
            }))
        );

        // A Cocoa flag immediately followed by another flag must not swallow that flag.
        let followed_by_flag = parse_cli_args(&argv(&["flowie", "-NSAppSleepDisabled", "--capture"]));
        assert_eq!(followed_by_flag, Ok(CliAction::Launch(LaunchOptions { capture: true, ..Default::default() })));
    }

    #[gpui::test]
    fn window_host_quit_recovers_after_save_failure_keep_open_and_persists_final_edit(cx: &mut gpui::TestAppContext) {
        // The real `flowie-store` writer thread signals save errors across an OS thread boundary.
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("quit_lifecycle.sqlite");
        let writer_conn = flowie_core::store::open(&db).unwrap();
        writer_conn.busy_timeout(std::time::Duration::from_millis(30)).unwrap();
        let (save_err_tx, save_err_rx) = futures::channel::mpsc::unbounded::<Option<String>>();
        let err_tx = save_err_tx.clone();
        let writer = flowie_core::store::Writer::spawn_with_error_hook(writer_conn, move |status| {
            let _ = err_tx.unbounded_send(status);
        });

        let mut tree = Tree::new();
        let first = tree.create_at(ROOT, 0, "Initial bullet");
        let mut ws = Workspace::new(tree);
        ws.writer = Some(writer);
        ws.persist();
        ws.flush().unwrap();

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });

        let mut cfg = crate::config::AppConfig::default();
        cfg.seen_version = Some(flowie_ui::build_info::running_version().to_string());
        let settings_path = dir.path().join("settings.json");
        let db_for_shell = db.clone();
        let handle = cx.open_window(size(px(920.), px(760.)), |window, cx| {
            let mut s =
                AppShell::new(ws, Some(db_for_shell), Vec::new(), settings_path, cfg, None, Some(save_err_tx), save_err_rx, false, cx);
            s.attach_window(window, cx);
            s
        });
        let shell = cx.update(|cx| handle.entity(cx).unwrap());
        let mut vcx = gpui::VisualTestContext::from_window(handle.into(), cx);
        vcx.run_until_parked();

        let host = Rc::new(WindowHost::new(shell.clone(), size(px(920.), px(760.)), size(px(420.), px(300.))));
        *host.window.borrow_mut() = Some(handle);
        let capture_host = Rc::new(CaptureWindowHost::new(shell.clone(), (*host).clone()));
        shell.update(&mut vcx, |s, _| wire_shell_host_callbacks(s, &host, &capture_host));
        assert_eq!(Rc::strong_count(&host), 1, "external_quit must not hold a strong cycle to WindowHost");
        assert_eq!(Rc::strong_count(&capture_host), 1, "external callbacks must not hold a strong cycle to CaptureWindowHost");

        // 1. Lock the isolated SQLite DB so the first explicit quit fails to save.
        let blocker = flowie_core::store::open(&db).unwrap();
        blocker.execute_batch("BEGIN EXCLUSIVE").unwrap();
        shell.update(&mut vcx, |s, cx| {
            s.session.update(cx, |sess, _| {
                sess.ws.tree.set_text(first, "Edited while locked");
                sess.ws.persist();
            });
        });

        vcx.dispatch_action(DispatchTarget::simple("app.quit"));
        vcx.run_until_parked();
        assert!(vcx.has_pending_prompt(), "save failure must prompt before quitting");
        assert!(!host.quitting.get(), "quitting reentrancy guard must stay false after failed flush");
        assert!(host.window.borrow().is_some(), "window slot must stay populated when quit is blocked");
        shell.read_with(&vcx, |s, _| {
            assert!(s.save_error.is_some());
            assert!(!s.is_quit_flush_settled(), "failed quit flush must not mark quit_flush_settled");
        });

        // 2. Choose "Keep open", continue editing, then restore DB writability.
        vcx.simulate_prompt_answer(t!("outline.keep_open"));
        vcx.run_until_parked();
        assert!(!vcx.has_pending_prompt());
        assert!(!host.quitting.get());

        shell.update(&mut vcx, |s, cx| {
            s.session.update(cx, |sess, _| {
                sess.ws.tree.set_text(first, "Final edit after keep open");
                sess.ws.persist();
            });
        });
        blocker.execute_batch("COMMIT").unwrap();
        drop(blocker);

        // 3. Explicit quit again through the real host path must succeed, save, and avoid duplicate flush.
        vcx.dispatch_action(DispatchTarget::simple("app.quit"));
        vcx.run_until_parked();
        assert!(!vcx.has_pending_prompt(), "second quit after DB recovery must succeed without prompting");
        assert!(host.quitting.get(), "quitting guard must latch once explicit quit succeeds");
        assert!(host.window.borrow().is_none(), "window slot must clear on successful quit");
        let flushes_after_quit = shell.read_with(&vcx, |s, _| {
            assert!(s.is_quit_flush_settled());
            s.test_flush_calls.get()
        });

        // Reentrant host.quit and on_app_quit shutdown must both skip repeating flush.
        vcx.update(|_, cx| host.quit(&capture_host, cx));
        vcx.run_until_parked();
        shell.update(&mut vcx, |s, cx| assert!(s.flush_on_app_quit(cx).is_ok()));
        assert_eq!(shell.read_with(&vcx, |s, _| s.test_flush_calls.get()), flushes_after_quit);

        // 4. Reopen the isolated DB fresh from disk and confirm the final edit persisted.
        let verify_conn = flowie_core::store::open(&db).unwrap();
        let (nodes, _) = flowie_core::store::load(&verify_conn).unwrap();
        let saved = nodes.iter().find(|n| n.id == first).expect("persisted node");
        assert_eq!(saved.text, "Final edit after keep open");
    }

    #[gpui::test]
    fn quick_capture_from_palette_render_and_shell_action_defers_without_reentrant_panic(cx: &mut gpui::TestAppContext) {
        use crate::command_schema::BindingTarget;
        use crate::overlays::palette::{PaletteChoice, PaletteMode};
        use crate::shell::overlay_stack::OverlayAction;

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });

        let dir = tempfile::tempdir().unwrap();
        let mut tree = Tree::new();
        let _ = tree.create_at(ROOT, 0, "Capture test item");
        let (save_err_tx, save_err_rx) = futures::channel::mpsc::unbounded();
        let mut cfg = crate::config::AppConfig::default();
        cfg.seen_version = Some(flowie_ui::build_info::running_version().to_string());
        let settings_path = dir.path().join("settings.json");
        let handle = cx.open_window(size(px(920.), px(760.)), |window, cx| {
            let mut s =
                AppShell::new(Workspace::new(tree), None, Vec::new(), settings_path, cfg, None, Some(save_err_tx), save_err_rx, false, cx);
            s.attach_window(window, cx);
            s
        });
        let shell = cx.update(|cx| handle.entity(cx).unwrap());
        let mut vcx = gpui::VisualTestContext::from_window(handle.into(), cx);
        vcx.run_until_parked();

        let host = Rc::new(WindowHost::new(shell.clone(), size(px(920.), px(760.)), size(px(420.), px(300.))));
        *host.window.borrow_mut() = Some(handle);
        let capture_host = Rc::new(CaptureWindowHost::new(shell.clone(), (*host).clone()));
        shell.update(&mut vcx, |s, _| wire_shell_host_callbacks(s, &host, &capture_host));
        assert_eq!(Rc::strong_count(&capture_host), 1, "external callbacks must not hold a strong cycle to CaptureWindowHost");

        // 1. Command palette choice path (repeated twice): OverlayAction::PaletteSelected
        // -> PendingWindowOp::ApplyPaletteChoice -> AppShell::render -> flush_pending_window_ops
        // -> apply_palette_choice -> dispatch(app.quick_capture).
        for round in 0..2 {
            shell.update(&mut vcx, |s, cx| {
                s.overlays.update(cx, |_, cx| {
                    cx.emit(OverlayAction::PaletteSelected {
                        mode: PaletteMode::Commands,
                        choice: PaletteChoice::Command(BindingTarget::simple("app.quick_capture")),
                    });
                });
            });
            vcx.run_until_parked();
            assert!(vcx.update(|_, cx| capture_host.is_open(cx)), "Quick Capture window must open from command palette (round {round})");

            vcx.update(|_, cx| capture_host.dismiss(true, cx));
            vcx.run_until_parked();
            assert!(!vcx.update(|_, cx| capture_host.is_open(cx)));
        }

        // 2. Direct action dispatch into AppShell::on_dispatch_action (while AppShell is being updated).
        vcx.dispatch_action(DispatchTarget::simple("app.quick_capture"));
        vcx.run_until_parked();
        assert!(vcx.update(|_, cx| capture_host.is_open(cx)), "Quick Capture window must open from in-window action dispatch");

        vcx.update(|_, cx| capture_host.dismiss(true, cx));
        vcx.run_until_parked();
        assert!(!vcx.update(|_, cx| capture_host.is_open(cx)));
    }
}
