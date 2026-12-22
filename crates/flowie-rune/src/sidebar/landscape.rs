//! Paper's seven original SVG layers from flowie-ui/src/components/landscape.rs.
//! Rune keeps monochrome masks in its icon atlas at the current display scale.
//! The shoreline and toolbar share one opaque colour at every window size.

use rune::{Color, Cx, Easing, El, Icon, el, icon};

use crate::{State, styles::Palette};

const WIDTH: f32 = 260.;
const HEIGHT: f32 = 112.;
const TWILIGHT_MS: f32 = 460.;

const SUN_COLOR: u32 = 0xd78a51;
static SUN: Icon = Icon::svg(
    "paper-sun",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 260 112" width="260" height="112"><circle cx="178" cy="31" r="15" fill="black" opacity=".74"/></svg>"#,
);

static MOON: Icon = Icon::svg(
    "paper-moon",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 260 112" width="260" height="112"><path fill="black" opacity=".58" d="M177.71 17.00A14.0 14.0 0 1 0 189.53 38.94A12.5 12.5 0 1 1 177.71 17.00Z"/></svg>"#,
);

static MIST: Icon = Icon::svg(
    "paper-mist",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 260 112" width="260" height="112"><path fill="black" opacity=".8" d="M128 27h55l-33 2Zm45 10 23-2h29Z"/></svg>"#,
);

static BIRDS: Icon = Icon::svg(
    "paper-birds",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 260 112" width="260" height="112"><path fill="none" stroke="black" stroke-width="1" d="M66 32q4 0 6 3 1-4 5-5m6-8q3 1 4 3 2-4 5-4m-5 16q4 0 5 3 1-3 5-4"/></svg>"#,
);

static HILLS: Icon = Icon::svg(
    "paper-hills",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 260 112" width="260" height="112"><g fill="black"><path opacity=".12" d="M0 47l18-4 28 7 9-2 39 12 18-5 14 2 22-10 16-3 17 6 19-11 7 2 22-12 10 2 21-9v90H0Z"/><path opacity=".2" d="M0 35l23 13 7-1 21 6 14 9 12-1 39 10 35-8 30-2 33-14 24-2 22-9v76H0Z"/><path opacity=".35" d="M0 50l12 6 24 3 23 11 40 4 15 5 63 1-35 5H0Zm260-4-28 15-17-3-30 11-58 5 81 6 52-6Z"/><path opacity=".65" d="M0 64l29 9 8-2 42 17 39 5 8 3-79 16H0Zm260-4-20 2-19 11-37 5-17 6 37 3 22 8-91 17h125Z"/></g></svg>"#,
);

static RIPPLES: Icon = Icon::svg(
    "paper-ripples",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 260 112" width="260" height="112"><path fill="none" stroke="black" stroke-width="1" opacity=".72" d="M112 87h58m-20 4h38m-53 7h33m-51 4h29"/></svg>"#,
);

/// Continuous foreground pine-and-shoreline silhouette bridging the left and right
/// banks below the lake ripples (`y = 87..102`) and filling solidly to `y = 112`
/// so the sidebar tool dock underneath inherits the exact same shore tone with no
/// horizontal seam.
static SHORE: Icon = Icon::svg(
    "paper-shore",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 260 112" width="260" height="112"><path fill="black" d="M0 112V85l9 2 3-8 2 5 3-13 4 15 2-8 3 12 35 11 9-1 17 5Q118 109.5 148 109.5Q178 109.5 204 106L225 97L233 88L236 92L239 76L241 82L244 69L248 87L260 81V112Z"/></svg>"#,
);

fn height(width: f32) -> f32 {
    (width.max(0.) * HEIGHT / WIDTH).round()
}

pub(super) fn visible(width: f32, viewport: f32) -> bool {
    // The Paper rail reserves 240 pt for the outline, 76 for search + dock
    // and a 38 pt title bar. Rune uses the title area for the wordmark.
    let available = viewport - 38.;
    available >= 460. && width > 0. && (available - 76. - height(width)) >= 240.
}

// The original GPUI surfaces are composited in sRGB. Rune stores linear RGB,
// so blend ink in the source colour space before flattening it.
pub(super) fn blend(base: Color, ink: Color, strength: f32) -> Color {
    let a = base.premul_srgb(1.);
    let b = ink.premul_srgb(1.);
    let channel = |i: usize| ((a[i] + (b[i] - a[i]) * strength) * 255.).round() as u8;
    Color::srgb_u8(channel(0), channel(1), channel(2))
}

#[derive(Clone, Copy)]
pub(super) struct Landscape {
    hills: Color,
    pub(super) shore: Color,
}

impl Landscape {
    pub(super) fn new(p: Palette) -> Self {
        let hills = if p.dark { blend(p.rail, p.accent, 0.42) } else { p.accent };
        Self { hills, shore: blend(p.rail, hills, 0.92) }
    }
}

/// Reverse from the current eased position, with Paper's 35% duration floor.
#[derive(Clone, Copy, Debug)]
pub(super) struct Twilight {
    start_ms: i64,
    from: f32,
    to: f32,
}

impl Twilight {
    fn settled(target: f32) -> Self {
        Self { start_ms: 0, from: target, to: target }
    }

    fn sample(&mut self, now: i64, target: f32, reduced: bool) -> (f32, bool) {
        if reduced || now < self.start_ms {
            *self = Self::settled(target);
            return (target, false);
        }
        let duration = TWILIGHT_MS * (self.to - self.from).abs().clamp(0.35, 1.);
        let progress = (now - self.start_ms) as f32 / duration;
        let current = if self.to == self.from || progress >= 1. {
            self.to
        } else {
            self.from + (self.to - self.from) * Easing::EASE_IN_OUT.eval(progress)
        };
        if (current - target).abs() < 1e-4 {
            *self = Self::settled(target);
            return (target, false);
        }
        if target != self.to {
            *self = Self { start_ms: now, from: current, to: target };
        }
        (current, true)
    }
}

fn night(s: &State, cx: &Cx<State>, dark: bool) -> f32 {
    let target = if dark { 1. } else { 0. };
    let now = cx.unix_ms();
    let mut motion = s.sidebar.twilight.get().unwrap_or_else(|| Twilight::settled(target));
    let (value, running) = motion.sample(now, target, cx.is_reduced_motion());
    s.sidebar.twilight.set(Some(motion));
    if running {
        // This view owns the wake. It is cancelled when hidden or settled.
        cx.wake_at_unix(now.saturating_add(8));
    }
    value
}

// Fade out at the translucent ridge before the other body rises.
fn orbit(distance: f32) -> (f32, f32) {
    let t = (distance * 2.).min(1.);
    (18. * t, 1. - t * t)
}

impl Landscape {
    pub(super) fn view(self, s: &State, cx: &Cx<State>, p: Palette, width: f32) -> El {
        let night = night(s, cx, p.dark);
        let unit = width / WIDTH;
        let drift = 4. * night * (1. - night) * unit;
        let h = height(width);
        // Rune centres each non-square viewBox in a square. Undo this
        // letterboxing and overlap the last row of shore with the toolbar.
        let y0 = h + 1. - (width + HEIGHT * unit) * 0.5;
        let layer = |art: &'static Icon, color: Color, x: f32, y: f32| {
            icon(art, width).key(art.name).icon_one_color().color(color).pin(Some(x), Some(y0 + y), None, None)
        };
        // The sampled positions already include easing. A second spring or
        // mount fade here would leave the birds moving after the moon rises.
        let mut sky = el().key("sidebar-landscape").w_full().h(h).instant_changes().clip_soft(0.).a11y_hidden().inert();
        if night < 0.5 {
            let (drop, opacity) = orbit(night);
            sky = sky.child(layer(&SUN, Color::srgb(SUN_COLOR), 0., drop * unit).dim(opacity));
        } else if night > 0.5 {
            let (drop, opacity) = orbit(1. - night);
            // Silhouette the setting moon against the new daylight sky.
            let ink = if p.dark { Color::srgb(0xd8c59e) } else { self.hills };
            sky = sky.child(layer(&MOON, ink, 0., drop * unit).dim(opacity));
        }
        sky.child(layer(&MIST, p.rail, 0., 0.))
            .child(layer(&BIRDS, self.hills, 0., -drift))
            .child(layer(&HILLS, self.hills, 0., 0.))
            .child(layer(&RIPPLES, p.rail, -2. * drift, 0.))
            .child(layer(&SHORE, self.shore, 0., 0.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_art_preserves_viewbox_and_tree_space() {
        for art in [&SUN, &MOON, &MIST, &BIRDS, &HILLS, &RIPPLES, &SHORE] {
            assert_eq!(art.view_box(), Some([0., 0., WIDTH, HEIGHT]));
        }
        assert_eq!(height(260.), 112.);
        assert_eq!(height(240.), 103.);
        assert!(!visible(260., 497.));
        assert!(visible(260., 498.));
        assert!(!visible(360., 498.));
        assert!(visible(322., 640.));
    }

    #[test]
    fn sunset_reverses_in_place_and_stops_under_reduced_motion() {
        let mut t = Twilight::settled(0.);
        assert_eq!(t.sample(0, 1., false), (0., true));
        let (mid, _) = t.sample(230, 1., false);
        assert!((mid - 0.5).abs() < 1e-5);
        assert_eq!(t.sample(230, 0., false), (mid, true));
        assert_eq!(t.sample(460, 0., false), (0., false));
        t.sample(500, 1., false);
        assert_eq!(t.sample(960, 1., false), (1., false));
        assert_eq!(t.sample(970, 0., true), (0., false));
        for step in 0..=100 {
            let value = step as f32 / 100.;
            assert_eq!(orbit(value).1 * orbit(1. - value).1, 0.);
        }
    }

    #[test]
    fn rune_clock_moves_the_sun_birds_and_lake_then_stops() {
        use rune::{Env, Runtime, time::UNIX_EPOCH};
        let mut state = State::demo();
        state.prefs.landscape = true;
        state.prefs.dark = false;
        let mut rt = Runtime::new(state, crate::view, (1100., 710.), Env::new(true, 1.));
        rt.set_strict_keys(true);
        rt.set_wall_time(UNIX_EPOCH);
        rt.frame(0.);
        let sun_y = rt.find("paper-sun").unwrap().1;
        let birds_y = rt.find("paper-birds").unwrap().1;
        let lake_x = rt.find("paper-ripples").unwrap().0;
        rt.state.prefs.dark = true;
        rt.invalidate();
        rt.frame(0.);
        // Step through each stage at normal display cadence.
        for _ in 0..9 {
            rt.frame(1. / 60.);
        }
        assert!(rt.find("paper-sun").unwrap().1 > sun_y);
        assert!(rt.find("paper-birds").unwrap().1 < birds_y);
        assert!(rt.find("paper-ripples").unwrap().0 < lake_x);
        for _ in 0..24 {
            rt.frame(1. / 60.);
        }
        assert!(rt.find("paper-sun").is_none());
        assert!(rt.find("paper-moon").is_some());
        assert_eq!(rt.find("paper-birds").unwrap().1, birds_y);
        rt.set_system_reduced_motion(true);
        rt.state.prefs.dark = false;
        rt.invalidate();
        rt.frame(0.);
        assert_eq!(rt.find("paper-sun").unwrap().1, sun_y);
        assert!(rt.find("paper-moon").is_none());
    }
}
