//! Browser input compatibility wrapper over official `gpui` / `gpui_platform_web` 0.3.0.
//!
//! Bridges five browser input behaviors at the host `Platform` / `PlatformWindow` seam without
//! forking or patching upstream GPUI crates:
//! 1. Intercepts IME `keyCode == 229` (`VK_PROCESSKEY`) and composing `keydown`/`keyup` before
//!    `gpui_platform_web` can insert duplicate leading Latin letters or trigger structural
//!    shortcuts (e.g. `Enter` splitting a bullet mid-composition), and commits single-step
//!    `compositionstart` -> `compositionend` inputs that emit no `compositionupdate`.
//! 2. Implements `PlatformWindow::update_ime_position` and coalesced `ime_candidate_bounds()`
//!    syncs so the hidden `<textarea>` tracks the active caret / composition rect instead of
//!    staying at `(0, 0)`.
//! 3. Applies whole-scalar, selection-bounded UTF-16 diffing on DOM `beforeinput`/`input`
//!    events while letting `gpui_platform_web` adopt the post-edit `<textarea>` state via a
//!    no-op input handler during target dispatch.
//! 4. Reconciles the hidden `<textarea>` mirror after `ClipboardEvent("paste")` (whose
//!    `preventDefault()` otherwise leaves `<textarea>` stale when no `keydown` follows).
//! 5. Rewrites macOS `Option` keystrokes (`⌥R` -> `®`, `⌥1` -> `¡`) to their physical
//!    `Digit*` / `Key*` base key for shortcut matching while preserving `Shift` on letters.

use std::cell::{Cell, RefCell};
use std::ffi::{c_void, OsString};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;

use futures::channel::oneshot;
use gpui::{
    A11yCallbacks, Action, ActivationPolicy, ActivityGuard, AnyWindowHandle, App, AppLifecyclePhase, AsyncWindowContext,
    BackgroundExecutor, Bounds, Capslock, ClipboardItem, ClipboardReadError, Corners, CursorStyle, Decorations, DispatchEventResult,
    ExternalDragPayload, ForegroundExecutor, GpuSpecs, GraphicalEnvironment, InputHandler, KeyDownEvent, KeybindingKeystroke, Keymap, Menu,
    MenuItem, Modifiers, OwnedMenu, PathPromptOptions, Pixels, Platform, PlatformAtlas, PlatformDisplay, PlatformGestures, PlatformInfo,
    PlatformInput, PlatformInputHandler, PlatformKeyboardLayout, PlatformKeyboardMapper, PlatformTextSystem, PlatformWindow, Point,
    PowerMode, PromptButton, PromptLevel, RequestFrameOptions, ResizeEdge, Result, Scene, ScreenCaptureSource, Size, SystemNotification,
    SystemNotificationResponse, SystemWindowTab, Task, TextInputConfiguration, TextInputStateChange, ThermalState, UTF16Selection, Window,
    WindowAppearance, WindowBackgroundAppearance, WindowBounds, WindowButtonLayout, WindowControlArea, WindowControls, WindowDecorations,
    WindowInsets, WindowParams, WindowVisibility, WindowingRequest,
};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::platform::web_input_edit::{
    diff as diff_input_edit, dom_key_to_gpui_key, is_modifier_only_key, normalize_keystroke_modifiers, option_base_key,
};

/// Handle returned by [`wrap_platform`] so the host can bind the window's [`AsyncWindowContext`]
/// once `cx.open_window` creates the `Window`.
#[derive(Clone)]
pub struct WebInputCompatHandle {
    async_window_cx: Rc<RefCell<Option<AsyncWindowContext>>>,
}

impl WebInputCompatHandle {
    pub fn bind_window(&self, cx: AsyncWindowContext) {
        *self.async_window_cx.borrow_mut() = Some(cx);
    }
}

pub fn wrap_platform<P: Platform>(inner: P) -> (Rc<dyn Platform>, WebInputCompatHandle) {
    let async_window_cx = Rc::new(RefCell::new(None));
    let handle = WebInputCompatHandle { async_window_cx: Rc::clone(&async_window_cx) };
    let platform = Rc::new(CompatWebPlatform { inner, async_window_cx });
    (platform, handle)
}

struct CompatWebPlatform<P> {
    inner: P,
    async_window_cx: Rc<RefCell<Option<AsyncWindowContext>>>,
}

impl<P: Platform> Platform for CompatWebPlatform<P> {
    fn platform_info(&self) -> PlatformInfo {
        self.inner.platform_info()
    }

    fn background_executor(&self) -> BackgroundExecutor {
        self.inner.background_executor()
    }

    fn foreground_executor(&self) -> ForegroundExecutor {
        self.inner.foreground_executor()
    }

    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        self.inner.text_system()
    }

    fn run(&self, on_finish_launching: Box<dyn 'static + FnOnce()>) {
        self.inner.run(on_finish_launching);
    }

    fn quit(&self) {
        self.inner.quit();
    }

    fn set_initial_windowing(&self, request: WindowingRequest) {
        self.inner.set_initial_windowing(request);
    }

    fn request_windowing(&self, request: WindowingRequest) -> Task<Result<()>> {
        self.inner.request_windowing(request)
    }

    fn restart(&self, binary_path: Option<PathBuf>, arguments: Vec<OsString>) {
        self.inner.restart(binary_path, arguments);
    }

    fn activate(&self, ignoring_other_apps: bool) {
        self.inner.activate(ignoring_other_apps);
    }

    fn set_activation_policy(&self, policy: ActivationPolicy) {
        self.inner.set_activation_policy(policy);
    }

    fn hide(&self) {
        self.inner.hide();
    }

    fn hide_other_apps(&self) {
        self.inner.hide_other_apps();
    }

    fn unhide_other_apps(&self) {
        self.inner.unhide_other_apps();
    }

    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        self.inner.displays()
    }

    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        self.inner.primary_display()
    }

    fn on_displays_changed(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_displays_changed(callback);
    }

    fn active_window(&self) -> Option<AnyWindowHandle> {
        self.inner.active_window()
    }

    fn window_stack(&self) -> Option<Vec<AnyWindowHandle>> {
        self.inner.window_stack()
    }

    fn is_screen_capture_supported(&self) -> bool {
        self.inner.is_screen_capture_supported()
    }

    fn screen_capture_sources(&self) -> oneshot::Receiver<Result<Vec<Rc<dyn ScreenCaptureSource>>>> {
        self.inner.screen_capture_sources()
    }

    fn open_window(&self, handle: AnyWindowHandle, options: WindowParams) -> Result<Box<dyn PlatformWindow>> {
        let window = self.inner.open_window(handle, options)?;
        Ok(Box::new(CompatWebWindow::new(window, Rc::clone(&self.async_window_cx))))
    }

    fn window_appearance(&self) -> WindowAppearance {
        self.inner.window_appearance()
    }

    fn set_window_appearance(&self, appearance: Option<WindowAppearance>) {
        self.inner.set_window_appearance(appearance);
    }

    fn button_layout(&self) -> Option<WindowButtonLayout> {
        self.inner.button_layout()
    }

    fn text_scale_factor(&self) -> f32 {
        self.inner.text_scale_factor()
    }

    fn on_text_scale_factor_change(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_text_scale_factor_change(callback);
    }

    fn open_url(&self, url: &str) {
        self.inner.open_url(url);
    }

    fn on_open_urls(&self, callback: Box<dyn FnMut(Vec<String>)>) {
        self.inner.on_open_urls(callback);
    }

    fn register_url_scheme(&self, url: &str) -> Task<Result<()>> {
        self.inner.register_url_scheme(url)
    }

    fn prompt_for_paths(&self, options: PathPromptOptions) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>> {
        self.inner.prompt_for_paths(options)
    }

    fn prompt_for_new_path(&self, directory: &Path, suggested_name: Option<&str>) -> oneshot::Receiver<Result<Option<PathBuf>>> {
        self.inner.prompt_for_new_path(directory, suggested_name)
    }

    fn can_select_mixed_files_and_dirs(&self) -> bool {
        self.inner.can_select_mixed_files_and_dirs()
    }

    fn reveal_path(&self, path: &Path) {
        self.inner.reveal_path(path);
    }

    fn open_with_system(&self, path: &Path) {
        self.inner.open_with_system(path);
    }

    fn on_quit(&self, callback: Box<dyn FnMut() -> bool>) {
        self.inner.on_quit(callback);
    }

    fn on_reopen(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_reopen(callback);
    }

    fn on_system_sleep(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_system_sleep(callback);
    }

    fn on_system_wake(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_system_wake(callback);
    }

    fn on_app_lifecycle(&self, callback: Box<dyn FnMut(AppLifecyclePhase)>) {
        self.inner.on_app_lifecycle(callback);
    }

    fn on_memory_warning(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_memory_warning(callback);
    }

    fn gestures(&self) -> Option<Rc<dyn PlatformGestures>> {
        self.inner.gestures()
    }

    fn set_menus(&self, menus: Vec<Menu>, keymap: &Keymap) {
        self.inner.set_menus(menus, keymap);
    }

    fn get_menus(&self) -> Option<Vec<OwnedMenu>> {
        self.inner.get_menus()
    }

    fn set_dock_menu(&self, menu: Vec<MenuItem>, keymap: &Keymap) {
        self.inner.set_dock_menu(menu, keymap);
    }

    fn perform_dock_menu_action(&self, action: usize) {
        self.inner.perform_dock_menu_action(action);
    }

    fn add_recent_document(&self, path: &Path) {
        self.inner.add_recent_document(path);
    }

    fn on_app_menu_action(&self, callback: Box<dyn FnMut(&dyn Action)>) {
        self.inner.on_app_menu_action(callback);
    }

    fn on_will_open_app_menu(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_will_open_app_menu(callback);
    }

    fn on_validate_app_menu_command(&self, callback: Box<dyn FnMut(&dyn Action) -> bool>) {
        self.inner.on_validate_app_menu_command(callback);
    }

    fn debug_state(&self) -> serde_json::Value {
        self.inner.debug_state()
    }

    fn thermal_state(&self) -> ThermalState {
        self.inner.thermal_state()
    }

    fn on_thermal_state_change(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_thermal_state_change(callback);
    }

    fn prevent_idle_sleep(&self, reason: &str) -> Task<Result<ActivityGuard>> {
        self.inner.prevent_idle_sleep(reason)
    }

    fn power_mode(&self) -> PowerMode {
        self.inner.power_mode()
    }

    fn on_power_mode_change(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_power_mode_change(callback);
    }

    fn set_app_identity(&self, identifier: &str, name: &str) {
        self.inner.set_app_identity(identifier, name);
    }

    fn show_system_notification(&self, notification: SystemNotification) {
        self.inner.show_system_notification(notification);
    }

    fn dismiss_system_notification(&self, tag: &str) -> Task<()> {
        self.inner.dismiss_system_notification(tag)
    }

    fn on_system_notification_response(&self, callback: Box<dyn FnMut(SystemNotificationResponse)>) {
        self.inner.on_system_notification_response(callback);
    }

    fn compositor_name(&self) -> &'static str {
        self.inner.compositor_name()
    }

    fn graphical_environment(&self) -> Option<GraphicalEnvironment> {
        self.inner.graphical_environment()
    }

    fn app_path(&self) -> Result<PathBuf> {
        self.inner.app_path()
    }

    fn path_for_auxiliary_executable(&self, name: &str) -> Result<PathBuf> {
        self.inner.path_for_auxiliary_executable(name)
    }

    fn set_cursor_style(&self, style: CursorStyle) {
        self.inner.set_cursor_style(style);
    }

    fn hide_cursor_until_mouse_moves(&self) {
        self.inner.hide_cursor_until_mouse_moves();
    }

    fn is_cursor_visible(&self) -> bool {
        self.inner.is_cursor_visible()
    }

    fn should_auto_hide_scrollbars(&self) -> bool {
        self.inner.should_auto_hide_scrollbars()
    }

    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        self.inner.read_from_clipboard()
    }

    fn write_to_clipboard(&self, item: ClipboardItem) {
        self.inner.write_to_clipboard(item);
    }

    fn read_from_clipboard_async(&self) -> Task<Result<Option<ClipboardItem>, ClipboardReadError>> {
        self.inner.read_from_clipboard_async()
    }

    fn write_credentials(&self, url: &str, username: &str, password: &[u8]) -> Task<Result<()>> {
        self.inner.write_credentials(url, username, password)
    }

    fn read_credentials(&self, url: &str) -> Task<Result<Option<(String, Vec<u8>)>>> {
        self.inner.read_credentials(url)
    }

    fn delete_credentials(&self, url: &str) -> Task<Result<()>> {
        self.inner.delete_credentials(url)
    }

    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        self.inner.keyboard_layout()
    }

    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        self.inner.keyboard_mapper()
    }

    fn on_keyboard_layout_change(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_keyboard_layout_change(callback);
    }
}

/// No-op [`InputHandler`] swapped in exclusively while `gpui_platform_web`'s target-phase `input`
/// listener runs so upstream adopts `<textarea>`'s post-edit state without re-applying its own
/// prefix/suffix diff.
struct AbsorbInputHandler;

impl InputHandler for AbsorbInputHandler {
    fn selected_text_range(&mut self, _ignore_disabled_input: bool, _window: &mut Window, _cx: &mut App) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
    }

    fn marked_text_range(&mut self, _window: &mut Window, _cx: &mut App) -> Option<Range<usize>> {
        None
    }

    fn text_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<String> {
        Some(String::new())
    }

    fn replace_text_in_range(&mut self, _replacement_range: Option<Range<usize>>, _text: &str, _window: &mut Window, _cx: &mut App) {}

    fn replace_and_mark_text_in_range(
        &mut self,
        _range_utf16: Option<Range<usize>>,
        _new_text: &str,
        _new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut App) {}

    fn bounds_for_range(&mut self, _range_utf16: Range<usize>, _window: &mut Window, _cx: &mut App) -> Option<Bounds<Pixels>> {
        None
    }

    fn character_index_for_point(&mut self, _point: Point<Pixels>, _window: &mut Window, _cx: &mut App) -> Option<usize> {
        None
    }
}

struct DomListenerGuard {
    target: web_sys::EventTarget,
    event_name: &'static str,
    capture: bool,
    closure: Closure<dyn FnMut(JsValue)>,
}

impl DomListenerGuard {
    fn add(target: &web_sys::EventTarget, event_name: &'static str, capture: bool, handler: impl FnMut(JsValue) + 'static) -> Self {
        let closure = Closure::<dyn FnMut(JsValue)>::new(handler);
        let _ = target.add_event_listener_with_callback_and_bool(event_name, closure.as_ref().unchecked_ref(), capture);
        Self { target: target.clone(), event_name, capture, closure }
    }
}

impl Drop for DomListenerGuard {
    fn drop(&mut self) {
        let _ =
            self.target.remove_event_listener_with_callback_and_bool(self.event_name, self.closure.as_ref().unchecked_ref(), self.capture);
    }
}

struct CompatWindowShared {
    inner: RefCell<Box<dyn PlatformWindow>>,
    async_window_cx: Rc<RefCell<Option<AsyncWindowContext>>>,
    browser_window: Option<web_sys::Window>,
    canvas: Option<web_sys::HtmlCanvasElement>,
    textarea: Option<web_sys::HtmlTextAreaElement>,
    is_composing: Cell<bool>,
    saw_composition_update: Cell<bool>,
    position_sync_scheduled: Cell<bool>,
    baseline_sync_scheduled: Cell<bool>,
    last_position: Cell<Option<(i32, i32, i32)>>,
    suppress_gpui_key_dispatch: Cell<bool>,
    pending_async_paste_sync: Cell<bool>,
    saw_input_handler_in_frame: Cell<bool>,
    pending_key_override: RefCell<Option<(String, bool)>>,
    pending_before_input: RefCell<Option<(String, (u32, u32))>>,
    last_known_mirror: RefCell<(String, (u32, u32))>,
    notified_selection: Cell<Option<(u32, u32)>>,
    stashed_input_handler: RefCell<Option<PlatformInputHandler>>,
    pending_pre_paint_edits: RefCell<Vec<(usize, usize, String)>>,
}

impl CompatWindowShared {
    fn is_mirror_target(&self, event: &web_sys::Event) -> bool {
        let Some(ref textarea) = self.textarea else { return false };
        let mirror_target: &web_sys::EventTarget = textarea.as_ref();
        event.target().as_ref() == Some(mirror_target)
    }

    fn take_raw_handler(&self) -> Option<PlatformInputHandler> {
        if let Some(stashed) = self.stashed_input_handler.borrow_mut().take() {
            let _ = self.inner.borrow_mut().take_input_handler();
            return Some(stashed);
        }
        self.inner.borrow_mut().take_input_handler()
    }

    fn set_raw_handler(&self, handler: PlatformInputHandler) {
        self.inner.borrow_mut().set_input_handler(handler);
    }

    fn restore_stashed_handler(&self) {
        if let Some(real) = self.stashed_input_handler.borrow_mut().take() {
            self.inner.borrow_mut().set_input_handler(real);
        }
    }

    /// A system selection can move immediately before typing, while its asynchronous
    /// selectionchange is still queued. Give GPUI's own importer a chance to apply the
    /// move before it handles the edit. Only the importer knows the current mirror
    /// window and can reject stale text; never treat DOM offsets as document offsets.
    fn flush_pending_selection(&self) {
        if self.is_composing.get() {
            return;
        }
        let Some(ref textarea) = self.textarea else { return };
        let Some(start) = textarea.selection_start().ok().flatten() else { return };
        let live = (start, textarea.selection_end().ok().flatten().unwrap_or(start));
        // A frame snapshot can observe a move before its notification. Conversely, GPUI
        // may have moved the caret since the last notification without changing the text.
        if self.notified_selection.get() == Some(live) && self.last_known_mirror.borrow().1 == live {
            return;
        }
        if let Some(doc) = self.browser_window.as_ref().and_then(|w| w.document()) {
            if let Ok(event) = web_sys::Event::new("selectionchange") {
                let _ = doc.dispatch_event(&event);
            }
        }
    }

    fn snapshot_mirror_state(&self) {
        let Some(ref textarea) = self.textarea else { return };
        let val = textarea.value();
        let start = textarea.selection_start().ok().flatten().unwrap_or(0);
        let end = textarea.selection_end().ok().flatten().unwrap_or(start);
        if !self.is_composing.get() {
            let utf16_len = val.encode_utf16().count();
            sync_scroll_for_selection(textarea, start, end, utf16_len);
        }
        *self.last_known_mirror.borrow_mut() = (val, (start, end));
    }

    fn update_textarea_position(&self, bounds: Bounds<Pixels>) {
        let (Some(ref canvas), Some(ref textarea)) = (&self.canvas, &self.textarea) else { return };
        let canvas_rect = canvas.get_bounding_client_rect();
        let canvas_width = canvas_rect.width().max(1.0);
        let canvas_height = canvas_rect.height().max(1.0);
        let height = f64::from(f32::from(bounds.size.height)).clamp(1.0, canvas_height);
        let left =
            (canvas_rect.left() + f64::from(f32::from(bounds.origin.x))).clamp(canvas_rect.left(), canvas_rect.left() + canvas_width - 1.0);
        let top = (canvas_rect.top() + f64::from(f32::from(bounds.origin.y)))
            .clamp(canvas_rect.top(), canvas_rect.top() + canvas_height - height);
        let key = (left.round() as i32, top.round() as i32, height.round() as i32);
        if self.last_position.get() == Some(key) {
            return;
        }
        self.last_position.set(Some(key));
        let style = textarea.style();
        let _ = style.set_property("left", &format!("{}px", key.0));
        let _ = style.set_property("top", &format!("{}px", key.1));
        let _ = style.set_property("height", &format!("{}px", key.2));
        let _ = style.set_property("line-height", &format!("{}px", key.2));
    }

    fn sync_ime_position_now(&self) {
        let Some(mut handler) = self.take_raw_handler() else { return };
        let bounds = handler.ime_candidate_bounds();
        self.set_raw_handler(handler);
        if let Some(bounds) = bounds {
            self.update_textarea_position(bounds);
        }
    }

    fn drain_pending_pre_paint_edits(self: &Rc<Self>) {
        let edits = std::mem::take(&mut *self.pending_pre_paint_edits.borrow_mut());
        if edits.is_empty() {
            return;
        }
        let Some(mut handler) = self.take_raw_handler() else { return };
        let mut any_applied = false;
        for (removed_before, removed_after, inserted_text) in edits {
            if let Some(selection) = handler.selected_text_range(false) {
                let range = selection.range.start.saturating_sub(removed_before)..selection.range.end + removed_after;
                handler.replace_text_in_range(Some(range), &inserted_text);
                any_applied = true;
            }
        }
        self.set_raw_handler(handler);
        if any_applied {
            self.request_ime_mirror_sync();
        }
    }

    fn schedule_position_sync(self: &Rc<Self>) {
        if self.position_sync_scheduled.replace(true) {
            return;
        }
        let Some(ref browser_window) = self.browser_window else {
            self.position_sync_scheduled.set(false);
            return;
        };
        let weak = Rc::downgrade(self);
        let closure = Closure::once_into_js(move || {
            if let Some(this) = weak.upgrade() {
                this.position_sync_scheduled.set(false);
                this.drain_pending_pre_paint_edits();
                this.sync_ime_position_now();
                this.snapshot_mirror_state();
            }
        });
        let _ = browser_window.set_timeout_with_callback(closure.unchecked_ref());
    }

    fn schedule_baseline_snapshot(self: &Rc<Self>) {
        if self.baseline_sync_scheduled.replace(true) {
            return;
        }
        let Some(ref browser_window) = self.browser_window else {
            self.baseline_sync_scheduled.set(false);
            return;
        };
        let weak = Rc::downgrade(self);
        let closure = Closure::once_into_js(move || {
            if let Some(this) = weak.upgrade() {
                this.baseline_sync_scheduled.set(false);
                this.snapshot_mirror_state();
            }
        });
        let _ = browser_window.set_timeout_with_callback(closure.unchecked_ref());
    }

    /// Triggers `gpui_platform_web`'s coalesced `ImeMirror::schedule_sync` without dispatching any
    /// keystroke to GPUI or mutating `<textarea>` mid-gesture.
    fn request_ime_mirror_sync(self: &Rc<Self>) {
        let Some(ref textarea) = self.textarea else { return };
        let modifiers = self.inner.borrow().modifiers();
        let Some(probe) = make_sync_probe_keydown(modifiers) else { return };
        let prev = self.suppress_gpui_key_dispatch.replace(true);
        let target: &web_sys::EventTarget = textarea.as_ref();
        let _ = target.dispatch_event(&probe);
        self.suppress_gpui_key_dispatch.set(prev);
        self.schedule_baseline_snapshot();
    }
}

struct CompatWebWindow {
    shared: Rc<CompatWindowShared>,
    pending_content_sync: Cell<bool>,
    _listeners: Vec<DomListenerGuard>,
}

impl CompatWebWindow {
    fn new(inner: Box<dyn PlatformWindow>, async_window_cx: Rc<RefCell<Option<AsyncWindowContext>>>) -> Self {
        let browser_window = web_sys::window();
        let document = browser_window.as_ref().and_then(|w| w.document());
        let canvas = document
            .as_ref()
            .and_then(|d| d.query_selector("canvas").ok().flatten())
            .and_then(|el| el.dyn_into::<web_sys::HtmlCanvasElement>().ok());
        let textarea = document
            .as_ref()
            .and_then(|d| d.query_selector("textarea").ok().flatten())
            .and_then(|el| el.dyn_into::<web_sys::HtmlTextAreaElement>().ok());

        if let Some(ref ta) = textarea {
            style_ime_textarea(ta);
        }

        let shared = Rc::new(CompatWindowShared {
            inner: RefCell::new(inner),
            async_window_cx,
            browser_window,
            canvas,
            textarea,
            is_composing: Cell::new(false),
            saw_composition_update: Cell::new(false),
            position_sync_scheduled: Cell::new(false),
            baseline_sync_scheduled: Cell::new(false),
            last_position: Cell::new(None),
            suppress_gpui_key_dispatch: Cell::new(false),
            pending_async_paste_sync: Cell::new(false),
            saw_input_handler_in_frame: Cell::new(false),
            pending_key_override: RefCell::new(None),
            pending_before_input: RefCell::new(None),
            last_known_mirror: RefCell::new((String::new(), (0, 0))),
            notified_selection: Cell::new(None),
            stashed_input_handler: RefCell::new(None),
            pending_pre_paint_edits: RefCell::new(Vec::new()),
        });

        let listeners = register_dom_compat_listeners(&shared);
        Self { shared, pending_content_sync: Cell::new(false), _listeners: listeners }
    }
}

fn style_ime_textarea(textarea: &web_sys::HtmlTextAreaElement) {
    let style = textarea.style();
    for (prop, val) in [
        ("padding", "0"),
        ("border", "0"),
        ("margin", "0"),
        ("outline", "none"),
        ("resize", "none"),
        ("overflow", "hidden"),
        ("white-space", "nowrap"),
        ("pointer-events", "none"),
    ] {
        let _ = style.set_property(prop, val);
    }
    let _ = textarea.set_attribute("wrap", "off");
}

fn sync_scroll_for_selection(textarea: &web_sys::HtmlTextAreaElement, selection_start: u32, selection_end: u32, utf16_len: usize) {
    let el: &web_sys::Element = textarea.as_ref();
    if selection_end as usize >= utf16_len {
        el.set_scroll_left(el.scroll_width());
        el.set_scroll_top(el.scroll_height());
    } else if selection_start == 0 {
        el.set_scroll_left(0);
        el.set_scroll_top(0);
    }
}

#[allow(deprecated)]
fn is_ime_key_event(event: &web_sys::KeyboardEvent) -> bool {
    event.is_composing() || event.key_code() == 229
}

fn make_sync_probe_keydown(modifiers: Modifiers) -> Option<web_sys::Event> {
    let win = web_sys::window()?;
    let ctor = js_sys::Reflect::get(&win, &"KeyboardEvent".into()).ok()?.dyn_into::<js_sys::Function>().ok()?;
    let init = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&init, &"key".into(), &"Unidentified".into());
    let _ = js_sys::Reflect::set(&init, &"ctrlKey".into(), &modifiers.control.into());
    let _ = js_sys::Reflect::set(&init, &"altKey".into(), &modifiers.alt.into());
    let _ = js_sys::Reflect::set(&init, &"shiftKey".into(), &modifiers.shift.into());
    let _ = js_sys::Reflect::set(&init, &"metaKey".into(), &modifiers.platform.into());
    let args = js_sys::Array::of2(&"keydown".into(), &init);
    js_sys::Reflect::construct(&ctor, &args).ok()?.dyn_into::<web_sys::Event>().ok()
}

fn register_dom_compat_listeners(shared: &Rc<CompatWindowShared>) -> Vec<DomListenerGuard> {
    let mut guards = Vec::new();
    let (Some(ref browser_window), Some(ref textarea)) = (&shared.browser_window, &shared.textarea) else {
        return guards;
    };
    let win_target: &web_sys::EventTarget = browser_window.as_ref();
    let ta_target: &web_sys::EventTarget = textarea.as_ref();

    // 1. Capture-phase `compositionstart`: mark composing, reset single-step tracker, and sync
    //    caret coordinates immediately so the OS candidate popup opens at the active line.
    {
        let s = Rc::clone(shared);
        guards.push(DomListenerGuard::add(win_target, "compositionstart", true, move |ev: JsValue| {
            let ev: web_sys::Event = ev.unchecked_into();
            if !s.is_mirror_target(&ev) {
                return;
            }
            s.flush_pending_selection();
            s.is_composing.set(true);
            s.saw_composition_update.set(false);
            s.pending_before_input.borrow_mut().take();
            s.sync_ime_position_now();
        }));
    }

    // 2. Capture-phase `compositionupdate`: record that marked text was sent to the handler.
    {
        let s = Rc::clone(shared);
        guards.push(DomListenerGuard::add(win_target, "compositionupdate", true, move |ev: JsValue| {
            let ev: web_sys::Event = ev.unchecked_into();
            if !s.is_mirror_target(&ev) {
                return;
            }
            s.is_composing.set(true);
            s.saw_composition_update.set(true);
        }));
    }

    // 3. Capture-phase `compositionend`: commit single-step compositions (where no
    //    `compositionupdate` created a marked range) before upstream resets `is_composing` and
    //    adopts `<textarea>`'s post-composition state.
    {
        let s = Rc::clone(shared);
        guards.push(DomListenerGuard::add(win_target, "compositionend", true, move |ev: JsValue| {
            let comp: web_sys::CompositionEvent = ev.unchecked_into();
            let base: &web_sys::Event = comp.as_ref();
            if !s.is_mirror_target(base) {
                return;
            }
            let saw_update = s.saw_composition_update.replace(false);
            s.is_composing.set(false);
            s.pending_before_input.borrow_mut().take();
            if !saw_update {
                let data = comp.data().unwrap_or_default();
                if !data.is_empty() {
                    if let Some(mut handler) = s.take_raw_handler() {
                        if handler.marked_text_range().is_none() {
                            handler.replace_text_in_range(None, &data);
                        }
                        s.set_raw_handler(handler);
                    }
                }
            }
        }));
    }
    {
        let s = Rc::clone(shared);
        guards.push(DomListenerGuard::add(ta_target, "compositionend", false, move |_| {
            s.snapshot_mirror_state();
            s.schedule_baseline_snapshot();
        }));
    }

    // 4. Capture-phase `keydown` / `keyup`: block `keyCode == 229` and composing keys without
    //    `preventDefault()`, and stash macOS Option physical base-key overrides.
    for event_name in ["keydown", "keyup"] {
        let s = Rc::clone(shared);
        guards.push(DomListenerGuard::add(win_target, event_name, true, move |ev: JsValue| {
            if s.suppress_gpui_key_dispatch.get() {
                return;
            }
            let key_ev: web_sys::KeyboardEvent = ev.unchecked_into();
            let base: &web_sys::Event = key_ev.as_ref();
            if !s.is_mirror_target(base) {
                return;
            }
            let gpui_key = dom_key_to_gpui_key(&key_ev.key());
            if is_modifier_only_key(&gpui_key) {
                return;
            }
            if s.is_composing.get() || is_ime_key_event(&key_ev) {
                base.stop_immediate_propagation();
                return;
            }
            if event_name == "keydown" {
                s.flush_pending_selection();
            }
            if crate::platform::is_mac_like() && key_ev.alt_key() && !key_ev.ctrl_key() {
                if let Some(physical) = option_base_key(&gpui_key, &key_ev.code()) {
                    *s.pending_key_override.borrow_mut() = Some((physical, key_ev.shift_key()));
                }
            }
        }));

        let s_post = Rc::clone(shared);
        guards.push(DomListenerGuard::add(ta_target, event_name, false, move |_| {
            s_post.pending_key_override.borrow_mut().take();
            if event_name == "keydown" && !s_post.suppress_gpui_key_dispatch.get() {
                s_post.schedule_baseline_snapshot();
            }
        }));
    }

    // 5. Capture-phase `beforeinput` + `input` + post-target `input`: snapshot `<textarea>`'s
    //    exact pre-edit value & selection, apply selection-bounded whole-scalar UTF-16 diff, and
    //    let upstream adopt the post-edit DOM state through `AbsorbInputHandler`.
    {
        let s = Rc::clone(shared);
        guards.push(DomListenerGuard::add(win_target, "beforeinput", true, move |ev: JsValue| {
            let input_ev: web_sys::InputEvent = ev.unchecked_into();
            let base: &web_sys::Event = input_ev.as_ref();
            if !s.is_mirror_target(base) {
                return;
            }
            if s.is_composing.get() || input_ev.is_composing() {
                s.pending_before_input.borrow_mut().take();
                return;
            }
            s.flush_pending_selection();
            if matches!(input_ev.input_type().as_str(), "insertLineBreak" | "insertParagraph") {
                s.pending_before_input.borrow_mut().take();
                return;
            }
            if let Some(ref ta) = s.textarea {
                let val = ta.value();
                let start = ta.selection_start().ok().flatten().unwrap_or(0);
                let end = ta.selection_end().ok().flatten().unwrap_or(start);
                *s.pending_before_input.borrow_mut() = Some((val, (start, end)));
            }
        }));
    }
    {
        let s = Rc::clone(shared);
        guards.push(DomListenerGuard::add(win_target, "input", true, move |ev: JsValue| {
            let input_ev: web_sys::InputEvent = ev.unchecked_into();
            let base: &web_sys::Event = input_ev.as_ref();
            if !s.is_mirror_target(base) {
                return;
            }
            if s.is_composing.get() || input_ev.is_composing() {
                s.pending_before_input.borrow_mut().take();
                return;
            }
            let Some(ref ta) = s.textarea else { return };
            let (old_value, pre_sel) = s.pending_before_input.borrow_mut().take().unwrap_or_else(|| s.last_known_mirror.borrow().clone());
            // A refill can select exactly the same offsets again before the next
            // selectionchange. A notification for the previous text cannot cover it.
            s.notified_selection.set(None);
            let new_value = ta.value();
            if new_value == old_value {
                s.snapshot_mirror_state();
                return;
            }
            let post_caret = ta.selection_start().ok().flatten();
            let (removed_before, removed_after, inserted_text) = diff_input_edit(&old_value, &new_value, pre_sel, post_caret);

            let Some(mut real_handler) = s.take_raw_handler() else {
                // On 120Hz/Metal Chrome, a DOM `insertText` immediately following a click can
                // arrive before the next `requestAnimationFrame` paints `ElementInputHandler`.
                // Buffer the edit so `set_input_handler` replays it right after that frame draws.
                if !ta.read_only() {
                    s.pending_pre_paint_edits.borrow_mut().push((removed_before, removed_after, inserted_text.to_string()));
                }
                return;
            };
            let Some(async_cx) = s.async_window_cx.borrow().clone() else {
                s.set_raw_handler(real_handler);
                return;
            };

            let applied = if let Some(selection) = real_handler.selected_text_range(false) {
                let range = selection.range.start.saturating_sub(removed_before)..selection.range.end + removed_after;
                real_handler.replace_text_in_range(Some(range), inserted_text);
                true
            } else {
                false
            };

            if applied {
                *s.stashed_input_handler.borrow_mut() = Some(real_handler);
                s.set_raw_handler(PlatformInputHandler::new(async_cx, Box::new(AbsorbInputHandler)));
            } else {
                s.set_raw_handler(real_handler);
                base.stop_immediate_propagation();
            }
        }));
    }
    {
        let s = Rc::clone(shared);
        guards.push(DomListenerGuard::add(ta_target, "input", false, move |_| {
            s.restore_stashed_handler();
            s.snapshot_mirror_state();
        }));
    }

    // 6. `paste` mirror reconciliation: schedule `ImeMirror` sync after `preventDefault()` pastes
    //    (both synchronous plain-text pastes and async image blob pastes).
    {
        let s = Rc::clone(shared);
        guards.push(DomListenerGuard::add(win_target, "paste", true, move |ev: JsValue| {
            let clip_ev: web_sys::ClipboardEvent = ev.unchecked_into();
            let base: &web_sys::Event = clip_ev.as_ref();
            if !s.is_mirror_target(base) {
                return;
            }
            s.flush_pending_selection();
            if let Some(data) = clip_ev.clipboard_data() {
                let items = data.items();
                for idx in 0..items.length() {
                    if let Some(item) = items.get(idx) {
                        if item.kind() == "file" && item.type_().starts_with("image/") {
                            s.pending_async_paste_sync.set(true);
                            break;
                        }
                    }
                }
            }
        }));
    }
    {
        let s = Rc::clone(shared);
        guards.push(DomListenerGuard::add(ta_target, "paste", false, move |ev: JsValue| {
            let ev: web_sys::Event = ev.unchecked_into();
            if ev.default_prevented() {
                s.request_ime_mirror_sync();
            }
        }));
    }

    // 7. Track `pointerdown` / `pointerup` / `selectionchange` mirror updates so `last_known_mirror` stays fresh.
    if let Some(ref canvas) = shared.canvas {
        let canvas_target: &web_sys::EventTarget = canvas.as_ref();
        let s_down = Rc::clone(shared);
        guards.push(DomListenerGuard::add(canvas_target, "pointerdown", true, move |_| {
            s_down.pending_pre_paint_edits.borrow_mut().clear();
        }));
        let s = Rc::clone(shared);
        guards.push(DomListenerGuard::add(canvas_target, "pointerup", false, move |_| {
            s.schedule_baseline_snapshot();
        }));
    }
    if let Some(doc) = browser_window.document() {
        let doc_target: &web_sys::EventTarget = doc.as_ref();
        let s = Rc::clone(shared);
        guards.push(DomListenerGuard::add(doc_target, "selectionchange", false, move |_| {
            if !s.is_composing.get() {
                s.snapshot_mirror_state();
                s.notified_selection.set(Some(s.last_known_mirror.borrow().1));
            }
        }));
    }

    guards
}

impl raw_window_handle::HasWindowHandle for CompatWebWindow {
    fn window_handle(&self) -> std::result::Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let Some(ref canvas) = self.shared.canvas else {
            return Err(raw_window_handle::HandleError::Unavailable);
        };
        let canvas_ref: &JsValue = canvas.as_ref();
        let obj = NonNull::from(canvas_ref).cast::<c_void>();
        let handle = raw_window_handle::WebCanvasWindowHandle::new(obj);
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(handle.into()) })
    }
}

impl raw_window_handle::HasDisplayHandle for CompatWebWindow {
    fn display_handle(&self) -> std::result::Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        Ok(raw_window_handle::DisplayHandle::web())
    }
}

impl PlatformWindow for CompatWebWindow {
    fn bounds(&self) -> Bounds<Pixels> {
        self.shared.inner.borrow().bounds()
    }

    fn is_maximized(&self) -> bool {
        self.shared.inner.borrow().is_maximized()
    }

    fn window_bounds(&self) -> WindowBounds {
        self.shared.inner.borrow().window_bounds()
    }

    fn content_size(&self) -> Size<Pixels> {
        self.shared.inner.borrow().content_size()
    }

    fn visual_viewport_bounds(&self) -> Bounds<Pixels> {
        self.shared.inner.borrow().visual_viewport_bounds()
    }

    fn on_visual_viewport_changed(&self, callback: Box<dyn FnMut()>) {
        self.shared.inner.borrow().on_visual_viewport_changed(callback);
    }

    fn prepare_frame(&self) -> bool {
        self.shared.inner.borrow().prepare_frame()
    }

    fn resize(&mut self, size: Size<Pixels>) {
        self.shared.inner.borrow_mut().resize(size);
    }

    fn scale_factor(&self) -> f32 {
        self.shared.inner.borrow().scale_factor()
    }

    fn appearance(&self) -> WindowAppearance {
        self.shared.inner.borrow().appearance()
    }

    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        self.shared.inner.borrow().display()
    }

    fn mouse_position(&self) -> Point<Pixels> {
        self.shared.inner.borrow().mouse_position()
    }

    fn modifiers(&self) -> Modifiers {
        self.shared.inner.borrow().modifiers()
    }

    fn capslock(&self) -> Capslock {
        self.shared.inner.borrow().capslock()
    }

    fn set_input_handler(&mut self, input_handler: PlatformInputHandler) {
        // Equal offsets in another field or a repainted mirror are not evidence
        // that this handler has already imported the selection.
        self.shared.notified_selection.set(None);
        self.shared.saw_input_handler_in_frame.set(true);
        self.shared.stashed_input_handler.borrow_mut().take();
        self.shared.inner.borrow_mut().set_input_handler(input_handler);
        let sync_content = self.pending_content_sync.replace(false) && !self.shared.is_composing.get();
        if self.shared.pending_async_paste_sync.replace(false) || sync_content {
            self.shared.request_ime_mirror_sync();
        }
        self.shared.schedule_position_sync();
    }

    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.shared.take_raw_handler()
    }

    fn set_text_input_configuration(&mut self, configuration: TextInputConfiguration) {
        self.shared.inner.borrow_mut().set_text_input_configuration(configuration);
    }

    fn prompt(&self, level: PromptLevel, msg: &str, detail: Option<&str>, answers: &[PromptButton]) -> Option<oneshot::Receiver<usize>> {
        self.shared.inner.borrow().prompt(level, msg, detail, answers)
    }

    fn activate(&self) {
        self.shared.inner.borrow().activate();
    }

    fn request_attention(&self) {
        self.shared.inner.borrow().request_attention();
    }

    fn is_active(&self) -> bool {
        self.shared.inner.borrow().is_active()
    }

    fn visibility(&self) -> WindowVisibility {
        self.shared.inner.borrow().visibility()
    }

    fn is_hovered(&self) -> bool {
        self.shared.inner.borrow().is_hovered()
    }

    fn background_appearance(&self) -> WindowBackgroundAppearance {
        self.shared.inner.borrow().background_appearance()
    }

    fn set_title(&mut self, title: &str) {
        self.shared.inner.borrow_mut().set_title(title);
    }

    fn set_background_appearance(&self, background_appearance: WindowBackgroundAppearance) {
        self.shared.inner.borrow().set_background_appearance(background_appearance);
    }

    fn minimize(&self) {
        self.shared.inner.borrow().minimize();
    }

    fn zoom(&self) {
        self.shared.inner.borrow().zoom();
    }

    fn toggle_fullscreen(&self) {
        self.shared.inner.borrow().toggle_fullscreen();
    }

    fn is_fullscreen(&self) -> bool {
        self.shared.inner.borrow().is_fullscreen()
    }

    fn debug_state(&self) -> serde_json::Value {
        self.shared.inner.borrow().debug_state()
    }

    fn frame_waker(&self) -> Option<Rc<dyn Fn()>> {
        self.shared.inner.borrow().frame_waker()
    }

    fn on_request_frame(&self, callback: Box<dyn FnMut(RequestFrameOptions)>) {
        self.shared.inner.borrow().on_request_frame(callback);
    }

    fn on_input(&self, mut callback: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {
        let shared = Rc::clone(&self.shared);
        self.shared.inner.borrow().on_input(Box::new(move |mut input| {
            if shared.suppress_gpui_key_dispatch.get() {
                return DispatchEventResult { propagate: true, default_prevented: false };
            }
            match &mut input {
                PlatformInput::KeyDown(KeyDownEvent { keystroke, .. }) | PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke }) => {
                    if let Some((base_key, raw_shift)) = shared.pending_key_override.borrow_mut().take() {
                        keystroke.modifiers = normalize_keystroke_modifiers(&base_key, keystroke.modifiers, raw_shift);
                        keystroke.key = base_key;
                    }
                }
                _ => {}
            }
            callback(input)
        }));
    }

    fn on_active_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.shared.inner.borrow().on_active_status_change(callback);
    }

    fn on_visibility_change(&self, callback: Box<dyn FnMut(WindowVisibility)>) {
        self.shared.inner.borrow().on_visibility_change(callback);
    }

    fn on_hover_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.shared.inner.borrow().on_hover_status_change(callback);
    }

    fn on_resize(&self, callback: Box<dyn FnMut(Size<Pixels>, f32)>) {
        self.shared.inner.borrow().on_resize(callback);
    }

    fn on_moved(&self, callback: Box<dyn FnMut()>) {
        self.shared.inner.borrow().on_moved(callback);
    }

    fn on_display_changed(&self, callback: Box<dyn FnMut()>) {
        self.shared.inner.borrow().on_display_changed(callback);
    }

    fn on_should_close(&self, callback: Box<dyn FnMut() -> bool>) {
        self.shared.inner.borrow().on_should_close(callback);
    }

    fn on_hit_test_window_control(&self, callback: Box<dyn FnMut() -> Option<WindowControlArea>>) {
        self.shared.inner.borrow().on_hit_test_window_control(callback);
    }

    fn on_close(&self, callback: Box<dyn FnOnce()>) {
        self.shared.inner.borrow().on_close(callback);
    }

    unsafe fn attach_native_view(&self, id: gpui::NativeViewId, view: NonNull<c_void>) -> Option<Box<dyn std::any::Any>> {
        unsafe { self.shared.inner.borrow().attach_native_view(id, view) }
    }

    fn set_focused_native_view(&self, id: Option<gpui::NativeViewId>) {
        self.shared.inner.borrow().set_focused_native_view(id);
    }

    fn on_hit_test_native_view(&self, callback: Box<dyn FnMut(Point<Pixels>) -> Option<gpui::NativeViewId>>) {
        self.shared.inner.borrow().on_hit_test_native_view(callback);
    }

    fn on_native_view_focused(&self, callback: Box<dyn FnMut(gpui::NativeViewId)>) {
        self.shared.inner.borrow().on_native_view_focused(callback);
    }

    fn on_key_down_before_native_view(&self, callback: Box<dyn FnMut(KeyDownEvent) -> bool>) {
        self.shared.inner.borrow().on_key_down_before_native_view(callback);
    }

    fn on_appearance_changed(&self, callback: Box<dyn FnMut()>) {
        self.shared.inner.borrow().on_appearance_changed(callback);
    }

    fn on_button_layout_changed(&self, callback: Box<dyn FnMut()>) {
        self.shared.inner.borrow().on_button_layout_changed(callback);
    }

    fn draw(&self, scene: &Scene) {
        if !self.shared.saw_input_handler_in_frame.replace(false) {
            self.shared.pending_pre_paint_edits.borrow_mut().clear();
        }
        self.shared.inner.borrow().draw(scene);
    }

    fn schedule_frame(&self) {
        self.shared.inner.borrow().schedule_frame();
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.shared.inner.borrow().sprite_atlas()
    }

    fn is_subpixel_rendering_supported(&self) -> bool {
        self.shared.inner.borrow().is_subpixel_rendering_supported()
    }

    fn get_title(&self) -> String {
        self.shared.inner.borrow().get_title()
    }

    fn tabbed_windows(&self) -> Option<Vec<SystemWindowTab>> {
        self.shared.inner.borrow().tabbed_windows()
    }

    fn tab_bar_visible(&self) -> bool {
        self.shared.inner.borrow().tab_bar_visible()
    }

    fn set_edited(&mut self, edited: bool) {
        self.shared.inner.borrow_mut().set_edited(edited);
    }

    fn set_document_path(&self, path: Option<&Path>) {
        self.shared.inner.borrow_mut().set_document_path(path);
    }

    fn can_preview_files(&self) -> bool {
        self.shared.inner.borrow().can_preview_files()
    }

    fn preview_file(&self, path: &Path, dismiss_keystrokes: Vec<KeybindingKeystroke>) {
        self.shared.inner.borrow().preview_file(path, dismiss_keystrokes);
    }

    fn toggle_simple_fullscreen(&self) {
        self.shared.inner.borrow().toggle_simple_fullscreen();
    }

    fn is_simple_fullscreen(&self) -> bool {
        self.shared.inner.borrow().is_simple_fullscreen()
    }

    fn show_character_palette(&self) {
        self.shared.inner.borrow().show_character_palette();
    }

    fn titlebar_double_click(&self, is_resizable: bool, is_minimizable: bool) {
        self.shared.inner.borrow().titlebar_double_click(is_resizable, is_minimizable);
    }

    fn on_move_tab_to_new_window(&self, callback: Box<dyn FnMut()>) {
        self.shared.inner.borrow().on_move_tab_to_new_window(callback);
    }

    fn on_merge_all_windows(&self, callback: Box<dyn FnMut()>) {
        self.shared.inner.borrow().on_merge_all_windows(callback);
    }

    fn on_select_previous_tab(&self, callback: Box<dyn FnMut()>) {
        self.shared.inner.borrow().on_select_previous_tab(callback);
    }

    fn on_select_next_tab(&self, callback: Box<dyn FnMut()>) {
        self.shared.inner.borrow().on_select_next_tab(callback);
    }

    fn on_toggle_tab_bar(&self, callback: Box<dyn FnMut()>) {
        self.shared.inner.borrow().on_toggle_tab_bar(callback);
    }

    fn merge_all_windows(&self) {
        self.shared.inner.borrow().merge_all_windows();
    }

    fn move_tab_to_new_window(&self) {
        self.shared.inner.borrow().move_tab_to_new_window();
    }

    fn toggle_window_tab_overview(&self) {
        self.shared.inner.borrow().toggle_window_tab_overview();
    }

    fn set_tabbing_identifier(&self, identifier: Option<String>) {
        self.shared.inner.borrow().set_tabbing_identifier(identifier);
    }

    fn native_window_state(&self) -> Option<Vec<u8>> {
        self.shared.inner.borrow().native_window_state()
    }

    fn restore_native_window_state(&self, state: &[u8]) {
        self.shared.inner.borrow().restore_native_window_state(state);
    }

    fn inner_window_bounds(&self) -> WindowBounds {
        self.shared.inner.borrow().inner_window_bounds()
    }

    fn request_decorations(&self, decorations: WindowDecorations) {
        self.shared.inner.borrow().request_decorations(decorations);
    }

    fn show_window_menu(&self, position: Point<Pixels>) {
        self.shared.inner.borrow().show_window_menu(position);
    }

    fn start_window_move(&self) {
        self.shared.inner.borrow().start_window_move();
    }

    fn can_start_external_drag(&self) -> bool {
        self.shared.inner.borrow().can_start_external_drag()
    }

    fn start_external_drag(&self, payload: &ExternalDragPayload) -> bool {
        self.shared.inner.borrow().start_external_drag(payload)
    }

    fn start_window_resize(&self, edge: ResizeEdge) {
        self.shared.inner.borrow().start_window_resize(edge);
    }

    fn set_exclusive_zone(&self, zone: Pixels) {
        self.shared.inner.borrow().set_exclusive_zone(zone);
    }

    fn set_input_region(&self, region: Option<&[Bounds<Pixels>]>) {
        self.shared.inner.borrow().set_input_region(region);
    }

    fn window_decorations(&self) -> Decorations {
        self.shared.inner.borrow().window_decorations()
    }

    fn set_app_id(&mut self, app_id: &str) {
        self.shared.inner.borrow_mut().set_app_id(app_id);
    }

    fn map_window(&mut self) -> Result<()> {
        self.shared.inner.borrow_mut().map_window()
    }

    fn window_controls(&self) -> WindowControls {
        self.shared.inner.borrow().window_controls()
    }

    fn set_client_inset(&self, inset: Pixels) {
        self.shared.inner.borrow().set_client_inset(inset);
    }

    fn set_client_corner_radii(&self, radii: Corners<Pixels>) {
        self.shared.inner.borrow().set_client_corner_radii(radii);
    }

    fn gpu_specs(&self) -> Option<GpuSpecs> {
        self.shared.inner.borrow().gpu_specs()
    }

    fn update_ime_position(&self, bounds: Bounds<Pixels>) {
        self.shared.update_textarea_position(bounds);
    }

    fn insets(&self) -> WindowInsets {
        self.shared.inner.borrow().insets()
    }

    fn on_insets_changed(&self, callback: Box<dyn FnMut(WindowInsets)>) {
        self.shared.inner.borrow().on_insets_changed(callback);
    }

    fn set_back_handler(&self, callback: Box<dyn FnMut()>) {
        self.shared.inner.borrow().set_back_handler(callback);
    }

    fn set_back_enabled(&self, enabled: bool) {
        self.shared.inner.borrow().set_back_enabled(enabled);
    }

    fn show_soft_keyboard(&self) {
        self.shared.inner.borrow().show_soft_keyboard();
    }

    fn hide_soft_keyboard(&self) {
        self.shared.inner.borrow().hide_soft_keyboard();
    }

    fn text_input_state_changed(&self, change: TextInputStateChange) {
        if matches!(change, TextInputStateChange::FocusLost) {
            self.shared.pending_pre_paint_edits.borrow_mut().clear();
            self.pending_content_sync.set(false);
        } else if matches!(change, TextInputStateChange::ContentChanged) {
            // GPUI Web ignores this notification. Wait for the painted handler
            // rather than dispatching a sync probe inside the edit callback.
            self.pending_content_sync.set(!self.shared.is_composing.get());
        }
        self.shared.inner.borrow().text_input_state_changed(change);
    }

    fn play_system_bell(&self) {
        self.shared.inner.borrow().play_system_bell();
    }

    fn a11y_init(&self, callbacks: A11yCallbacks) {
        self.shared.inner.borrow().a11y_init(callbacks);
    }

    fn a11y_tree_update(&self, tree_update: gpui::accesskit::TreeUpdate) {
        self.shared.inner.borrow().a11y_tree_update(tree_update);
    }

    fn a11y_update_window_bounds(&self) {
        self.shared.inner.borrow().a11y_update_window_bounds();
    }
}
