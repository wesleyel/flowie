#![cfg_attr(all(windows, not(any(debug_assertions, feature = "capture"))), windows_subsystem = "windows")]
fn main() {
    #[cfg(target_os = "linux")]
    rune::set_app_id("org.flowie.rune");
    flowie_rune::app().run()
}
