//! Headless & Live GPUI debug API (`flowie shot`, `flowie bench-ui`, `--headless` IPC daemon,
//! and `flowie_debug_shot` / `flowie_debug_perf` / `flowie_debug_edit` MCP tools) powered by `gpui/test-support`
//! (`HeadlessAppContext` + offscreen `MetalHeadlessRenderer` / `WgpuHeadlessRenderer`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use flowie_core::{images::ImageDir, BlockKind, Item, Tree, ROOT};
use flowie_doc::Workspace;
use gpui::{
    div, prelude::*, px, rgb, rgba, size, AnyWindowHandle, App, Context, Entity, FontWeight, HeadlessAppContext, Keystroke, Modifiers,
    PlatformTextSystem, Render, Window,
};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use flowie_app::actions::keymap::KeymapEngine;
use flowie_app::agent::{self as agent};
use flowie_app::commands::{builtin::register_builtins, install_commands, CommandDispatcher, CommandRegistry};
use flowie_app::debug_hooks::HeadlessStart;
use flowie_app::page::PageRoute;
use flowie_app::services::file_service::FileService;
use flowie_app::shell::agent_tools::image_read;
use flowie_app::shell::app_shell::AppShell;
use flowie_app::Assets;
use flowie_ui::command_schema::{BindingTarget, SettingsTabId};
use flowie_ui::config::{AppConfig, ThemeMode};
use flowie_ui::platform;
use flowie_ui::ui::styled::{h_flex, v_flex};
use flowie_ui::ui::theme::{ActiveTheme, ThemeRegistry};

/// True when running an automated screenshot session (`FLOWIE_SHOT_SOCKET` or `--headless`).
pub fn is_shot_session() -> bool {
    crate::shots::is_headless() || std::env::var_os("FLOWIE_SHOT_SOCKET").is_some()
}

/// Request parameters for capturing either a live or headless Flowie UI screenshot.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ShotRequest {
    pub zoom: Option<String>,
    pub search: Option<String>,
    pub theme: Option<String>,
    pub accent: Option<String>,
    pub sidebar: Option<bool>,
    pub settings: Option<String>,
    pub overlay: Option<String>,
    pub keys: Option<String>,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub scale_factor: Option<f32>,
    pub chrome: Option<bool>,
    pub live: Option<bool>,
    pub out_path: Option<PathBuf>,
}

impl ShotRequest {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(w) = self.width {
            if !w.is_finite() || w <= 0.0 {
                return Err(format!("invalid width `{w}`: must be positive and finite"));
            }
        }
        if let Some(h) = self.height {
            if !h.is_finite() || h <= 0.0 {
                return Err(format!("invalid height `{h}`: must be positive and finite"));
            }
        }
        if let Some(s) = self.scale_factor {
            if !s.is_finite() || s <= 0.0 {
                return Err(format!("invalid scale_factor `{s}`: must be positive and finite"));
            }
        }
        Ok(())
    }

    pub fn from_json(args: &Value) -> Result<Self, String> {
        let mut req: Self = serde_json::from_value(args.clone()).map_err(|e| format!("invalid shot request arguments: {e}"))?;
        if let Some(size_str) = args.get("size").and_then(Value::as_str) {
            let (w, h) = parse_size_arg(size_str)?;
            req.width.get_or_insert(w);
            req.height.get_or_insert(h);
        }
        if let Some(p) = args.get("path").and_then(Value::as_str).filter(|_| req.out_path.is_none()) {
            req.out_path = Some(PathBuf::from(p));
        }
        req.validate()?;
        Ok(req)
    }
}

/// Metrics returned for a rendered screenshot PNG.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShotReport {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub logical_width: f32,
    pub logical_height: f32,
    pub scale_factor: f32,
    pub draw_ms: f64,
    pub render_ms: f64,
    pub quad_count: usize,
    pub mode: String,
}

/// Per-scene frame-time quantiles from headless or live profiling.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PagePerfStats {
    pub scene: String,
    pub frames: usize,
    pub initial_draw_ms: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
    pub avg_ms: f64,
    pub quad_count: usize,
}

/// Stress-test benchmark output (`flowie bench-ui`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchReport {
    pub node_count: usize,
    pub root_count: usize,
    pub seed_ms: f64,
    pub scenes: Vec<PagePerfStats>,
}

struct HeadlessFrame {
    shell: Entity<AppShell>,
    chrome: bool,
}

impl Render for HeadlessFrame {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.chrome {
            return div().size_full().child(self.shell.clone()).into_any_element();
        }
        let theme = cx.theme();
        let dark = theme.dark;
        let title = self.shell.read(cx).page_host.read(cx).title(cx);
        let bar_bg = if dark { rgb(0x2d2a28) } else { rgb(0xffffff) };
        let title_fg = if dark { rgba(0xffffffd9) } else { rgba(0x1f2328d9) };
        let dot = |fill_hex: u32, border_hex: u32| {
            div().size(px(12.)).rounded_full().bg(rgb(fill_hex)).border(px(0.5)).border_color(rgb(border_hex))
        };

        let titlebar = h_flex()
            .flex_none()
            .w_full()
            .h(px(32.))
            .pl(px(11.))
            .pr(px(14.))
            .items_center()
            .bg(bar_bg)
            .border_b(px(0.5))
            .border_color(theme.colors.divider)
            .child(
                h_flex()
                    .flex_none()
                    .gap(px(8.))
                    .items_center()
                    .child(dot(0xff5f57, 0xe0443e))
                    .child(dot(0xfebc2e, 0xdea123))
                    .child(dot(0x28c840, 0x1aab29)),
            )
            .child(
                div()
                    .ml(px(11.))
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_family(theme.fonts.ui)
                    .text_size(px(13.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(title_fg)
                    .child(title),
            );

        v_flex()
            .size_full()
            .overflow_hidden()
            .bg(theme.colors.bg)
            .child(titlebar)
            .child(div().flex_1().min_h_0().w_full().child(self.shell.clone()))
            .into_any_element()
    }
}

fn headless_text_system() -> Arc<dyn PlatformTextSystem> {
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn pthread_main_np() -> std::ffi::c_int;
        }
        let is_main = unsafe { pthread_main_np() != 0 };
        if is_main {
            return gpui_platform::current_platform(true).text_system();
        }
        Arc::new(gpui::NoopTextSystem::new())
    }
    #[cfg(not(target_os = "macos"))]
    {
        gpui_platform::current_platform(true).text_system()
    }
}

fn parse_window_size() -> (f32, f32) {
    std::env::var("FLOWIE_WINDOW_SIZE").ok().and_then(|v| parse_size_arg(&v).ok()).unwrap_or((1200.0, 750.0))
}

fn parse_scale_factor() -> f32 {
    std::env::var("FLOWIE_SHOT_SCALE").ok().and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(2.0).clamp(1.0, 3.0)
}

fn use_macos_chrome(override_opt: Option<bool>) -> bool {
    if let Some(c) = override_opt {
        return c;
    }
    match std::env::var("FLOWIE_SHOT_CHROME").as_deref() {
        Ok("0" | "false" | "none") => false,
        Ok("1" | "true" | "macos") => true,
        _ => cfg!(target_os = "macos"),
    }
}

fn write_png(path: &Path, img: &RgbaImage) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("failed to create directory `{}`: {e}", parent.display()))?;
    }
    img.save(path).map_err(|e| format!("failed to write PNG `{}`: {e}", path.display()))
}

fn resolve_shot_theme(theme_str: &str, cx: &App) -> Result<(ThemeMode, Option<(String, bool)>), String> {
    match theme_str {
        "light" => Ok((ThemeMode::Light, None)),
        "dark" => Ok((ThemeMode::Dark, None)),
        "system" => Ok((ThemeMode::System, None)),
        other => {
            let reg = ThemeRegistry::global(cx);
            if let Some(entry) = reg.find(other) {
                let mode = if entry.dark { ThemeMode::Dark } else { ThemeMode::Light };
                Ok((mode, Some((entry.id.to_string(), entry.dark))))
            } else {
                let available: Vec<&str> = ["light", "dark", "system"].into_iter().chain(reg.themes().iter().map(|t| t.id)).collect();
                Err(format!("unknown theme `{other}`; available: {}", available.join(", ")))
            }
        }
    }
}

fn apply_shot_request(shell: &Entity<AppShell>, req: &ShotRequest, window: &mut Window, cx: &mut App) -> Result<(), String> {
    if let Some(theme_str) = &req.theme {
        let (mode, named) = resolve_shot_theme(theme_str, cx)?;
        shell.update(cx, |s, cx| {
            s.config.update(cx, |store, cx| {
                store.update_mut(cx, |c| {
                    c.theme = mode;
                    if let Some((id, dark)) = &named {
                        if *dark {
                            c.dark_theme = id.clone();
                        } else {
                            c.light_theme = id.clone();
                        }
                    }
                });
            });
        });
    }
    if let Some(accent) = &req.accent {
        shell.update(cx, |s, cx| {
            s.config.update(cx, |store, cx| {
                store.update_mut(cx, |c| c.accent = accent.clone());
            });
        });
    }
    if let Some(sidebar) = req.sidebar {
        shell.update(cx, |s, cx| {
            s.config.update(cx, |store, cx| {
                store.update_mut(cx, |c| c.sidebar_open = sidebar);
            });
        });
    }
    if let Some(zoom_q) = &req.zoom {
        let mut p = json!({});
        if zoom_q != "home" && zoom_q != "root" && !zoom_q.is_empty() {
            p["id"] = Value::String(zoom_q.clone());
        }
        shell.update(cx, |s, cx| crate::shots::handle_shot(s, "zoom", &p, cx))?;
    }
    if let Some(q) = &req.search {
        shell.update(cx, |s, cx| crate::shots::handle_shot(s, "search", &json!({ "query": q }), cx))?;
    }
    if let Some(tab) = &req.settings {
        let tab_id = match tab.as_str() {
            "appearance" => SettingsTabId::Appearance,
            "agent" => SettingsTabId::Agent,
            "sync" => SettingsTabId::Sync,
            "about" => SettingsTabId::About,
            "general" => SettingsTabId::General,
            "editor" => SettingsTabId::Editor,
            _ => SettingsTabId::Shortcuts,
        };
        shell.update(cx, |s, cx| {
            s.page_host.update(cx, |ph, cx| ph.navigate(PageRoute::Settings(tab_id), Some(window), cx));
        });
    }
    if let Some(ov) = &req.overlay {
        shell.update(cx, |s, cx| match ov.as_str() {
            "jump" | "quick_open" => {
                let _ = CommandDispatcher::dispatch(&BindingTarget::simple("nav.jump"), s, window, cx);
            }
            "commands" | "command_palette" => {
                let _ = CommandDispatcher::dispatch(&BindingTarget::simple("app.command_palette"), s, window, cx);
            }
            "calendar" => {
                let _ = crate::shots::handle_shot(s, "calendar", &json!({}), cx);
            }
            "trash" => {
                s.page_host.update(cx, |ph, cx| ph.navigate(PageRoute::Trash, Some(window), cx));
            }
            _ => {}
        });
    }
    if let Some(keys) = &req.keys {
        let os = cx.platform_info().os;
        for token in keys.split_whitespace() {
            let ks = Keystroke::parse_with_os(token, os).map_err(|e| format!("invalid keystroke `{token}`: {e}"))?;
            window.dispatch_keystroke(ks, cx);
        }
    }
    Ok(())
}

/// Deterministically advances tasks, timers, async asset loads, and layout passes so every
/// frame is completely settled with zero wall-clock sleep.
fn settle_window(hcx: &mut HeadlessAppContext, any_win: AnyWindowHandle, shell: &Entity<AppShell>) -> (f64, usize) {
    hcx.allow_parking();
    hcx.run_until_parked();

    let _ = hcx.update_window(any_win, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });

    hcx.advance_clock(Duration::from_millis(250));
    hcx.run_until_parked();

    for _ in 0..60 {
        let running = hcx
            .update_window(any_win, |_, window, cx| {
                if !shell.read(cx).page_host.read(cx).node_page.read(cx).wheel.running() {
                    return false;
                }
                let still_running = shell.update(cx, |s, cx| {
                    s.page_host.update(cx, |ph, cx| ph.node_page.update(cx, |np, cx| np.step_wheel_headless(1.0 / 30.0, window, cx)))
                });
                window.refresh();
                window.draw(cx).clear(cx);
                still_running
            })
            .unwrap_or(false);
        if !running {
            break;
        }
    }

    hcx.update(|cx| {
        shell.update(cx, |s, cx| {
            s.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| {
                    np.anims.clear();
                    np.zoom_tween = None;
                    np.search_tween = None;
                    np.wheel.stop();
                    np.follow_edit = 0;
                    np.follow_row = None;
                    if !np.model.leaving_indices.is_empty() {
                        np.refresh(false, cx);
                    }
                    cx.notify();
                });
            });
        });
    });
    hcx.run_until_parked();

    let t0 = Instant::now();
    let quad_count = hcx
        .update_window(any_win, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            window.painted_quads().len()
        })
        .unwrap_or(0);
    let draw_ms = t0.elapsed().as_secs_f64() * 1000.0;
    hcx.forbid_parking();
    (draw_ms, quad_count)
}

fn capture_headless_window_png(
    hcx: &mut HeadlessAppContext,
    any_win: AnyWindowHandle,
    shell: &Entity<AppShell>,
    out_path: &Path,
) -> Result<ShotReport, String> {
    let (draw_ms, quad_count) = settle_window(hcx, any_win, shell);
    let (bounds, scale_factor) = hcx
        .update_window(any_win, |_, window, _| (window.bounds().size, window.scale_factor()))
        .map_err(|e| format!("headless window query failed: {e}"))?;
    let t_render = Instant::now();
    let img = hcx.capture_screenshot(any_win).map_err(|e| format!("headless render_to_image failed: {e}"))?;
    let render_ms = t_render.elapsed().as_secs_f64() * 1000.0;
    write_png(out_path, &img)?;

    Ok(ShotReport {
        path: out_path.display().to_string(),
        width: img.width(),
        height: img.height(),
        logical_width: f32::from(bounds.width),
        logical_height: f32::from(bounds.height),
        scale_factor,
        draw_ms,
        render_ms,
        quad_count,
        mode: "headless".into(),
    })
}

fn measure_headless_draw_loop(
    hcx: &mut HeadlessAppContext,
    any_win: AnyWindowHandle,
    shell: &Entity<AppShell>,
    label: &str,
    frames: usize,
) -> Result<PagePerfStats, String> {
    let (initial_draw_ms, _) = settle_window(hcx, any_win, shell);
    let n = frames.clamp(1, 200);
    let mut samples = Vec::with_capacity(n);
    let mut quad_count = 0usize;
    for _ in 0..n {
        hcx.update(|cx| {
            shell.update(cx, |s, cx| {
                s.page_host.update(cx, |_, cx| cx.notify());
                cx.notify();
            });
        });
        let (dt, quads) = hcx
            .update_window(any_win, |_, window, cx| {
                window.refresh();
                let t0 = Instant::now();
                window.draw(cx).clear(cx);
                (t0.elapsed().as_secs_f64() * 1000.0, window.painted_quads().len())
            })
            .map_err(|e| format!("headless perf draw failed: {e}"))?;
        samples.push(dt);
        quad_count = quads;
    }
    samples.sort_by(|a, b| a.total_cmp(b));
    let p50_ms = samples[n / 2];
    let p95_ms = samples[((n * 95) / 100).min(n.saturating_sub(1))];
    let max_ms = *samples.last().unwrap_or(&0.0);
    let avg_ms = samples.iter().sum::<f64>() / (n as f64);

    Ok(PagePerfStats { scene: label.to_string(), frames: n, initial_draw_ms, p50_ms, p95_ms, max_ms, avg_ms, quad_count })
}

fn simulate_keystrokes(hcx: &mut HeadlessAppContext, any_win: AnyWindowHandle, keys: &str) -> Result<String, String> {
    hcx.update_window(any_win, |_, window, cx| {
        let os = cx.platform_info().os;
        for token in keys.split_whitespace() {
            let ks = Keystroke::parse_with_os(token, os).map_err(|e| format!("invalid keystroke `{token}`: {e}"))?;
            window.dispatch_keystroke(ks, cx);
        }
        Ok::<_, String>(())
    })
    .map_err(|e| format!("headless window update failed: {e}"))??;
    hcx.run_until_parked();
    Ok("dispatched".into())
}

fn simulate_input(hcx: &mut HeadlessAppContext, any_win: AnyWindowHandle, text: &str) -> Result<String, String> {
    hcx.update_window(any_win, |_, window, cx| {
        for ch in text.chars() {
            let s = ch.to_string();
            let ks = Keystroke { modifiers: Modifiers::default(), key: s.clone(), key_char: Some(s) };
            window.dispatch_keystroke(ks, cx);
        }
    })
    .map_err(|e| format!("headless window update failed: {e}"))?;
    hcx.run_until_parked();
    Ok("typed".into())
}

/// Captures a single scene via GPUI `HeadlessAppContext` + offscreen `MetalHeadlessRenderer` / `WgpuHeadlessRenderer`.
pub fn capture_headless_scene(ws: Workspace, db_path: Option<PathBuf>, req: &ShotRequest) -> Result<ShotReport, String> {
    req.validate()?;
    let host_platform = platform::create_host();
    let config_path = host_platform.config_path(db_path.as_deref());
    let mut config = FileService::load_config_sync(&config_path);
    config.seen_version = Some(flowie_ui::build_info::running_version().to_string());

    let (def_w, def_h) = parse_window_size();
    let win_w = req.width.unwrap_or(def_w).max(420.0);
    let win_h = req.height.unwrap_or(def_h).max(300.0);
    let scale = req.scale_factor.unwrap_or_else(parse_scale_factor).clamp(1.0, 3.0);
    let chrome = use_macos_chrome(req.chrome);

    let mut hcx = HeadlessAppContext::with_platform(headless_text_system(), Arc::new(Assets), gpui_platform::current_headless_renderer);
    let cfg_for_init = config.clone();
    hcx.update(|cx| {
        platform::install_platform(host_platform.clone(), cx);
        let mut reg = CommandRegistry::new();
        register_builtins(&mut reg);
        install_commands(reg, cx);
        mathglyph::load_fonts(cx);
        KeymapEngine::install(&cfg_for_init, host_platform.as_ref(), cx);
    });

    let (save_err_tx, save_err_rx) = futures::channel::mpsc::unbounded();
    let mut shell_slot = None;
    let win = hcx
        .open_window(size(px(win_w), px(win_h)), |window, cx| {
            let shell = cx.new(|cx| {
                let mut s = AppShell::new(ws, db_path, Vec::new(), config_path, config, None, Some(save_err_tx), save_err_rx, false, cx);
                s.attach_window(window, cx);
                s
            });
            shell_slot = Some(shell.clone());
            cx.new(|_| HeadlessFrame { shell, chrome })
        })
        .map_err(|e| format!("failed to open headless window: {e}"))?;

    let shell = shell_slot.expect("shell initialized");
    let any_win: AnyWindowHandle = win.into();
    hcx.simulate_window_scale_factor_change(any_win, scale);
    let _ = settle_window(&mut hcx, any_win, &shell);

    hcx.update_window(any_win, |_, window, cx| apply_shot_request(&shell, req, window, cx))
        .map_err(|e| format!("headless update_window failed: {e}"))??;

    let out_path = req.out_path.clone().unwrap_or_else(|| std::env::temp_dir().join("flowie-headless-shot.png"));
    capture_headless_window_png(&mut hcx, any_win, &shell, &out_path)
}

/// Runs a multi-scene headless UI frame-pacing benchmark (`flowie bench-ui`).
pub fn run_ui_benchmark(nodes: usize, frames: usize) -> Result<BenchReport, String> {
    let t_seed = Instant::now();
    let roots_n = (nodes / 20).clamp(1, 6000);
    let per_root = (nodes / roots_n).max(1);
    let items: Vec<Item> = (0..roots_n)
        .map(|r| Item {
            text: format!("Section {r}: distributed outline benchmark #perf"),
            kind: BlockKind::H1,
            children: (0..per_root.saturating_sub(1))
                .map(|k| Item {
                    text: if k % 5 == 0 {
                        format!("Todo item {r}.{k} due 2026-12-10 #work $E = mc^2$")
                    } else {
                        format!("Paragraph {r}.{k} with **bold**, ==highlight==, and @alice notes")
                    },
                    kind: if k % 5 == 0 { BlockKind::Todo } else { BlockKind::Bullet },
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        })
        .collect();
    let mut tree = Tree::new();
    tree.insert_items(ROOT, 0, &items);
    tree.expand_to_level(ROOT, usize::MAX);
    let total_nodes = tree.len();
    let root_count = tree.children(ROOT).len();
    let seed_ms = t_seed.elapsed().as_secs_f64() * 1000.0;

    let host_platform = platform::create_host();
    let mut config = AppConfig::default();
    config.seen_version = Some(flowie_ui::build_info::running_version().to_string());

    let mut hcx = HeadlessAppContext::with_platform(headless_text_system(), Arc::new(Assets), gpui_platform::current_headless_renderer);
    let cfg_for_init = config.clone();
    hcx.update(|cx| {
        platform::install_platform(host_platform.clone(), cx);
        let mut reg = CommandRegistry::new();
        register_builtins(&mut reg);
        install_commands(reg, cx);
        mathglyph::load_fonts(cx);
        KeymapEngine::install(&cfg_for_init, host_platform.as_ref(), cx);
    });

    let (save_err_tx, save_err_rx) = futures::channel::mpsc::unbounded();
    let mut shell_slot = None;
    let win = hcx
        .open_window(size(px(1280.), px(820.)), |window, cx| {
            let shell = cx.new(|cx| {
                let mut s = AppShell::new(
                    Workspace::new(tree),
                    None,
                    Vec::new(),
                    PathBuf::from("/tmp/flowie-bench-ui-settings.json"),
                    config,
                    None,
                    Some(save_err_tx),
                    save_err_rx,
                    false,
                    cx,
                );
                s.attach_window(window, cx);
                s
            });
            shell_slot = Some(shell.clone());
            cx.new(|_| HeadlessFrame { shell, chrome: false })
        })
        .map_err(|e| format!("failed to open headless bench window: {e}"))?;

    let shell = shell_slot.expect("shell initialized");
    let any_win: AnyWindowHandle = win.into();
    hcx.simulate_window_scale_factor_change(any_win, 2.0);

    let mut scenes = Vec::new();
    scenes.push(measure_headless_draw_loop(&mut hcx, any_win, &shell, "outline_sidebar_closed", frames)?);

    // Scene 2: Sidebar open
    hcx.update(|cx| {
        shell.update(cx, |s, cx| {
            s.config.update(cx, |store, cx| store.update_mut(cx, |c| c.sidebar_open = true));
        });
    });
    scenes.push(measure_headless_draw_loop(&mut hcx, any_win, &shell, "outline_sidebar_open", frames)?);

    // Scene 3: Search filter active
    hcx.update(|cx| {
        shell.update(cx, |s, cx| {
            s.config.update(cx, |store, cx| store.update_mut(cx, |c| c.sidebar_open = false));
            let _ = crate::shots::handle_shot(s, "search", &json!({ "query": "is:todo #work" }), cx);
        });
    });
    scenes.push(measure_headless_draw_loop(&mut hcx, any_win, &shell, "search_filtered", frames)?);

    Ok(BenchReport { node_count: total_nodes, root_count, seed_ms, scenes })
}

/// Handles `flowie_debug_shot` / `flowie_debug_perf` / `flowie_debug_edit` / `shot.capture` on a live desktop `AppShell`.
pub fn handle_live_debug_rpc(shell: &Entity<AppShell>, method: &str, p: &Value, cx: &mut App) -> Option<Result<String, String>> {
    match method {
        "shot.capture" | "flowie_debug_shot" => {
            let req = match ShotRequest::from_json(p) {
                Ok(r) => r,
                Err(e) => return Some(Err(e)),
            };
            let force_headless = req.live == Some(false);
            let win_opt = shell.read(cx).window_handle;
            if !force_headless {
                if let Some(any_win) = win_opt {
                    let out_path = req.out_path.clone().unwrap_or_else(|| std::env::temp_dir().join("flowie-live-shot.png"));
                    let res = cx
                        .update_window(any_win, |_, window, cx| -> Result<ShotReport, String> {
                            apply_shot_request(shell, &req, window, cx)?;
                            window.draw(cx).clear(cx);
                            window.refresh();
                            let t_draw = Instant::now();
                            window.draw(cx).clear(cx);
                            let draw_ms = t_draw.elapsed().as_secs_f64() * 1000.0;
                            let quad_count = window.painted_quads().len();
                            let bounds = window.bounds().size;
                            let scale_factor = window.scale_factor();
                            let t_render = Instant::now();
                            let img = window.render_to_image().map_err(|e| format!("live render_to_image failed: {e}"))?;
                            let render_ms = t_render.elapsed().as_secs_f64() * 1000.0;
                            write_png(&out_path, &img)?;
                            Ok(ShotReport {
                                path: out_path.display().to_string(),
                                width: img.width(),
                                height: img.height(),
                                logical_width: f32::from(bounds.width),
                                logical_height: f32::from(bounds.height),
                                scale_factor,
                                draw_ms,
                                render_ms,
                                quad_count,
                                mode: "live".into(),
                            })
                        })
                        .map_err(|e| format!("live window update failed: {e}"));
                    return Some(res.and_then(|r| r).and_then(|rep| serde_json::to_string_pretty(&rep).map_err(|e| e.to_string())));
                }
            }
            // Snapshot live tree into an isolated headless workspace capture
            let tree_copy = {
                let s = shell.read(cx).session.read(cx);
                let items = s.ws.tree.to_items(s.ws.tree.children(ROOT));
                let mut copy = Tree::new();
                copy.insert_items(ROOT, 0, &items);
                copy
            };
            let res = capture_headless_scene(Workspace::new(tree_copy), None, &req)
                .and_then(|rep| serde_json::to_string_pretty(&rep).map_err(|e| e.to_string()));
            Some(res)
        }
        "shot.perf" | "flowie_debug_perf" => {
            let frames = p.get("frames").and_then(Value::as_u64).map(|n| n as usize).unwrap_or(20).clamp(1, 200);
            let nodes = p.get("nodes").and_then(Value::as_u64).map(|n| n as usize);
            let mode = p.get("mode").and_then(Value::as_str).unwrap_or("auto");
            if nodes.is_some() || mode == "stress" {
                return Some(
                    run_ui_benchmark(nodes.unwrap_or(5000), frames)
                        .and_then(|rep| serde_json::to_string_pretty(&rep).map_err(|e| e.to_string())),
                );
            }
            if let Some(any_win) = shell.read(cx).window_handle {
                let res = cx
                    .update_window(any_win, |_, window, cx| -> Result<PagePerfStats, String> {
                        let t_init = Instant::now();
                        window.draw(cx).clear(cx);
                        let initial_draw_ms = t_init.elapsed().as_secs_f64() * 1000.0;
                        let mut samples = Vec::with_capacity(frames);
                        let mut quad_count = 0usize;
                        for _ in 0..frames {
                            shell.update(cx, |s, cx| {
                                s.page_host.update(cx, |_, cx| cx.notify());
                                cx.notify();
                            });
                            window.refresh();
                            let t0 = Instant::now();
                            window.draw(cx).clear(cx);
                            samples.push(t0.elapsed().as_secs_f64() * 1000.0);
                            quad_count = window.painted_quads().len();
                        }
                        samples.sort_by(|a, b| a.total_cmp(b));
                        let n = samples.len();
                        Ok(PagePerfStats {
                            scene: "live_window".into(),
                            frames: n,
                            initial_draw_ms,
                            p50_ms: samples[n / 2],
                            p95_ms: samples[((n * 95) / 100).min(n.saturating_sub(1))],
                            max_ms: *samples.last().unwrap_or(&0.0),
                            avg_ms: samples.iter().sum::<f64>() / (n as f64),
                            quad_count,
                        })
                    })
                    .map_err(|e| format!("live perf window update failed: {e}"));
                return Some(
                    res.and_then(|r| r)
                        .and_then(|st| serde_json::to_string_pretty(&json!({ "mode": "live", "stats": st })).map_err(|e| e.to_string())),
                );
            }
            Some(run_ui_benchmark(5000, frames).and_then(|rep| serde_json::to_string_pretty(&rep).map_err(|e| e.to_string())))
        }
        "edit.state" | "flowie_debug_edit" => {
            let Some(any_win) = shell.read(cx).window_handle else { return Some(Err("no live window".into())) };
            let Some(page) = shell.read(cx).page_host.read(cx).active_node_page(cx) else {
                return Some(Err("the window is not showing an outline page".into()));
            };
            let res = cx
                .update_window(any_win, |_, window, cx| page.read(cx).debug_edit_snapshot(window, cx))
                .map_err(|e| format!("live window update failed: {e}"))
                .and_then(|v| serde_json::to_string_pretty(&v).map_err(|e| e.to_string()));
            Some(res)
        }
        _ => None,
    }
}

/// CLI entrypoint for `flowie shot`.
pub fn cmd_shot(args: &[String], db_path: &Path) -> Result<(), String> {
    let mut req = ShotRequest::default();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--live" => req.live = Some(true),
            "--headless" => req.live = Some(false),
            "--no-chrome" => req.chrome = Some(false),
            "--chrome" => req.chrome = Some(true),
            "--sidebar" => req.sidebar = Some(true),
            "--theme" => {
                i += 1;
                req.theme = Some(args.get(i).ok_or("missing value after `--theme`")?.clone());
            }
            "--accent" => {
                i += 1;
                req.accent = Some(args.get(i).ok_or("missing value after `--accent`")?.clone());
            }
            "--size" => {
                i += 1;
                let (w, h) = parse_size_arg(args.get(i).ok_or("missing value after `--size`")?)?;
                req.width = Some(w);
                req.height = Some(h);
            }
            "--scale" => {
                i += 1;
                let s = args.get(i).ok_or("missing value after `--scale`")?;
                req.scale_factor = Some(s.parse().map_err(|_| format!("invalid scale factor `{s}`"))?);
            }
            "--zoom" => {
                i += 1;
                req.zoom = Some(args.get(i).ok_or("missing value after `--zoom`")?.clone());
            }
            "--search" => {
                i += 1;
                req.search = Some(args.get(i).ok_or("missing value after `--search`")?.clone());
            }
            "--settings" => {
                i += 1;
                req.settings = Some(args.get(i).ok_or("missing value after `--settings`")?.clone());
            }
            "--overlay" => {
                i += 1;
                req.overlay = Some(args.get(i).ok_or("missing value after `--overlay`")?.clone());
            }
            "--keys" => {
                i += 1;
                req.keys = Some(args.get(i).ok_or("missing value after `--keys`")?.clone());
            }
            pos if !pos.starts_with('-') => req.out_path = Some(PathBuf::from(pos)),
            other => return Err(format!("unknown flag `{other}`")),
        }
        i += 1;
    }

    if req.out_path.is_none() {
        req.out_path = Some(PathBuf::from("flowie-shot.png"));
    }
    req.validate()?;

    if req.live == Some(true) {
        use interprocess::local_socket::prelude::*;
        let name = flowie_app::agent::ipc::socket_name(db_path)?;
        let stream =
            LocalSocketStream::connect(name).map_err(|e| format!("live Flowie window not found on `{}`: {e}", db_path.display()))?;
        let payload = serde_json::to_value(&req).map_err(|e| e.to_string())?;
        let text = flowie_app::agent::ipc::call(&stream, "flowie_debug_shot", payload)?;
        println!("{text}");
        return Ok(());
    }

    let ws = if db_path.is_file() {
        let conn = flowie_core::store::open(db_path).map_err(|e| e.to_string())?;
        let (records, _) = flowie_core::store::load(&conn).map_err(|e| e.to_string())?;
        let blobs = flowie_core::store::load_blobs(&conn).map_err(|e| e.to_string())?;
        let prefs = flowie_core::store::load_prefs(&conn).map_err(|e| e.to_string())?;
        let mut ws = Workspace::new(Tree::from_nodes(records));
        ws.blobs = blobs.into_iter().map(|b| (b.name.clone(), b)).collect();
        ws.prefs = prefs.into_iter().map(|(k, v, _)| (k, v)).collect();
        ws.image_dir = Some(ImageDir::beside(db_path));
        ws
    } else {
        Workspace::new(Tree::new())
    };
    let report = capture_headless_scene(ws, Some(db_path.to_path_buf()), &req)?;
    println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    Ok(())
}

/// CLI entrypoint for `flowie bench-ui`.
pub fn cmd_bench_ui(args: &[String]) -> Result<(), String> {
    let mut nodes = 5000usize;
    let mut frames = 20usize;
    let mut out_path: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--nodes" | "--items" => {
                i += 1;
                let raw = args.get(i).ok_or("missing integer after `--nodes`")?;
                nodes = raw.parse().map_err(|_| format!("invalid --nodes value `{raw}`"))?;
            }
            "--frames" => {
                i += 1;
                let raw = args.get(i).ok_or("missing integer after `--frames`")?;
                frames = raw.parse().map_err(|_| format!("invalid --frames value `{raw}`"))?;
            }
            "--out" => {
                i += 1;
                out_path = Some(PathBuf::from(args.get(i).ok_or("missing path after `--out`")?));
            }
            other => return Err(format!("unknown flag `{other}`")),
        }
        i += 1;
    }

    let report = run_ui_benchmark(nodes, frames)?;
    let pretty = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    if let Some(path) = out_path {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&path, &pretty).map_err(|e| e.to_string())?;
    }
    println!("{pretty}");
    Ok(())
}

fn parse_size_arg(raw: &str) -> Result<(f32, f32), String> {
    let clean = raw.trim().to_ascii_lowercase();
    let (w_s, h_s) = clean.split_once('x').ok_or_else(|| format!("invalid size `{raw}` (expected WxH, e.g. 1200x750)"))?;
    let w: f32 = w_s.trim().parse().map_err(|_| format!("invalid width in `{raw}`"))?;
    let h: f32 = h_s.trim().parse().map_err(|_| format!("invalid height in `{raw}`"))?;
    if !w.is_finite() || w <= 0.0 {
        return Err(format!("invalid width in `{raw}`: must be positive and finite"));
    }
    if !h.is_finite() || h <= 0.0 {
        return Err(format!("invalid height in `{raw}`: must be positive and finite"));
    }
    Ok((w, h))
}

struct HeadlessWindowState {
    any_win: AnyWindowHandle,
    frame: Entity<HeadlessFrame>,
    shell: Entity<AppShell>,
    width: f32,
    height: f32,
    scale_factor: f32,
}

fn apply_headless_capture_request(
    hcx: &mut HeadlessAppContext,
    state: &mut HeadlessWindowState,
    sreq: &ShotRequest,
) -> Result<ShotReport, String> {
    sreq.validate()?;
    if let Some(theme_str) = &sreq.theme {
        hcx.update(|cx| resolve_shot_theme(theme_str, cx))?;
    }
    if let Some(chrome) = sreq.chrome {
        hcx.update(|cx| {
            state.frame.update(cx, |f, cx| {
                if f.chrome != chrome {
                    f.chrome = chrome;
                    cx.notify();
                }
            });
        });
    }
    let new_w = sreq.width.map(|w| w.max(420.0)).unwrap_or(state.width);
    let new_h = sreq.height.map(|h| h.max(300.0)).unwrap_or(state.height);
    let new_scale = sreq.scale_factor.map(|s| s.clamp(1.0, 3.0)).unwrap_or(state.scale_factor);
    if (new_w - state.width).abs() > f32::EPSILON
        || (new_h - state.height).abs() > f32::EPSILON
        || (new_scale - state.scale_factor).abs() > f32::EPSILON
    {
        hcx.update_window(state.any_win, |_, window, _| {
            window.resize(size(px(new_w), px(new_h)));
        })
        .map_err(|e| format!("headless window resize failed: {e}"))?;
        hcx.simulate_window_scale_factor_change(state.any_win, new_scale);
        state.width = new_w;
        state.height = new_h;
        state.scale_factor = new_scale;
    }
    hcx.update_window(state.any_win, |_, window, cx| apply_shot_request(&state.shell, sreq, window, cx))
        .map_err(|e| format!("headless update_window failed: {e}"))??;
    let out = sreq.out_path.clone().unwrap_or_else(|| std::env::temp_dir().join("flowie-headless-shot.png"));
    capture_headless_window_png(hcx, state.any_win, &state.shell, &out)
}

/// `flowie --headless`: serve the outline over the agent socket without a window.
pub fn run_headless(start: HeadlessStart) {
    let HeadlessStart { ws, db_path, meta, config_path, mut config, load_error, save_err_tx, save_err_rx, listener } = start;
    let Some(listener) = listener else {
        eprintln!("flowie: headless mode requires an active IPC socket (set FLOWIE_DB or FLOWIE_SHOT_SOCKET)");
        std::process::exit(1);
    };
    crate::shots::mark_headless();

    if config.theme == ThemeMode::System {
        match std::env::var("FLOWIE_SHOT_APPEARANCE").as_deref() {
            Ok("dark") => config.theme = ThemeMode::Dark,
            Ok("light") => config.theme = ThemeMode::Light,
            _ => {}
        }
    }

    let (raw_w, raw_h) = parse_window_size();
    let win_w = raw_w.max(420.0);
    let win_h = raw_h.max(300.0);
    let scale = parse_scale_factor();
    let chrome = use_macos_chrome(None);
    let host_platform = platform::create_host();

    let mut hcx = HeadlessAppContext::with_platform(headless_text_system(), Arc::new(Assets), gpui_platform::current_headless_renderer);

    let cfg_for_init = config.clone();
    hcx.update(|cx| {
        platform::install_platform(host_platform.clone(), cx);
        let mut reg = CommandRegistry::new();
        register_builtins(&mut reg);
        install_commands(reg, cx);
        mathglyph::load_fonts(cx);
        KeymapEngine::install(&cfg_for_init, host_platform.as_ref(), cx);
    });

    let mut shell_slot: Option<Entity<AppShell>> = None;
    let mut frame_slot: Option<Entity<HeadlessFrame>> = None;
    let win = hcx
        .open_window(size(px(win_w), px(win_h)), |window, cx| {
            let shell = cx.new(|cx| {
                let mut s = AppShell::new(ws, db_path, meta, config_path, config, load_error, Some(save_err_tx), save_err_rx, false, cx);
                s.attach_window(window, cx);
                s
            });
            shell_slot = Some(shell.clone());
            let frame = cx.new(|_| HeadlessFrame { shell, chrome });
            frame_slot = Some(frame.clone());
            frame
        })
        .expect("open headless GPUI window");

    let shell = shell_slot.expect("shell initialized");
    let frame = frame_slot.expect("frame initialized");
    let any_win: AnyWindowHandle = win.into();
    hcx.simulate_window_scale_factor_change(any_win, scale);
    let _ = settle_window(&mut hcx, any_win, &shell);

    let mut win_state = HeadlessWindowState { any_win, frame, shell: shell.clone(), width: win_w, height: win_h, scale_factor: scale };

    let (rx, cleanup) = agent::start_sync(listener);
    while let Ok((mut req, reply)) = rx.recv() {
        if req.method == "shot.quit" {
            let _ = hcx.update(|cx| shell.update(cx, |s, cx| s.flush(cx)));
            let _ = reply.send(Ok("bye".into()));
            break;
        }
        if req.method == "shot.capture" || req.method == "flowie_debug_shot" {
            let res = ShotRequest::from_json(&req.params).and_then(|sreq| {
                let rep = apply_headless_capture_request(&mut hcx, &mut win_state, &sreq)?;
                serde_json::to_string(&rep).map_err(|e| e.to_string())
            });
            let _ = reply.send(res);
            continue;
        }
        if req.method == "shot.perf" || req.method == "flowie_debug_perf" {
            let frames = req.params.get("frames").and_then(Value::as_u64).map(|n| n as usize).unwrap_or(20);
            let res = measure_headless_draw_loop(&mut hcx, any_win, &shell, "headless_ipc", frames)
                .and_then(|st| serde_json::to_string_pretty(&json!({ "mode": "headless", "stats": st })).map_err(|e| e.to_string()));
            let _ = reply.send(res);
            continue;
        }
        if req.method == "shot.keystroke" {
            let res = match req.params.get("keys").and_then(Value::as_str) {
                Some(keys) => {
                    let r = simulate_keystrokes(&mut hcx, any_win, keys);
                    let _ = settle_window(&mut hcx, any_win, &shell);
                    r
                }
                None => Err("missing `keys`".into()),
            };
            let _ = reply.send(res);
            continue;
        }
        if req.method == "shot.input" {
            let res = match req.params.get("text").and_then(Value::as_str) {
                Some(text) => {
                    let r = simulate_input(&mut hcx, any_win, text);
                    let _ = settle_window(&mut hcx, any_win, &shell);
                    r
                }
                None => Err("missing `text`".into()),
            };
            let _ = reply.send(res);
            continue;
        }
        if req.method == "shot.idle" {
            let _ = settle_window(&mut hcx, any_win, &shell);
            let _ = reply.send(Ok("idle".into()));
            continue;
        }

        if let Some(read) = hcx.update(|cx| image_read(&req, &shell, cx)) {
            match read() {
                Ok(bytes) => req.file = Some(bytes),
                Err(e) => {
                    let _ = reply.send(Err(e));
                    continue;
                }
            }
        }

        let res = hcx.update(|cx| shell.update(cx, |s, cx| s.handle_agent(&req.method, &req.params, req.file.clone(), cx)));
        let _ = settle_window(&mut hcx, any_win, &shell);
        let _ = reply.send(res);
    }

    cleanup();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_test_headless(
        ws: Workspace,
        mut config: AppConfig,
        width: f32,
        height: f32,
        scale: f32,
        with_renderer: bool,
    ) -> (HeadlessAppContext, HeadlessWindowState) {
        config.seen_version = Some(flowie_ui::build_info::running_version().to_string());
        let host_platform = platform::create_host();
        let mut hcx = if with_renderer {
            HeadlessAppContext::with_platform(headless_text_system(), Arc::new(Assets), || {
                if cfg!(target_os = "macos") {
                    gpui_platform::current_headless_renderer()
                } else {
                    // Windows returns Ok(None) and headless CI Linux runners may lack a Vulkan adapter;
                    // degrade gracefully so non-rasterization assertions still run there.
                    Ok(gpui_platform::current_headless_renderer().ok().flatten())
                }
            })
        } else {
            HeadlessAppContext::with_asset_source(headless_text_system(), Arc::new(Assets))
        };
        let cfg_for_init = config.clone();
        hcx.update(|cx| {
            platform::install_platform(host_platform.clone(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
            mathglyph::load_fonts(cx);
            KeymapEngine::install(&cfg_for_init, host_platform.as_ref(), cx);
        });
        let (save_err_tx, save_err_rx) = futures::channel::mpsc::unbounded();
        let mut shell_slot = None;
        let mut frame_slot = None;
        let config_path = std::env::temp_dir().join(format!("flowie-headless-test-{}.json", std::process::id()));
        let win = hcx
            .open_window(size(px(width), px(height)), |window, cx| {
                let shell = cx.new(|cx| {
                    let mut s = AppShell::new(ws, None, Vec::new(), config_path, config, None, Some(save_err_tx), save_err_rx, false, cx);
                    s.attach_window(window, cx);
                    s
                });
                shell_slot = Some(shell.clone());
                let frame = cx.new(|_| HeadlessFrame { shell, chrome: false });
                frame_slot = Some(frame.clone());
                frame
            })
            .expect("open headless window");
        let shell = shell_slot.expect("shell initialized");
        let frame = frame_slot.expect("frame initialized");
        let any_win: AnyWindowHandle = win.into();
        hcx.simulate_window_scale_factor_change(any_win, scale);
        let _ = settle_window(&mut hcx, any_win, &shell);
        let state = HeadlessWindowState { any_win, frame, shell, width, height, scale_factor: scale };
        (hcx, state)
    }

    #[test]
    fn shot_request_rejects_non_positive_or_non_finite_geometry() {
        assert!(ShotRequest::from_json(&json!({ "width": 0.0 })).is_err());
        assert!(ShotRequest::from_json(&json!({ "width": -100.0 })).is_err());
        assert!(ShotRequest::from_json(&json!({ "height": 0.0 })).is_err());
        assert!(ShotRequest::from_json(&json!({ "scale_factor": 0.0 })).is_err());
        assert!(ShotRequest::from_json(&json!({ "scale_factor": -2.0 })).is_err());
        assert!(ShotRequest::from_json(&json!({ "size": "0x600" })).is_err());
        assert!(ShotRequest::from_json(&json!({ "size": "800x-10" })).is_err());

        let nan_req = ShotRequest { width: Some(f32::NAN), ..Default::default() };
        assert!(nan_req.validate().is_err());
        let inf_req = ShotRequest { scale_factor: Some(f32::INFINITY), ..Default::default() };
        assert!(inf_req.validate().is_err());

        let ok_req = ShotRequest::from_json(&json!({ "width": 800.0, "height": 600.0, "scale_factor": 2.0 })).unwrap();
        assert_eq!(ok_req.width, Some(800.0));
        assert_eq!(ok_req.height, Some(600.0));
        assert_eq!(ok_req.scale_factor, Some(2.0));
    }

    #[test]
    fn headless_theme_resolution_handles_custom_dark_theme_and_rejects_unknown() {
        let mut config = AppConfig::default();
        config.themes.push(json!({
            "id": "candlelight",
            "name": "Candlelight",
            "appearance": "dark",
            "extends": "flowie-dark"
        }));
        let (mut hcx, state) = open_test_headless(Workspace::new(Tree::new()), config, 800.0, 600.0, 1.0, false);

        // Custom dark theme without dark/mocha/night substring resolves as Dark.
        let req_dark = ShotRequest { theme: Some("candlelight".into()), ..Default::default() };
        hcx.update_window(state.any_win, |_, window, cx| apply_shot_request(&state.shell, &req_dark, window, cx)).unwrap().unwrap();
        let _ = settle_window(&mut hcx, state.any_win, &state.shell);
        hcx.update(|cx| {
            let cfg = state.shell.read(cx).config.read(cx).config().clone();
            assert_eq!(cfg.theme, ThemeMode::Dark);
            assert_eq!(cfg.dark_theme, "candlelight");
            assert!(cx.theme().dark);
            assert_eq!(cx.theme().id, "candlelight");
        });

        // Built-in light theme resolves as Light.
        let req_light = ShotRequest { theme: Some("daylight".into()), ..Default::default() };
        hcx.update_window(state.any_win, |_, window, cx| apply_shot_request(&state.shell, &req_light, window, cx)).unwrap().unwrap();
        let _ = settle_window(&mut hcx, state.any_win, &state.shell);
        hcx.update(|cx| {
            let cfg = state.shell.read(cx).config.read(cx).config().clone();
            assert_eq!(cfg.theme, ThemeMode::Light);
            assert_eq!(cfg.light_theme, "daylight");
            assert!(!cx.theme().dark);
        });

        // Unknown theme returns a descriptive error listing available themes.
        let req_unknown = ShotRequest { theme: Some("no-such-theme".into()), ..Default::default() };
        let err = hcx
            .update_window(state.any_win, |_, window, cx| apply_shot_request(&state.shell, &req_unknown, window, cx))
            .unwrap()
            .unwrap_err();
        assert!(err.contains("unknown theme `no-such-theme`"), "{err}");
        assert!(err.contains("available:"), "{err}");
        assert!(err.contains("candlelight"), "{err}");
    }

    fn assert_headless_capture_resize(
        hcx: &mut HeadlessAppContext,
        state: &mut HeadlessWindowState,
        logical_w: f32,
        logical_h: f32,
        scale: f32,
        chrome: bool,
        out_path: &Path,
    ) {
        let req = ShotRequest {
            width: Some(logical_w),
            height: Some(logical_h),
            scale_factor: Some(scale),
            chrome: Some(chrome),
            out_path: Some(out_path.to_path_buf()),
            ..Default::default()
        };
        match apply_headless_capture_request(hcx, state, &req) {
            Ok(rep) => {
                assert_eq!(rep.logical_width, logical_w);
                assert_eq!(rep.logical_height, logical_h);
                assert_eq!(rep.scale_factor, scale);
                assert_eq!(rep.width, (logical_w * scale) as u32);
                assert_eq!(rep.height, (logical_h * scale) as u32);
            }
            Err(err) if !cfg!(target_os = "macos") && err.contains("no HeadlessRenderer configured") => {
                let (bounds, actual_scale) =
                    hcx.update_window(state.any_win, |_, window, _| (window.bounds().size, window.scale_factor())).unwrap();
                assert_eq!(f32::from(bounds.width), logical_w);
                assert_eq!(f32::from(bounds.height), logical_h);
                assert_eq!(actual_scale, scale);
            }
            Err(err) => panic!("headless capture failed: {err}"),
        }
        assert_eq!(hcx.update(|cx| state.frame.read(cx).chrome), chrome);
    }

    #[test]
    fn headless_ipc_capture_resizes_window_scale_and_chrome() {
        let (mut hcx, mut state) = open_test_headless(Workspace::new(Tree::new()), AppConfig::default(), 800.0, 600.0, 1.0, true);
        let out1 = std::env::temp_dir().join(format!("flowie-test-resize-1-{}.png", std::process::id()));
        let out2 = std::env::temp_dir().join(format!("flowie-test-resize-2-{}.png", std::process::id()));

        assert_headless_capture_resize(&mut hcx, &mut state, 640.0, 480.0, 2.0, true, &out1);
        assert_headless_capture_resize(&mut hcx, &mut state, 500.0, 400.0, 1.0, false, &out2);

        let _ = fs::remove_file(&out1);
        let _ = fs::remove_file(&out2);
    }

    #[test]
    fn headless_shot_trash_restore_by_id_and_prefix() {
        let mut tree = Tree::new();
        let first = tree.create_at(ROOT, 0, "First trashed bullet");
        let second = tree.create_at(ROOT, 1, "Second trashed bullet");
        tree.trash(first);
        tree.trash(second);
        assert!(!tree.contains(first));
        assert!(!tree.contains(second));
        assert_eq!(tree.trashed().len(), 2);

        let (mut hcx, state) = open_test_headless(Workspace::new(tree), AppConfig::default(), 800.0, 600.0, 1.0, false);
        hcx.update_window(state.any_win, |_, window, cx| {
            state.shell.update(cx, |s, cx| {
                s.page_host.update(cx, |ph, cx| ph.navigate(PageRoute::Trash, Some(window), cx));
            });
        })
        .unwrap();
        let _ = settle_window(&mut hcx, state.any_win, &state.shell);

        // Restore first by full UUID.
        let r1 = hcx
            .update(|cx| {
                state.shell.update(cx, |s, cx| crate::shots::handle_shot(s, "trash_restore", &json!({ "id": first.to_string() }), cx))
            })
            .unwrap();
        assert_eq!(r1, first.to_string());

        // Re-open Trash page (restore may navigate to the restored bullet) and restore second by short hex prefix.
        hcx.update_window(state.any_win, |_, window, cx| {
            state.shell.update(cx, |s, cx| {
                s.page_host.update(cx, |ph, cx| ph.navigate(PageRoute::Trash, Some(window), cx));
            });
        })
        .unwrap();
        let _ = settle_window(&mut hcx, state.any_win, &state.shell);

        let prefix: String = second.to_string().chars().take(8).collect();
        let r2 = hcx
            .update(|cx| state.shell.update(cx, |s, cx| crate::shots::handle_shot(s, "trash_restore", &json!({ "id": prefix }), cx)))
            .unwrap();
        assert_eq!(r2, second.to_string());

        // Verify both are restored and no longer trashed.
        hcx.update(|cx| {
            let sess = state.shell.read(cx).session.read(cx);
            assert!(sess.ws.tree.contains(first));
            assert!(sess.ws.tree.contains(second));
            assert!(sess.ws.tree.trashed().is_empty());
        });

        // Unknown ID returns an error.
        let err = hcx
            .update(|cx| state.shell.update(cx, |s, cx| crate::shots::handle_shot(s, "trash_restore", &json!({ "id": "deadbeef" }), cx)))
            .unwrap_err();
        assert!(err.contains("no trashed bullet"), "{err}");
    }

    #[test]
    fn headless_settle_window_drains_smooth_wheel_scroll() {
        let mut tree = Tree::new();
        for i in 0..80 {
            tree.create_at(ROOT, i, &format!("Scrollable bullet row {i} with enough content to measure"));
        }
        let (mut hcx, state) = open_test_headless(Workspace::new(tree), AppConfig::default(), 700.0, 400.0, 1.0, false);

        let before = hcx.update(|cx| state.shell.read(cx).page_host.read(cx).node_page.read(cx).list.logical_scroll_top());
        assert_eq!(before.item_ix, 0);

        hcx.update(|cx| state.shell.update(cx, |s, cx| crate::shots::handle_shot(s, "wheel", &json!({ "dy": 600.0 }), cx))).unwrap();
        let _ = settle_window(&mut hcx, state.any_win, &state.shell);

        let (after, still_running) = hcx.update(|cx| {
            let np = state.shell.read(cx).page_host.read(cx).node_page.read(cx);
            (np.list.logical_scroll_top(), np.wheel.running())
        });
        assert!(!still_running, "smooth wheel should be fully drained after settle_window");
        assert!(after.item_ix > 0, "expected wheel scroll to advance list top, got {after:?}");
    }

    #[test]
    fn headless_shot_toast_sets_and_clears() {
        let (mut hcx, state) = open_test_headless(Workspace::new(Tree::new()), AppConfig::default(), 800.0, 600.0, 1.0, false);

        let call_shot = |hcx: &mut HeadlessAppContext, method: &str, params: Value| -> String {
            hcx.update(|cx| state.shell.update(cx, |s, cx| crate::shots::handle_shot(s, method, &params, cx))).unwrap()
        };

        let (_, base_quads) = settle_window(&mut hcx, state.any_win, &state.shell);

        assert_eq!(call_shot(&mut hcx, "toast", json!({ "text": "Ctrl+K · Quick Jump" })), "toast");
        let (_, shown_quads) = settle_window(&mut hcx, state.any_win, &state.shell);
        assert!(shown_quads > base_quads, "expected toast to paint extra quads ({shown_quads} > {base_quads})");
        let st_shown: Value = serde_json::from_str(&call_shot(&mut hcx, "state", json!({}))).unwrap();
        assert_eq!(st_shown["toast"], "Ctrl+K · Quick Jump");

        assert_eq!(call_shot(&mut hcx, "toast", json!({})), "cleared");
        let (_, cleared_quads) = settle_window(&mut hcx, state.any_win, &state.shell);
        assert!(cleared_quads < shown_quads, "expected fewer quads after clearing toast ({cleared_quads} < {shown_quads})");
        let st_cleared: Value = serde_json::from_str(&call_shot(&mut hcx, "state", json!({}))).unwrap();
        assert!(st_cleared["toast"].is_null());
    }

    fn run_shot(hcx: &mut HeadlessAppContext, state: &HeadlessWindowState, method: &str, params: Value) -> Result<String, String> {
        let result = hcx.update(|cx| state.shell.update(cx, |s, cx| crate::shots::handle_shot(s, method, &params, cx)));
        settle_window(hcx, state.any_win, &state.shell);
        result
    }

    #[test]
    fn headless_shot_capsule_opens_edits_and_renames_tag() {
        let mut tree = Tree::new();
        let first = tree.create_at(ROOT, 0, "Review #launch");
        let second = tree.create_at(ROOT, 1, "Publish #launch");
        let (mut hcx, state) = open_test_headless(Workspace::new(tree), AppConfig::default(), 800.0, 600.0, 1.0, false);
        run_shot(&mut hcx, &state, "caret", json!({ "id": second.to_string() })).unwrap();

        let mut capsule = |params| run_shot(&mut hcx, &state, "capsule", params);
        assert!(capsule(json!({ "confirm": true })).is_err());
        capsule(json!({ "open": true })).unwrap();
        let err = capsule(json!({ "text": "two words", "confirm": true })).unwrap_err();
        assert!(err.contains("InvalidTag"), "{err}");
        capsule(json!({ "text": "#ship" })).unwrap();
        assert_eq!(capsule(json!({ "confirm": true })).unwrap(), "confirmed");

        hcx.update(|cx| {
            let page = state.shell.read(cx).page_host.read(cx).node_page.read(cx);
            assert!(page.capsule_panel.is_none());
            let tree = &state.shell.read(cx).session.read(cx).ws.tree;
            assert_eq!(tree.node(first).text, "Review #ship");
            assert_eq!(tree.node(second).text, "Publish #ship");
        });
    }

    #[test]
    fn headless_shot_capsule_rejects_invalid_requests_before_editing() {
        let mut tree = Tree::new();
        let id = tree.create_at(ROOT, 0, "See [Site](https://example.com)");
        let (mut hcx, state) = open_test_headless(Workspace::new(tree), AppConfig::default(), 800.0, 600.0, 1.0, false);
        run_shot(&mut hcx, &state, "caret", json!({ "id": id.to_string(), "offset": 6 })).unwrap();
        let mut capsule = |params| run_shot(&mut hcx, &state, "capsule", params);
        assert!(capsule(json!({ "close": true })).is_err());
        capsule(json!({ "open": true })).unwrap();

        // An invalid field must never fall back to the link label.
        for field in [json!(-1), json!("1"), json!(0.5), json!(2)] {
            let err = capsule(json!({ "field": field, "text": "wrong" })).unwrap_err();
            assert!(err.contains("field"), "{err}");
        }
        assert!(capsule(json!({ "close": true, "confirm": true })).is_err());
        capsule(json!({ "field": 1, "text": "https://example.org", "confirm": true })).unwrap();
        hcx.update(|cx| {
            let tree = &state.shell.read(cx).session.read(cx).ws.tree;
            assert_eq!(tree.node(id).text, "See [Site](https://example.org)");
        });
    }

    #[test]
    fn headless_shot_capsule_updates_calendar_and_restores_focus_on_close() {
        let mut tree = Tree::new();
        let id = tree.create_at(ROOT, 0, "Due 2026-01-15");
        let (mut hcx, state) = open_test_headless(Workspace::new(tree), AppConfig::default(), 800.0, 600.0, 1.0, false);
        run_shot(&mut hcx, &state, "caret", json!({ "id": id.to_string() })).unwrap();
        run_shot(&mut hcx, &state, "capsule", json!({ "open": true })).unwrap();
        let page = hcx.update(|cx| state.shell.read(cx).page_host.read(cx).node_page.clone());

        assert!(run_shot(&mut hcx, &state, "capsule", json!({ "text": "2026-02-30", "confirm": true })).is_err());
        hcx.update(|cx| assert!(page.read(cx).capsule_panel.as_ref().unwrap().error.is_some()));
        run_shot(&mut hcx, &state, "capsule", json!({ "text": "2026-03-15" })).unwrap();
        hcx.update(|cx| {
            let panel = page.read(cx).capsule_panel.as_ref().unwrap();
            assert!(panel.error.is_none());
            assert_eq!(panel.month, Some((2026, 3)));
            let input = panel.fields[0].1.read(cx);
            assert_eq!(input.selection(), input.text().len()..input.text().len());
        });

        assert_eq!(run_shot(&mut hcx, &state, "capsule", json!({ "close": true })).unwrap(), "closed");
        hcx.update_window(state.any_win, |_, window, cx| {
            assert!(page.read(cx).capsule_panel.is_none());
            assert!(page.read(cx).focus.is_focused(window));
        })
        .unwrap();
    }

    #[test]
    fn headless_shot_state_returns_flat_o1_fields() {
        let mut tree = Tree::new();
        let r1 = tree.create_at(ROOT, 0, "Root one");
        let _c1 = tree.create_at(r1, 0, "Child one");
        let _r2 = tree.create_at(ROOT, 1, "Root two");
        let cfg = AppConfig::default();
        let default_sidebar_open = cfg.sidebar_open;
        let default_sidebar_width = cfg.sidebar_width;

        let (mut hcx, state) = open_test_headless(Workspace::new(tree), cfg, 800.0, 600.0, 1.0, false);
        let _ = settle_window(&mut hcx, state.any_win, &state.shell);

        let raw = hcx.update(|cx| state.shell.update(cx, |s, cx| crate::shots::handle_shot(s, "state", &json!({}), cx))).unwrap();
        let v: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(v["nodes"], 3);
        assert_eq!(v["roots"], 2);
        assert_eq!(v["saved_searches"], 0);
        assert_eq!(v["templates"], 0);
        assert_eq!(v["hide_completed"], false);
        assert_eq!(v["route"], "node");
        assert_eq!(v["zoom"], "home");
        assert_eq!(v["display_rows"], 3);
        assert_eq!(v["query"], "");
        assert_eq!(v["sidebar_open"], default_sidebar_open);
        assert_eq!(v["sidebar_width"], default_sidebar_width);
        assert_eq!(v["reading_mode"], false);
        assert!(v["toast"].is_null());
        assert!(v.get("idle").is_none());

        hcx.update(|cx| {
            state.shell.update(cx, |s, cx| {
                crate::shots::handle_shot(s, "zoom", &json!({ "id": r1.to_string() }), cx).unwrap();
                crate::shots::handle_shot(s, "sidebar", &json!({ "open": true, "width": 260 }), cx).unwrap();
            });
        });
        let raw2 = hcx.update(|cx| state.shell.update(cx, |s, cx| crate::shots::handle_shot(s, "state", &json!({}), cx))).unwrap();
        let v2: Value = serde_json::from_str(&raw2).unwrap();
        assert_eq!(v2["zoom"], r1.to_string());
        assert_eq!(v2["display_rows"], 1);
        assert_eq!(v2["sidebar_open"], true);
        assert_eq!(v2["sidebar_width"], 260);
    }

    #[test]
    fn headless_shot_inline_query_sets_preserves_and_clamps() {
        let mut tree = Tree::new();
        let qid = tree.create_at(ROOT, 0, "{{query \"#paged\"}}");
        for i in 0..45 {
            tree.create_at(ROOT, i + 1, &format!("Item {i} #paged"));
        }

        let (mut hcx, state) = open_test_headless(Workspace::new(tree), AppConfig::default(), 800.0, 600.0, 1.0, false);
        let _ = settle_window(&mut hcx, state.any_win, &state.shell);

        let call_qp = |hcx: &mut HeadlessAppContext, params: Value| -> Value {
            let raw = hcx.update(|cx| state.shell.update(cx, |s, cx| crate::shots::handle_shot(s, "inline_query", &params, cx))).unwrap();
            serde_json::from_str(&raw).unwrap()
        };

        let q0 = call_qp(&mut hcx, json!({ "id": qid.to_string() }));
        assert_eq!(q0["page"], 0);
        assert_eq!(q0["page_count"], 3);
        assert_eq!(q0["total"], 45);
        assert!(q0.get("tree_nodes").is_none());

        let q1 = call_qp(&mut hcx, json!({ "id": qid.to_string(), "page": 1 }));
        assert_eq!(q1["page"], 1);
        assert_eq!(q1["page_count"], 3);
        assert_eq!(q1["total"], 45);

        // Omitting `page` keeps the current page instead of resetting to 0.
        let q_kept = call_qp(&mut hcx, json!({ "id": qid.to_string() }));
        assert_eq!(q_kept["page"], 1);
        assert_eq!(q_kept["page_count"], 3);
        assert_eq!(q_kept["total"], 45);

        // Out-of-range page is clamped to the last page in the returned view.
        let q_clamped = call_qp(&mut hcx, json!({ "id": qid.to_string(), "page": 99 }));
        assert_eq!(q_clamped["page"], 2);
        assert_eq!(q_clamped["page_count"], 3);
        assert_eq!(q_clamped["total"], 45);
    }

    #[test]
    fn headless_shot_offset_scroll_matches_user_scroll() {
        let mut tree = Tree::new();
        for i in 0..80 {
            tree.create_at(ROOT, i, &format!("Scrollable bullet row {i} with enough content to measure"));
        }
        let (mut hcx, state) = open_test_headless(Workspace::new(tree), AppConfig::default(), 700.0, 400.0, 1.0, false);
        let _ = settle_window(&mut hcx, state.any_win, &state.shell);

        let scroll = |hcx: &mut HeadlessAppContext, params: Value| -> Result<String, String> {
            hcx.update(|cx| state.shell.update(cx, |s, cx| crate::shots::handle_shot(s, "scroll", &params, cx)))
        };
        let top = |hcx: &mut HeadlessAppContext| {
            hcx.update(|cx| state.shell.read(cx).page_host.read(cx).node_page.read(cx).list.logical_scroll_top())
        };

        assert_eq!(scroll(&mut hcx, json!({ "ratio": 1.0 })).unwrap(), "scrolled");
        let _ = settle_window(&mut hcx, state.any_win, &state.shell);
        assert!(top(&mut hcx).item_ix > 0, "a ratio scroll should reach the bottom");

        // A pixel jump with `drag` must release the height map in the same call: otherwise the
        // smooth wheel below could not move the list at all.
        assert_eq!(scroll(&mut hcx, json!({ "px": 0.0, "drag": true })).unwrap(), "scrolled");
        let _ = settle_window(&mut hcx, state.any_win, &state.shell);
        assert_eq!(top(&mut hcx).item_ix, 0, "px scroll should land back at the top");

        hcx.update(|cx| state.shell.update(cx, |s, cx| crate::shots::handle_shot(s, "wheel", &json!({ "dy": 600.0 }), cx))).unwrap();
        let _ = settle_window(&mut hcx, state.any_win, &state.shell);
        assert!(top(&mut hcx).item_ix > 0, "a drag jump must not leave the height map frozen");

        let err = scroll(&mut hcx, json!({ "px": "top" })).unwrap_err();
        assert!(err.contains("`px` must be a number"), "{err}");
    }

    #[test]
    fn headless_shot_inline_query_rejects_code_blocks() {
        let mut tree = Tree::new();
        let code = tree.create_at(ROOT, 0, "{{query \"#paged\"}}");
        tree.set_kind(code, BlockKind::Code);
        tree.create_at(ROOT, 1, "Item #paged");

        let (mut hcx, state) = open_test_headless(Workspace::new(tree), AppConfig::default(), 800.0, 600.0, 1.0, false);
        let _ = settle_window(&mut hcx, state.any_win, &state.shell);

        let err = hcx
            .update(|cx| {
                state.shell.update(cx, |s, cx| crate::shots::handle_shot(s, "inline_query", &json!({ "id": code.to_string() }), cx))
            })
            .unwrap_err();
        assert!(err.contains("code blocks"), "{err}");
    }

    #[test]
    fn headless_shot_sidebar_scroll_needs_an_open_sidebar() {
        let mut tree = Tree::new();
        tree.create_at(ROOT, 0, "Only root");
        let mut cfg = AppConfig::default();
        cfg.sidebar_open = false;

        let (mut hcx, state) = open_test_headless(Workspace::new(tree), cfg, 800.0, 600.0, 1.0, false);
        let _ = settle_window(&mut hcx, state.any_win, &state.shell);

        let err = hcx
            .update(|cx| state.shell.update(cx, |s, cx| crate::shots::handle_shot(s, "sidebar_scroll", &json!({ "ratio": 0.5 }), cx)))
            .unwrap_err();
        assert!(err.contains("sidebar is closed"), "{err}");
    }
}
