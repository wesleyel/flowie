#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    flowie_ui::build_info::set_commit(option_env!("FLOWIE_COMMIT").unwrap_or("dev"));
    flowie_debug::install();
    flowie_app::shell::desktop_host::run_desktop();
}
