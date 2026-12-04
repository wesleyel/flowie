//! iOS (`gpui_ios`) platform host implementation.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{AnyElement, App, ClipboardItem, Div, Menu, Stateful, Task, Window};

use crate::i18n::t;
use crate::platform::{
    OpenSpec, Os, PickedFile, PlatformCapabilities, PlatformError, PlatformHost, SaveSpec, SaveTarget, WindowFrameStyle, MONO_FONT,
};

pub struct IosPlatformHost {
    caps: PlatformCapabilities,
}

impl Default for IosPlatformHost {
    fn default() -> Self {
        Self::new()
    }
}

impl IosPlatformHost {
    pub fn new() -> Self {
        let caps = PlatformCapabilities {
            os: Os::Ios,
            shortcut_os: Os::Mac,
            menu_bar_in_window: false,
            supports_icloud: false,
            supports_local_mcp: false,
            supports_reveal_in_file_manager: false,
            supports_system_tray: false,
            supports_close_action_setting: false,
            supports_window_frame: false,
            supports_touch_ui: true,
            mono_font: MONO_FONT,
            os_display_name: "iOS",
            file_manager_name: t!("settings.about.file_manager_other"),
            show_web_header_links: false,
        };
        Self { caps }
    }
}

pub fn create_host() -> Rc<dyn PlatformHost> {
    Rc::new(IosPlatformHost::new())
}

pub fn is_mac_like() -> bool {
    true
}

pub fn key_os() -> Os {
    Os::Mac
}

/// The outline database: `FLOWIE_DB`, or `flowie.sqlite` in the iOS app's Application Support folder.
pub fn data_path() -> PathBuf {
    match std::env::var_os("FLOWIE_DB") {
        Some(p) => PathBuf::from(p),
        None => data_dir().join("flowie.sqlite"),
    }
}

pub fn data_dir() -> PathBuf {
    let base = dirs::data_dir().unwrap_or_else(|| {
        std::env::var_os("HOME").map(PathBuf::from).map(|h| h.join("Library/Application Support")).unwrap_or_else(|| PathBuf::from("."))
    });
    let dir = base.join("Flowie");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn os_version() -> String {
    use objc2_foundation::NSProcessInfo;
    let v = NSProcessInfo::processInfo().operatingSystemVersion();
    if v.patchVersion > 0 {
        format!("iOS {}.{}.{}", v.majorVersion, v.minorVersion, v.patchVersion)
    } else {
        format!("iOS {}.{}", v.majorVersion, v.minorVersion)
    }
}

impl PlatformHost for IosPlatformHost {
    fn capabilities(&self) -> &PlatformCapabilities {
        &self.caps
    }

    fn os_version(&self) -> String {
        os_version()
    }

    fn full_user_name(&self) -> String {
        String::new()
    }

    fn binding_context(&self, _id: &str, default_ctx: Option<&str>) -> Option<std::borrow::Cow<'static, str>> {
        default_ctx.map(|s| std::borrow::Cow::Owned(s.to_string()))
    }

    fn menu_bar_height(&self) -> f32 {
        0.0
    }

    fn content_top(&self, _window: &Window) -> f32 {
        0.0
    }

    fn wrap_window_frame(&self, content: AnyElement, _style: WindowFrameStyle, _window: &mut Window) -> AnyElement {
        content
    }

    fn title_bar_handlers(&self, bar: Stateful<Div>, _window: &Window) -> Stateful<Div> {
        bar
    }

    fn window_buttons(&self, _left: bool, _style: WindowFrameStyle, _window: &Window, _cx: &App) -> Option<AnyElement> {
        None
    }

    fn sync_native_menus(&self, _menus: Vec<Menu>, _cx: &mut App) {}

    fn github_stars_text(&self) -> Option<String> {
        None
    }

    fn pick_files(&self, _spec: OpenSpec, _cx: &mut App) -> Task<Result<Option<Vec<PickedFile>>, PlatformError>> {
        Task::ready(Err(PlatformError {
            message: "File picker is not yet implemented on iOS GPUI".to_string(),
            is_linux_portal_missing: false,
        }))
    }

    fn pick_save_target(&self, _spec: SaveSpec, _cx: &mut App) -> Task<Result<Option<SaveTarget>, PlatformError>> {
        Task::ready(Err(PlatformError {
            message: "Save dialog is not yet implemented on iOS GPUI".to_string(),
            is_linux_portal_missing: false,
        }))
    }

    fn read_clipboard(&self, cx: &mut App) -> Task<Option<ClipboardItem>> {
        Task::ready(cx.read_from_clipboard())
    }

    fn write_clipboard(&self, item: ClipboardItem, cx: &mut App) {
        cx.write_to_clipboard(item);
    }

    fn remember_copied_items(&self, _text: String, _items: Vec<flowie_core::Item>) {}

    fn cached_copied_items(&self, _text: &str) -> Option<Vec<flowie_core::Item>> {
        None
    }

    fn config_path(&self, db: Option<&Path>) -> PathBuf {
        match db.and_then(|p| p.parent()) {
            Some(dir) => dir.join("settings.json"),
            None => data_path().with_file_name("settings.json"),
        }
    }

    fn db_label(&self, db: Option<&Path>, fallback_in_memory: &str) -> String {
        db.map_or_else(|| fallback_in_memory.to_string(), |p| p.display().to_string())
    }

    fn settings_label(&self, path: &Path) -> String {
        path.display().to_string()
    }

    fn open_url(&self, url: &str, cx: &mut App) {
        cx.open_url(url);
    }

    fn reveal_in_file_manager(&self, _path: &Path, _cx: &mut App) {}
}
