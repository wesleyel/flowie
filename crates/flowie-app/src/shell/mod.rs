//! Application shell: `AppShell`, `PageHost` (cross-page history & focus/theme scoping),
//! `OverlayStack` (layered modal focus isolation), `MenuBar`, `WindowState`, and platform entry hosts.

#[cfg(all(not(target_family = "wasm"), not(target_os = "ios")))]
pub mod agent_tools;
pub mod app_shell;
pub mod menu_bar;
pub mod mobile_bar;
pub mod overlay_stack;
pub mod page_host;
pub mod window;

#[cfg(all(not(target_family = "wasm"), not(target_os = "ios")))]
pub mod desktop_host;
#[cfg(target_os = "ios")]
pub mod ios_host;
#[cfg(target_family = "wasm")]
pub mod web_host;
