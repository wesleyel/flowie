//! Flowie's design tokens.
//!
//! A [`Theme`] is the single value every component reads its look from. It is
//! assembled from four token families, each in its own module:
//!
//! - [`color`]: named colors in three layers (primitives → semantic → outline),
//!   each derived from the ones before it unless a theme names it;
//! - [`typography`]: font families per role and two base sizes (interface,
//!   content) that every text size is a ratio of;
//! - [`metrics`]: corner radii, the control size scale and elevation;
//! - [`registry`]: theme files (built-in and the user's own) and the resolution
//!   of the user's settings into a `Theme`.
//!
//! Components never hard-code a color, size or radius; they read `cx.theme()`.
//! `Theme` is `Copy` so render code can hold it by value across closures.

pub mod color;
pub mod metrics;
pub mod registry;
pub mod typography;

use gpui::{px, App, BoxShadow, Global, Pixels};

pub use color::{Colors, COLOR_TOKENS};
pub use metrics::{ControlMetrics, ControlSize, Elevation, Radii};
pub use registry::{Appearance, ThemeEntry, ThemeOptions, ThemeRegistry, ThemeSpec, ThemeSwatch, ACCENTS, DEFAULT_DARK, DEFAULT_LIGHT};
pub use typography::{
    ContentMetrics, FontSizes, Fonts, TextMetric, CONTENT_SIZES, DEFAULT_CONTENT_SIZE, DEFAULT_UI_SIZE, SYSTEM_UI_FONT, UI_SIZES,
};

/// Global active theme, set by `AppShell` (and scoped per page by `PageHost`).
#[derive(Clone, Copy)]
struct GlobalTheme(Theme);

impl Global for GlobalTheme {}

/// Extension trait giving any `App` (and `Context<T>` via `Deref`) direct access to `cx.theme()`.
pub trait ActiveTheme {
    fn theme(&self) -> Theme;
}

impl ActiveTheme for App {
    fn theme(&self) -> Theme {
        active_theme(self)
    }
}

pub fn active_theme(cx: &App) -> Theme {
    cx.try_global::<GlobalTheme>().map_or_else(Theme::light, |t| t.0)
}

pub fn set_active_theme(theme: Theme, cx: &mut App) {
    cx.set_global(GlobalTheme(theme));
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// The theme file's id (`flowie-light`, `tokyonight`, a user theme's id).
    pub id: &'static str,
    pub name: &'static str,
    pub dark: bool,
    pub colors: Colors,
    pub fonts: Fonts,
    /// Interface text sizes.
    pub font_size: FontSizes,
    /// Outline text sizes and line heights.
    pub content: ContentMetrics,
    pub radius: Radii,
    pub control: ControlMetrics,
    /// Interface size / 13: how far the interface is zoomed.
    pub ui_scale: f32,
}

impl Theme {
    /// The default light theme at default sizes.
    pub fn light() -> Theme {
        ThemeRegistry::builtin().resolve(&ThemeOptions::default())
    }

    /// The default dark theme at default sizes.
    pub fn dark() -> Theme {
        ThemeRegistry::builtin().resolve(&ThemeOptions { dark: true, ..Default::default() })
    }

    /// The window's rem size: 16px at the default interface size, so rem-based spacing
    /// (`gap_2`, `p_3`) grows with the interface size.
    pub fn rem_size(&self) -> Pixels {
        px((16. * self.ui_scale).round())
    }

    pub fn shadow(&self, elevation: Elevation) -> Vec<BoxShadow> {
        metrics::elevation_shadow(elevation, self.dark)
    }

    /// Menus, popovers, sheets and toasts.
    pub fn popover_shadow(&self) -> Vec<BoxShadow> {
        self.shadow(Elevation::Overlay)
    }

    /// The selected segment of a segmented control, push buttons.
    pub fn control_shadow(&self) -> Vec<BoxShadow> {
        self.shadow(Elevation::Raised)
    }

    /// Keyboard focus around a field: a spread shadow, so focus never changes the
    /// field's box.
    pub fn focus_ring(&self) -> Vec<BoxShadow> {
        vec![BoxShadow { spread_radius: px(3.), ..metrics::shadow(0., 0., 0., self.colors.focus) }]
    }
}
