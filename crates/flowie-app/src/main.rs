#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(all(not(target_family = "wasm"), not(target_os = "ios")))]
fn main() {
    flowie_app::run_desktop();
}

#[cfg(target_os = "ios")]
fn main() {
    flowie_app::run_ios();
}

#[cfg(target_family = "wasm")]
fn main() {}
