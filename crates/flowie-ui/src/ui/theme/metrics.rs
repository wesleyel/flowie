//! Shape and size tokens: corner radii, the control size scale and elevation.

use gpui::{point, px, BoxShadow, Hsla, Pixels};

use super::color::black;

/// Corner radii, smallest to largest. A theme may round or square them all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Radii {
    /// Key caps, checkboxes, tags.
    pub sm: Pixels,
    /// Rows, buttons, fields.
    pub md: Pixels,
    /// Cards and toasts.
    pub lg: Pixels,
    /// Menus, popovers and sheets.
    pub xl: Pixels,
}

impl Default for Radii {
    fn default() -> Self {
        Radii { sm: px(4.), md: px(6.), lg: px(10.), xl: px(12.) }
    }
}

impl Radii {
    /// The radius for a child drawn inside a 1px-bordered control (a segment in its
    /// track), so the corners stay concentric.
    pub fn inner(r: Pixels) -> Pixels {
        (r - px(1.)).max(px(0.))
    }
}

/// A rung on the shared control scale. Controls that sit on one row take the same
/// rung, so a button, a field and a segmented control line up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ControlSize {
    /// Dense chrome: toolbars, inline actions.
    Small,
    /// The default for buttons and segmented controls.
    #[default]
    Medium,
    /// Fields, list rows and toolbar buttons.
    Large,
}

/// Control heights for the current interface size (24 / 28 at 13px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlMetrics {
    pub small: Pixels,
    pub medium: Pixels,
    pub large: Pixels,
    /// Glyph size inside icon buttons, per rung.
    pub icon_small: Pixels,
    pub icon_medium: Pixels,
    pub icon_large: Pixels,
}

impl ControlMetrics {
    pub fn from_ui_size(ui_size: f32) -> ControlMetrics {
        let k = ui_size / super::typography::DEFAULT_UI_SIZE;
        let s = |at13: f32| px((at13 * k).round());
        ControlMetrics { small: s(20.), medium: s(24.), large: s(28.), icon_small: s(12.), icon_medium: s(14.), icon_large: s(16.) }
    }

    pub fn height(&self, size: ControlSize) -> Pixels {
        match size {
            ControlSize::Small => self.small,
            ControlSize::Medium => self.medium,
            ControlSize::Large => self.large,
        }
    }

    pub fn icon(&self, size: ControlSize) -> Pixels {
        match size {
            ControlSize::Small => self.icon_small,
            ControlSize::Medium => self.icon_medium,
            ControlSize::Large => self.icon_large,
        }
    }

    /// Push buttons.
    pub fn button(&self) -> Pixels {
        self.medium
    }

    /// List rows and text fields.
    pub fn row(&self) -> Pixels {
        self.large
    }
}

/// How far a surface sits above the page; picks its shadow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Elevation {
    /// On the page: no shadow.
    Flat,
    /// Slightly raised: selected segments, push buttons.
    Raised,
    /// Floating: menus, popovers, sheets, toasts.
    Overlay,
}

pub(super) fn shadow(x: f32, y: f32, blur: f32, color: Hsla) -> BoxShadow {
    BoxShadow { color, offset: point(px(x), px(y)), blur_radius: px(blur), spread_radius: Pixels::ZERO, inset: false }
}

pub(super) fn elevation_shadow(e: Elevation, dark: bool) -> Vec<BoxShadow> {
    match e {
        Elevation::Flat => Vec::new(),
        Elevation::Raised => vec![shadow(0., 1., 2., black(if dark { 0.2 } else { 0.08 }))],
        Elevation::Overlay => vec![shadow(0., 8., 28., black(if dark { 0.4 } else { 0.16 })), shadow(0., 1., 4., black(0.09))],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_scale_matches_original_controls() {
        let m = ControlMetrics::from_ui_size(13.);
        assert_eq!((m.button(), m.row(), m.icon_medium), (px(24.), px(28.), px(14.)));
        let big = ControlMetrics::from_ui_size(16.);
        assert!(big.medium > m.medium);
        assert_eq!(Radii::inner(px(6.)), px(5.));
        assert_eq!(Radii::inner(px(0.)), px(0.));
    }
}
