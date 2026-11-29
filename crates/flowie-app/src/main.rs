#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(target_family = "wasm"))]
fn main() {
    flowie_app::run_desktop();
}

#[cfg(target_family = "wasm")]
fn main() {}
