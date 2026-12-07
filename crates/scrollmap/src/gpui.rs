//! GPUI overlay scrollbar and `ListState` ↔ [`HeightMap`] helpers.
//!
//! Requires the `gpui` Cargo feature.
//!
//! Provides macOS-style overlay scrollbars (a thin thumb at the right edge that appears while
//! content scrolls or the pointer hovers it, widens on hover, supports dragging and track-click
//! jumping, and fades out after lingering) alongside helper functions that translate between
//! GPUI's `ListState` and [`HeightMap`].

use std::rc::Rc;
use std::time::Duration;

#[cfg(not(target_family = "wasm"))]
use std::time::Instant;
#[cfg(target_family = "wasm")]
use web_time::Instant;

use ::gpui::{
    canvas, div, fill, point, prelude::*, px, size, AnyElement, App, Bounds, DispatchPhase, ElementId, Entity, Hsla, IntoElement,
    ListOffset, ListState, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollHandle, StyleRefinement, Window,
};

pub use crate::ScrollModel;
use crate::{HeightMap, ScrollTarget};

/// Appearance and animation hooks for [`scrollbar`] and [`ScrollArea`].
#[derive(Debug, Clone, Copy)]
pub struct ScrollbarStyle {
    /// Base foreground color used for the thumb and hover track (opacity is applied automatically).
    pub fg: Hsla,
    /// Optional frame probe callback invoked when an animation frame is requested during linger/fade.
    pub on_animate: Option<fn()>,
}

impl Default for ScrollbarStyle {
    fn default() -> Self {
        Self::light()
    }
}

impl ScrollbarStyle {
    /// Light-surface preset using black ink for the thumb and track.
    pub fn light() -> Self {
        Self { fg: ::gpui::black(), on_animate: None }
    }

    /// Dark-surface preset using white ink for the thumb and track.
    pub fn dark() -> Self {
        Self { fg: ::gpui::white(), on_animate: None }
    }

    /// Select [`dark`](Self::dark) when `dark` is `true`, otherwise [`light`](Self::light).
    pub fn for_dark(dark: bool) -> Self {
        if dark {
            Self::dark()
        } else {
            Self::light()
        }
    }

    /// Attach a callback invoked whenever the scrollbar requests an animation frame.
    pub fn with_on_animate(mut self, cb: fn()) -> Self {
        self.on_animate = Some(cb);
        self
    }
}

/// What an overlay [`scrollbar`] tracks: a `ScrollHandle`, a `ListState`, or a custom
/// [`ScrollModel`].
#[derive(Clone)]
pub enum Source {
    /// A GPUI scrollable element backed by a `ScrollHandle`.
    Handle(ScrollHandle),
    /// A GPUI virtualized `list` backed by a `ListState`.
    List(ListState),
    /// A caller-maintained [`ScrollModel`], such as a [`HeightMap`]-backed list.
    Model(Rc<dyn ScrollModel>),
}

impl From<Rc<dyn ScrollModel>> for Source {
    fn from(m: Rc<dyn ScrollModel>) -> Self {
        Source::Model(m)
    }
}

impl From<&ScrollHandle> for Source {
    fn from(h: &ScrollHandle) -> Self {
        Source::Handle(h.clone())
    }
}

impl From<&ListState> for Source {
    fn from(l: &ListState) -> Self {
        Source::List(l.clone())
    }
}

impl Source {
    /// How far the content is scrolled, `>= 0`.
    fn top(&self) -> f64 {
        match self {
            Source::Handle(h) => f64::from(-h.offset().y),
            Source::List(l) => f64::from(-l.scroll_px_offset_for_scrollbar().y),
            Source::Model(m) => m.top(),
        }
    }

    fn max(&self) -> f64 {
        match self {
            Source::Handle(h) => f64::from(h.max_offset().y),
            Source::List(l) => f64::from(l.max_offset_for_scrollbar().y),
            Source::Model(m) => m.max(),
        }
    }

    fn set_top(&self, top: f64) {
        let max = self.max();
        let top = top.clamp(0., max);
        match self {
            Source::Handle(h) => h.set_offset(point(h.offset().x, px(-top as f32))),
            // A list knows only the heights of the rows it has drawn and estimates the
            // rest, and drawing the rows it scrolls to corrects the total. So the thumb's
            // place is kept as a fraction of the current total (not pixels of the total
            // when the drag began), and its ends are the page's ends: the end is laid out
            // back from the last row, so it is reached however tall the rows turn out.
            Source::List(l) if top == 0. => l.scroll_to(ListOffset { item_ix: 0, offset_in_item: Pixels::ZERO }),
            Source::List(l) if top == max => l.scroll_to_end(),
            Source::List(l) => l.set_offset_from_scrollbar(point(Pixels::ZERO, px(-top as f32))),
            Source::Model(m) => m.set_top(top),
        }
    }

    fn drag(&self, on: bool) {
        if let Source::Model(m) = self {
            m.drag(on);
        }
    }

    fn activity(&self) -> Option<(u64, u64)> {
        match self {
            Source::Model(m) => m.activity(),
            _ => None,
        }
    }
}

/// Width of the strip that takes the pointer.
const STRIP: f32 = 14.;
const INSET: f32 = 3.;
const THIN: f32 = 6.;
const WIDE: f32 = 9.;
const MIN_THUMB: f32 = 24.;
/// How long the thumb stays after scrolling, then how long it fades.
const LINGER: Duration = Duration::from_millis(900);
const FADE: Duration = Duration::from_millis(300);

#[derive(Default)]
struct State {
    last_top: Option<f64>,
    last_activity: Option<(u64, u64)>,
    display_metrics: Option<(f64, f64)>,
    shown_at: Option<Instant>,
    hovered: bool,
    was_hovered: bool,
    drag: Option<Drag>,
}

fn thumb_alpha(state: &State) -> f32 {
    if state.hovered || state.drag.is_some() {
        return 1.;
    }
    match state.shown_at.map(|t| t.elapsed()) {
        Some(e) if e < LINGER => 1.,
        Some(e) if e < LINGER + FADE => 1. - (e - LINGER).as_secs_f32() / FADE.as_secs_f32(),
        _ => 0.,
    }
}

/// Owning the dragged source pairs freeze/thaw even if the element disappears (e.g. on zoom).
struct Drag {
    source: Source,
    grab: Pixels,
    last_pointer: Pixels,
}

impl Drop for Drag {
    fn drop(&mut self) {
        self.source.drag(false);
    }
}

struct Frame {
    state: Entity<State>,
    /// Thumb top and height, relative to the strip; `None` when nothing overflows.
    thumb: Option<(Pixels, Pixels)>,
    track: Pixels,
    max: f64,
}

fn top_for_pointer(pointer: Pixels, grab: Pixels, track: Pixels, max: f64) -> f64 {
    if track <= Pixels::ZERO {
        return 0.;
    }
    let fraction = (f64::from(pointer) - f64::from(grab)) / f64::from(track);
    max * fraction.clamp(0., 1.)
}

/// Render a macOS-style overlay scrollbar pinned to the right edge of a `relative()` parent.
///
/// Place `scrollbar(..)` as the last child of a `relative()` container sized to the scroll
/// viewport (not inside the scrolling element itself), or use [`ScrollArea`] to wrap both.
pub fn scrollbar(id: impl Into<ElementId>, source: impl Into<Source>, style: ScrollbarStyle) -> impl IntoElement {
    let id = id.into();
    let source = source.into();
    let src = source.clone();
    canvas(
        move |bounds, window, cx| {
            let state = window.use_keyed_state(id, cx, |_, _| State::default());
            let (top, max) = (src.top(), src.max());
            let activity = src.activity();
            let (disp_top, disp_max) = state.update(cx, |s, _| {
                if let Some((scroll_epoch, reset_epoch)) = activity {
                    let visible = thumb_alpha(s) > 0.;
                    let hover_entered = s.hovered && !s.was_hovered;
                    s.was_hovered = s.hovered;
                    match s.last_activity {
                        None => {
                            s.display_metrics = Some((top, max));
                        }
                        Some((prev_scroll, _)) if scroll_epoch != prev_scroll => {
                            s.shown_at = Some(Instant::now());
                            s.display_metrics = Some((top, max));
                        }
                        Some((_, prev_reset))
                            if reset_epoch != prev_reset || s.drag.is_some() || !visible || hover_entered || max <= 0.5 =>
                        {
                            s.display_metrics = Some((top, max));
                        }
                        _ => {}
                    }
                    s.last_activity = Some((scroll_epoch, reset_epoch));
                    s.last_top = Some(top);
                    s.display_metrics.unwrap_or((top, max))
                } else {
                    if s.last_top.is_some_and(|t| (t - top).abs() > 0.5) {
                        s.shown_at = Some(Instant::now());
                    }
                    s.last_top = Some(top);
                    (top, max)
                }
            });
            let view = bounds.size.height;
            if disp_max <= 0.5 || view <= px(2. * INSET + MIN_THUMB) {
                state.update(cx, |s, _| s.drag = None);
                return Frame { state, thumb: None, track: Pixels::ZERO, max: disp_max };
            }
            let room = view - px(2. * INSET);
            let view = f64::from(view);
            let thumb_h = px((f64::from(room) * view / (view + disp_max)) as f32).max(px(MIN_THUMB)).min(room);
            let track = room - thumb_h;
            let y = px(INSET) + px((f64::from(track) * (disp_top / disp_max).clamp(0., 1.)) as f32);
            Frame { state, thumb: Some((y, thumb_h)), track, max: disp_max }
        },
        move |bounds, frame, window, cx| {
            let Some((y, thumb_h)) = frame.thumb else { return };
            let state = frame.state.clone();
            let (active, alpha) = {
                let s = state.read(cx);
                (s.hovered || s.drag.is_some(), thumb_alpha(s))
            };
            if alpha > 0. && !active {
                window.request_animation_frame();
                if let Some(cb) = style.on_animate {
                    cb();
                }
            }
            let fg = style.fg;
            if alpha > 0. {
                let w = px(if active { WIDE } else { THIN });
                if active {
                    // The track, as macOS shows it under the pointer.
                    window.paint_quad(fill(bounds, fg.opacity(0.04)));
                    window.paint_quad(fill(Bounds::new(bounds.origin, size(px(1.), bounds.size.height)), fg.opacity(0.08)));
                }
                let thumb = Bounds::new(point(bounds.right() - px(INSET) - w, bounds.top() + y), size(w, thumb_h));
                let a = if active { 0.5 } else { 0.38 };
                window.paint_quad(fill(thumb, fg.opacity(a * alpha)).corner_radii(w / 2.));
            }

            let (track, max) = (frame.track, frame.max);
            // Where the thumb would be grabbed for a pointer at `py`.
            let top_for = move |py: Pixels, grab: Pixels| top_for_pointer(py - bounds.top() - px(INSET), grab, track, max);

            let st = state.clone();
            let visible = alpha > 0.;
            let s2 = source.clone();
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || ev.button != MouseButton::Left || !bounds.contains(&ev.position) {
                    return;
                }
                if !visible && !st.read(cx).hovered {
                    return;
                }
                let rel = ev.position.y - bounds.top();
                // On the thumb: keep the grab point; on the track: center the thumb there.
                let on_thumb = rel >= y && rel <= y + thumb_h;
                let grab = if on_thumb { rel - y } else { thumb_h / 2. };
                st.update(cx, |s, _| {
                    s.drag = None;
                    s2.drag(true);
                    s.drag = Some(Drag { source: s2.clone(), grab, last_pointer: ev.position.y });
                });
                // Grabbing the thumb without moving must not round-trip through screen coordinates.
                if !on_thumb {
                    s2.set_top(top_for(ev.position.y, grab));
                }
                cx.stop_propagation();
                window.refresh();
            });
            let st = state.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let over = bounds.contains(&ev.position);
                let was = st.read(cx).hovered;
                if st.read(cx).drag.is_some() {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        st.update(cx, |s, _| {
                            if let Some(drag) = &mut s.drag {
                                if ev.position.y != drag.last_pointer {
                                    drag.last_pointer = ev.position.y;
                                    drag.source.set_top(top_for(ev.position.y, drag.grab));
                                }
                            }
                        });
                        window.refresh();
                        cx.stop_propagation();
                        return;
                    }
                    // The mouse-up may have happened outside the window.
                    st.update(cx, |s, _| s.drag = None);
                    window.refresh();
                }
                if over != was {
                    st.update(cx, |s, _| {
                        s.hovered = over;
                        if !over {
                            // Fade out from here, as after a scroll.
                            s.shown_at = Some(Instant::now());
                        }
                    });
                    window.refresh();
                }
            });
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || ev.button != MouseButton::Left {
                    return;
                }
                if state.read(cx).drag.is_some() {
                    state.update(cx, |s, _| {
                        s.drag = None;
                        s.shown_at = Some(Instant::now());
                    });
                    cx.stop_propagation();
                    window.refresh();
                }
            });
        },
    )
    .absolute()
    .top_0()
    .right_0()
    .bottom_0()
    .w(px(STRIP))
}

/// A `relative` box holding `scroller` and its overlay [`scrollbar`] (`RenderOnce`).
#[derive(IntoElement)]
pub struct ScrollArea {
    id: ElementId,
    source: Source,
    scroller: AnyElement,
    scrollbar_style: ScrollbarStyle,
    style: StyleRefinement,
}

impl ScrollArea {
    /// Wrap `scroller` with an overlay scrollbar bound to `source` and styled with `style`.
    pub fn new(id: impl Into<ElementId>, source: impl Into<Source>, scroller: impl IntoElement, style: ScrollbarStyle) -> Self {
        Self {
            id: id.into(),
            source: source.into(),
            scroller: scroller.into_any_element(),
            scrollbar_style: style,
            style: StyleRefinement::default(),
        }
    }
}

impl Styled for ScrollArea {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for ScrollArea {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut base = div().relative().child(self.scroller).child(scrollbar(self.id, self.source, self.scrollbar_style));
        base.style().refine(&self.style);
        base
    }
}

/// Current document-space scroll offset of `list` in pixels, computed through `map`.
pub fn list_scroll_px(map: &HeightMap, list: &ListState) -> f64 {
    let top = list.logical_scroll_top();
    map.scroll_px(top.item_ix, f32::from(top.offset_in_item))
}

/// Maximum document-space scroll offset of `list` for its current viewport height.
pub fn list_max_scroll(map: &HeightMap, list: &ListState) -> f64 {
    map.max_scroll(f64::from(list.viewport_bounds().size.height))
}

/// Scroll `list` to document-space pixel offset `top_px` using `map`.
pub fn scroll_list_to(map: &HeightMap, list: &ListState, top_px: f64) {
    match map.scroll_target(f64::from(list.viewport_bounds().size.height), top_px) {
        ScrollTarget::End => list.scroll_to_end(),
        ScrollTarget::At { item_ix, into } => list.scroll_to(ListOffset { item_ix, offset_in_item: px(into) }),
    }
}

/// Apply a real pixel delta to `list`'s current logical anchor using `map`.
///
/// Returns `false` when the map is frozen, the viewport is empty, or movement has reached either
/// end of the list.
pub fn scroll_list_by(map: &HeightMap, list: &ListState, delta: Pixels) -> bool {
    if map.is_frozen() || list.viewport_bounds().size.height <= Pixels::ZERO {
        return false;
    }
    let max = list_max_scroll(map, list);
    // scroll_to_end() uses a past-the-last-item sentinel until layout resolves it.
    let target = list_scroll_px(map, list).min(max) + f64::from(delta);
    scroll_list_to(map, list, target);
    target > 0. && target < max
}

#[cfg(all(test, feature = "gpui", not(target_family = "wasm")))]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct Model {
        top: Cell<f64>,
        grabbed: Cell<bool>,
    }

    impl ScrollModel for Model {
        fn top(&self) -> f64 {
            self.top.get()
        }
        fn max(&self) -> f64 {
            32_000_000.25
        }
        fn set_top(&self, top: f64) {
            self.top.set(top);
        }
        fn drag(&self, on: bool) {
            self.grabbed.set(on);
        }
    }

    struct View(Option<Rc<Model>>);
    impl Render for View {
        fn render(&mut self, _: &mut Window, _: &mut ::gpui::Context<Self>) -> impl IntoElement {
            div()
                .relative()
                .size_full()
                .children(self.0.clone().map(|m| scrollbar("bar", m as Rc<dyn ScrollModel>, ScrollbarStyle::light())))
        }
    }

    #[::gpui::test]
    fn dragging_a_long_document_preserves_the_grab_and_reaches_both_ends(cx: &mut ::gpui::TestAppContext) {
        let model = Rc::new(Model::default());
        let start = model.max() / 2. + 0.25;
        model.set_top(start);
        let (view, cx) = cx.add_window_view(|_, _| View(Some(model.clone())));
        cx.simulate_resize(size(px(800.), px(600.)));
        cx.run_until_parked();
        let pointer = |y| point(px(796.), px(y));
        cx.simulate_mouse_move(pointer(300.), None, Default::default());
        cx.simulate_mouse_down(pointer(300.), MouseButton::Left, Default::default());
        assert!(model.grabbed.get());
        cx.simulate_mouse_move(pointer(300.), MouseButton::Left, Default::default());
        assert_eq!(model.top(), start);
        cx.simulate_mouse_move(pointer(600.), MouseButton::Left, Default::default());
        assert_eq!(model.top(), model.max());
        cx.simulate_mouse_move(pointer(0.), MouseButton::Left, Default::default());
        assert_eq!(model.top(), 0.);
        cx.simulate_mouse_up(pointer(0.), MouseButton::Left, Default::default());
        assert!(!model.grabbed.get());

        // Navigation can remove the scrollbar without delivering its mouse-up.
        cx.simulate_mouse_move(pointer(12.), None, Default::default());
        cx.simulate_mouse_down(pointer(12.), MouseButton::Left, Default::default());
        assert!(model.grabbed.get());
        view.update(cx, |v, cx| {
            v.0 = None;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
        assert!(!model.grabbed.get());
    }

    #[::gpui::test]
    fn scrollbar_ignores_background_drift_and_wakes_only_on_scroll_epoch(cx: &mut ::gpui::TestAppContext) {
        static ANIM_CALLS: AtomicUsize = AtomicUsize::new(0);
        fn count_animate() {
            ANIM_CALLS.fetch_add(1, Ordering::Relaxed);
        }

        struct ActivityModel {
            top: Cell<f64>,
            max: Cell<f64>,
            scroll_epoch: Cell<u64>,
            reset_epoch: Cell<u64>,
        }

        impl ScrollModel for ActivityModel {
            fn top(&self) -> f64 {
                self.top.get()
            }
            fn max(&self) -> f64 {
                self.max.get()
            }
            fn set_top(&self, top: f64) {
                self.top.set(top);
                self.scroll_epoch.set(self.scroll_epoch.get() + 1);
            }
            fn activity(&self) -> Option<(u64, u64)> {
                Some((self.scroll_epoch.get(), self.reset_epoch.get()))
            }
        }

        struct ActivityView(Rc<ActivityModel>, Entity<Option<Entity<State>>>);
        impl Render for ActivityView {
            fn render(&mut self, window: &mut Window, cx: &mut ::gpui::Context<Self>) -> impl IntoElement {
                let state = window.use_keyed_state("act-bar", cx, |_, _| State::default());
                self.1.update(cx, |slot, _| *slot = Some(state));
                let style = ScrollbarStyle::light().with_on_animate(count_animate);
                div().relative().size_full().child(scrollbar("act-bar", self.0.clone() as Rc<dyn ScrollModel>, style))
            }
        }

        ANIM_CALLS.store(0, Ordering::Relaxed);
        let model =
            Rc::new(ActivityModel { top: Cell::new(500.), max: Cell::new(5000.), scroll_epoch: Cell::new(1), reset_epoch: Cell::new(1) });
        let captured = cx.new(|_| None);
        let (view, cx) = cx.add_window_view(|_, _| ActivityView(model.clone(), captured.clone()));
        cx.simulate_resize(size(px(800.), px(600.)));
        cx.run_until_parked();

        let state = captured.read_with(cx, |s, _| s.clone().unwrap());
        // Initial render and background height drift must not wake the hidden scrollbar.
        model.top.set(900.);
        model.max.set(9000.);
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        state.read_with(cx, |s, _| {
            assert!(s.shown_at.is_none());
            assert_eq!(s.display_metrics, Some((900., 9000.)));
        });
        assert_eq!(ANIM_CALLS.load(Ordering::Relaxed), 0);

        // A real scroll wakes the scrollbar, snapshots metrics, and invokes on_animate.
        model.top.set(1200.);
        model.max.set(9000.);
        model.scroll_epoch.set(2);
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        state.read_with(cx, |s, _| {
            assert!(s.shown_at.is_some());
            assert_eq!(s.display_metrics, Some((1200., 9000.)));
        });
        assert!(ANIM_CALLS.load(Ordering::Relaxed) > 0);

        // Subsequent background height drift while lingering keeps the displayed thumb steady.
        model.top.set(1800.);
        model.max.set(14000.);
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        state.read_with(cx, |s, _| {
            assert_eq!(s.display_metrics, Some((1200., 9000.)));
        });
    }
}
