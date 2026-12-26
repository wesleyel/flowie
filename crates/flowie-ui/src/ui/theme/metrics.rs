//! Shape and size tokens: corner radii, the control size scale and elevation.

use gpui::{point, px, size, Bounds, BoxShadow, Hsla, Pixels};

use super::color::black;

/// Default maximum width of the reading column (`ContentWidth::Medium`), in logical pixels.
pub const DEFAULT_CONTENT_WIDTH: f32 = 960.;
/// Narrow reading-column maximum width (`ContentWidth::Narrow`), in logical pixels.
pub const NARROW_CONTENT_WIDTH: f32 = 680.;
/// Minimum horizontal side gutter on each side of a reading column at the default UI size.
pub const DEFAULT_CONTENT_GUTTER: f32 = 28.;
/// Minimum horizontal side gutter on each side in narrow windows at the default UI size.
pub const COMPACT_CONTENT_GUTTER: f32 = 12.;

/// Computed horizontal geometry of a centered reading column inside a pane of width `available_w`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContentColumnLayout {
    /// Minimum horizontal side gutter reserved on each side of the column.
    pub gutter: f32,
    /// Effective width of the reading column: `min(max_width, available_w - 2 * gutter)`.
    pub column: f32,
    /// Distance from the pane's leading edge to the column's leading edge (`>= gutter`).
    pub left: f32,
}

/// Computes the responsive side gutter for a pane of width `available_w` from a
/// pre-scaled desktop gutter token (`base_gutter = theme.content_gutter`) and `ui_scale`.
///
/// Uses `base_gutter` on desktop panes (`>= 640 * k`), eases down to
/// `COMPACT_CONTENT_GUTTER * ui_scale` on narrow windows (`<= 420 * k`), and caps
/// each side at 25% of `available_w` so tiny viewports never collapse.
pub fn content_gutter_for_base(base_gutter: f32, available_w: f32, ui_scale: f32) -> f32 {
    let k = ui_scale.max(0.5);
    let full = base_gutter.max(0.).round();
    let compact = (COMPACT_CONTENT_GUTTER * k).round().min(full);
    if available_w <= 0. {
        return full;
    }
    let scale_bp = ui_scale.max(0.75);
    let lo = 420. * scale_bp;
    let hi = 640. * scale_bp;
    let raw = if available_w <= lo {
        compact
    } else if available_w >= hi {
        full
    } else {
        let t = (available_w - lo) / (hi - lo);
        (compact + (full - compact) * t).round()
    };
    raw.min((available_w * 0.25).floor().max(0.))
}

/// Computes the responsive side gutter using [`DEFAULT_CONTENT_GUTTER`] scaled by `ui_scale`.
pub fn content_gutter_for(available_w: f32, ui_scale: f32) -> f32 {
    content_gutter_for_base((DEFAULT_CONTENT_GUTTER * ui_scale.max(0.5)).round(), available_w, ui_scale)
}

impl ContentColumnLayout {
    /// Measures the centered reading column inside `available_w` using [`content_gutter_for`].
    pub fn measure(available_w: f32, max_width: Option<f32>, ui_scale: f32) -> Self {
        Self::measure_with_gutter(available_w, max_width, content_gutter_for(available_w, ui_scale))
    }

    /// Measures the centered reading column inside `available_w` with an explicit side `gutter`.
    pub fn measure_with_gutter(available_w: f32, max_width: Option<f32>, gutter: f32) -> Self {
        let available = available_w.max(0.);
        let gutter = gutter.max(0.).min((available * 0.25).floor().max(0.));
        let inner = (available - 2. * gutter).max(0.);
        let column = max_width.map_or(inner, |max| inner.min(max.max(0.)));
        let left = ((available - column) * 0.5).max(gutter);
        Self { gutter, column, left }
    }

    /// Clamps a full-pane row slot `slot` (with optional leading `top_inset`, e.g. heading section gap)
    /// to this centered reading column's horizontal bounds `[slot.left() + left, slot.left() + left + column]`.
    pub fn clamp_row_bounds(self, slot: Bounds<Pixels>, top_inset: f32) -> Bounds<Pixels> {
        let top = (slot.top() + px(top_inset.max(0.))).min(slot.bottom());
        Bounds::new(point(slot.left() + px(self.left), top), size(px(self.column), (slot.bottom() - top).max(Pixels::ZERO)))
    }
}

/// Corner radii, smallest to largest. A theme may round or square them all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Radii {
    /// Key caps, checkboxes, tags.
    pub sm: Pixels,
    /// Rows, buttons, fields.
    pub md: Pixels,
    /// Cards and toasts.
    pub lg: Pixels,
    /// Large sheets.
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
    /// General overlay shadow for direct callers such as toasts.
    Overlay,
}

/// The visual depth of a floating surface. A picker belongs to its field,
/// a popover to the passage it annotates, and a sheet to the whole window.
/// These are paint tokens only: never add spacing or change a hit target.
#[derive(Clone, Copy)]
pub(crate) enum FloatingLayer {
    Flyout,
    Popover,
    Sheet,
}

impl FloatingLayer {
    pub(crate) fn radius(self, radii: Radii) -> Pixels {
        match self {
            Self::Flyout => radii.md,
            Self::Popover => radii.lg,
            Self::Sheet => radii.xl,
        }
    }

    pub(crate) fn lift(self, dark: bool) -> BoxShadow {
        let (y, blur, alpha) = match self {
            Self::Flyout => (2., 6., if dark { 0.18 } else { 0.08 }),
            Self::Popover => (4., 12., if dark { 0.26 } else { 0.11 }),
            Self::Sheet => (8., 22., if dark { 0.32 } else { 0.14 }),
        };
        shadow(0., y, blur, black(alpha))
    }
}

fn shadow(x: f32, y: f32, blur: f32, color: Hsla) -> BoxShadow {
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

    #[test]
    fn content_column_keeps_side_gutters_across_widths_and_scales() {
        // Desktop 1200px window with 240px sidebar -> 960px pane: Medium & Full both keep 28px gutters.
        let med_tight = ContentColumnLayout::measure(960., Some(DEFAULT_CONTENT_WIDTH), 1.);
        assert_eq!((med_tight.gutter, med_tight.column, med_tight.left), (28., 904., 28.));
        let full_tight = ContentColumnLayout::measure(960., None, 1.);
        assert_eq!((full_tight.gutter, full_tight.column, full_tight.left), (28., 904., 28.));
        let narrow_tight = ContentColumnLayout::measure(960., Some(NARROW_CONTENT_WIDTH), 1.);
        assert_eq!((narrow_tight.gutter, narrow_tight.column, narrow_tight.left), (28., 680., 140.));

        // Wide pane (sidebar collapsed at 1280px): Medium centers at 960px, Full spans 1280 - 56 = 1224px.
        let med_wide = ContentColumnLayout::measure(1280., Some(DEFAULT_CONTENT_WIDTH), 1.);
        assert_eq!((med_wide.gutter, med_wide.column, med_wide.left), (28., 960., 160.));
        let full_wide = ContentColumnLayout::measure(1280., None, 1.);
        assert_eq!((full_wide.gutter, full_wide.column, full_wide.left), (28., 1224., 28.));

        // Narrow windows ease down to the 12px floor while never letting content touch the edge.
        let phone = ContentColumnLayout::measure(390., Some(DEFAULT_CONTENT_WIDTH), 1.);
        assert_eq!((phone.gutter, phone.column, phone.left), (12., 366., 12.));
        let narrow_win = ContentColumnLayout::measure(480., None, 1.);
        assert!(narrow_win.gutter > 12. && narrow_win.gutter < 28.);
        assert_eq!(narrow_win.column, 480. - 2. * narrow_win.gutter);
        assert_eq!(narrow_win.left, narrow_win.gutter);

        // Scaling with UI size grows both desktop gutter and narrow floor.
        let big = ContentColumnLayout::measure(1280., None, 18. / 13.);
        assert!(big.gutter > full_wide.gutter);
        let big_compact = ContentColumnLayout::measure(390., None, 18. / 13.);
        assert!(big_compact.gutter > phone.gutter);

        // Full-pane virtual-list row slots clamp cleanly to the reading column bounds.
        let slot = Bounds::new(point(px(240.), px(620.)), size(px(960.), px(34.)));
        let clamped_med = med_tight.clamp_row_bounds(slot, 6.);
        assert_eq!(clamped_med, Bounds::new(point(px(268.), px(626.)), size(px(904.), px(28.))));
        let clamped_narrow = narrow_tight.clamp_row_bounds(slot, 0.);
        assert_eq!(clamped_narrow, Bounds::new(point(px(380.), px(620.)), size(px(680.), px(34.))));
    }
}
