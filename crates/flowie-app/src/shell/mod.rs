//! Application shell: `AppShell`, `PageHost` (cross-page history & focus/theme scoping),
//! `OverlayStack` (layered modal focus isolation), `MenuBar`, `WindowState`, and platform entry hosts.

#[cfg(not(target_family = "wasm"))]
pub mod agent_tools;
pub mod app_shell;
pub mod menu_bar;
pub mod outline_sidebar;
pub mod overlay_stack;
pub mod page_host;
pub mod window;

#[cfg(not(target_family = "wasm"))]
pub mod desktop_host;
#[cfg(target_family = "wasm")]
pub mod web_host;
