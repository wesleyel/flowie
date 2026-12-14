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

use gpui::{px, App, BoxShadow, Font, FontFallbacks, Global, Pixels};

pub use color::{Colors, COLOR_TOKENS};
pub use metrics::{
    content_gutter_for, ContentColumnLayout, ControlMetrics, ControlSize, Elevation, Radii, COMPACT_CONTENT_GUTTER, DEFAULT_CONTENT_GUTTER,
    DEFAULT_CONTENT_WIDTH, NARROW_CONTENT_WIDTH,
};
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
    /// Default reading-column maximum width (`ContentWidth::Medium`), in logical pixels.
    pub content_width: f32,
    /// Minimum desktop horizontal gutter on each side of the reading column, scaled with `ui_scale`.
    pub content_gutter: f32,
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

    /// Minimum horizontal gutter on each side of a reading column inside a pane of width `available_w`.
    pub fn content_gutter_for(&self, available_w: f32) -> f32 {
        metrics::content_gutter_for_base(self.content_gutter, available_w, self.ui_scale)
    }

    /// Centered reading-column geometry (`gutter`, `column`, `left`) inside a pane of width `available_w`.
    pub fn content_column(&self, available_w: f32, max_width: Option<f32>) -> ContentColumnLayout {
        ContentColumnLayout::measure_with_gutter(available_w, max_width, self.content_gutter_for(available_w))
    }

    pub fn shadow(&self, elevation: Elevation) -> Vec<BoxShadow> {
        metrics::elevation_shadow(elevation, self.dark)
    }

    /// Menus, popovers, sheets and toasts.
    pub fn popover_shadow(&self) -> Vec<BoxShadow> {
        self.shadow(Elevation::Overlay)
    }

    /// CJK Song / serif fallback chain when `fonts.heading` uses the built-in heading font.
    pub fn heading_fallbacks(&self) -> Option<FontFallbacks> {
        if (self.fonts.heading == crate::platform::HEADING_FONT || self.fonts.heading == "Georgia")
            && !crate::platform::HEADING_FALLBACKS.is_empty()
        {
            Some(FontFallbacks::from_fonts(crate::platform::HEADING_FALLBACKS.iter().map(|s| (*s).to_string()).collect()))
        } else {
            None
        }
    }

    /// Derive a GPUI `Font` for page titles and outline headings from `base`.
    pub fn heading_font(&self, mut base: Font) -> Font {
        base.family = self.fonts.heading.into();
        if let Some(fallbacks) = self.heading_fallbacks() {
            base.fallbacks = Some(fallbacks);
        }
        base
    }
}

impl crate::platform::WindowFrameStyle {
    /// Project minimal window-frame colors from a resolved [`Theme`].
    pub fn from_theme(theme: &Theme) -> Self {
        Self { dark: theme.dark, bg: theme.colors.bg, border: theme.colors.border, divider: theme.colors.divider, text: theme.colors.text }
    }
}
