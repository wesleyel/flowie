//! Headless & live GPUI screenshot, keystroke & frame-telemetry debug API (`flowie shot`,
//! `flowie bench-ui`, `flowie --headless`, `shot.*` IPC and the `flowie_debug_*` MCP tools).
//! The `flowie-debug` binary calls [`install`] at startup.

pub mod headless;
pub mod scroll_bench;
pub mod shots;

use flowie_app::debug_hooks::{self, DebugHooks};
use serde_json::{json, Value};

fn debug_mcp_tools() -> Vec<Value> {
    vec![
        json!({
            "name": "flowie_debug_shot",
            "description": "Render an offscreen GPUI screenshot (PNG) of Flowie's live window or an isolated headless scene, returning image dimensions, draw/render latency, and painted quad count.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Output PNG path (defaults to temp dir)"},
                    "live": {"type": "boolean", "description": "true to capture the running window, false for isolated headless offscreen render"},
                    "zoom": {"type": "string", "description": "Bullet id or 'home' to zoom into"},
                    "search": {"type": "string", "description": "Search query filter"},
                    "theme": {"type": "string", "description": "light, dark, or theme slug"},
                    "accent": {"type": "string", "description": "Accent palette key"},
                    "sidebar": {"type": "boolean", "description": "Show or hide the outline sidebar"},
                    "settings": {"type": "string", "description": "Open Settings tab (general, appearance, editor, shortcuts, sync, agent, about)"},
                    "overlay": {"type": "string", "description": "Open overlay (jump, commands, calendar, trash)"},
                    "keys": {"type": "string", "description": "Space-separated GPUI keystrokes to dispatch before capture"},
                    "size": {"type": "string", "description": "Logical window size WxH (e.g. 1200x750)"},
                    "scale_factor": {"type": "number", "description": "HiDPI scale factor (1.0..3.0, default 2.0)"},
                    "chrome": {"type": "boolean", "description": "Include macOS window titlebar chrome in headless mode"}
                }
            },
            "annotations": {"readOnlyHint": true}
        }),
        json!({
            "name": "flowie_debug_perf",
            "description": "Measure GPUI frame draw latency (p50/p95/max/avg ms) and painted quad counts on the live Flowie window or a headless stress outline.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "frames": {"type": "integer", "default": 20, "minimum": 1, "maximum": 200},
                    "nodes": {"type": "integer", "description": "Run headless stress benchmark with N synthetic nodes"},
                    "mode": {"type": "string", "enum": ["auto", "live", "stress"]}
                }
            },
            "annotations": {"readOnlyHint": true}
        }),
        json!({
            "name": "flowie_debug_edit",
            "description": "Inspect the live Flowie window's caret: the edited bullet (virtual mirror rows resolved to their real node), whether a row shows it, keyboard focus, the rows around it, and the recent moments the caret was dropped, left on a bullet the page does not show, or moved onto a mirror's row (with the call site).",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true}
        }),
    ]
}

const CLI_USAGE_DEBUG: &str = r#"Usage: flowie [OPTIONS] [PACKAGE.flowie]
       flowie <COMMAND> [ARGS...]

Commands:
  mcp           Run the MCP stdio server against the local outline database
  shot          Capture a headless or live UI screenshot
  bench-ui      Run the headless UI frame-pacing benchmark

Options:
  -h, --help        Print help and exit
  -V, --version     Print version and exit
      --background  Start in the background without focusing the window
      --capture     Open the Quick Capture panel on launch
      --stress <N>  Launch with an in-memory stress-test outline of N bullets
      --headless    Run as a headless IPC daemon without opening a desktop window"#;

/// Plugs the debug API into the shell and agent runtime.
pub fn install() {
    flowie_app::agent::ipc::enable_shot_socket();
    flowie_app::agent::mcp::register_extra_tools(debug_mcp_tools);
    flowie_app::outline::node_page::edit_trace::enable();
    debug_hooks::install(DebugHooks {
        cli_usage: CLI_USAGE_DEBUG,
        is_shot_session: headless::is_shot_session,
        cmd_shot: headless::cmd_shot,
        cmd_bench_ui: headless::cmd_bench_ui,
        run_headless: headless::run_headless,
        apply_appearance: shots::apply_appearance,
        live_rpc: headless::handle_live_debug_rpc,
        handle_shot: shots::handle_shot,
    });
}
