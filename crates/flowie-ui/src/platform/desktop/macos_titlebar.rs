//! Public-API macOS transparent-titlebar hit-test shield.
//!
//! When `NSWindow.titlebarAppearsTransparent` is enabled with `NSFullSizeContentViewWindowMask`,
//! AppKit's titlebar drag-region builder ignores `-[NSView mouseDownCanMoveWindow]` on
//! `contentView` subviews (`GPUIView`). Without a private `_opaqueRectForWindowMoveWhenInTitlebar`
//! override, macOS 27 delays single clicks inside the top titlebar band by ~200ms (waiting to
//! disambiguate titlebar double-click zoom) and hijacks 2-3pt pointer jitter into a native window
//! drag before `mouseUp:` can reach buttons or breadcrumbs.
//!
//! AppKit *does* honor the public `-[NSView mouseDownCanMoveWindow]` property on views hosted in a
//! public `NSTitlebarAccessoryViewController`. This module attaches a transparent accessory view
//! covering the titlebar strip to the right of the traffic lights (leaving the top 4pt uncovered
//! for top-edge window resizing), returns `NO` from `mouseDownCanMoveWindow`, and forwards pointer
//! and gesture events straight to `GPUIView`. Empty-space dragging and double-click zoom are then
//! handled explicitly by `page_chrome::chrome_drag_handlers` via `Window::start_window_move` and
//! `Window::titlebar_double_click`.

use gpui::{Context, Window};

/// Lifetime guard keeping window bounds/activation/appearance observers alive while a transparent
/// macOS titlebar window is open.
pub struct TitlebarShield {
    #[cfg(target_os = "macos")]
    inner: macos::MacTitlebarShield,
}

/// Attaches the public titlebar drag-shield to `window` on macOS (no-op on Windows/Linux).
pub fn install_transparent_titlebar_shield<T: 'static>(window: &mut Window, cx: &mut Context<T>) -> Option<TitlebarShield> {
    #[cfg(target_os = "macos")]
    {
        macos::install(window, cx).map(|inner| TitlebarShield { inner })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, cx);
        None
    }
}

impl TitlebarShield {
    /// Re-applies the shield geometry immediately (for example after programmatic window resize).
    pub fn sync(&self) {
        #[cfg(target_os = "macos")]
        self.inner.sync();
    }
}

/// Diagnostic snapshot returned by [`probe_transparent_titlebar`] on a live macOS window.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TitlebarProbeReport {
    pub supported: bool,
    pub window_movable: bool,
    pub shield_installed: bool,
    pub shield_can_move_window: bool,
    pub hit_close_widget: String,
    pub hit_zoom_widget: String,
    pub hit_top_resize_edge: String,
    pub hit_nav_button: String,
    pub hit_empty_chrome: String,
    pub send_event_down_ms: f64,
    pub window_moved_on_3px_jitter: bool,
}

/// Exercises AppKit `NSThemeFrame.hitTest:` and `NSWindow.sendEvent:` (`leftMouseDown` -> 3pt
/// `leftMouseDragged` -> `leftMouseUp` at `(click_x, click_y)` in top-left window coordinates)
/// against the live GPUI window without touching the system cursor or stealing focus.
pub fn probe_transparent_titlebar(click_x: f64, click_y: f64) -> Result<TitlebarProbeReport, String> {
    #[cfg(target_os = "macos")]
    {
        macos::probe(click_x, click_y)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (click_x, click_y);
        Ok(TitlebarProbeReport::default())
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::{c_void, CStr};
    use std::ptr::{self, NonNull};
    use std::rc::Rc;
    use std::sync::Once;
    use std::time::Instant;

    use gpui::{Context, Subscription, Window};
    use objc2::declare::ClassBuilder;
    use objc2::runtime::{AnyClass, AnyObject, Bool, Sel};
    use objc2::{class, msg_send, sel, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSEventType};
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    const GPUI_VIEW_IVAR: &std::ffi::CStr = c"gpuiView";
    const NS_WINDOW_CLOSE_BUTTON: usize = 0;
    const NS_WINDOW_ZOOM_BUTTON: usize = 2;
    const NS_WINDOW_STYLE_MASK_FULL_SCREEN: usize = 1 << 14;
    const NS_LAYOUT_ATTRIBUTE_RIGHT: isize = 2;
    const TOP_RESIZE_EDGE_PT: f64 = 4.0;
    const TRAFFIC_LIGHT_CLEARANCE_PT: f64 = 8.0;

    static REGISTER_CLASS: Once = Once::new();
    static mut SHIELD_CLASS: *const AnyClass = ptr::null();

    fn shield_class() -> &'static AnyClass {
        REGISTER_CLASS.call_once(|| unsafe {
            let mut decl = ClassBuilder::new(c"FlowieTitlebarShieldView", class!(NSView)).expect("register FlowieTitlebarShieldView");
            decl.add_ivar::<*mut c_void>(GPUI_VIEW_IVAR);
            decl.add_method(sel!(mouseDownCanMoveWindow), ret_no as extern "C" fn(_, Sel) -> Bool);
            decl.add_method(sel!(acceptsFirstResponder), ret_no as extern "C" fn(_, Sel) -> Bool);
            decl.add_method(sel!(acceptsFirstMouse:), accepts_first_mouse as extern "C" fn(_, Sel, *mut AnyObject) -> Bool);
            for selector in [
                sel!(mouseDown:),
                sel!(mouseUp:),
                sel!(rightMouseDown:),
                sel!(rightMouseUp:),
                sel!(otherMouseDown:),
                sel!(otherMouseUp:),
                sel!(mouseMoved:),
                sel!(pressureChangeWithEvent:),
                sel!(mouseExited:),
                sel!(magnifyWithEvent:),
                sel!(mouseDragged:),
                sel!(rightMouseDragged:),
                sel!(otherMouseDragged:),
                sel!(scrollWheel:),
                sel!(swipeWithEvent:),
                sel!(flagsChanged:),
            ] {
                decl.add_method(selector, forward_event as extern "C" fn(_, Sel, *mut AnyObject));
            }
            SHIELD_CLASS = decl.register();
        });
        unsafe { &*SHIELD_CLASS }
    }

    extern "C" fn ret_no(_: &AnyObject, _: Sel) -> Bool {
        Bool::NO
    }

    unsafe fn target_gpui_view(this: &AnyObject) -> *mut AnyObject {
        unsafe {
            let ivar = this.class().instance_variable(GPUI_VIEW_IVAR).expect("FlowieTitlebarShieldView gpuiView ivar");
            (*ivar.load::<*mut c_void>(this)).cast::<AnyObject>()
        }
    }

    extern "C" fn accepts_first_mouse(this: &AnyObject, _: Sel, event: *mut AnyObject) -> Bool {
        unsafe {
            let view = target_gpui_view(this);
            if view.is_null() {
                Bool::YES
            } else {
                msg_send![view, acceptsFirstMouse: event]
            }
        }
    }

    extern "C" fn forward_event(this: &AnyObject, selector: Sel, event: *mut AnyObject) {
        unsafe {
            let view = target_gpui_view(this);
            if view.is_null() {
                return;
            }
            if selector == sel!(mouseDown:) {
                let _: () = msg_send![view, mouseDown: event];
            } else if selector == sel!(mouseUp:) {
                let _: () = msg_send![view, mouseUp: event];
            } else if selector == sel!(mouseDragged:) {
                let _: () = msg_send![view, mouseDragged: event];
            } else if selector == sel!(rightMouseDown:) {
                let _: () = msg_send![view, rightMouseDown: event];
            } else if selector == sel!(rightMouseUp:) {
                let _: () = msg_send![view, rightMouseUp: event];
            } else if selector == sel!(rightMouseDragged:) {
                let _: () = msg_send![view, rightMouseDragged: event];
            } else if selector == sel!(otherMouseDown:) {
                let _: () = msg_send![view, otherMouseDown: event];
            } else if selector == sel!(otherMouseUp:) {
                let _: () = msg_send![view, otherMouseUp: event];
            } else if selector == sel!(otherMouseDragged:) {
                let _: () = msg_send![view, otherMouseDragged: event];
            } else if selector == sel!(mouseMoved:) {
                let _: () = msg_send![view, mouseMoved: event];
            } else if selector == sel!(mouseExited:) {
                let _: () = msg_send![view, mouseExited: event];
            } else if selector == sel!(scrollWheel:) {
                let _: () = msg_send![view, scrollWheel: event];
            } else if selector == sel!(magnifyWithEvent:) {
                let _: () = msg_send![view, magnifyWithEvent: event];
            } else if selector == sel!(swipeWithEvent:) {
                let _: () = msg_send![view, swipeWithEvent: event];
            } else if selector == sel!(pressureChangeWithEvent:) {
                let _: () = msg_send![view, pressureChangeWithEvent: event];
            } else if selector == sel!(flagsChanged:) {
                let _: () = msg_send![view, flagsChanged: event];
            }
        }
    }

    struct ShieldRefs {
        ns_window: NonNull<AnyObject>,
        shield_vc: NonNull<AnyObject>,
        shield_view: NonNull<AnyObject>,
    }

    impl ShieldRefs {
        fn sync(&self) {
            unsafe {
                let ns_window = self.ns_window.as_ptr();
                let shield_vc = self.shield_vc.as_ptr();
                let shield_view = self.shield_view.as_ptr();

                let style_mask: usize = msg_send![ns_window, styleMask];
                if (style_mask & NS_WINDOW_STYLE_MASK_FULL_SCREEN) != 0 {
                    let _: () = msg_send![shield_vc, setHidden: Bool::YES];
                    return;
                }

                let close_btn: *mut AnyObject = msg_send![ns_window, standardWindowButton: NS_WINDOW_CLOSE_BUTTON];
                let zoom_btn: *mut AnyObject = msg_send![ns_window, standardWindowButton: NS_WINDOW_ZOOM_BUTTON];
                if close_btn.is_null() || zoom_btn.is_null() {
                    return;
                }
                let titlebar_view: *mut AnyObject = msg_send![close_btn, superview];
                if titlebar_view.is_null() {
                    return;
                }
                let titlebar_container: *mut AnyObject = msg_send![titlebar_view, superview];
                if titlebar_container.is_null() {
                    return;
                }

                let container_frame: NSRect = msg_send![titlebar_container, frame];
                let zoom_frame: NSRect = msg_send![zoom_btn, frame];

                // Ensure NSTitlebarView spans the full resized NSTitlebarContainerView height (38pt)
                // so the accessory clip view isn't clipped to AppKit's default 28pt bar height.
                let mut tv_frame: NSRect = msg_send![titlebar_view, frame];
                if (tv_frame.size.width - container_frame.size.width).abs() > 0.5
                    || (tv_frame.size.height - container_frame.size.height).abs() > 0.5
                    || tv_frame.origin.x != 0.0
                    || tv_frame.origin.y != 0.0
                {
                    tv_frame.origin = NSPoint::new(0.0, 0.0);
                    tv_frame.size = container_frame.size;
                    let _: () = msg_send![titlebar_view, setFrame: tv_frame];
                }

                let shield_x = (zoom_frame.origin.x + zoom_frame.size.width + TRAFFIC_LIGHT_CLEARANCE_PT).max(0.0);
                let shield_w = (container_frame.size.width - shield_x).max(0.0);
                let shield_h = (container_frame.size.height - TOP_RESIZE_EDGE_PT).max(0.0);

                let _: () = msg_send![shield_vc, setHidden: Bool::NO];
                let _: () = msg_send![shield_view, setHidden: Bool::NO];
                let _: () = msg_send![
                    shield_view,
                    setFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(shield_w, shield_h))
                ];
                let clip_view: *mut AnyObject = msg_send![shield_view, superview];
                if !clip_view.is_null() {
                    let _: () = msg_send![
                        clip_view,
                        setFrame: NSRect::new(NSPoint::new(shield_x, 0.0), NSSize::new(shield_w, shield_h))
                    ];
                }
            }
        }
    }

    pub(super) struct MacTitlebarShield {
        refs: Rc<ShieldRefs>,
        _subscriptions: Vec<Subscription>,
    }

    impl MacTitlebarShield {
        pub(super) fn sync(&self) {
            self.refs.sync();
        }
    }

    impl Drop for MacTitlebarShield {
        fn drop(&mut self) {
            unsafe {
                let shield_view = self.refs.shield_view.as_ptr();
                if let Some(ivar) = (*shield_view).class().instance_variable(GPUI_VIEW_IVAR) {
                    *ivar.load_ptr::<*mut c_void>(&*shield_view) = ptr::null_mut();
                }
            }
        }
    }

    unsafe fn window_has_shield(ns_window: *mut AnyObject, cls: &AnyClass) -> bool {
        unsafe {
            let vcs: *mut AnyObject = msg_send![ns_window, titlebarAccessoryViewControllers];
            if vcs.is_null() {
                return false;
            }
            let count: usize = msg_send![vcs, count];
            for i in 0..count {
                let vc: *mut AnyObject = msg_send![vcs, objectAtIndex: i];
                if vc.is_null() {
                    continue;
                }
                let view: *mut AnyObject = msg_send![vc, view];
                if !view.is_null() {
                    let matches: Bool = msg_send![view, isKindOfClass: cls];
                    if matches == Bool::YES {
                        return true;
                    }
                }
            }
            false
        }
    }

    unsafe fn find_unshielded_gpui_window(mtm: MainThreadMarker, shield_cls: &AnyClass) -> Option<(*mut AnyObject, *mut AnyObject)> {
        unsafe {
            let gpui_win_cls = AnyClass::get(c"GPUIWindow")?;
            let gpui_view_cls = AnyClass::get(c"GPUIView")?;
            let app = NSApplication::sharedApplication(mtm);
            let windows: *mut AnyObject = msg_send![&*app, windows];
            if windows.is_null() {
                return None;
            }
            let count: usize = msg_send![windows, count];
            for i in (0..count).rev() {
                let win: *mut AnyObject = msg_send![windows, objectAtIndex: i];
                if win.is_null() {
                    continue;
                }
                let is_gpui_win: Bool = msg_send![win, isKindOfClass: gpui_win_cls];
                let is_panel: Bool = msg_send![win, isKindOfClass: class!(NSPanel)];
                if is_gpui_win != Bool::YES || is_panel == Bool::YES || window_has_shield(win, shield_cls) {
                    continue;
                }
                let content_view: *mut AnyObject = msg_send![win, contentView];
                if content_view.is_null() {
                    continue;
                }
                let subviews: *mut AnyObject = msg_send![content_view, subviews];
                if subviews.is_null() {
                    continue;
                }
                let sub_count: usize = msg_send![subviews, count];
                for j in 0..sub_count {
                    let sub: *mut AnyObject = msg_send![subviews, objectAtIndex: j];
                    if !sub.is_null() {
                        let is_gpui_view: Bool = msg_send![sub, isKindOfClass: gpui_view_cls];
                        if is_gpui_view == Bool::YES {
                            return Some((win, sub));
                        }
                    }
                }
            }
            None
        }
    }

    pub(super) fn install<T: 'static>(window: &mut Window, cx: &mut Context<T>) -> Option<MacTitlebarShield> {
        let mtm = MainThreadMarker::new()?;
        let cls = shield_class();
        let (ns_window, gpui_view) = unsafe { find_unshielded_gpui_window(mtm, cls)? };

        let (shield_vc, shield_view) = unsafe {
            let view: *mut AnyObject = msg_send![cls, alloc];
            let view: *mut AnyObject = msg_send![view, initWithFrame: NSRect::ZERO];
            if view.is_null() {
                return None;
            }
            (*view)
                .class()
                .instance_variable(GPUI_VIEW_IVAR)
                .expect("FlowieTitlebarShieldView gpuiView ivar")
                .load_ptr::<*mut c_void>(&*view)
                .write(gpui_view.cast());
            let view: *mut AnyObject = msg_send![view, autorelease];

            let vc: *mut AnyObject = msg_send![class!(NSTitlebarAccessoryViewController), alloc];
            let vc: *mut AnyObject = msg_send![vc, init];
            if vc.is_null() {
                return None;
            }
            let _: () = msg_send![vc, setView: view];
            let _: () = msg_send![vc, setLayoutAttribute: NS_LAYOUT_ATTRIBUTE_RIGHT];
            let vc: *mut AnyObject = msg_send![vc, autorelease];

            // Note: GPUIWindow overrides `addTitlebarAccessoryViewController:` to hide automatic
            // tab-bar accessories and zero their height; `refs.sync()` immediately unhides and
            // sizes our shield view right afterwards.
            let _: () = msg_send![ns_window, addTitlebarAccessoryViewController: vc];
            (NonNull::new(vc)?, NonNull::new(view)?)
        };

        let refs = Rc::new(ShieldRefs { ns_window: NonNull::new(ns_window)?, shield_vc, shield_view });
        refs.sync();

        let sub_bounds = {
            let refs = Rc::clone(&refs);
            cx.observe_window_bounds(window, move |_, window, cx| {
                refs.sync();
                let refs_deferred = Rc::clone(&refs);
                window.defer(cx, move |_, _| refs_deferred.sync());
            })
        };
        let sub_active = {
            let refs = Rc::clone(&refs);
            cx.observe_window_activation(window, move |_, window, cx| {
                refs.sync();
                let refs_deferred = Rc::clone(&refs);
                window.defer(cx, move |_, _| refs_deferred.sync());
            })
        };
        let sub_appearance = {
            let refs = Rc::clone(&refs);
            cx.observe_window_appearance(window, move |_, window, cx| {
                refs.sync();
                let refs_deferred = Rc::clone(&refs);
                window.defer(cx, move |_, _| refs_deferred.sync());
            })
        };

        let refs_init = Rc::clone(&refs);
        window.defer(cx, move |_, _| refs_init.sync());

        Some(MacTitlebarShield { refs, _subscriptions: vec![sub_bounds, sub_active, sub_appearance] })
    }

    unsafe fn class_name_of(obj: *mut AnyObject) -> String {
        if obj.is_null() {
            return "nil".into();
        }
        unsafe { CStr::from_ptr((*obj).class().name().as_ptr()).to_string_lossy().into_owned() }
    }

    pub(super) fn probe(click_x: f64, click_y: f64) -> Result<super::TitlebarProbeReport, String> {
        let mtm = MainThreadMarker::new().ok_or_else(|| "must run on AppKit main thread".to_string())?;
        let cls = shield_class();
        unsafe {
            let gpui_win_cls = AnyClass::get(c"GPUIWindow").ok_or_else(|| "GPUIWindow class missing".to_string())?;
            let app = NSApplication::sharedApplication(mtm);
            let windows: *mut AnyObject = msg_send![&*app, windows];
            if windows.is_null() {
                return Err("NSApp.windows returned nil".into());
            }
            let count: usize = msg_send![windows, count];
            let mut target_win: *mut AnyObject = ptr::null_mut();
            let mut found_shield: *mut AnyObject = ptr::null_mut();
            for i in (0..count).rev() {
                let win: *mut AnyObject = msg_send![windows, objectAtIndex: i];
                if win.is_null() {
                    continue;
                }
                let is_gpui: Bool = msg_send![win, isKindOfClass: gpui_win_cls];
                let is_panel: Bool = msg_send![win, isKindOfClass: class!(NSPanel)];
                if is_gpui == Bool::YES && is_panel != Bool::YES {
                    target_win = win;
                    let vcs: *mut AnyObject = msg_send![win, titlebarAccessoryViewControllers];
                    if !vcs.is_null() {
                        let vc_count: usize = msg_send![vcs, count];
                        for k in 0..vc_count {
                            let vc: *mut AnyObject = msg_send![vcs, objectAtIndex: k];
                            if !vc.is_null() {
                                let v: *mut AnyObject = msg_send![vc, view];
                                if !v.is_null() {
                                    let is_shield: Bool = msg_send![v, isKindOfClass: cls];
                                    if is_shield == Bool::YES {
                                        found_shield = v;
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    break;
                }
            }
            if target_win.is_null() {
                return Err("no live GPUIWindow found".into());
            }

            let win_frame: NSRect = msg_send![target_win, frame];
            let win_h = win_frame.size.height;
            let content_view: *mut AnyObject = msg_send![target_win, contentView];
            let theme_frame: *mut AnyObject = msg_send![content_view, superview];
            if theme_frame.is_null() {
                return Err("NSThemeFrame missing".into());
            }

            let hit_at = |x: f64, y_from_top: f64| -> String {
                let pt = NSPoint::new(x, win_h - y_from_top);
                let hit: *mut AnyObject = msg_send![theme_frame, hitTest: pt];
                class_name_of(hit)
            };

            let movable: Bool = msg_send![target_win, isMovable];
            let shield_can_move: Bool = if found_shield.is_null() { Bool::YES } else { msg_send![found_shield, mouseDownCanMoveWindow] };

            let hit_close_widget = hit_at(20.0, 19.0);
            let hit_zoom_widget = hit_at(60.0, 19.0);
            let hit_top_resize_edge = hit_at(300.0, 2.0);
            let hit_nav_button = hit_at(click_x, click_y);
            let hit_empty_chrome = hit_at((win_frame.size.width * 0.5).max(200.0), 19.0);

            let win_num: isize = msg_send![target_win, windowNumber];
            let loc0 = NSPoint::new(click_x, win_h - click_y);
            let loc_drag = NSPoint::new(click_x + 3.0, win_h - click_y);

            let make_ev = |ty: NSEventType, loc: NSPoint, ts: f64, pressure: f32| -> Result<*mut AnyObject, String> {
                let ev: *mut AnyObject = msg_send![
                    class!(NSEvent),
                    mouseEventWithType: ty,
                    location: loc,
                    modifierFlags: 0usize,
                    timestamp: ts,
                    windowNumber: win_num,
                    context: ptr::null_mut::<AnyObject>(),
                    eventNumber: 4200isize,
                    clickCount: 1isize,
                    pressure: pressure
                ];
                if ev.is_null() {
                    Err("failed to construct synthetic NSEvent".into())
                } else {
                    Ok(ev)
                }
            };

            let down = make_ev(NSEventType::LeftMouseDown, loc0, 1.0, 1.0)?;
            let drag = make_ev(NSEventType::LeftMouseDragged, loc_drag, 1.004, 1.0)?;
            let up = make_ev(NSEventType::LeftMouseUp, loc_drag, 1.008, 0.0)?;

            let origin_before = win_frame.origin;
            let t0 = Instant::now();
            let _: () = msg_send![target_win, sendEvent: down];
            let send_event_down_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let _: () = msg_send![target_win, sendEvent: drag];
            let _: () = msg_send![target_win, sendEvent: up];
            let frame_after: NSRect = msg_send![target_win, frame];
            let moved = (frame_after.origin.x - origin_before.x).abs() > 0.5 || (frame_after.origin.y - origin_before.y).abs() > 0.5;

            Ok(super::TitlebarProbeReport {
                supported: true,
                window_movable: movable == Bool::YES,
                shield_installed: !found_shield.is_null(),
                shield_can_move_window: shield_can_move == Bool::YES,
                hit_close_widget,
                hit_zoom_widget,
                hit_top_resize_edge,
                hit_nav_button,
                hit_empty_chrome,
                send_event_down_ms,
                window_moved_on_3px_jitter: moved,
            })
        }
    }
}
