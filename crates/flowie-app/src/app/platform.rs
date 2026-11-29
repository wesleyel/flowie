//! What differs between macOS, Windows and Linux, in one place: where data
//! lives, how keys are written, fonts, the menu bar and the OS's own names.
//! The rest of the app asks this module instead of testing `target_os`.

#[cfg(not(target_family = "wasm"))]
use std::path::PathBuf;

#[cfg(not(target_family = "wasm"))]
pub use std::time::Instant;
#[cfg(target_family = "wasm")]
pub use web_time::Instant;

use crate::app::i18n::t;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Mac,
    Windows,
    /// Linux and the other Unix desktops GPUI supports.
    Linux,
    /// Browser (`gpui_web`).
    Web,
}

pub const OS: Os = if cfg!(target_family = "wasm") {
    Os::Web
} else if cfg!(target_os = "macos") {
    Os::Mac
} else if cfg!(target_os = "windows") {
    Os::Windows
} else {
    Os::Linux
};

/// Determine which desktop shortcut convention (`Os::Mac`, `Os::Windows`, or `Os::Linux`)
/// a browser User-Agent and platform string correspond to.
#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
pub fn web_os_from_ua(ua: &str, uad_platform: &str, nav_platform: &str) -> Os {
    let ua = ua.to_ascii_lowercase();
    if ua.contains("android") {
        return Os::Linux;
    }
    if ua.contains("iphone") || ua.contains("ipad") || ua.contains("ipod") || ua.contains("mac os") || ua.contains("macintosh") {
        return Os::Mac;
    }
    if ua.contains("windows") || ua.contains("win32") || ua.contains("win64") || ua.contains("wow64") {
        return Os::Windows;
    }
    if ua.contains("linux") || ua.contains("x11") || ua.contains("cros") || ua.contains("freebsd") {
        return Os::Linux;
    }
    for hint in [uad_platform, nav_platform] {
        let h = hint.to_ascii_lowercase();
        if h.contains("android") {
            return Os::Linux;
        }
        if h.contains("mac") || h.contains("ios") || h.contains("iphone") || h.contains("ipad") || h.contains("ipod") {
            return Os::Mac;
        }
        if h.contains("win") {
            return Os::Windows;
        }
    }
    Os::Linux
}

#[cfg(target_family = "wasm")]
fn web_os() -> Os {
    static WEB_OS: std::sync::OnceLock<Os> = std::sync::OnceLock::new();
    *WEB_OS.get_or_init(|| {
        let Some(win) = web_sys::window() else { return Os::Linux };
        let nav = win.navigator();
        let ua = nav.user_agent().unwrap_or_default();
        let uad_platform = js_sys::Reflect::get(nav.as_ref(), &"userAgentData".into())
            .ok()
            .and_then(|uad| js_sys::Reflect::get(&uad, &"platform".into()).ok())
            .and_then(|v| v.as_string())
            .unwrap_or_default();
        let nav_platform = nav.platform().unwrap_or_default();
        web_os_from_ua(&ua, &uad_platform, &nav_platform)
    })
}

/// Whether this target uses macOS modifier/shortcut conventions (⌘ primary, Mac key names).
pub fn is_mac_like() -> bool {
    match OS {
        Os::Mac => true,
        Os::Windows | Os::Linux => false,
        Os::Web => {
            #[cfg(target_family = "wasm")]
            {
                web_os() == Os::Mac
            }
            #[cfg(not(target_family = "wasm"))]
            false
        }
    }
}

/// Windows, Linux, and Web have no global menu bar, so the window draws its own.
pub const MENU_BAR_IN_WINDOW: bool = !matches!(OS, Os::Mac);

/// Local MCP agent IPC is only available on desktop builds.
pub const HAS_AGENT_SETTINGS: bool = !matches!(OS, Os::Web);

/// The `claude mcp add` command shown in the tutorial.
pub fn mcp_command(db_path: Option<&std::path::Path>) -> String {
    #[cfg(not(target_family = "wasm"))]
    {
        crate::agent::mcp::Setup::new(db_path).claude_command()
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = db_path;
        "claude mcp add flowie -- flowie mcp".to_string()
    }
}

/// On the web, let Cmd/Ctrl+V in `editing` reach the browser's native `paste`
/// event on `ImeMirror`, which delivers both text and pasted images synchronously
/// without triggering an async clipboard permission prompt. Outside `editing`
/// (block selection, etc.) `Paste` still runs and reads asynchronously.
pub fn binding_context(id: &str, default_ctx: Option<&'static str>) -> Option<&'static str> {
    if OS == Os::Web && id == "paste" && default_ctx == Some("Outline") {
        Some("Outline && !editing")
    } else {
        default_ctx
    }
}

/// Linux: the display server to run on. Wayland when the session has it, else X11;
/// `FLOWIE_X11=1` runs on X11 (XWayland under a Wayland session) instead, where the window
/// manager always draws the title bar. Only a fallback: XWayland blurs text under
/// fractional scaling.
#[cfg(not(target_family = "wasm"))]
pub fn choose_display(app: gpui::Application) -> gpui::Application {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    if std::env::var_os("FLOWIE_X11").is_some_and(|v| !v.is_empty() && v != "0") {
        let x11 = gpui::GraphicalEnvironment { wayland_display: None, ..gpui::GraphicalEnvironment::detect() };
        return app.with_windowing(gpui::WindowingRequest::Windowed(x11));
    }
    app
}

/// The code font. `monospace` is fontconfig's alias for the desktop's choice.
pub const MONO_FONT: &str = match OS {
    Os::Mac => "Menlo",
    Os::Windows => "Consolas",
    Os::Linux => "monospace",
    Os::Web => "Liberation Mono",
};

/// The signed-in user's full name as the OS knows it (the default author
/// name), else the login name, else empty.
pub fn full_user_name() -> String {
    #[cfg(target_family = "wasm")]
    return String::new();
    #[cfg(not(target_family = "wasm"))]
    {
        #[cfg(unix)]
        {
            // SAFETY: getpwuid returns a pointer to static storage or null; its fields are C strings.
            let gecos = unsafe {
                let pw = libc::getpwuid(libc::getuid());
                if pw.is_null() || (*pw).pw_gecos.is_null() {
                    String::new()
                } else {
                    std::ffi::CStr::from_ptr((*pw).pw_gecos).to_string_lossy().into_owned()
                }
            };
            // GECOS is "Full Name,room,phone,…" on Linux; just the name on macOS.
            let name = gecos.split(',').next().unwrap_or("").trim().to_string();
            if !name.is_empty() {
                return name;
            }
        }
        std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default()
    }
}

/// The OS's name, as in "Follow macOS".
pub fn name() -> &'static str {
    match OS {
        Os::Mac => "macOS",
        Os::Windows => "Windows",
        Os::Linux => "Linux",
        Os::Web => "Browser",
    }
}

/// The file manager's name, as in "Show data in Finder".
pub fn file_manager() -> &'static str {
    match OS {
        Os::Mac => t!("settings.about.file_manager_macos"),
        Os::Windows => t!("settings.about.file_manager_windows"),
        Os::Linux | Os::Web => t!("settings.about.file_manager_other"),
    }
}

/// The OS and its version for feedback mail, e.g. "macOS 15.1" or "Windows 11 (10.0.22631)".
pub fn os_version() -> String {
    #[cfg(target_family = "wasm")]
    return format!(
        "Web ({})",
        match web_os() {
            Os::Mac => "macOS",
            Os::Windows => "Windows",
            _ => "Linux",
        }
    );
    #[cfg(target_os = "macos")]
    let version = std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|v| format!("macOS {}", v.trim()));
    #[cfg(target_os = "windows")]
    let version = {
        let v = windows_version::OsVersion::current();
        // Windows 11 still reports 10.0; build 22000 is its first release.
        let release = match (v.major, v.build) {
            (10, b) if b >= 22000 => "Windows 11",
            (10, _) => "Windows 10",
            _ => "Windows",
        };
        Some(format!("{release} ({}.{}.{})", v.major, v.minor, v.build))
    };
    #[cfg(all(not(target_family = "wasm"), not(any(target_os = "macos", target_os = "windows"))))]
    let version = std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map(|v| format!("Linux ({})", v.trim_matches('"'))));
    #[cfg(not(target_family = "wasm"))]
    version.unwrap_or_else(|| name().to_string())
}

// ------------------------------------------------------------------ data

/// Inside the App Sandbox (Mac App Store build): the container's `Data`
/// directory. Built from the real home directory and the container id, so
/// `flowie mcp` started by an agent from a terminal (whose `HOME` is the
/// user's real home) finds the same database and socket as the app.
#[cfg(target_os = "macos")]
pub fn sandbox_container() -> Option<PathBuf> {
    let id = std::env::var("APP_SANDBOX_CONTAINER_ID").ok().filter(|s| !s.is_empty())?;
    // SAFETY: getpwuid returns a pointer to static storage or null; pw_dir is a C string.
    let real_home = unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if pw.is_null() || (*pw).pw_dir.is_null() {
            return None;
        }
        std::ffi::CStr::from_ptr((*pw).pw_dir).to_string_lossy().into_owned()
    };
    Some(PathBuf::from(real_home).join("Library/Containers").join(id).join("Data"))
}

#[cfg(not(any(target_os = "macos", target_family = "wasm")))]
pub fn sandbox_container() -> Option<PathBuf> {
    None
}

/// The folder for the outline and settings:
/// `~/Library/Application Support/Flowie` (inside the container on the
/// App Store build), `%LOCALAPPDATA%\Flowie` (a database doesn't belong in
/// the roaming profile), or `$XDG_DATA_HOME/flowie`.
#[cfg(not(target_family = "wasm"))]
pub fn data_dir() -> PathBuf {
    if let Some(container) = sandbox_container() {
        return container.join("Library/Application Support/Flowie");
    }
    let dir = match OS {
        Os::Mac => dirs::data_dir().map(|d| d.join("Flowie")),
        Os::Windows => dirs::data_local_dir().map(|d| d.join("Flowie")),
        Os::Linux | Os::Web => dirs::data_dir().map(|d| d.join("flowie")),
    };
    dir.unwrap_or_else(|| PathBuf::from("."))
}

/// This program as another program should start it: the AppImage file when running from one
/// (the folder it runs from is unmounted when it exits), else the running executable.
#[cfg(not(target_family = "wasm"))]
pub fn executable() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    if OS == Os::Linux {
        if let (Some(image), Some(mount)) = (std::env::var_os("APPIMAGE"), std::env::var_os("APPDIR")) {
            let image = PathBuf::from(image);
            // Only our own AppImage: the variables also reach programs an AppImage starts.
            if image.is_absolute() && exe.starts_with(mount) {
                return Ok(image);
            }
        }
    }
    Ok(exe)
}

/// `s` quoted as one argument for the shell a user pastes commands into:
/// POSIX shells on macOS and Linux; PowerShell or cmd on Windows, where
/// double quotes work in both.
#[cfg_attr(target_family = "wasm", allow(dead_code))]
pub fn shell_quote(s: &str) -> String {
    let plain = !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "/\\:._-+=@%,".contains(c));
    if plain {
        return s.to_string();
    }
    match OS {
        Os::Windows => format!("\"{}\"", s.replace('"', "\"\"")),
        Os::Mac | Os::Linux | Os::Web => format!("'{}'", s.replace('\'', r"'\''")),
    }
}

// ------------------------------------------------------------------ keys

/// Modifiers in the order each platform writes them: ⌃⌥⇧⌘ on macOS,
/// Ctrl+Alt+Shift+Win elsewhere. `cmd` stands for the platform key, which
/// GPUI also spells `super`, `win` or `platform`.
const MODIFIERS: [&str; 5] = ["ctrl", "alt", "shift", "cmd", "fn"];

/// A keystroke such as "cmd-shift-up" or "ctrl--" split into its modifiers
/// (in display order, platform key as `cmd`) and its key.
pub fn split_stroke(stroke: &str) -> (Vec<&'static str>, &str) {
    let (mods, key) = match stroke.strip_suffix('-').filter(|m| m.is_empty() || m.ends_with('-')) {
        Some(mods) => (mods, "-"),
        None => stroke.rsplit_once('-').unwrap_or(("", stroke)),
    };
    let given: Vec<&str> = mods
        .split('-')
        .map(|m| match m {
            "super" | "win" | "platform" => "cmd",
            m => m,
        })
        .collect();
    (MODIFIERS.into_iter().filter(|m| given.contains(m)).collect(), key)
}

fn key_os() -> Os {
    #[cfg(target_family = "wasm")]
    {
        web_os()
    }
    #[cfg(not(target_family = "wasm"))]
    OS
}

/// A modifier as prose: "⌥" on macOS, "Alt" elsewhere.
pub fn modifier_name(modifier: &str) -> &'static str {
    modifier_name_on(key_os(), modifier)
}

fn modifier_name_on(os: Os, modifier: &str) -> &'static str {
    match (os, modifier) {
        (Os::Mac, "ctrl") => "⌃",
        (Os::Mac, "alt") => "⌥",
        (Os::Mac, "shift") => "⇧",
        (Os::Mac, "cmd") => "⌘",
        (Os::Mac, _) => "fn",
        (_, "ctrl") => "Ctrl",
        (_, "alt") => "Alt",
        (_, "shift") => "Shift",
        (Os::Windows, "cmd") => "Win",
        (_, "cmd") => "Super",
        _ => "Fn",
    }
}

/// A key as prose: arrows as arrows, named keys in words, the rest uppercased.
pub fn key_name(key: &str) -> String {
    key_name_on(key_os(), key)
}

fn key_name_on(os: Os, key: &str) -> String {
    match key {
        "up" => "↑",
        "down" => "↓",
        "left" => "←",
        "right" => "→",
        "enter" => "Enter",
        "backspace" => "Backspace",
        // macOS calls Backspace "delete"; its forward delete is ⌦.
        "delete" if os == Os::Mac => "⌦",
        "delete" => "Delete",
        "tab" => "Tab",
        "space" => "Space",
        "escape" => "Esc",
        "home" => "Home",
        "end" => "End",
        "pageup" => "PgUp",
        "pagedown" => "PgDn",
        "mouse-back" => t!("settings.shortcuts.mouse_back"),
        "mouse-forward" => t!("settings.shortcuts.mouse_forward"),
        k => return k.to_uppercase(),
    }
    .to_string()
}

/// Keys ("cmd-shift-p", or a sequence "ctrl-k ctrl-c") as prose for hints,
/// toasts and the tutorial: "⇧⌘P" on macOS, "Ctrl+Shift+P" elsewhere.
pub fn key_text(keys: &str) -> String {
    key_text_on(key_os(), keys)
}

fn key_text_on(os: Os, keys: &str) -> String {
    let strokes = keys.split_whitespace().map(|stroke| {
        if stroke.starts_with("mouse-") {
            return key_name_on(os, stroke);
        }
        let (mods, key) = split_stroke(stroke);
        let mut parts: Vec<String> = mods.iter().map(|m| modifier_name_on(os, m).to_string()).collect();
        parts.push(key_name_on(os, key));
        parts.join(if os == Os::Mac { "" } else { "+" })
    });
    strokes.collect::<Vec<_>>().join(" ")
}

/// Adds the standard Window menu before Help and registers it as the app's
/// Windows menu, so macOS fills in its own items (Fill, Center, Move & Resize,
/// Move to another display or iPad, the window list). GPUI only does this for a
/// menu titled exactly "Window", which a localized title isn't. The items use
/// AppKit's own selectors, so they reach the key window through the responder
/// chain. Call after every `cx.set_menus`, which replaces the whole menu bar.
#[cfg(target_os = "macos")]
pub fn install_window_menu() {
    use objc2::{sel, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
    use objc2_foundation::NSString;

    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    let Some(bar) = app.mainMenu() else { return };
    let title = NSString::from_str(t!("menu.window.title"));
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &title);
    let items = [
        Some((t!("menu.window.minimize"), sel!(performMiniaturize:))),
        Some((t!("menu.window.zoom"), sel!(performZoom:))),
        None,
        Some((t!("menu.window.bring_all_to_front"), sel!(arrangeInFront:))),
    ];
    for item in items {
        let item = match item {
            // SAFETY: a plain menu item with a nil target; AppKit sends the action
            // down the responder chain, where NSWindow / NSApplication implement it.
            Some((label, action)) => unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(label),
                    Some(action),
                    &NSString::new(),
                )
            },
            None => NSMenuItem::separatorItem(mtm),
        };
        menu.addItem(&item);
    }
    let entry = NSMenuItem::new(mtm);
    entry.setTitle(&title);
    entry.setSubmenu(Some(&menu));
    // Just before Help, which macOS expects last.
    bar.insertItem_atIndex(&entry, (bar.numberOfItems() - 1).max(0));
    app.setWindowsMenu(Some(&menu));
}

#[cfg(not(target_os = "macos"))]
pub fn install_window_menu() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strokes_split_into_ordered_modifiers_and_key() {
        assert_eq!(split_stroke("shift-cmd-up"), (vec!["shift", "cmd"], "up"));
        assert_eq!(split_stroke("ctrl--"), (vec!["ctrl"], "-"));
        assert_eq!(split_stroke("-"), (vec![], "-"));
        assert_eq!(split_stroke("win-alt-x"), (vec!["alt", "cmd"], "x"));
        assert_eq!(split_stroke("f3"), (vec![], "f3"));
    }

    #[test]
    fn keys_read_as_each_platform_writes_them() {
        assert_eq!(key_text_on(Os::Mac, "cmd-shift-p"), "⇧⌘P");
        assert_eq!(key_text_on(Os::Windows, "ctrl-shift-p"), "Ctrl+Shift+P");
        assert_eq!(key_text_on(Os::Linux, "super-enter"), "Super+Enter");
        assert_eq!(key_text_on(Os::Windows, "alt-left"), "Alt+←");
        assert_eq!(key_text_on(Os::Mac, "cmd-shift-delete"), "⇧⌘⌦");
        assert_eq!(key_text_on(Os::Windows, "ctrl-k ctrl-c"), "Ctrl+K Ctrl+C");
    }

    #[test]
    fn shell_quoting_keeps_plain_paths_and_quotes_the_rest() {
        assert_eq!(shell_quote("/usr/local/bin/flowie"), "/usr/local/bin/flowie");
        let spaced = shell_quote("/Users/a b/flowie");
        assert!(spaced.starts_with(['\'', '"']) && spaced.contains("a b"), "{spaced}");
    }

    #[test]
    fn web_os_follows_user_agent() {
        assert_eq!(web_os_from_ua("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36", "", "Win32"), Os::Mac);
        assert_eq!(web_os_from_ua("Mozilla/5.0 (iPad; CPU OS 17_0 like Mac OS X)", "", ""), Os::Mac);
        assert_eq!(web_os_from_ua("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36", "", "MacIntel"), Os::Windows);
        assert_eq!(web_os_from_ua("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36", "", "MacIntel"), Os::Linux);
        assert_eq!(web_os_from_ua("Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36", "", ""), Os::Linux);
        assert_eq!(web_os_from_ua("", "Windows", "MacIntel"), Os::Windows);
        assert_eq!(web_os_from_ua("", "macOS", ""), Os::Mac);
    }
}
