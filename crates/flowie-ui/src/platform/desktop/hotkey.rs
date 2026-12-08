//! Cross-platform OS global hotkey driver and floating capture-window focus/display helpers.
//!
//! - **macOS**: Public Carbon HIToolbox (`RegisterEventHotKey` / `InstallEventHandler` on
//!   `GetApplicationEventTarget()`), Mac App Store sandbox & Guideline 2.5.1 compliant without
//!   Accessibility or Input Monitoring TCC prompts.
//! - **Windows**: Dedicated message-only Win32 window (`HWND_MESSAGE`) calling `RegisterHotKey`
//!   with `MOD_NOREPEAT`.
//! - **Linux / FreeBSD**: Pure-Rust `x11rb` + `xkeysym` worker thread on X11 (grabbing all 4
//!   CapsLock/NumLock modifier permutations with XKB detectable auto-repeat), and XDG Desktop Portal
//!   `org.freedesktop.portal.GlobalShortcuts` via `ashpd` on native Wayland sessions (returning
//!   [`HotkeyError::UnsupportedOnWayland`] when the desktop session lacks the portal so Settings
//!   can direct users to bind `flowie --capture`).

use futures::channel::mpsc::UnboundedSender;
use gpui::{App, DisplayId};

use crate::platform::{split_stroke, HotkeyError};

/// Notification emitted when the registered OS global shortcut is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyEvent {
    Triggered,
}

/// Canonical parsed global shortcut (`at least one modifier + single non-mouse key`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedHotkey {
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: String,
}

pub(crate) fn parse_global_stroke(raw: &str) -> Result<ParsedHotkey, HotkeyError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.split_whitespace().count() != 1 || trimmed.starts_with("mouse-") {
        return Err(HotkeyError::InvalidShortcut(trimmed.to_string()));
    }
    let (mods, key) = split_stroke(trimmed);
    if key.is_empty() || mods.contains(&"fn") {
        return Err(HotkeyError::InvalidShortcut(trimmed.to_string()));
    }
    let cmd = mods.contains(&"cmd");
    let ctrl = mods.contains(&"ctrl");
    let alt = mods.contains(&"alt");
    let shift = mods.contains(&"shift");
    if !(cmd || ctrl || alt || shift) {
        return Err(HotkeyError::InvalidShortcut(trimmed.to_string()));
    }
    Ok(ParsedHotkey { cmd, ctrl, alt, shift, key: key.to_ascii_lowercase() })
}

#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
pub(crate) fn xdg_keysym_name(key: &str) -> Option<String> {
    let named = match key {
        "space" => "space",
        "enter" | "return" => "Return",
        "tab" => "Tab",
        "backspace" => "BackSpace",
        "delete" => "Delete",
        "escape" => "Escape",
        "left" => "Left",
        "right" => "Right",
        "up" => "Up",
        "down" => "Down",
        "home" => "Home",
        "end" => "End",
        "pageup" => "Page_Up",
        "pagedown" => "Page_Down",
        "-" => "minus",
        "=" => "equal",
        "[" => "bracketleft",
        "]" => "bracketright",
        "\\" => "backslash",
        ";" => "semicolon",
        "'" => "apostrophe",
        "," => "comma",
        "." => "period",
        "/" => "slash",
        "`" => "grave",
        _ => "",
    };
    if !named.is_empty() {
        return Some(named.to_string());
    }
    if let Some(n) = key.strip_prefix('f').and_then(|r| r.parse::<u8>().ok()).filter(|n| (1..=24).contains(n)) {
        return Some(format!("F{n}"));
    }
    if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() {
        return Some(key.to_ascii_lowercase());
    }
    None
}

/// Format a canonical hotkey into the XDG Shortcuts Specification trigger syntax
/// (`LOGO`/`CTRL`/`ALT`/`SHIFT` + `+` + XKB keysym name, e.g. `CTRL+SHIFT+space`).
#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
pub(crate) fn format_xdg_shortcut_trigger(parsed: &ParsedHotkey) -> Option<String> {
    let keysym = xdg_keysym_name(&parsed.key)?;
    let mut parts: Vec<&'static str> = Vec::with_capacity(5);
    if parsed.cmd {
        parts.push("LOGO");
    }
    if parsed.ctrl {
        parts.push("CTRL");
    }
    if parsed.alt {
        parts.push("ALT");
    }
    if parsed.shift {
        parts.push("SHIFT");
    }
    if parts.is_empty() {
        return None;
    }
    Some(format!("{}+{keysym}", parts.join("+")))
}

/// Whether the current desktop session supports direct OS global hotkey registration.
pub fn is_wayland_session() -> bool {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        let force_x11 = std::env::var_os("FLOWIE_X11").is_some_and(|v| !v.is_empty() && v != "0");
        !force_x11 && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    {
        false
    }
}

/// Running OS global hotkey registration handle. Dropping unregisters any active shortcut
/// and tears down background hooks/threads cleanly.
pub struct GlobalHotkey {
    current: Option<String>,
    inner: imp::HotkeyImpl,
}

impl GlobalHotkey {
    pub fn new(tx: UnboundedSender<HotkeyEvent>) -> Self {
        Self { current: None, inner: imp::HotkeyImpl::new(tx) }
    }

    /// Register `Some(stroke)` (replacing any prior shortcut) or clear with `None`.
    pub fn set_shortcut(&mut self, shortcut: Option<&str>) -> Result<(), HotkeyError> {
        let normalized = shortcut.map(str::trim).filter(|s| !s.is_empty());
        if self.current.as_deref() == normalized {
            return Ok(());
        }
        match normalized {
            None => {
                self.inner.unregister();
                self.current = None;
                Ok(())
            }
            Some(stroke) => {
                let parsed = parse_global_stroke(stroke)?;
                self.inner.unregister();
                self.current = None;
                self.inner.register(&parsed)?;
                self.current = Some(stroke.to_string());
                Ok(())
            }
        }
    }

    pub fn current_shortcut(&self) -> Option<&str> {
        self.current.as_deref()
    }
}

impl Drop for GlobalHotkey {
    fn drop(&mut self) {
        self.inner.unregister();
    }
}

/// Snapshot of which window/application held foreground focus before Quick Capture opened,
/// so dismissing Quick Capture via `Esc` or `Enter` returns focus without disturbing Flowie's
/// open main window.
pub enum CaptureOrigin {
    MainWindow,
    #[cfg(target_os = "macos")]
    ExternalApp(objc2::rc::Retained<objc2_app_kit::NSRunningApplication>),
    #[cfg(windows)]
    ExternalHwnd(isize),
    None,
}

impl CaptureOrigin {
    /// Snapshot the currently active foreground target right before opening Quick Capture.
    pub fn snapshot(main_window_active: bool) -> Self {
        if main_window_active {
            return Self::MainWindow;
        }
        #[cfg(target_os = "macos")]
        {
            let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
            if let Some(front) = workspace.frontmostApplication() {
                let pid: i32 = unsafe { objc2::msg_send![&*front, processIdentifier] };
                if pid != std::process::id() as i32 {
                    return Self::ExternalApp(front);
                }
            }
        }
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
            let hwnd = GetForegroundWindow();
            if !hwnd.is_null() {
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, &mut pid);
                if pid != 0 && pid != std::process::id() {
                    return Self::ExternalHwnd(hwnd as isize);
                }
            }
        }
        Self::None
    }

    /// Yield focus back to an external app if one was active before Quick Capture opened.
    /// Returns `true` when focus should instead be restored to Flowie's own main window.
    pub fn restore_external(self, main_window_visible: bool, cx: &mut App) -> bool {
        match self {
            Self::MainWindow => true,
            #[cfg(target_os = "macos")]
            Self::ExternalApp(prev_app) => {
                #[allow(deprecated)]
                let activated = prev_app.activateWithOptions(objc2_app_kit::NSApplicationActivationOptions::empty());
                if !activated && !main_window_visible {
                    cx.hide();
                }
                false
            }
            #[cfg(windows)]
            Self::ExternalHwnd(raw) => {
                let _ = (main_window_visible, cx);
                unsafe {
                    use windows_sys::Win32::Foundation::HWND;
                    use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindow, SetForegroundWindow};
                    let hwnd = raw as HWND;
                    if IsWindow(hwnd) != 0 {
                        SetForegroundWindow(hwnd);
                    }
                }
                false
            }
            Self::None => {
                let _ = (main_window_visible, cx);
                false
            }
        }
    }
}

/// Find the display currently containing the mouse cursor (falling back to GPUI's active or
/// primary display) so Quick Capture opens on the monitor where the user is working.
pub fn active_display_id(cx: &App) -> Option<DisplayId> {
    #[cfg(target_os = "macos")]
    {
        use objc2::{msg_send, MainThreadMarker};
        use objc2_app_kit::{NSEvent, NSScreen};
        use objc2_foundation::ns_string;

        if let Some(mtm) = MainThreadMarker::new() {
            let loc = NSEvent::mouseLocation();
            let screens = NSScreen::screens(mtm);
            for i in 0..screens.count() {
                let screen = screens.objectAtIndex(i);
                let f = screen.frame();
                if loc.x >= f.origin.x && loc.x <= f.origin.x + f.size.width && loc.y >= f.origin.y && loc.y <= f.origin.y + f.size.height {
                    let num: u32 = unsafe {
                        let desc: *const objc2::runtime::AnyObject = msg_send![&*screen, deviceDescription];
                        if desc.is_null() {
                            0
                        } else {
                            let val: *const objc2::runtime::AnyObject = msg_send![desc, objectForKey: ns_string!("NSScreenNumber")];
                            if val.is_null() {
                                0
                            } else {
                                msg_send![val, unsignedIntValue]
                            }
                        }
                    };
                    if num != 0 {
                        let id = DisplayId::new(u64::from(num));
                        if cx.find_display(id).is_some() {
                            return Some(id);
                        }
                    }
                }
            }
        }
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
        use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

        let mut pt = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut pt) != 0 {
            let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            if !hmon.is_null() {
                let id = DisplayId::new(hmon as usize as u64);
                if cx.find_display(id).is_some() {
                    return Some(id);
                }
            }
        }
    }
    cx.active_display().or_else(|| cx.primary_display()).map(|d| d.id())
}

// --------------------------------------------------------------------------- macOS (Carbon HIToolbox)

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicU32, Ordering};

    use futures::channel::mpsc::UnboundedSender;
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    use super::{HotkeyError, HotkeyEvent, ParsedHotkey};

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EventTypeSpec {
        event_class: u32,
        event_kind: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EventHotKeyID {
        signature: u32,
        id: u32,
    }

    const EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
    const EVENT_HOT_KEY_PRESSED: u32 = 5;
    const EVENT_PARAM_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
    const TYPE_EVENT_HOT_KEY_ID: u32 = u32::from_be_bytes(*b"hkid");
    const FLOWIE_HOTKEY_SIG: u32 = u32::from_be_bytes(*b"FlwC");
    const EVENT_HOT_KEY_EXISTS_ERR: i32 = -9878;

    const CMD_KEY: u32 = 1 << 8;
    const SHIFT_KEY: u32 = 1 << 9;
    const OPTION_KEY: u32 = 1 << 11;
    const CONTROL_KEY: u32 = 1 << 12;

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn GetApplicationEventTarget() -> *mut c_void;
        fn InstallEventHandler(
            in_target: *mut c_void,
            in_handler: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
            in_num_types: usize,
            in_list: *const EventTypeSpec,
            in_user_data: *mut c_void,
            out_ref: *mut *mut c_void,
        ) -> i32;
        fn RemoveEventHandler(in_handler_ref: *mut c_void) -> i32;
        fn RegisterEventHotKey(
            in_hot_key_code: u32,
            in_hot_key_modifiers: u32,
            in_hot_key_id: EventHotKeyID,
            in_target: *mut c_void,
            in_options: u32,
            out_ref: *mut *mut c_void,
        ) -> i32;
        fn UnregisterEventHotKey(in_hot_key_ref: *mut c_void) -> i32;
        fn GetEventParameter(
            in_event: *mut c_void,
            in_name: u32,
            in_desired_type: u32,
            out_actual_type: *mut u32,
            in_buffer_size: usize,
            out_actual_size: *mut usize,
            out_data: *mut c_void,
        ) -> i32;

        fn TISCopyCurrentKeyboardLayoutInputSource() -> *mut AnyObject;
        fn TISGetInputSourceProperty(input_source: *mut AnyObject, property_key: *const c_void) -> *mut AnyObject;
        fn UCKeyTranslate(
            key_layout_ptr: *const c_void,
            virtual_key_code: u16,
            key_action: u16,
            modifier_key_state: u32,
            keyboard_type: u32,
            key_translate_options: u32,
            dead_key_state: *mut u32,
            max_string_length: usize,
            actual_string_length: *mut usize,
            unicode_string: *mut u16,
        ) -> u32;
        fn LMGetKbdType() -> u16;
        static kTISPropertyUnicodeKeyLayoutData: *const c_void;
    }

    struct CallbackState {
        tx: UnboundedSender<HotkeyEvent>,
        active_id: AtomicU32,
    }

    unsafe extern "C" fn hotkey_handler(_next: *mut c_void, event: *mut c_void, user_data: *mut c_void) -> i32 {
        if event.is_null() || user_data.is_null() {
            return -9874; // eventNotHandledErr
        }
        let mut hk_id = EventHotKeyID { signature: 0, id: 0 };
        let status = unsafe {
            GetEventParameter(
                event,
                EVENT_PARAM_DIRECT_OBJECT,
                TYPE_EVENT_HOT_KEY_ID,
                null_mut(),
                std::mem::size_of::<EventHotKeyID>(),
                null_mut(),
                (&raw mut hk_id).cast::<c_void>(),
            )
        };
        if status == 0 && hk_id.signature == FLOWIE_HOTKEY_SIG {
            let state = unsafe { &*(user_data as *const CallbackState) };
            let active = state.active_id.load(Ordering::Relaxed);
            if active != 0 && hk_id.id == active {
                let _ = state.tx.unbounded_send(HotkeyEvent::Triggered);
                return 0;
            }
        }
        -9874
    }

    pub struct HotkeyImpl {
        handler_ref: *mut c_void,
        hotkey_ref: *mut c_void,
        next_id: u32,
        state_ptr: *mut CallbackState,
    }

    impl HotkeyImpl {
        pub fn new(tx: UnboundedSender<HotkeyEvent>) -> Self {
            let state = Box::new(CallbackState { tx, active_id: AtomicU32::new(0) });
            Self { handler_ref: null_mut(), hotkey_ref: null_mut(), next_id: 1, state_ptr: Box::into_raw(state) }
        }

        fn ensure_handler(&mut self) -> Result<(), HotkeyError> {
            if !self.handler_ref.is_null() {
                return Ok(());
            }
            let spec = EventTypeSpec { event_class: EVENT_CLASS_KEYBOARD, event_kind: EVENT_HOT_KEY_PRESSED };
            let mut out_ref: *mut c_void = null_mut();
            let status = unsafe {
                let target = GetApplicationEventTarget();
                if target.is_null() {
                    return Err(HotkeyError::Platform("GetApplicationEventTarget returned null".into()));
                }
                InstallEventHandler(target, hotkey_handler, 1, &raw const spec, self.state_ptr.cast::<c_void>(), &raw mut out_ref)
            };
            if status != 0 || out_ref.is_null() {
                return Err(HotkeyError::Platform(format!("InstallEventHandler failed ({status})")));
            }
            self.handler_ref = out_ref;
            Ok(())
        }

        pub fn register(&mut self, parsed: &ParsedHotkey) -> Result<(), HotkeyError> {
            let keycode = mac_virtual_keycode(&parsed.key).ok_or_else(|| HotkeyError::InvalidShortcut(parsed.key.clone()))?;
            let mut mods = 0u32;
            if parsed.cmd {
                mods |= CMD_KEY;
            }
            if parsed.shift {
                mods |= SHIFT_KEY;
            }
            if parsed.alt {
                mods |= OPTION_KEY;
            }
            if parsed.ctrl {
                mods |= CONTROL_KEY;
            }
            self.ensure_handler()?;
            let id = self.next_id;
            self.next_id = self.next_id.wrapping_add(1).max(1);
            let hk_id = EventHotKeyID { signature: FLOWIE_HOTKEY_SIG, id };
            let mut out_ref: *mut c_void = null_mut();
            let status = unsafe { RegisterEventHotKey(keycode, mods, hk_id, GetApplicationEventTarget(), 0, &raw mut out_ref) };
            if status == EVENT_HOT_KEY_EXISTS_ERR {
                return Err(HotkeyError::AlreadyInUse);
            }
            if status != 0 || out_ref.is_null() {
                return Err(HotkeyError::Platform(format!("RegisterEventHotKey failed ({status})")));
            }
            unsafe {
                (*self.state_ptr).active_id.store(id, Ordering::Relaxed);
            }
            self.hotkey_ref = out_ref;
            Ok(())
        }

        pub fn unregister(&mut self) {
            if !self.state_ptr.is_null() {
                unsafe {
                    (*self.state_ptr).active_id.store(0, Ordering::Relaxed);
                }
            }
            if !self.hotkey_ref.is_null() {
                unsafe {
                    let _ = UnregisterEventHotKey(self.hotkey_ref);
                }
                self.hotkey_ref = null_mut();
            }
        }
    }

    impl Drop for HotkeyImpl {
        fn drop(&mut self) {
            self.unregister();
            if !self.handler_ref.is_null() {
                unsafe {
                    let _ = RemoveEventHandler(self.handler_ref);
                }
                self.handler_ref = null_mut();
            }
            if !self.state_ptr.is_null() {
                unsafe {
                    drop(Box::from_raw(self.state_ptr));
                }
                self.state_ptr = null_mut();
            }
        }
    }

    fn layout_keycode_for_char(target: char) -> Option<u32> {
        const UC_KEY_ACTION_DOWN: u16 = 0;
        const UC_NO_DEAD_KEYS: u32 = 0;

        let target_lower = target.to_ascii_lowercase();
        unsafe {
            let keyboard = TISCopyCurrentKeyboardLayoutInputSource();
            if keyboard.is_null() {
                return None;
            }
            let data = TISGetInputSourceProperty(keyboard, kTISPropertyUnicodeKeyLayoutData);
            if data.is_null() {
                let _: () = msg_send![keyboard, release];
                return None;
            }
            let bytes_ptr: *const c_void = msg_send![data, bytes];
            if bytes_ptr.is_null() {
                let _: () = msg_send![keyboard, release];
                return None;
            }
            let kbd_type = u32::from(LMGetKbdType());
            let mut found = None;
            for code in 0u16..=50u16 {
                let mut dead = 0u32;
                let mut buf = [0u16; 4];
                let mut len = 0usize;
                let status = UCKeyTranslate(
                    bytes_ptr,
                    code,
                    UC_KEY_ACTION_DOWN,
                    0,
                    kbd_type,
                    UC_NO_DEAD_KEYS,
                    &raw mut dead,
                    buf.len(),
                    &raw mut len,
                    buf.as_mut_ptr(),
                );
                if status == 0 && len == 1 {
                    if let Some(ch) = char::from_u32(u32::from(buf[0])) {
                        if ch.to_ascii_lowercase() == target_lower {
                            found = Some(u32::from(code));
                            break;
                        }
                    }
                }
            }
            let _: () = msg_send![keyboard, release];
            found
        }
    }

    fn mac_virtual_keycode(key: &str) -> Option<u32> {
        match key {
            "space" => return Some(0x31),
            "enter" | "return" => return Some(0x24),
            "tab" => return Some(0x30),
            "backspace" => return Some(0x33),
            "delete" => return Some(0x75),
            "escape" => return Some(0x35),
            "left" => return Some(0x7B),
            "right" => return Some(0x7C),
            "down" => return Some(0x7D),
            "up" => return Some(0x7E),
            "home" => return Some(0x73),
            "end" => return Some(0x77),
            "pageup" => return Some(0x74),
            "pagedown" => return Some(0x79),
            "f1" => return Some(0x7A),
            "f2" => return Some(0x78),
            "f3" => return Some(0x63),
            "f4" => return Some(0x76),
            "f5" => return Some(0x60),
            "f6" => return Some(0x61),
            "f7" => return Some(0x62),
            "f8" => return Some(0x64),
            "f9" => return Some(0x65),
            "f10" => return Some(0x6D),
            "f11" => return Some(0x67),
            "f12" => return Some(0x6F),
            "f13" => return Some(0x69),
            "f14" => return Some(0x6B),
            "f15" => return Some(0x71),
            "f16" => return Some(0x6A),
            "f17" => return Some(0x40),
            "f18" => return Some(0x4F),
            "f19" => return Some(0x50),
            "f20" => return Some(0x5A),
            _ => {}
        }
        if key.chars().count() == 1 {
            let ch = key.chars().next()?;
            if let Some(code) = layout_keycode_for_char(ch) {
                return Some(code);
            }
            return ansi_keycode(ch);
        }
        None
    }

    fn ansi_keycode(ch: char) -> Option<u32> {
        Some(match ch.to_ascii_lowercase() {
            'a' => 0x00,
            's' => 0x01,
            'd' => 0x02,
            'f' => 0x03,
            'h' => 0x04,
            'g' => 0x05,
            'z' => 0x06,
            'x' => 0x07,
            'c' => 0x08,
            'v' => 0x09,
            'b' => 0x0B,
            'q' => 0x0C,
            'w' => 0x0D,
            'e' => 0x0E,
            'r' => 0x0F,
            'y' => 0x10,
            't' => 0x11,
            '1' => 0x12,
            '2' => 0x13,
            '3' => 0x14,
            '4' => 0x15,
            '6' => 0x16,
            '5' => 0x17,
            '=' => 0x18,
            '9' => 0x19,
            '7' => 0x1A,
            '-' => 0x1B,
            '8' => 0x1C,
            '0' => 0x1D,
            ']' => 0x1E,
            'o' => 0x1F,
            'u' => 0x20,
            '[' => 0x21,
            'i' => 0x22,
            'p' => 0x23,
            'l' => 0x25,
            'j' => 0x26,
            '\'' => 0x27,
            'k' => 0x28,
            ';' => 0x29,
            '\\' => 0x2A,
            ',' => 0x2B,
            '/' => 0x2C,
            'n' => 0x2D,
            'm' => 0x2E,
            '.' => 0x2F,
            '`' => 0x32,
            _ => return None,
        })
    }
}

// --------------------------------------------------------------------------- Windows (`RegisterHotKey`)

#[cfg(windows)]
mod imp {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use std::sync::{mpsc, Arc, Mutex};
    use std::thread::JoinHandle;

    use futures::channel::mpsc::UnboundedSender;
    use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VK_BACK, VK_DELETE, VK_DOWN, VK_END,
        VK_ESCAPE, VK_F1, VK_HOME, VK_LEFT, VK_NEXT, VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_OEM_COMMA,
        VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, GetWindowLongPtrW, PostMessageW, PostQuitMessage,
        RegisterClassW, SetWindowLongPtrW, TranslateMessage, GWLP_USERDATA, HWND_MESSAGE, MSG, WM_APP, WM_CLOSE, WM_DESTROY, WM_HOTKEY,
        WNDCLASSW,
    };

    use super::{HotkeyError, HotkeyEvent, ParsedHotkey};

    const HOTKEY_ID: i32 = 1;
    const WM_REBIND: u32 = WM_APP + 10;
    const ERROR_HOTKEY_ALREADY_REGISTERED: u32 = 1409;

    struct PendingRebind {
        spec: Option<(u32, u32)>,
        reply: mpsc::SyncSender<Result<(), HotkeyError>>,
    }

    struct WindowState {
        tx: UnboundedSender<HotkeyEvent>,
        pending: Arc<Mutex<Option<PendingRebind>>>,
        registered: bool,
    }

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowState };
        if !ptr.is_null() {
            let state = unsafe { &mut *ptr };
            if msg == WM_HOTKEY && wparam as i32 == HOTKEY_ID {
                let _ = state.tx.unbounded_send(HotkeyEvent::Triggered);
                return 0;
            }
            if msg == WM_REBIND {
                let req = state.pending.lock().ok().and_then(|mut g| g.take());
                if let Some(req) = req {
                    if state.registered {
                        unsafe {
                            let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
                        }
                        state.registered = false;
                    }
                    let res = match req.spec {
                        None => Ok(()),
                        Some((mods, vk)) => {
                            let ok = unsafe { RegisterHotKey(hwnd, HOTKEY_ID, mods | MOD_NOREPEAT, vk) != 0 };
                            if ok {
                                state.registered = true;
                                Ok(())
                            } else {
                                let code = unsafe { GetLastError() };
                                if code == ERROR_HOTKEY_ALREADY_REGISTERED {
                                    Err(HotkeyError::AlreadyInUse)
                                } else {
                                    Err(HotkeyError::Platform(format!("RegisterHotKey error {code}")))
                                }
                            }
                        }
                    };
                    let _ = req.reply.send(res);
                }
                return 0;
            }
            if msg == WM_CLOSE {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return 0;
            }
            if msg == WM_DESTROY {
                if state.registered {
                    unsafe {
                        let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
                    }
                    state.registered = false;
                }
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(ptr));
                    PostQuitMessage(0);
                }
                return 0;
            }
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    pub struct HotkeyImpl {
        hwnd: usize,
        pending: Arc<Mutex<Option<PendingRebind>>>,
        thread: Option<JoinHandle<()>>,
    }

    impl HotkeyImpl {
        pub fn new(tx: UnboundedSender<HotkeyEvent>) -> Self {
            let pending = Arc::new(Mutex::new(None));
            let thread_pending = Arc::clone(&pending);
            let (ready_tx, ready_rx) = mpsc::sync_channel::<usize>(1);
            let thread = std::thread::Builder::new()
                .name("flowie-hotkey".into())
                .spawn(move || unsafe {
                    let class_name = wide("FlowieHotkeyWindow");
                    let hinst = GetModuleHandleW(null());
                    let mut wc: WNDCLASSW = std::mem::zeroed();
                    wc.lpfnWndProc = Some(wnd_proc);
                    wc.hInstance = hinst;
                    wc.lpszClassName = class_name.as_ptr();
                    RegisterClassW(&wc);

                    let hwnd = CreateWindowExW(
                        0,
                        class_name.as_ptr(),
                        class_name.as_ptr(),
                        0,
                        0,
                        0,
                        0,
                        0,
                        HWND_MESSAGE,
                        null_mut(),
                        hinst,
                        null(),
                    );
                    if hwnd.is_null() {
                        let _ = ready_tx.send(0);
                        return;
                    }
                    let state = Box::new(WindowState { tx, pending: thread_pending, registered: false });
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
                    let _ = ready_tx.send(hwnd as usize);

                    let mut msg: MSG = std::mem::zeroed();
                    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                })
                .ok();
            let hwnd = ready_rx.recv().unwrap_or(0);
            Self { hwnd, pending, thread }
        }

        fn send_rebind(&mut self, spec: Option<(u32, u32)>) -> Result<(), HotkeyError> {
            if self.hwnd == 0 {
                return Err(HotkeyError::Platform("hotkey message window unavailable".into()));
            }
            let (reply_tx, reply_rx) = mpsc::sync_channel(1);
            if let Ok(mut slot) = self.pending.lock() {
                *slot = Some(PendingRebind { spec, reply: reply_tx });
            }
            unsafe {
                PostMessageW(self.hwnd as HWND, WM_REBIND, 0, 0);
            }
            reply_rx.recv().map_err(|_| HotkeyError::Platform("hotkey worker stopped".into()))?
        }

        pub fn register(&mut self, parsed: &ParsedHotkey) -> Result<(), HotkeyError> {
            let vk = win_virtual_key(&parsed.key).ok_or_else(|| HotkeyError::InvalidShortcut(parsed.key.clone()))?;
            let mut mods = 0u32;
            if parsed.ctrl {
                mods |= MOD_CONTROL;
            }
            if parsed.alt {
                mods |= MOD_ALT;
            }
            if parsed.shift {
                mods |= MOD_SHIFT;
            }
            if parsed.cmd {
                mods |= MOD_WIN;
            }
            self.send_rebind(Some((mods, u32::from(vk))))
        }

        pub fn unregister(&mut self) {
            if self.hwnd != 0 {
                let _ = self.send_rebind(None);
            }
        }
    }

    impl Drop for HotkeyImpl {
        fn drop(&mut self) {
            if self.hwnd != 0 {
                unsafe {
                    PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0);
                }
                self.hwnd = 0;
            }
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn win_virtual_key(key: &str) -> Option<u16> {
        match key {
            "space" => return Some(VK_SPACE),
            "enter" | "return" => return Some(VK_RETURN),
            "tab" => return Some(VK_TAB),
            "backspace" => return Some(VK_BACK),
            "delete" => return Some(VK_DELETE),
            "escape" => return Some(VK_ESCAPE),
            "left" => return Some(VK_LEFT),
            "up" => return Some(VK_UP),
            "right" => return Some(VK_RIGHT),
            "down" => return Some(VK_DOWN),
            "home" => return Some(VK_HOME),
            "end" => return Some(VK_END),
            "pageup" => return Some(VK_PRIOR),
            "pagedown" => return Some(VK_NEXT),
            ";" => return Some(VK_OEM_1),
            "=" => return Some(VK_OEM_PLUS),
            "," => return Some(VK_OEM_COMMA),
            "-" => return Some(VK_OEM_MINUS),
            "." => return Some(VK_OEM_PERIOD),
            "/" => return Some(VK_OEM_2),
            "`" => return Some(VK_OEM_3),
            "[" => return Some(VK_OEM_4),
            "\\" => return Some(VK_OEM_5),
            "]" => return Some(VK_OEM_6),
            "'" => return Some(VK_OEM_7),
            _ => {}
        }
        if let Some(rest) = key.strip_prefix('f') {
            if let Ok(n) = rest.parse::<u16>() {
                if (1..=24).contains(&n) {
                    return Some(VK_F1 + (n - 1));
                }
            }
        }
        if key.len() == 1 {
            let b = key.as_bytes()[0];
            if b.is_ascii_lowercase() {
                return Some(u16::from(b.to_ascii_uppercase()));
            }
            if b.is_ascii_digit() {
                return Some(u16::from(b));
            }
        }
        None
    }
}

// --------------------------------------------------------------------------- Linux / FreeBSD (x11rb + ashpd Wayland portal)

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod imp {
    use std::ffi::{c_int, c_void};
    use std::future::Future;
    use std::os::fd::AsRawFd;
    use std::pin::Pin;
    use std::sync::{mpsc, Arc, Mutex};
    use std::task::Poll;
    use std::thread::JoinHandle;

    use ashpd::desktop::global_shortcuts::{Activated, BindShortcutsOptions, GlobalShortcuts, NewShortcut};
    use ashpd::desktop::{CreateSessionOptions, Session};
    use futures::channel::mpsc::{self as async_mpsc, UnboundedSender};
    use futures::Stream;
    use x11rb::connection::Connection;
    use x11rb::errors::ReplyError;
    use x11rb::protocol::xproto::{ConnectionExt as _, GrabMode, KeyButMask, Keycode, ModMask, Window};
    use x11rb::protocol::{xkb, ErrorKind, Event};
    use x11rb::rust_connection::RustConnection;
    use xkeysym::RawKeysym;

    use crate::i18n::t;

    use super::{format_xdg_shortcut_trigger, is_wayland_session, HotkeyError, HotkeyEvent, ParsedHotkey};

    const QUICK_CAPTURE_SHORTCUT_ID: &str = "quick_capture";

    enum Backend {
        None,
        Wayland(WaylandWorker),
        X11(X11Worker),
    }

    pub struct HotkeyImpl {
        tx: UnboundedSender<HotkeyEvent>,
        backend: Backend,
    }

    impl HotkeyImpl {
        pub fn new(tx: UnboundedSender<HotkeyEvent>) -> Self {
            Self { tx, backend: Backend::None }
        }

        pub fn register(&mut self, parsed: &ParsedHotkey) -> Result<(), HotkeyError> {
            if is_wayland_session() {
                if !matches!(self.backend, Backend::Wayland(_)) {
                    self.backend = Backend::Wayland(WaylandWorker::new(self.tx.clone()));
                }
                if let Backend::Wayland(ref mut worker) = self.backend {
                    worker.register(parsed)
                } else {
                    Err(HotkeyError::UnsupportedOnWayland)
                }
            } else {
                if !matches!(self.backend, Backend::X11(_)) {
                    self.backend = Backend::X11(X11Worker::new(self.tx.clone()));
                }
                if let Backend::X11(ref mut worker) = self.backend {
                    worker.register(parsed)
                } else {
                    Err(HotkeyError::UnsupportedPlatform)
                }
            }
        }

        pub fn unregister(&mut self) {
            match self.backend {
                Backend::None => {}
                Backend::Wayland(ref mut worker) => worker.unregister(),
                Backend::X11(ref mut worker) => worker.unregister(),
            }
        }
    }

    // --- X11 backend (`x11rb` + `xkeysym`) ----------------------------------------------------

    enum X11Cmd {
        Register(ParsedHotkey, mpsc::SyncSender<Result<(), HotkeyError>>),
        Unregister(mpsc::SyncSender<()>),
        Quit,
    }

    struct X11Worker {
        tx: UnboundedSender<HotkeyEvent>,
        cmd_queue: Arc<Mutex<Vec<X11Cmd>>>,
        wake_w: c_int,
        thread: Option<JoinHandle<()>>,
    }

    impl X11Worker {
        fn new(tx: UnboundedSender<HotkeyEvent>) -> Self {
            Self { tx, cmd_queue: Arc::new(Mutex::new(Vec::new())), wake_w: -1, thread: None }
        }

        fn cleanup_finished_worker(&mut self) {
            if self.thread.as_ref().is_some_and(JoinHandle::is_finished) {
                if let Some(h) = self.thread.take() {
                    let _ = h.join();
                }
                if self.wake_w >= 0 {
                    unsafe {
                        libc::close(self.wake_w);
                    }
                    self.wake_w = -1;
                }
            }
        }

        fn ensure_worker(&mut self) -> Result<(), HotkeyError> {
            self.cleanup_finished_worker();
            if self.thread.is_some() {
                return Ok(());
            }
            let mut fds: [c_int; 2] = [0; 2];
            if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
                return Err(HotkeyError::Platform("pipe() failed".into()));
            }
            let (wake_r, wake_w) = (fds[0], fds[1]);
            let queue = Arc::clone(&self.cmd_queue);
            let tx = self.tx.clone();
            let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), HotkeyError>>(1);
            let handle = std::thread::Builder::new()
                .name("flowie-hotkey-x11".into())
                .spawn(move || {
                    let (conn, screen_num) = match RustConnection::connect(None) {
                        Ok(pair) => pair,
                        Err(e) => {
                            unsafe {
                                libc::close(wake_r);
                            }
                            let _ = ready_tx.send(Err(HotkeyError::Platform(format!("X11 connect failed: {e}"))));
                            return;
                        }
                    };
                    let Some(screen) = conn.setup().roots.get(screen_num) else {
                        unsafe {
                            libc::close(wake_r);
                        }
                        let _ = ready_tx.send(Err(HotkeyError::Platform("X11 screen not found".into())));
                        return;
                    };
                    let root = screen.root;

                    // Enable detectable auto-repeat so key-hold only fires KeyPress (no synthetic KeyRelease).
                    let _ = enable_detectable_autorepeat(&conn);

                    let xfd = conn.stream().as_raw_fd();
                    let _ = ready_tx.send(Ok(()));

                    run_x11_event_loop(conn, root, xfd, wake_r, queue, tx);

                    unsafe {
                        libc::close(wake_r);
                    }
                })
                .map_err(|e| {
                    unsafe {
                        libc::close(wake_r);
                        libc::close(wake_w);
                    }
                    HotkeyError::Platform(e.to_string())
                })?;

            match ready_rx.recv() {
                Ok(Ok(())) => {
                    self.wake_w = wake_w;
                    self.thread = Some(handle);
                    Ok(())
                }
                Ok(Err(e)) => {
                    unsafe {
                        libc::close(wake_w);
                    }
                    let _ = handle.join();
                    Err(e)
                }
                Err(_) => {
                    unsafe {
                        libc::close(wake_w);
                    }
                    let _ = handle.join();
                    Err(HotkeyError::Platform("X11 worker failed to start".into()))
                }
            }
        }

        fn push_cmd(&self, cmd: X11Cmd) {
            if let Ok(mut q) = self.cmd_queue.lock() {
                q.push(cmd);
            }
            if self.wake_w >= 0 {
                let byte = [1u8];
                unsafe {
                    let _ = libc::write(self.wake_w, byte.as_ptr().cast::<c_void>(), 1);
                }
            }
        }

        fn register(&mut self, parsed: &ParsedHotkey) -> Result<(), HotkeyError> {
            self.ensure_worker()?;
            let (tx, rx) = mpsc::sync_channel(1);
            self.push_cmd(X11Cmd::Register(parsed.clone(), tx));
            rx.recv().map_err(|_| HotkeyError::Platform("X11 hotkey worker disconnected".into()))?
        }

        fn unregister(&mut self) {
            self.cleanup_finished_worker();
            if self.thread.is_some() {
                let (tx, rx) = mpsc::sync_channel(1);
                self.push_cmd(X11Cmd::Unregister(tx));
                let _ = rx.recv();
            }
        }
    }

    impl Drop for X11Worker {
        fn drop(&mut self) {
            if self.thread.is_some() {
                self.push_cmd(X11Cmd::Quit);
                if let Some(h) = self.thread.take() {
                    let _ = h.join();
                }
            }
            if self.wake_w >= 0 {
                unsafe {
                    libc::close(self.wake_w);
                }
                self.wake_w = -1;
            }
        }
    }

    fn enable_detectable_autorepeat(conn: &RustConnection) -> Option<()> {
        xkb::ConnectionExt::xkb_use_extension(conn, 1, 0).ok()?.reply().ok()?;
        xkb::ConnectionExt::xkb_per_client_flags(
            conn,
            xkb::ID::USE_CORE_KBD.into(),
            xkb::PerClientFlag::DETECTABLE_AUTO_REPEAT,
            xkb::PerClientFlag::DETECTABLE_AUTO_REPEAT,
            Default::default(),
            Default::default(),
            Default::default(),
        )
        .ok()?
        .reply()
        .ok()?;
        Some(())
    }

    fn run_x11_event_loop(
        conn: RustConnection,
        root: Window,
        xfd: c_int,
        wake_r: c_int,
        queue: Arc<Mutex<Vec<X11Cmd>>>,
        tx: UnboundedSender<HotkeyEvent>,
    ) {
        let lock_perms = [ModMask::default(), ModMask::LOCK, ModMask::M2, ModMask::LOCK | ModMask::M2];
        let mut active: Option<(Keycode, ModMask, bool)> = None;
        let relevant_mods = KeyButMask::SHIFT | KeyButMask::CONTROL | KeyButMask::MOD1 | KeyButMask::MOD4;

        let ungrab = |active: &mut Option<(Keycode, ModMask, bool)>| {
            if let Some((kc, mods, _)) = active.take() {
                ungrab_all(&conn, root, kc, mods, &lock_perms);
            }
        };

        loop {
            let cmds: Vec<X11Cmd> = queue.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
            let mut quit = false;
            for cmd in cmds {
                match cmd {
                    X11Cmd::Unregister(reply) => {
                        ungrab(&mut active);
                        let _ = reply.send(());
                    }
                    X11Cmd::Register(parsed, reply) => {
                        ungrab(&mut active);
                        let res = grab_x11_shortcut(&conn, root, &lock_perms, &parsed).map(|(kc, mods)| {
                            active = Some((kc, mods, false));
                        });
                        let _ = reply.send(res);
                    }
                    X11Cmd::Quit => {
                        quit = true;
                    }
                }
            }
            if quit {
                ungrab(&mut active);
                break;
            }

            let mut disconnected = false;
            loop {
                match conn.poll_for_event() {
                    Ok(Some(Event::KeyPress(ev))) => {
                        let Some((kc, mods, ref mut pressed)) = active else { continue };
                        let ev_mods = ModMask::from((ev.state & relevant_mods).bits());
                        if ev.detail == kc && ev_mods == mods && !*pressed {
                            *pressed = true;
                            let _ = tx.unbounded_send(HotkeyEvent::Triggered);
                        }
                    }
                    Ok(Some(Event::KeyRelease(ev))) => {
                        let Some((kc, _, ref mut pressed)) = active else { continue };
                        if ev.detail == kc {
                            *pressed = false;
                        }
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => break,
                    Err(_) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if disconnected {
                ungrab(&mut active);
                break;
            }

            let mut pfds =
                [libc::pollfd { fd: xfd, events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: wake_r, events: libc::POLLIN, revents: 0 }];
            let rc = unsafe { libc::poll(pfds.as_mut_ptr(), 2, -1) };
            if rc < 0 {
                if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                ungrab(&mut active);
                break;
            }
            if (pfds[1].revents & libc::POLLIN) != 0 {
                let mut drain = [0u8; 256];
                let _ = unsafe { libc::read(wake_r, drain.as_mut_ptr().cast::<c_void>(), drain.len()) };
            }
        }
    }

    fn ungrab_all(conn: &RustConnection, root: Window, kc: Keycode, mods: ModMask, lock_perms: &[ModMask; 4]) {
        for &extra in lock_perms {
            if let Ok(cookie) = conn.ungrab_key(kc, root, mods | extra) {
                cookie.ignore_error();
            }
        }
        let _ = conn.flush();
    }

    fn grab_x11_shortcut(
        conn: &RustConnection,
        root: Window,
        lock_perms: &[ModMask; 4],
        parsed: &ParsedHotkey,
    ) -> Result<(Keycode, ModMask), HotkeyError> {
        let (primary, alt) = x11_keysyms(&parsed.key).ok_or_else(|| HotkeyError::InvalidShortcut(parsed.key.clone()))?;
        let keycode = resolve_keycode(conn, primary, alt)?.ok_or_else(|| HotkeyError::InvalidShortcut(parsed.key.clone()))?;

        let mut mods = ModMask::default();
        if parsed.shift {
            mods |= ModMask::SHIFT;
        }
        if parsed.ctrl {
            mods |= ModMask::CONTROL;
        }
        if parsed.alt {
            mods |= ModMask::M1;
        }
        if parsed.cmd {
            mods |= ModMask::M4;
        }

        for &extra in lock_perms {
            let cookie = conn
                .grab_key(false, root, mods | extra, keycode, GrabMode::ASYNC, GrabMode::ASYNC)
                .map_err(|e| HotkeyError::Platform(e.to_string()))?;
            if let Err(err) = cookie.check() {
                ungrab_all(conn, root, keycode, mods, lock_perms);
                return match err {
                    ReplyError::X11Error(xerr) if xerr.error_kind == ErrorKind::Access => Err(HotkeyError::AlreadyInUse),
                    other => Err(HotkeyError::Platform(other.to_string())),
                };
            }
        }
        Ok((keycode, mods))
    }

    fn resolve_keycode(conn: &RustConnection, primary: RawKeysym, alt: Option<RawKeysym>) -> Result<Option<Keycode>, HotkeyError> {
        let setup = conn.setup();
        let min_kc = setup.min_keycode;
        let max_kc = setup.max_keycode;
        if max_kc < min_kc {
            return Ok(None);
        }
        let count = (max_kc - min_kc).saturating_add(1);
        let mapping = conn
            .get_keyboard_mapping(min_kc, count)
            .map_err(|e| HotkeyError::Platform(e.to_string()))?
            .reply()
            .map_err(|e| HotkeyError::Platform(e.to_string()))?;
        let per_kc = usize::from(mapping.keysyms_per_keycode);
        if per_kc == 0 {
            return Ok(None);
        }
        for (idx, chunk) in mapping.keysyms.chunks(per_kc).enumerate() {
            if chunk.contains(&primary) || alt.is_some_and(|upper| chunk.contains(&upper)) {
                return Ok(u8::try_from(idx).ok().and_then(|off| min_kc.checked_add(off)));
            }
        }
        Ok(None)
    }

    fn x11_keysyms(key: &str) -> Option<(RawKeysym, Option<RawKeysym>)> {
        use xkeysym::key;
        const F_KEYS: [RawKeysym; 24] = [
            key::F1,
            key::F2,
            key::F3,
            key::F4,
            key::F5,
            key::F6,
            key::F7,
            key::F8,
            key::F9,
            key::F10,
            key::F11,
            key::F12,
            key::F13,
            key::F14,
            key::F15,
            key::F16,
            key::F17,
            key::F18,
            key::F19,
            key::F20,
            key::F21,
            key::F22,
            key::F23,
            key::F24,
        ];
        let named = match key {
            "space" => Some(key::space),
            "enter" | "return" => Some(key::Return),
            "tab" => Some(key::Tab),
            "backspace" => Some(key::BackSpace),
            "delete" => Some(key::Delete),
            "escape" => Some(key::Escape),
            "left" => Some(key::Left),
            "right" => Some(key::Right),
            "up" => Some(key::Up),
            "down" => Some(key::Down),
            "home" => Some(key::Home),
            "end" => Some(key::End),
            "pageup" => Some(key::Page_Up),
            "pagedown" => Some(key::Page_Down),
            "-" => Some(key::minus),
            "=" => Some(key::equal),
            "[" => Some(key::bracketleft),
            "]" => Some(key::bracketright),
            "\\" => Some(key::backslash),
            ";" => Some(key::semicolon),
            "'" => Some(key::apostrophe),
            "," => Some(key::comma),
            "." => Some(key::period),
            "/" => Some(key::slash),
            "`" => Some(key::grave),
            _ => None,
        };
        if let Some(ks) = named {
            return Some((ks, None));
        }
        if let Some(n) = key.strip_prefix('f').and_then(|r| r.parse::<usize>().ok()).filter(|n| (1..=24).contains(n)) {
            return Some((F_KEYS[n - 1], None));
        }
        if key.len() == 1 {
            let b = key.as_bytes()[0];
            if b.is_ascii_lowercase() {
                return Some((RawKeysym::from(b), Some(RawKeysym::from(b.to_ascii_uppercase()))));
            }
            if b.is_ascii_digit() {
                return Some((RawKeysym::from(b), None));
            }
        }
        None
    }

    // --- Wayland backend (`ashpd` `org.freedesktop.portal.GlobalShortcuts`) -------------------

    enum WaylandCmd {
        Register { trigger: String, description: String, reply: mpsc::SyncSender<Result<(), HotkeyError>> },
        Unregister { reply: mpsc::SyncSender<()> },
        Quit,
    }

    struct WaylandWorker {
        tx: UnboundedSender<HotkeyEvent>,
        cmd_tx: Option<async_mpsc::UnboundedSender<WaylandCmd>>,
        thread: Option<JoinHandle<()>>,
    }

    impl WaylandWorker {
        fn new(tx: UnboundedSender<HotkeyEvent>) -> Self {
            Self { tx, cmd_tx: None, thread: None }
        }

        fn ensure_worker(&mut self) -> Result<&async_mpsc::UnboundedSender<WaylandCmd>, HotkeyError> {
            if self.thread.as_ref().is_some_and(JoinHandle::is_finished) {
                self.cmd_tx = None;
                if let Some(h) = self.thread.take() {
                    let _ = h.join();
                }
            }
            if self.cmd_tx.is_none() {
                let (cmd_tx, cmd_rx) = async_mpsc::unbounded();
                let event_tx = self.tx.clone();
                let handle = std::thread::Builder::new()
                    .name("flowie-hotkey-wayland".into())
                    .spawn(move || {
                        futures::executor::block_on(run_wayland_loop(cmd_rx, event_tx));
                    })
                    .map_err(|e| HotkeyError::Platform(e.to_string()))?;
                self.cmd_tx = Some(cmd_tx);
                self.thread = Some(handle);
            }
            self.cmd_tx.as_ref().ok_or(HotkeyError::UnsupportedOnWayland)
        }

        fn register(&mut self, parsed: &ParsedHotkey) -> Result<(), HotkeyError> {
            let trigger = format_xdg_shortcut_trigger(parsed).ok_or_else(|| HotkeyError::InvalidShortcut(parsed.key.clone()))?;
            let description = t!("settings.shortcuts.global_quick_capture").to_string();
            let cmd_tx = self.ensure_worker()?;
            let (reply_tx, reply_rx) = mpsc::sync_channel(1);
            cmd_tx
                .unbounded_send(WaylandCmd::Register { trigger, description, reply: reply_tx })
                .map_err(|_| HotkeyError::UnsupportedOnWayland)?;
            reply_rx.recv().map_err(|_| HotkeyError::UnsupportedOnWayland)?
        }

        fn unregister(&mut self) {
            if self.thread.as_ref().is_some_and(JoinHandle::is_finished) {
                self.cmd_tx = None;
                if let Some(h) = self.thread.take() {
                    let _ = h.join();
                }
                return;
            }
            if let Some(cmd_tx) = self.cmd_tx.as_ref() {
                let (reply_tx, reply_rx) = mpsc::sync_channel(1);
                if cmd_tx.unbounded_send(WaylandCmd::Unregister { reply: reply_tx }).is_ok() {
                    let _ = reply_rx.recv();
                }
            }
        }
    }

    impl Drop for WaylandWorker {
        fn drop(&mut self) {
            if let Some(cmd_tx) = self.cmd_tx.take() {
                let _ = cmd_tx.unbounded_send(WaylandCmd::Quit);
            }
            if let Some(h) = self.thread.take() {
                let _ = h.join();
            }
        }
    }

    enum WaylandLoopEvent {
        Cmd(Option<WaylandCmd>),
        BindDone(bool),
        Activated(Option<Activated>),
    }

    async fn run_wayland_loop(mut cmd_rx: async_mpsc::UnboundedReceiver<WaylandCmd>, event_tx: UnboundedSender<HotkeyEvent>) {
        let mut portal: Option<(Arc<GlobalShortcuts>, Pin<Box<dyn Stream<Item = Activated>>>)> = None;
        let mut current_session: Option<Arc<Session<GlobalShortcuts>>> = None;
        let mut pending_bind: Option<Pin<Box<dyn Future<Output = bool>>>> = None;

        loop {
            let ev = futures::future::poll_fn(|cx| {
                if let Poll::Ready(cmd) = Pin::new(&mut cmd_rx).poll_next(cx) {
                    return Poll::Ready(WaylandLoopEvent::Cmd(cmd));
                }
                if let Some(Poll::Ready(ok)) = pending_bind.as_mut().map(|f| f.as_mut().poll(cx)) {
                    return Poll::Ready(WaylandLoopEvent::BindDone(ok));
                }
                if let Some(Poll::Ready(act)) = portal.as_mut().map(|(_, s)| s.as_mut().poll_next(cx)) {
                    return Poll::Ready(WaylandLoopEvent::Activated(act));
                }
                Poll::Pending
            })
            .await;

            match ev {
                WaylandLoopEvent::Cmd(Some(WaylandCmd::Register { trigger, description, reply })) => {
                    pending_bind = None;
                    if let Some(prev) = current_session.take() {
                        let _ = prev.close().await;
                    }
                    if portal.is_none() {
                        let Ok(proxy) = GlobalShortcuts::new().await else {
                            let _ = reply.send(Err(HotkeyError::UnsupportedOnWayland));
                            continue;
                        };
                        let Ok(stream) = proxy.receive_activated().await else {
                            let _ = reply.send(Err(HotkeyError::UnsupportedOnWayland));
                            continue;
                        };
                        portal = Some((Arc::new(proxy), Box::pin(stream)));
                    }
                    let Some((ref proxy, _)) = portal else {
                        let _ = reply.send(Err(HotkeyError::UnsupportedOnWayland));
                        continue;
                    };
                    let Ok(session) = proxy.create_session(CreateSessionOptions::default()).await else {
                        // Drop cached proxy if session creation fails (e.g. xdg-desktop-portal absent).
                        portal = None;
                        let _ = reply.send(Err(HotkeyError::UnsupportedOnWayland));
                        continue;
                    };
                    let session = Arc::new(session);
                    current_session = Some(Arc::clone(&session));
                    // Return immediately so portal confirmation dialogs never block Flowie startup or Settings UI.
                    let _ = reply.send(Ok(()));

                    let proxy_bg = Arc::clone(proxy);
                    pending_bind = Some(Box::pin(async move {
                        let shortcut = NewShortcut::new(QUICK_CAPTURE_SHORTCUT_ID, description).preferred_trigger(Some(trigger.as_str()));
                        match proxy_bg.bind_shortcuts(&session, &[shortcut], None, BindShortcutsOptions::default()).await {
                            Ok(req) => req.response().is_ok(),
                            Err(_) => false,
                        }
                    }));
                }
                WaylandLoopEvent::Cmd(Some(WaylandCmd::Unregister { reply })) => {
                    pending_bind = None;
                    if let Some(prev) = current_session.take() {
                        let _ = prev.close().await;
                    }
                    let _ = reply.send(());
                }
                WaylandLoopEvent::Cmd(Some(WaylandCmd::Quit)) | WaylandLoopEvent::Cmd(None) => {
                    drop(pending_bind.take());
                    if let Some(prev) = current_session.take() {
                        let _ = prev.close().await;
                    }
                    break;
                }
                WaylandLoopEvent::BindDone(true) => {
                    pending_bind = None;
                }
                WaylandLoopEvent::BindDone(false) => {
                    pending_bind = None;
                    if let Some(prev) = current_session.take() {
                        let _ = prev.close().await;
                    }
                }
                WaylandLoopEvent::Activated(Some(act)) => {
                    if current_session.is_some() && act.shortcut_id() == QUICK_CAPTURE_SHORTCUT_ID {
                        let _ = event_tx.unbounded_send(HotkeyEvent::Triggered);
                    }
                }
                WaylandLoopEvent::Activated(None) => {
                    pending_bind = None;
                    portal = None;
                    if let Some(prev) = current_session.take() {
                        let _ = prev.close().await;
                    }
                }
            }
        }
    }
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux", target_os = "freebsd")))]
mod imp {
    use futures::channel::mpsc::UnboundedSender;

    use super::{HotkeyError, HotkeyEvent, ParsedHotkey};

    pub struct HotkeyImpl;

    impl HotkeyImpl {
        pub fn new(_tx: UnboundedSender<HotkeyEvent>) -> Self {
            Self
        }

        pub fn register(&mut self, _parsed: &ParsedHotkey) -> Result<(), HotkeyError> {
            Err(HotkeyError::UnsupportedPlatform)
        }

        pub fn unregister(&mut self) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_stroke_parser_accepts_single_modified_keys_and_rejects_invalid_chords() {
        assert_eq!(
            parse_global_stroke("cmd-shift-space").unwrap(),
            ParsedHotkey { cmd: true, ctrl: false, alt: false, shift: true, key: "space".into() }
        );
        assert_eq!(
            parse_global_stroke("ctrl-alt-n").unwrap(),
            ParsedHotkey { cmd: false, ctrl: true, alt: true, shift: false, key: "n".into() }
        );
        assert_eq!(
            parse_global_stroke("ctrl--").unwrap(),
            ParsedHotkey { cmd: false, ctrl: true, alt: false, shift: false, key: "-".into() }
        );
        assert_eq!(
            parse_global_stroke("win-f12").unwrap(),
            ParsedHotkey { cmd: true, ctrl: false, alt: false, shift: false, key: "f12".into() }
        );

        assert!(matches!(parse_global_stroke(""), Err(HotkeyError::InvalidShortcut(_))));
        assert!(matches!(parse_global_stroke("space"), Err(HotkeyError::InvalidShortcut(_))));
        assert!(matches!(parse_global_stroke("cmd-k cmd-c"), Err(HotkeyError::InvalidShortcut(_))));
        assert!(matches!(parse_global_stroke("mouse-back"), Err(HotkeyError::InvalidShortcut(_))));
    }

    #[test]
    fn xdg_shortcut_trigger_formats_modifiers_and_keysyms() {
        assert_eq!(format_xdg_shortcut_trigger(&parse_global_stroke("ctrl-shift-space").unwrap()).as_deref(), Some("CTRL+SHIFT+space"));
        assert_eq!(format_xdg_shortcut_trigger(&parse_global_stroke("cmd-alt-n").unwrap()).as_deref(), Some("LOGO+ALT+n"));
        assert_eq!(format_xdg_shortcut_trigger(&parse_global_stroke("ctrl-enter").unwrap()).as_deref(), Some("CTRL+Return"));
        assert_eq!(format_xdg_shortcut_trigger(&parse_global_stroke("alt-backspace").unwrap()).as_deref(), Some("ALT+BackSpace"));
        assert_eq!(format_xdg_shortcut_trigger(&parse_global_stroke("ctrl-pageup").unwrap()).as_deref(), Some("CTRL+Page_Up"));
        assert_eq!(format_xdg_shortcut_trigger(&parse_global_stroke("win-f12").unwrap()).as_deref(), Some("LOGO+F12"));
        assert_eq!(format_xdg_shortcut_trigger(&parse_global_stroke("ctrl--").unwrap()).as_deref(), Some("CTRL+minus"));
        assert_eq!(
            format_xdg_shortcut_trigger(&ParsedHotkey { cmd: false, ctrl: true, alt: false, shift: false, key: "capslock".into() }),
            None
        );
    }
}
