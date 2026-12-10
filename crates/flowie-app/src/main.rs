#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(target_family = "wasm"))]
fn main() {
    flowie_ui::build_info::set_commit(option_env!("FLOWIE_COMMIT").unwrap_or("dev"));
    #[cfg(feature = "debug-api")]
    flowie_debug::install();
    flowie_shell::shell::desktop_host::run_desktop();
}

#[cfg(target_family = "wasm")]
fn main() {}
