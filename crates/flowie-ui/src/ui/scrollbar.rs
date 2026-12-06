//! macOS overlay scrollbars: a thin thumb at the right edge that shows while
//! the content scrolls or the pointer is over it, then fades. It widens on
//! hover, and it can be dragged or clicked to jump.
//!
//! Put `scrollbar(..)` as the last child of a `relative()` box that has the
//! scrolling area's size (not inside the scrolling element itself).

use std::time::Duration;

use crate::platform::Instant;

use gpui::{
    canvas, div, fill, point, prelude::*, px, size, AnyElement, App, Bounds, DispatchPhase, ElementId, Hsla, IntoElement, ListState,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollHandle, StyleRefinement, Window,
};

use crate::ui::theme::{ActiveTheme, Theme};

/// A scroll position the caller keeps itself (the outline's height map), for content
/// whose full height the scrolling element can't know.
pub trait ScrollModel {
    /// How far the content is scrolled, ≥ 0.
    fn top(&self) -> f64;
    /// How far it can scroll. Document-space pixels can exceed the precision of GPUI's `Pixels`.
    fn max(&self) -> f64;
    /// Scroll to `top` (clamped to 0…max by the caller).
    fn set_top(&self, top: f64);
    /// A thumb drag starts or ends.
    fn drag(&self, _on: bool) {}
    /// Monotonic `(scroll_epoch, reset_epoch)` for callers whose `top`/`max` can shift during
    /// background height refinement. Bumping `scroll_epoch` wakes and updates the thumb; bumping
    /// `reset_epoch` refreshes it silently; background drift while lingering keeps the thumb still.
    fn activity(&self) -> Option<(u64, u64)> {
        None
    }
}

/// What scrolls: a scrolling div, a `list`, or a model of either.
#[derive(Clone)]
pub enum Source {
    Handle(ScrollHandle),
    List(ListState),
    Model(std::rc::Rc<dyn ScrollModel>),
}

impl From<std::rc::Rc<dyn ScrollModel>> for Source {
    fn from(m: std::rc::Rc<dyn ScrollModel>) -> Self {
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
    /// How far the content is scrolled, ≥ 0.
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
            Source::List(l) if top == 0. => l.scroll_to(gpui::ListOffset { item_ix: 0, offset_in_item: Pixels::ZERO }),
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
    state: gpui::Entity<State>,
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

pub fn scrollbar(id: impl Into<ElementId>, source: impl Into<Source>, theme: Theme) -> impl IntoElement {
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
                #[cfg(feature = "screenshots")]
                crate::ui::probe::animating();
            }
            let fg: Hsla = if theme.dark { gpui::white() } else { gpui::black() };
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

/// A `relative` box holding `scroller` and its overlay scrollbar (`RenderOnce`).
#[derive(IntoElement)]
pub struct ScrollArea {
    id: ElementId,
    source: Source,
    scroller: AnyElement,
    style: StyleRefinement,
}

impl ScrollArea {
    pub fn new(id: impl Into<ElementId>, source: impl Into<Source>, scroller: impl IntoElement) -> Self {
        Self { id: id.into(), source: source.into(), scroller: scroller.into_any_element(), style: StyleRefinement::default() }
    }
}

impl Styled for ScrollArea {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for ScrollArea {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let mut base = div().relative().child(self.scroller).child(scrollbar(self.id, self.source, theme));
        base.style().refine(&self.style);
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};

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
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().relative().size_full().children(self.0.clone().map(|m| scrollbar("bar", m as Rc<dyn ScrollModel>, Theme::light())))
        }
    }

    #[gpui::test]
    fn dragging_a_long_document_preserves_the_grab_and_reaches_both_ends(cx: &mut gpui::TestAppContext) {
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

    #[gpui::test]
    fn scrollbar_ignores_background_drift_and_wakes_only_on_scroll_epoch(cx: &mut gpui::TestAppContext) {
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

        struct ActivityView(Rc<ActivityModel>, gpui::Entity<Option<gpui::Entity<State>>>);
        impl Render for ActivityView {
            fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
                let state = window.use_keyed_state("act-bar", cx, |_, _| State::default());
                self.1.update(cx, |slot, _| *slot = Some(state));
                div().relative().size_full().child(scrollbar("act-bar", self.0.clone() as Rc<dyn ScrollModel>, Theme::light()))
            }
        }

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

        // A real scroll wakes the scrollbar and snapshots metrics.
        model.top.set(1200.);
        model.max.set(9000.);
        model.scroll_epoch.set(2);
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        state.read_with(cx, |s, _| {
            assert!(s.shown_at.is_some());
            assert_eq!(s.display_metrics, Some((1200., 9000.)));
        });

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
