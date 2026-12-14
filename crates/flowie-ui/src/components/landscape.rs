//! Paper mountain landscape illustration for the sidebar bottom.
//!
//! Ported from Flowie UI Paper's `landscape()` SVG (`viewBox="0 0 260 112"`),
//! rendered as layered monochrome GPUI `svg()` sprites so every layer renders
//! crisply at native DPI, caches in GPUI's sprite atlas, works identically on
//! desktop/headless/wasm, and adapts automatically to light and dark themes.
//!
//! Purely decorative: never allocates an interactive hitbox or blocks pointer
//! events.

use crate::ui::anim::{CubicBezier, RailSpec, ReversibleTween};
use gpui::{div, prelude::*, px, svg, App, Hsla, IntoElement, RenderOnce, Window};

use crate::ui::theme::color::{hex, over};
use crate::ui::theme::{ActiveTheme, Theme};

/// Intrinsic width of Paper's `landscape()` viewBox.
pub const LANDSCAPE_ASPECT_W: f32 = 260.0;
/// Intrinsic height of Paper's `landscape()` viewBox.
pub const LANDSCAPE_ASPECT_H: f32 = 112.0;
/// Minimum viewport height (at `ui_scale = 1.0`) required to display the landscape.
pub const LANDSCAPE_MIN_VIEWPORT_H: f32 = 460.0;
/// Minimum remaining vertical height (at `ui_scale = 1.0`) reserved for the tree
/// list after accounting for search box, landscape, and bottom tool dock.
const MIN_TREE_HEIGHT: f32 = 240.0;
/// Combined approximate vertical chrome for sidebar search box + bottom tool dock
/// at `ui_scale = 1.0`.
const SIDEBAR_CHROME_HEIGHT: f32 = 76.0;

const SUN_COLOR: u32 = 0xd78a51;
const SUN_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 260 112" width="260" height="112"><circle cx="178" cy="31" r="15" fill="black" opacity=".74"/></svg>"#;

const MOON_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 260 112" width="260" height="112"><path fill="black" opacity=".58" d="M177.71 17.00A14.0 14.0 0 1 0 189.53 38.94A12.5 12.5 0 1 1 177.71 17.00Z"/></svg>"#;

const MIST_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 260 112" width="260" height="112"><path fill="black" opacity=".8" d="M128 27h55l-33 2Zm45 10 23-2h29Z"/></svg>"#;

const BIRDS_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 260 112" width="260" height="112"><path fill="none" stroke="black" stroke-width="1" d="M66 32q4 0 6 3 1-4 5-5m6-8q3 1 4 3 2-4 5-4m-5 16q4 0 5 3 1-3 5-4"/></svg>"#;

const HILLS_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 260 112" width="260" height="112"><g fill="black"><path opacity=".12" d="M0 47l18-4 28 7 9-2 39 12 18-5 14 2 22-10 16-3 17 6 19-11 7 2 22-12 10 2 21-9v90H0Z"/><path opacity=".2" d="M0 35l23 13 7-1 21 6 14 9 12-1 39 10 35-8 30-2 33-14 24-2 22-9v76H0Z"/><path opacity=".35" d="M0 50l12 6 24 3 23 11 40 4 15 5 63 1-35 5H0Zm260-4-28 15-17-3-30 11-58 5 81 6 52-6Z"/><path opacity=".65" d="M0 64l29 9 8-2 42 17 39 5 8 3-79 16H0Zm260-4-20 2-19 11-37 5-17 6 37 3 22 8-91 17h125Z"/></g></svg>"#;

const RIPPLES_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 260 112" width="260" height="112"><path fill="none" stroke="black" stroke-width="1" opacity=".72" d="M112 87h58m-20 4h38m-53 7h33m-51 4h29"/></svg>"#;

/// Continuous foreground pine-and-shoreline silhouette bridging the left and right
/// banks below the lake ripples (`y = 87..102`) and filling solidly to `y = 112`
/// so the sidebar tool dock underneath inherits the exact same shore tone with no
/// horizontal seam.
const SHORE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 260 112" width="260" height="112"><path fill="black" d="M0 112V85l9 2 3-8 2 5 3-13 4 15 2-8 3 12 35 11 9-1 17 5Q118 109.5 148 109.5Q178 109.5 204 106L225 97L233 88L236 92L239 76L241 82L244 69L248 87L260 81V112Z"/></svg>"#;

/// Exact rendered height for a given sidebar `width`, preserving Paper's 260:112 aspect ratio.
pub fn landscape_height(width: f32) -> f32 {
    if width <= 0.0 {
        return 0.0;
    }
    (width * LANDSCAPE_ASPECT_H / LANDSCAPE_ASPECT_W).round()
}

/// Whether the sidebar has enough vertical breathing room to display the landscape
/// without crowding the outline tree.
pub fn landscape_visible(sidebar_width: f32, viewport_height: f32, ui_scale: f32) -> bool {
    let k = ui_scale.max(0.5);
    if viewport_height < LANDSCAPE_MIN_VIEWPORT_H * k {
        return false;
    }
    let art_h = landscape_height(sidebar_width);
    art_h > 0.0 && (viewport_height - SIDEBAR_CHROME_HEIGHT * k - art_h) >= MIN_TREE_HEIGHT * k
}

/// Resolved palette for the landscape illustration's layered monochrome sprites.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LandscapePalette {
    pub celestial: Hsla,
    pub hills: Hsla,
    /// Solid foreground shoreline fill continued behind the sidebar tool dock.
    pub shore: Hsla,
    pub side: Hsla,
    pub dark: bool,
}

impl LandscapePalette {
    pub fn resolve(theme: Theme) -> Self {
        let side = theme.colors.input_bg;
        if theme.dark {
            // In dark themes, bright accents would make foreground ridges glow;
            // blend accent gently into the sidebar surface for calm night hills
            // paired with a soft crescent moon.
            let hills = over(side, theme.colors.accent.opacity(0.42));
            let shore = over(side, hills.opacity(0.92));
            Self { celestial: hex(0xd8c59e), hills, shore, side, dark: true }
        } else {
            // Light mode follows Paper's exact warm terracotta sun and accent-tinted pine ridges.
            let hills = theme.colors.accent;
            let shore = over(side, hills.opacity(0.92));
            Self { celestial: hex(SUN_COLOR), hills, shore, side, dark: false }
        }
    }
}

/// Decorative, pointer-transparent Paper mountain landscape for the sidebar.
#[derive(IntoElement)]
pub struct SidebarLandscape {
    width: f32,
}

impl SidebarLandscape {
    pub fn new(width: f32) -> Self {
        Self { width: width.max(0.0) }
    }
}

const TWILIGHT: RailSpec = RailSpec { duration: std::time::Duration::from_millis(460), curve: CubicBezier::EASE_IN_OUT };

// Fade out at the ridge before the other body rises. The ridges are translucent.
fn orbit(distance: f32) -> (f32, f32) {
    let t = (distance * 2.).min(1.);
    (18. * t, 1. - t * t)
}

impl RenderOnce for SidebarLandscape {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let palette = LandscapePalette::resolve(theme);
        let w = self.width;
        let h = landscape_height(w);
        let layer = |bytes: &'static [u8], color: Hsla| svg().data(bytes).absolute().left_0().top_0().w(px(w)).h(px(h)).text_color(color);

        let target = if palette.dark { 1. } else { 0. };
        let state = window.use_keyed_state("sidebar-twilight", cx, |_, _| ReversibleTween::settled(target));
        let night = state.update(cx, |motion, cx| {
            if motion.target() != target {
                motion.animate_to(target, TWILIGHT, crate::platform::prefers_reduced_motion(cx));
            }
            if motion.is_running() {
                motion.sample(window, cx)
            } else {
                target
            }
        });
        // The sky changes immediately. Silhouette the setting moon against daylight.
        let moon = if palette.dark { palette.celestial } else { palette.hills };
        let unit = w / LANDSCAPE_ASPECT_W;
        let drift = 4. * night * (1. - night) * unit;
        let body = |bytes, color: Hsla, distance| {
            let (drop, alpha) = orbit(distance);
            layer(bytes, color.opacity(alpha)).top(px(drop * unit))
        };
        div()
            .relative()
            .flex_none()
            .w(px(w))
            .h(px(h))
            .overflow_hidden()
            .when(night < 0.5, |d| d.child(body(SUN_SVG, hex(SUN_COLOR), night)))
            .when(night > 0.5, |d| d.child(body(MOON_SVG, moon, 1. - night)))
            .child(layer(MIST_SVG, palette.side))
            .child(layer(BIRDS_SVG, palette.hills).top(px(-drift)))
            .child(layer(HILLS_SVG, palette.hills))
            .child(layer(RIPPLES_SVG, palette.side).left(px(-2. * drift)))
            .child(layer(SHORE_SVG, palette.shore))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::Theme;

    #[test]
    fn twilight_reverses_from_either_half_and_can_finish_immediately() {
        for (start, target) in [(0.25, 0.), (0.75, 1.)] {
            let mut motion = ReversibleTween::settled(start);
            motion.animate_to(target, TWILIGHT, false);
            assert_eq!(motion.value_at(0.), start);
            motion.animate_to(target, TWILIGHT, true);
            assert_eq!(motion.value(), target);
            assert!(!motion.is_running());
        }
    }

    #[test]
    fn twilight_hides_each_body_before_the_other_rises() {
        assert_eq!(orbit(0.), (0., 1.));
        assert_eq!(orbit(0.5), (18., 0.));
        for step in 0..=100 {
            let night = step as f32 / 100.;
            assert_eq!(orbit(night).1 * orbit(1. - night).1, 0.);
        }
    }

    #[test]
    fn aspect_height_and_visibility_thresholds_behave_across_window_sizes() {
        assert_eq!(landscape_height(0.0), 0.0);
        assert_eq!(landscape_height(260.0), 112.0);
        assert_eq!(landscape_height(240.0), 103.0);

        // Tall desktop window shows landscape; short window hides it.
        assert!(landscape_visible(240.0, 720.0, 1.0));
        assert!(landscape_visible(240.0, 500.0, 1.0));
        assert!(!landscape_visible(240.0, 420.0, 1.0));
        assert!(!landscape_visible(240.0, 320.0, 1.0));

        // Very wide sidebar on a barely-tall window hides landscape rather than cramping tree rows.
        assert!(!landscape_visible(380.0, 460.0, 1.0));
        assert!(landscape_visible(380.0, 640.0, 1.0));

        // Scaling UI font size scales the minimum height threshold proportionally.
        let large_k = 18.0 / 13.0;
        assert!(!landscape_visible(240.0 * large_k, 580.0, large_k));
        assert!(landscape_visible(240.0 * large_k, 800.0, large_k));
    }

    #[test]
    fn dark_variant_dims_hills_and_uses_moon_palette() {
        let light = LandscapePalette::resolve(Theme::light());
        let dark = LandscapePalette::resolve(Theme::dark());
        assert!(!light.dark);
        assert!(dark.dark);
        assert_eq!(light.celestial, hex(SUN_COLOR));
        assert_eq!(light.hills, Theme::light().colors.accent);
        assert_ne!(dark.celestial, light.celestial);
        assert_ne!(dark.hills, Theme::dark().colors.accent);
        assert_ne!(dark.hills, dark.side);
    }
}
