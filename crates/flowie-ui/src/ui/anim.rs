//! Approved Paper motion tokens, cubic-bezier easing, and generic animation
//! helpers (`flowie-ui`).
//!
//! Parameters match the approved `motion.json` v1 specification and
//! `docs/motion-design.md`:
//! - `PRESET` ("Paper"): 240ms `ease-in-out`, 8px travel, 0.32 initial opacity,
//!   0.98 initial scale, 0 spring.
//! - `RAIL_MOTION`: desktop open 220ms `[0.32, 0.14, 0.24, 1]`, close 175ms
//!   `[0.32, 0.05, 0.36, 1]`, narrow drawer 235ms `[0.29, 0.21, 0.24, 1]`.
//! - `SCROLL_MOTION`: wheel 115ms, page 185ms (0.86 viewport fraction), jump
//!   265ms, `easeOutCubic`.
//!
//! Views request animation frames only while a tween is running so idle CPU
//! stays at zero, and reduced motion snaps every transition to its final state.

use std::collections::HashMap;
use std::hash::Hash;
use std::time::Duration;

use gpui::{px, Styled};

use crate::platform::{prefers_reduced_motion, Instant};

/// Approved `motion.json` schema version.
pub const MOTION_VERSION: u32 = 1;

/// Cubic Bézier timing curve `cubic-bezier(x1, y1, x2, y2)` with fixed endpoints
/// `(0, 0)` and `(1, 1)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicBezier {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

impl CubicBezier {
    pub const LINEAR: Self = Self::new(0.0, 0.0, 1.0, 1.0);
    /// Standard CSS `ease-in-out` used by `motion.json` `preset.curve`.
    pub const EASE_IN_OUT: Self = Self::new(0.42, 0.0, 0.58, 1.0);
    /// Cubic ease-out approximation matching `1 - (1 - t)^3`.
    pub const EASE_OUT_CUBIC: Self = Self::new(0.33, 1.0, 0.68, 1.0);
    /// Desktop sidebar open (`railMotion.open.curve`).
    pub const RAIL_OPEN: Self = Self::new(0.32, 0.14, 0.24, 1.0);
    /// Desktop sidebar & drawer close (`railMotion.close.curve`).
    pub const RAIL_CLOSE: Self = Self::new(0.32, 0.05, 0.36, 1.0);
    /// Narrow-window drawer open (`railMotion.drawer.curve`).
    pub const RAIL_DRAWER: Self = Self::new(0.29, 0.21, 0.24, 1.0);
    /// Decelerating float curve for anchored menus and popovers (`docs/motion-design.md`).
    pub const FLOAT_DECEL: Self = Self::new(0.20, 0.67, 0.24, 1.0);
    /// Subtree height fold/unfold curve (`docs/motion-design.md`).
    pub const FOLD_BRANCH: Self = Self::new(0.26, 0.58, 0.28, 1.0);
    /// Fold disclosure chevron rotation curve (`docs/motion-design.md`).
    pub const FOLD_CHEVRON: Self = Self::new(0.20, 0.65, 0.30, 1.0);

    pub const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self { x1, y1, x2, y2 }
    }

    pub const fn points(self) -> [f32; 4] {
        [self.x1, self.y1, self.x2, self.y2]
    }

    #[inline]
    fn sample_axis(p1: f32, p2: f32, u: f32) -> f32 {
        let a = 1.0 - 3.0 * p2 + 3.0 * p1;
        let b = 3.0 * p2 - 6.0 * p1;
        let c = 3.0 * p1;
        ((a * u + b) * u + c) * u
    }

    #[inline]
    fn sample_axis_deriv(p1: f32, p2: f32, u: f32) -> f32 {
        let a = 1.0 - 3.0 * p2 + 3.0 * p1;
        let b = 3.0 * p2 - 6.0 * p1;
        let c = 3.0 * p1;
        (3.0 * a * u + 2.0 * b) * u + c
    }

    /// Evaluates the curve at normalized time `t` in `0.0..=1.0`.
    pub fn sample(self, t: f32) -> f32 {
        if t <= 0.0 || !t.is_finite() {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        if self == Self::LINEAR {
            return t;
        }

        // Solve B_x(u) = t via Newton-Raphson, falling back to bisection when the
        // derivative flattens or steps outside [0, 1].
        let mut u = t;
        let mut lo = 0.0_f32;
        let mut hi = 1.0_f32;
        for _ in 0..8 {
            let x = Self::sample_axis(self.x1, self.x2, u);
            let err = x - t;
            if err.abs() < 1e-6 {
                return Self::sample_axis(self.y1, self.y2, u);
            }
            if err < 0.0 {
                lo = u;
            } else {
                hi = u;
            }
            let d = Self::sample_axis_deriv(self.x1, self.x2, u);
            if d.abs() > 1e-5 {
                let next = u - err / d;
                if next > lo && next < hi {
                    u = next;
                    continue;
                }
            }
            u = 0.5 * (lo + hi);
        }
        for _ in 0..20 {
            let x = Self::sample_axis(self.x1, self.x2, u);
            let err = x - t;
            if err.abs() < 1e-6 {
                break;
            }
            if err < 0.0 {
                lo = u;
            } else {
                hi = u;
            }
            u = 0.5 * (lo + hi);
        }
        Self::sample_axis(self.y1, self.y2, u)
    }
}

/// Approved entrance/transition preset (`motion.json` -> `preset`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionPreset {
    pub name: &'static str,
    pub duration: Duration,
    pub curve: CubicBezier,
    pub distance: f32,
    pub opacity: f32,
    pub scale: f32,
    pub spring: f32,
}

impl MotionPreset {
    /// Sample an enter transition at normalized linear progress `t` (`0.0..=1.0`).
    /// Reduced motion snaps immediately to [`MotionFrame::SETTLED`].
    pub fn enter_frame(self, t: f32, reduced: bool) -> MotionFrame {
        if reduced || t >= 1.0 {
            return MotionFrame::SETTLED;
        }
        let p = self.curve.sample(t.clamp(0.0, 1.0));
        MotionFrame {
            progress: p,
            opacity: self.opacity + (1.0 - self.opacity) * p,
            offset_px: self.distance * (1.0 - p),
            scale: self.scale + (1.0 - self.scale) * p,
        }
    }

    /// Sample an exit transition at normalized linear progress `t` (`0.0..=1.0`).
    /// Reduced motion snaps immediately to the hidden end state.
    pub fn exit_frame(self, t: f32, reduced: bool) -> MotionFrame {
        if reduced || t >= 1.0 {
            return MotionFrame { progress: 1.0, opacity: 0.0, offset_px: self.distance, scale: self.scale };
        }
        let p = self.curve.sample(t.clamp(0.0, 1.0));
        MotionFrame { progress: p, opacity: (1.0 - p).clamp(0.0, 1.0), offset_px: self.distance * p, scale: 1.0 - (1.0 - self.scale) * p }
    }
}

/// Approved Paper motion preset (`motion.json`, status `"approved"`).
pub const PRESET: MotionPreset = MotionPreset {
    name: "Paper",
    duration: Duration::from_millis(240),
    curve: CubicBezier::EASE_IN_OUT,
    distance: 8.0,
    opacity: 0.32,
    scale: 0.98,
    spring: 0.0,
};

/// Structural sidebar/drawer timing specification (`motion.json` -> `railMotion.*`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RailSpec {
    pub duration: Duration,
    pub curve: CubicBezier,
}

/// Approved sidebar & narrow drawer motion tokens (`motion.json` -> `railMotion`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RailMotion {
    pub open: RailSpec,
    pub close: RailSpec,
    pub drawer: RailSpec,
}

pub const RAIL_MOTION: RailMotion = RailMotion {
    open: RailSpec { duration: Duration::from_millis(220), curve: CubicBezier::RAIL_OPEN },
    close: RailSpec { duration: Duration::from_millis(175), curve: CubicBezier::RAIL_CLOSE },
    drawer: RailSpec { duration: Duration::from_millis(235), curve: CubicBezier::RAIL_DRAWER },
};

/// Fade the incoming form on the shorter rail beat. Keep it legible and
/// stationary throughout, including when stepping through several tabs.
pub const TAB: MotionPreset = MotionPreset {
    name: "Tab",
    duration: RAIL_MOTION.close.duration,
    curve: CubicBezier::EASE_OUT_CUBIC,
    distance: 0.0,
    opacity: 0.82,
    scale: 1.0,
    spring: 0.0,
};

/// New auxiliary pages cover more of the reading pane than a tab. Use a
/// lighter, shorter version of the same stationary fade, never a translation.
pub const PAGE: MotionPreset = MotionPreset { name: "Page", duration: Duration::from_millis(140), opacity: 0.86, ..TAB };

/// Approved discrete scroll timing tokens (`motion.json` -> `scrollMotion`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollMotion {
    pub wheel: Duration,
    pub page: Duration,
    pub jump: Duration,
    pub page_fraction: f32,
}

impl ScrollMotion {
    /// `easeOutCubic` (`1 - (1 - t)^3`) as specified by `scrollMotion.curve`.
    pub fn ease(t: f32) -> f32 {
        ease_out(t)
    }
}

pub const SCROLL_MOTION: ScrollMotion = ScrollMotion {
    wheel: Duration::from_millis(115),
    page: Duration::from_millis(185),
    jump: Duration::from_millis(265),
    page_fraction: 0.86,
};

/// Distance-scaled subtree fold/unfold duration in `105..=225 ms` (`docs/motion-design.md`).
pub fn fold_branch_duration(distance_px: f32) -> Duration {
    let ms = (105.0 + distance_px.abs().sqrt() * 6.0).clamp(105.0, 225.0).round() as u64;
    Duration::from_millis(ms)
}

pub const ROW_IN: Duration = PRESET.duration;
pub const ROW_OUT: Duration = RAIL_MOTION.close.duration;
pub const FOLD_CHEVRON: Duration = Duration::from_millis(145);
pub const ZOOM: Duration = PRESET.duration;
/// The search icon widening into the search box, and back.
pub const SEARCH: Duration = Duration::from_millis(200);
pub const FLAG: Duration = PRESET.duration;
/// Floating surface entrance duration (`PRESET.duration`).
pub const PANEL_ENTER: Duration = PRESET.duration;
/// Quick fade-out duration for dismissed floating layers (`docs/motion-design.md`).
pub const FLOAT_EXIT: Duration = Duration::from_millis(115);

pub fn panel_scrim_fraction(t: f32) -> f32 {
    // Keep a legible separation from the document even on the first frame.
    0.36 + 0.64 * ease_out(t)
}
/// Highlight on rows an agent just changed.
pub const FLASH: Duration = Duration::from_millis(1600);

/// Ease-out cubic (`1 - (1 - t)^3`, matching `scrollMotion.curve = "easeOutCubic"`).
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Ease-in-out cubic.
pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Direction of visual travel for [`apply_enter_motion`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionAxis {
    /// Emerges downward into place (`top: -offset_px -> 0`).
    YDown,
    /// Emerges upward into place (`top: +offset_px -> 0`).
    YUp,
    /// Slides in from the right (`left: +offset_px -> 0`, forward / zoom-in).
    XForward,
    /// Slides in from the left (`left: -offset_px -> 0`, back / zoom-out).
    XBack,
    /// Opacity/scale only, no positional offset.
    None,
}

/// Sampled animation state for one frame of an enter or exit transition.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionFrame {
    /// Eased progress `0.0..=1.0`.
    pub progress: f32,
    /// Effective opacity `0.0..=1.0`.
    pub opacity: f32,
    /// Remaining travel distance in logical pixels (`0.0` when settled on enter).
    pub offset_px: f32,
    /// Uniform scale token (`preset.scale..=1.0`, `1.0` when settled on enter).
    pub scale: f32,
}

impl MotionFrame {
    pub const SETTLED: Self = Self { progress: 1.0, opacity: 1.0, offset_px: 0.0, scale: 1.0 };

    pub fn is_settled(self) -> bool {
        self.progress >= 1.0 && self.opacity >= 1.0 && self.offset_px.abs() < 1e-4
    }

    /// Scrim opacity multiplier starting at `PRESET.opacity` (0.32) and settling at 1.0.
    pub fn scrim_factor(self) -> f32 {
        self.opacity.clamp(0.0, 1.0)
    }
}

/// Applies sampled entrance opacity and relative positional offset to any GPUI
/// [`Styled`] container without disturbing its flex box or hit-test layout.
///
/// When `frame` is already settled, `el` is returned untouched.
pub fn apply_enter_motion<T: Styled>(el: T, frame: MotionFrame, axis: MotionAxis) -> T {
    if frame.is_settled() {
        return el;
    }
    let mut el = el.opacity(frame.opacity);
    match axis {
        MotionAxis::YDown => el = el.relative().top(px(-frame.offset_px)),
        MotionAxis::YUp => el = el.relative().top(px(frame.offset_px)),
        MotionAxis::XForward => el = el.relative().left(px(frame.offset_px)),
        MotionAxis::XBack => el = el.relative().left(px(-frame.offset_px)),
        MotionAxis::None => {}
    }
    el
}

#[derive(Debug, Clone, Copy)]
pub struct Tween {
    start: Instant,
    dur: Duration,
}

impl Tween {
    pub fn new(dur: Duration) -> Self {
        Tween { start: Instant::now(), dur }
    }

    /// Linear progress 0..=1.
    pub fn t(&self) -> f32 {
        if self.dur.is_zero() {
            return 1.0;
        }
        (self.start.elapsed().as_secs_f32() / self.dur.as_secs_f32()).min(1.0)
    }

    pub fn done(&self) -> bool {
        self.start.elapsed() >= self.dur
    }
}

/// Reusable one-shot entrance controller for popovers, menus, palettes, and dialogs.
///
/// Respects [`prefers_reduced_motion`], requests animation frames only while
/// running, and automatically clears its timer once settled for zero idle CPU.
#[derive(Debug, Clone, Copy)]
pub struct EnterAnim {
    tween: Option<Tween>,
    preset: MotionPreset,
}

impl Default for EnterAnim {
    fn default() -> Self {
        Self::settled()
    }
}

impl EnterAnim {
    /// Start an entrance using the approved Paper [`PRESET`], or snap immediately
    /// when reduced motion is enabled.
    pub fn start(cx: &gpui::App) -> Self {
        Self::start_with(PRESET, prefers_reduced_motion(cx))
    }

    /// Pure constructor for custom presets and unit tests.
    pub fn start_with(preset: MotionPreset, reduced: bool) -> Self {
        let tween = (!reduced && !preset.duration.is_zero()).then(|| Tween::new(preset.duration));
        Self { tween, preset }
    }

    /// Already settled (requests no frames).
    pub const fn settled() -> Self {
        Self { tween: None, preset: PRESET }
    }

    pub fn is_running(&self) -> bool {
        self.tween.is_some_and(|t| !t.done())
    }

    /// Immediately snap to the settled end state.
    pub fn finish(&mut self) {
        self.tween = None;
    }

    /// Sample the current frame and request the next animation frame iff still active.
    pub fn sample(&mut self, window: &gpui::Window, cx: &gpui::App) -> MotionFrame {
        // Don't query the platform's accessibility settings on idle renders.
        match self.tween {
            Some(tween) if !tween.done() && !prefers_reduced_motion(cx) => {
                window.request_animation_frame();
                crate::ui::probe::animating();
                self.preset.enter_frame(tween.t(), false)
            }
            _ => {
                self.tween = None;
                MotionFrame::SETTLED
            }
        }
    }

    /// Deterministic sampling at linear progress `t` for unit tests.
    pub fn sample_at(&self, t: f32, reduced: bool) -> MotionFrame {
        if self.tween.is_none() || reduced {
            MotionFrame::SETTLED
        } else {
            self.preset.enter_frame(t, false)
        }
    }
}

/// Reversible 0..=1 scalar tween for structural transitions (desktop sidebar
/// push/pull, narrow drawer slide + scrim fade).
///
/// Re-targeting mid-flight reverses smoothly from the current rendered value
/// without jumping or resetting scroll containers.
#[derive(Debug, Clone, Copy)]
pub struct ReversibleTween {
    from: f32,
    to: f32,
    tween: Option<Tween>,
    curve: CubicBezier,
}

impl ReversibleTween {
    pub const fn settled(value: f32) -> Self {
        Self { from: value, to: value, tween: None, curve: CubicBezier::LINEAR }
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    pub fn is_running(&self) -> bool {
        self.tween.is_some_and(|t| !t.done())
    }

    /// Current eased value at wall-clock time.
    pub fn value(&self) -> f32 {
        match self.tween {
            Some(tween) if !tween.done() => self.value_at(tween.t()),
            _ => self.to,
        }
    }

    /// Deterministic eased value at linear progress `t` (`0.0..=1.0`).
    pub fn value_at(&self, t: f32) -> f32 {
        let p = self.curve.sample(t.clamp(0.0, 1.0));
        self.from + (self.to - self.from) * p
    }

    /// Snap immediately without scheduling any frames.
    pub fn snap(&mut self, value: f32) {
        self.from = value;
        self.to = value;
        self.tween = None;
    }

    /// Transition from the current rendered value to `target` using `spec`.
    /// Under `reduced`, snaps immediately.
    pub fn animate_to(&mut self, target: f32, spec: RailSpec, reduced: bool) {
        let current = self.value();
        let delta = (target - current).abs();
        if reduced || delta < 1e-4 || spec.duration.is_zero() {
            self.snap(target);
            return;
        }
        // Keep full spec duration for complete 0<->1 travels; scale proportionally
        // on mid-flight reversals so short pull-backs stay responsive.
        let scale = delta.clamp(0.35, 1.0);
        let dur = spec.duration.mul_f32(scale);
        self.from = current;
        self.to = target;
        self.curve = spec.curve;
        self.tween = Some(Tween::new(dur));
    }

    /// Sample the current value, requesting an animation frame iff still in flight.
    pub fn sample(&mut self, window: &gpui::Window, cx: &gpui::App) -> f32 {
        if prefers_reduced_motion(cx) {
            self.snap(self.to);
            return self.to;
        }
        match self.tween {
            Some(tween) if !tween.done() => {
                window.request_animation_frame();
                crate::ui::probe::animating();
                self.value_at(tween.t())
            }
            _ => {
                self.snap(self.to);
                self.to
            }
        }
    }
}

/// Discrete smooth-scroll accumulator driven by [`SCROLL_MOTION`] (`easeOutCubic`).
///
/// Conserves the exact total pixel distance across frames, accumulates continuous
/// same-direction wheel ticks from the current rendered position, and stops
/// immediately on reversal or completion so idle CPU stays at zero.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScrollJourney {
    total: f32,
    delivered: f32,
    elapsed: f32,
    duration: f32,
    last_frame: Option<Instant>,
}

impl ScrollJourney {
    pub fn stop(&mut self) {
        self.total = 0.0;
        self.delivered = 0.0;
        self.elapsed = 0.0;
        self.duration = 0.0;
        self.last_frame = None;
    }

    pub fn running(&self) -> bool {
        self.duration > 0.0 && (self.total - self.delivered).abs() > 1e-3
    }

    pub fn remaining(&self) -> f32 {
        if self.running() {
            self.total - self.delivered
        } else {
            0.0
        }
    }

    pub fn take_remaining(&mut self) -> f32 {
        let rem = self.remaining();
        self.stop();
        rem
    }

    /// Add `distance` using the default wheel duration (`SCROLL_MOTION.wheel` = 115ms).
    pub fn push(&mut self, distance: f32) {
        self.push_with(distance, SCROLL_MOTION.wheel);
    }

    /// Add `distance` over `dur`; same-direction triggers extend from the current
    /// rendered position, while opposite-direction triggers replace the old target.
    pub fn push_with(&mut self, distance: f32, dur: Duration) {
        self.push_at_with(distance, dur, Instant::now());
    }

    /// Deterministic clock variant of [`Self::push_with`].
    pub fn push_at_with(&mut self, distance: f32, dur: Duration, now: Instant) {
        if distance.abs() < 1e-3 {
            return;
        }
        let rem = self.remaining();
        let next_total = if rem != 0.0 && (distance > 0.0) == (rem > 0.0) { rem + distance } else { distance };
        // Keep the active frame anchor when re-targeting mid-flight so an input
        // arriving shortly before vsync does not compress the next frame's `dt`.
        let frame_anchor = self.running().then_some(self.last_frame).flatten().unwrap_or(now);
        self.set_at_with(next_total, dur, frame_anchor);
    }

    /// Replace the active scroll journey with a fresh `distance` over `dur`.
    pub fn set_with(&mut self, distance: f32, dur: Duration) {
        self.set_at_with(distance, dur, Instant::now());
    }

    /// Deterministic clock variant of [`Self::set_with`].
    pub fn set_at_with(&mut self, distance: f32, dur: Duration, now: Instant) {
        if distance.abs() < 1e-3 || dur.is_zero() {
            self.stop();
            return;
        }
        self.total = distance;
        self.delivered = 0.0;
        self.elapsed = 0.0;
        self.duration = dur.as_secs_f32();
        self.last_frame = Some(now);
    }

    /// Advance using wall-clock frame delta (clamped to 50ms for hitch resilience).
    pub fn step_with(&mut self, apply: impl FnMut(f32) -> bool) {
        self.step_at_with(Instant::now(), apply);
    }

    /// Deterministic clock variant of [`Self::step_with`].
    pub fn step_at_with(&mut self, now: Instant, apply: impl FnMut(f32) -> bool) {
        if !self.running() {
            return;
        }
        let dt = self.last_frame.map_or(1.0 / 60.0, |t| now.saturating_duration_since(t).as_secs_f32()).min(0.05);
        self.last_frame = Some(now);
        self.step_dt_with(dt, apply);
    }

    /// Deterministic step by `dt` seconds (used by headless stepping and unit tests).
    pub fn step_dt_with(&mut self, dt: f32, mut apply: impl FnMut(f32) -> bool) {
        if !self.running() {
            return;
        }
        self.elapsed += dt.max(0.0);
        let t = (self.elapsed / self.duration).clamp(0.0, 1.0);
        let target = if t >= 1.0 { self.total } else { self.total * ScrollMotion::ease(t) };
        let mut step = target - self.delivered;
        let snap_eps = (self.total.abs() * 0.015).clamp(1e-3, 0.04);
        if (self.total - target).abs() < snap_eps {
            step = self.total - self.delivered;
        }
        if step == 0.0 {
            if t >= 1.0 {
                self.stop();
            }
            return;
        }
        if apply(step) {
            self.delivered += step;
            if t >= 1.0 || (self.total - self.delivered).abs() < 1e-3 {
                self.stop();
            }
        } else {
            self.stop();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    /// Row appearing (height + opacity grow).
    Enter,
    /// Row disappearing (shrink + fade); the row is dropped when done.
    Leave,
    /// Chevron rotation / collapse state change.
    Fold,
    /// Completed state change (strike + fade + checkmark).
    Complete,
    /// Background highlight fading out (rows changed by an agent).
    Flash,
}

pub struct KeyedAnims<K> {
    tweens: HashMap<(K, Channel), Tween>,
}

impl<K> Default for KeyedAnims<K> {
    fn default() -> Self {
        Self { tweens: HashMap::new() }
    }
}

impl<K: Copy + Eq + Hash> KeyedAnims<K> {
    pub fn start(&mut self, id: K, ch: Channel, dur: Duration) {
        self.tweens.insert((id, ch), Tween::new(dur));
    }

    /// Start a keyed tween only when reduced motion is disabled.
    pub fn start_respecting(&mut self, id: K, ch: Channel, dur: Duration, reduced: bool) {
        if !reduced {
            self.start(id, ch, dur);
        }
    }

    /// Linear progress, or None if no tween is running on this channel.
    pub fn t(&self, id: K, ch: Channel) -> Option<f32> {
        self.tweens.get(&(id, ch)).map(Tween::t)
    }

    pub fn is_leaving_done(&self, id: K) -> bool {
        self.tweens.get(&(id, Channel::Leave)).is_none_or(Tween::done)
    }

    pub fn any_running(&self) -> bool {
        self.tweens.values().any(|t| !t.done())
    }

    /// Drop finished tweens, except `Leave` ones (the view removes those rows first).
    pub fn gc(&mut self) {
        self.tweens.retain(|(_, ch), t| *ch == Channel::Leave || !t.done());
    }

    pub fn clear_leave(&mut self, id: K) {
        self.tweens.remove(&(id, Channel::Leave));
    }

    pub fn clear(&mut self) {
        self.tweens.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approved_motion_json_tokens_match_spec() {
        assert_eq!(MOTION_VERSION, 1);

        // preset ("Paper")
        assert_eq!(PRESET.name, "Paper");
        assert_eq!(PRESET.duration, Duration::from_millis(240));
        assert_eq!(PRESET.curve, CubicBezier::EASE_IN_OUT);
        assert_eq!(PRESET.distance, 8.0);
        assert_eq!(PRESET.opacity, 0.32);
        assert_eq!(PRESET.scale, 0.98);
        assert_eq!(PRESET.spring, 0.0);

        // railMotion
        assert_eq!(RAIL_MOTION.open.duration, Duration::from_millis(220));
        assert_eq!(RAIL_MOTION.open.curve.points(), [0.32, 0.14, 0.24, 1.0]);
        assert_eq!(RAIL_MOTION.close.duration, Duration::from_millis(175));
        assert_eq!(RAIL_MOTION.close.curve.points(), [0.32, 0.05, 0.36, 1.0]);
        assert_eq!(RAIL_MOTION.drawer.duration, Duration::from_millis(235));
        assert_eq!(RAIL_MOTION.drawer.curve.points(), [0.29, 0.21, 0.24, 1.0]);

        // scrollMotion
        assert_eq!(SCROLL_MOTION.wheel, Duration::from_millis(115));
        assert_eq!(SCROLL_MOTION.page, Duration::from_millis(185));
        assert_eq!(SCROLL_MOTION.jump, Duration::from_millis(265));
        assert!((SCROLL_MOTION.page_fraction - 0.86).abs() < 1e-6);

        // Derived subtree fold duration clamps to documented 105..=225ms range.
        assert_eq!(fold_branch_duration(0.0), Duration::from_millis(105));
        assert!(fold_branch_duration(100.0) > Duration::from_millis(150));
        assert_eq!(fold_branch_duration(10_000.0), Duration::from_millis(225));
    }

    #[test]
    fn cubic_bezier_curves_are_monotonic_bounded_and_accurate() {
        let curves = [
            CubicBezier::LINEAR,
            CubicBezier::EASE_IN_OUT,
            CubicBezier::EASE_OUT_CUBIC,
            CubicBezier::RAIL_OPEN,
            CubicBezier::RAIL_CLOSE,
            CubicBezier::RAIL_DRAWER,
            CubicBezier::FLOAT_DECEL,
            CubicBezier::FOLD_BRANCH,
            CubicBezier::FOLD_CHEVRON,
        ];
        for curve in curves {
            assert_eq!(curve.sample(-0.5), 0.0);
            assert_eq!(curve.sample(0.0), 0.0);
            assert_eq!(curve.sample(1.0), 1.0);
            assert_eq!(curve.sample(1.5), 1.0);
            assert_eq!(curve.sample(f32::NAN), 0.0);

            let mut prev = 0.0;
            for i in 1..=100 {
                let t = i as f32 / 100.0;
                let y = curve.sample(t);
                assert!(y.is_finite());
                assert!(y >= prev - 1e-5, "curve {curve:?} decreased at t={t}: {prev} -> {y}");
                assert!((0.0..=1.0).contains(&y), "curve {curve:?} out of [0,1] at t={t}: {y}");
                prev = y;
            }
        }

        // CSS ease-in-out is symmetric around (0.5, 0.5).
        assert!((CubicBezier::EASE_IN_OUT.sample(0.5) - 0.5).abs() < 1e-4);
        let a = CubicBezier::EASE_IN_OUT.sample(0.25);
        let b = CubicBezier::EASE_IN_OUT.sample(0.75);
        assert!((a + b - 1.0).abs() < 1e-4);

        // Rail open / drawer decelerate smoothly and surpass linear progress past midpoint.
        assert!(CubicBezier::RAIL_OPEN.sample(0.5) > 0.65);
        assert!(CubicBezier::RAIL_DRAWER.sample(0.5) > 0.65);
        assert!(CubicBezier::RAIL_CLOSE.sample(0.5) > 0.55);
    }

    #[test]
    fn preset_enter_and_exit_frames_follow_paper_tokens_and_reduced_motion() {
        let f0 = PRESET.enter_frame(0.0, false);
        assert_eq!(f0.progress, 0.0);
        assert!((f0.opacity - 0.32).abs() < 1e-5);
        assert!((f0.offset_px - 8.0).abs() < 1e-5);
        assert!((f0.scale - 0.98).abs() < 1e-5);
        assert!(!f0.is_settled());

        let f_mid = PRESET.enter_frame(0.5, false);
        assert!((f_mid.progress - 0.5).abs() < 1e-3);
        assert!((f_mid.opacity - 0.66).abs() < 1e-2);
        assert!((f_mid.offset_px - 4.0).abs() < 1e-2);
        assert!((f_mid.scale - 0.99).abs() < 1e-3);

        let f1 = PRESET.enter_frame(1.0, false);
        assert_eq!(f1, MotionFrame::SETTLED);
        assert!(f1.is_settled());

        // Reduced motion snaps immediately even at t = 0.
        assert_eq!(PRESET.enter_frame(0.0, true), MotionFrame::SETTLED);
        let exit_reduced = PRESET.exit_frame(0.0, true);
        assert_eq!(exit_reduced.opacity, 0.0);
        assert_eq!(exit_reduced.offset_px, PRESET.distance);
    }

    #[test]
    fn tab_fade_keeps_the_form_legible_and_stationary() {
        let first = TAB.enter_frame(0.0, false);
        let middle = TAB.enter_frame(0.5, false);
        assert_eq!(TAB.duration, RAIL_MOTION.close.duration);
        assert!(first.opacity >= 0.8 && first.opacity < middle.opacity && middle.opacity < 1.0);
        assert_eq!((first.offset_px, first.scale), (0.0, 1.0));
        assert_eq!(TAB.enter_frame(1.0, false), MotionFrame::SETTLED);
        assert_eq!(TAB.enter_frame(0.0, true), MotionFrame::SETTLED);
    }

    #[test]
    fn page_fade_is_lighter_and_shorter_than_a_tab_and_never_moves_the_body() {
        let duration = PAGE.duration;
        assert!((120..=160).contains(&duration.as_millis()));
        assert!(duration < TAB.duration);
        let first = PAGE.enter_frame(0.0, false);
        let middle = PAGE.enter_frame(0.5, false);
        assert!(first.opacity >= TAB.opacity && first.opacity < middle.opacity && middle.opacity < 1.0);
        assert_eq!((first.offset_px, first.scale), (0.0, 1.0));
        assert_eq!(PAGE.enter_frame(1.0, false), MotionFrame::SETTLED);
        assert_eq!(PAGE.enter_frame(0.0, true), MotionFrame::SETTLED);
    }

    #[test]
    fn enter_anim_and_reversible_tween_respect_reduced_motion_and_reverse_smoothly() {
        let reduced_enter = EnterAnim::start_with(PRESET, true);
        assert!(!reduced_enter.is_running());
        assert_eq!(reduced_enter.sample_at(0.0, false), MotionFrame::SETTLED);

        let mut active_enter = EnterAnim::start_with(PRESET, false);
        assert!(active_enter.is_running());
        assert!((active_enter.sample_at(0.0, false).opacity - 0.32).abs() < 1e-5);
        assert_eq!(active_enter.sample_at(0.0, true), MotionFrame::SETTLED);
        active_enter.finish();
        assert!(!active_enter.is_running());

        // Reversible tween snaps under reduced motion.
        let mut rail = ReversibleTween::settled(0.0);
        rail.animate_to(1.0, RAIL_MOTION.open, true);
        assert!(!rail.is_running());
        assert_eq!(rail.value(), 1.0);

        // Normal open -> close reversal starts from current value without jumping.
        let mut rail = ReversibleTween::settled(0.0);
        rail.animate_to(1.0, RAIL_MOTION.open, false);
        assert!(rail.is_running());
        assert_eq!(rail.target(), 1.0);
        assert!((rail.value_at(0.0) - 0.0).abs() < 1e-5);
        assert!((rail.value_at(1.0) - 1.0).abs() < 1e-5);
        let mid = rail.value();
        rail.animate_to(0.0, RAIL_MOTION.close, false);
        assert_eq!(rail.target(), 0.0);
        assert!((rail.value_at(0.0) - mid).abs() < 1e-3);
        assert_eq!(rail.value_at(1.0), 0.0);
    }

    #[test]
    fn scroll_journey_conserves_exact_distance_and_stops_cleanly() {
        let mut journey = ScrollJourney::default();
        assert!(!journey.running());

        journey.push_with(240.0, SCROLL_MOTION.wheel);
        assert!(journey.running());
        let mut total = 0.0_f32;
        let mut steps = 0;
        while journey.running() && steps < 64 {
            journey.step_dt_with(1.0 / 60.0, |dy| {
                total += dy;
                true
            });
            steps += 1;
        }
        assert!(!journey.running());
        assert!((total - 240.0).abs() < 1e-3, "expected 240px total, got {total}");

        // Opposite-direction trigger replaces previous target immediately.
        journey.push_with(200.0, SCROLL_MOTION.page);
        journey.push_with(-80.0, SCROLL_MOTION.wheel);
        assert!((journey.remaining() - (-80.0)).abs() < 1e-3);
    }

    #[test]
    fn scroll_journey_resists_input_phase_jitter_at_60_and_120hz_and_smooths_small_increments() {
        for (label, frame_us, min_step_floor) in [("60Hz", 16_667u64, 8.0_f32), ("120Hz", 8_333u64, 3.5_f32)] {
            let t0 = Instant::now();
            // Ticks arrive 2-3ms before vsync frames (31ms, 64ms, 97ms, 130ms).
            let ticks_us = [0u64, 31_000, 64_000, 97_000, 130_000];
            let mut next_tick = 0usize;
            let mut journey = ScrollJourney::default();
            let mut steps = Vec::new();
            let mut frame = 0u64;
            while frame < 45 {
                let f_us = frame * frame_us;
                while next_tick < ticks_us.len() && ticks_us[next_tick] <= f_us {
                    journey.push_at_with(20.0, SCROLL_MOTION.wheel, t0 + Duration::from_micros(ticks_us[next_tick]));
                    next_tick += 1;
                }
                if frame > 0 {
                    let mut dy = 0.0_f32;
                    journey.step_at_with(t0 + Duration::from_micros(f_us), |s| {
                        dy = s;
                        true
                    });
                    if dy != 0.0 {
                        steps.push((f_us, dy));
                    }
                    if next_tick == ticks_us.len() && !journey.running() {
                        break;
                    }
                }
                frame += 1;
            }
            assert!(!journey.running(), "{label}: journey should settle cleanly");
            let total: f32 = steps.iter().map(|s| s.1).sum();
            assert!((total - 100.0).abs() < 1e-3, "{label}: expected 100px total, got {total}");
            // Active tick window (30ms..=150ms) must never dip from input-phase `dt` compression.
            for &(t_us, dy) in &steps {
                if (30_000..=150_000).contains(&t_us) {
                    assert!(dy >= min_step_floor, "{label}: phase-compressed dip at {}ms: {dy}", t_us / 1000);
                }
            }
        }

        // Small increments (0.25px) still ease across multiple frames at 60Hz and 120Hz without snapping on frame 1.
        for (label, dt, min_frames) in [("60Hz", 1.0 / 60.0, 4usize), ("120Hz", 1.0 / 120.0, 8usize)] {
            let mut small = ScrollJourney::default();
            small.push_with(0.25, SCROLL_MOTION.wheel);
            let mut steps = Vec::new();
            for _ in 0..32 {
                if !small.running() {
                    break;
                }
                small.step_dt_with(dt, |d| {
                    steps.push(d);
                    true
                });
            }
            assert!(!small.running(), "{label}: small increment should finish");
            assert!(steps.len() >= min_frames, "{label}: expected >= {min_frames} smooth steps, got {}", steps.len());
            assert!(steps.iter().all(|&s| s > 0.0), "{label}: all steps must be positive");
            let total: f32 = steps.iter().sum();
            assert!((total - 0.25).abs() < 1e-4, "{label}: expected 0.25px total, got {total}");
        }

        // Reversal mid-flight flips direction on the very next frame with exact net displacement.
        let t0 = Instant::now();
        let mut rev = ScrollJourney::default();
        rev.push_at_with(240.0, SCROLL_MOTION.page, t0);
        let mut forward = 0.0_f32;
        for f in 1..=3 {
            rev.step_at_with(t0 + Duration::from_micros(f * 8_333), |d| {
                forward += d;
                true
            });
        }
        assert!(forward > 20.0);
        // Reversal arrives 1ms before frame 4.
        rev.push_at_with(-80.0, SCROLL_MOTION.wheel, t0 + Duration::from_micros(4 * 8_333 - 1_000));
        let mut first_rev = 0.0_f32;
        rev.step_at_with(t0 + Duration::from_micros(4 * 8_333), |d| {
            first_rev = d;
            true
        });
        assert!(first_rev < -12.0, "expected full-frame negative step without dt collapse, got {first_rev}");
        let mut backward = first_rev;
        for f in 5..=30 {
            if !rev.running() {
                break;
            }
            rev.step_at_with(t0 + Duration::from_micros(f * 8_333), |d| {
                backward += d;
                true
            });
        }
        assert!(!rev.running());
        assert!((backward - (-80.0)).abs() < 1e-3, "expected -80px after reversal, got {backward}");
    }

    #[test]
    fn panel_scrim_settles_monotonically() {
        assert_eq!(panel_scrim_fraction(-1.), 0.36);
        assert!(panel_scrim_fraction(0.2) < panel_scrim_fraction(0.5));
        assert_eq!(panel_scrim_fraction(1.), 1.);
        assert_eq!(panel_scrim_fraction(2.), 1.);
    }
}
