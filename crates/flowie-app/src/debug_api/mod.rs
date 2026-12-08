//! Headless & live GPUI screenshot, keystroke & frame-telemetry debug API (`debug-api` feature).

#[cfg(not(target_family = "wasm"))]
pub mod headless;
pub mod shots;

#[cfg(not(target_family = "wasm"))]
pub use headless::{
    capture_headless_scene, cmd_bench_ui, cmd_shot, handle_live_debug_rpc, is_shot_session, run_headless, run_ui_benchmark, BenchReport,
    PagePerfStats, ShotReport, ShotRequest,
};
