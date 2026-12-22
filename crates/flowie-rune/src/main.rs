#![cfg_attr(all(windows, not(any(debug_assertions, feature = "capture"))), windows_subsystem = "windows")]
fn main() {
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "mcp") {
        if let Err(reason) = flowie_rune::run_mcp() {
            eprintln!("Flowie MCP: {reason}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(target_os = "linux")]
    rune::set_app_id("org.flowie.rune");
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    rune::url_schemes(["flowie"]);
    flowie_rune::app().run()
}
