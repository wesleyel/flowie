//! Sidebar presentation: virtualized column, paper-ink row hierarchy and column-resize
//! handle. The host projects visible row slices on demand and handles typed intents;
//! it owns navigation, storage and expansion.
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    canvas, div, fill, linear_color_stop, linear_gradient, point, prelude::*, px, size, svg, uniform_list, AnyElement, App, Bounds, Div,
    ElementId, FocusHandle, FontWeight, Hsla, MouseButton, MouseDownEvent, Pixels, Rgba, ScrollHandle, SharedString, Stateful,
    UniformListScrollHandle, Window,
};
use unicode_segmentation::UnicodeSegmentation;

use super::landscape::{LandscapePalette, SidebarLandscape};
use super::menu::scroll_fade_factors;
use super::outline::header::HistoryTip;
use super::{IconButton, Scrim, ScrollArea};
use crate::config::{clamp_sidebar_width, MAX_SIDEBAR_WIDTH, MIN_SIDEBAR_WIDTH};
use crate::ui::icons::{icon, path as icon_path};
use crate::ui::styled::{h_flex, v_flex, StyledExt};
use crate::ui::theme::color::{black, contrast_ratio, over, relative_luminance, white};
use crate::ui::theme::{ControlSize, Theme};

const MAX_VISUAL_DEPTH: usize = 10;
const MAX_LABEL_GRAPHEMES: usize = 160;
/// Unscaled height of the fade that melts overflowing rows into the landscape's sky.
const LIST_FADE_H: f32 = 44.;
/// Unscaled distance from the end of the list over which that fade clears.
const LIST_FADE_RAMP: f32 = 24.;
const AA_NORMAL_TEXT: f32 = 4.5;
const AA_UI_ICON: f32 = 3.0;
/// Small headroom above 3:1 for graphical icons on translucent hover/press chips.
const AA_ICON_FLOOR: f32 = 3.15;
/// Quiet resting contrast target for dock icons over the landscape shore so they
/// recede gently into the scenery while clearing 3:1 with sRGB quantization margin.
const DOCK_REST_ICON_TARGET: f32 = 3.28;
#[cfg(test)]
const AAA_HIGH_CONTRAST_TEXT: f32 = 7.0;
/// Small headroom above 4.5:1 when lifting sub-AA secondary ink locally so
/// 8-bit sRGB rasterization cannot quantize back below 4.5:1.
const AA_INK_FLOOR: f32 = 4.53;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupIntent {
    ToggleGroup,
    ExpandAll(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageIntent {
    Open,
    Toggle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RailGroup {
    pub id: &'static str,
    pub title: &'static str,
    pub collapsed: bool,
    pub has_actions: bool,
    pub cursor: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Branch {
    pub depth: usize,
    pub next_depth: usize,
    pub expandable: bool,
    pub expanded: bool,
    pub starred: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailMarker {
    Home,
    Favourite,
    SavedSearch,
    Tree(Branch),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RailPage {
    pub key: ElementId,
    pub position: usize,
    pub label: String,
    pub marker: RailMarker,
    pub current: bool,
    pub ancestor: bool,
    pub cursor: bool,
}

/// One projected row inside the virtualized sidebar list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RailRow {
    Group(RailGroup),
    Page(RailPage),
}

/// Typed interaction intent emitted by the sidebar's bottom tool dock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockIntent {
    OpenSettings,
    OpenTrash,
    OpenToday,
    OpenCommands,
    OpenUpdate,
}

/// Visual state of the optional right-end update indicator in the sidebar dock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockUpdateKind {
    Available,
    Downloading,
    Installing,
    Failed,
}

/// Optional update indicator shown at the right end of the sidebar dock only when
/// an update is available, downloading, installing, or retrying.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockUpdate {
    pub kind: DockUpdateKind,
    /// Optional short pill label (e.g. `"1.3.0"` or `"42%"`), shown when width allows.
    pub badge: Option<SharedString>,
    /// Localized hover tooltip and accessible label (e.g. `"Flowie 1.3.0 is available"`).
    pub tooltip: SharedString,
}

/// Display props for the Paper sidebar mountain landscape and bottom icon tool dock,
/// shared between the Outline sidebar and the Settings navigation sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarDockChrome {
    pub show_landscape: bool,
    pub active: Option<DockIntent>,
    pub settings_label: &'static str,
    pub settings_shortcut: Option<String>,
    pub trash_label: &'static str,
    pub trash_shortcut: Option<String>,
    pub today_label: &'static str,
    pub today_shortcut: Option<String>,
    pub commands_label: &'static str,
    pub commands_shortcut: Option<String>,
    pub update: Option<DockUpdate>,
}

/// Display props for the Paper sidebar search trigger, landscape visibility,
/// and bottom icon tool dock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarChrome {
    pub search_label: &'static str,
    pub search_shortcut: Option<String>,
    pub show_landscape: bool,
    pub settings_label: &'static str,
    pub settings_shortcut: Option<String>,
    pub trash_label: &'static str,
    pub trash_shortcut: Option<String>,
    pub today_label: &'static str,
    pub today_shortcut: Option<String>,
    pub commands_label: &'static str,
    pub commands_shortcut: Option<String>,
    pub update: Option<DockUpdate>,
}

impl SidebarChrome {
    pub fn dock_chrome(&self, active: Option<DockIntent>) -> SidebarDockChrome {
        SidebarDockChrome {
            show_landscape: self.show_landscape,
            active,
            settings_label: self.settings_label,
            settings_shortcut: self.settings_shortcut.clone(),
            trash_label: self.trash_label,
            trash_shortcut: self.trash_shortcut.clone(),
            today_label: self.today_label,
            today_shortcut: self.today_shortcut.clone(),
            commands_label: self.commands_label,
            commands_shortcut: self.commands_shortcut.clone(),
            update: self.update.clone(),
        }
    }
}

/// Typed interaction intent emitted by a virtualized row or sidebar chrome control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailIntent {
    Group(usize, GroupIntent),
    Page(usize, PageIntent),
    OpenSearch,
    Dock(DockIntent),
}

/// Typed interaction intent emitted by the sidebar's column-resize handle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ResizeIntent {
    Begin { start_x: f32, width_px: f32 },
    Reset,
}

/// Typed interaction intent emitted by [`SidebarDrawer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawerIntent {
    Dismiss,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ActiveResize {
    start_x: f32,
    start_width_px: f32,
    live_width_px: f32,
}

/// Pure pixel-geometry drag tracker for resizing the sidebar column and committing
/// an unscaled logical width (`MIN_SIDEBAR_WIDTH..=MAX_SIDEBAR_WIDTH`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SidebarResize {
    active: Option<ActiveResize>,
}

impl SidebarResize {
    pub const fn new() -> Self {
        Self { active: None }
    }

    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    pub fn begin(&mut self, start_x: f32, start_width_px: f32) {
        self.active = Some(ActiveResize { start_x, start_width_px, live_width_px: start_width_px });
    }

    pub fn update(&mut self, cur_x: f32, ui_scale: f32, window_width: f32) -> Option<f32> {
        let drag = self.active.as_mut()?;
        let next = clamp_sidebar_width(drag.start_width_px + (cur_x - drag.start_x), ui_scale, window_width);
        drag.live_width_px = next;
        Some(next)
    }

    pub fn finish(&mut self, ui_scale: f32) -> Option<u16> {
        let drag = self.active.take()?;
        let unscaled = (drag.live_width_px / ui_scale.max(0.5)).round().clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH);
        Some(unscaled as u16)
    }

    pub fn cancel(&mut self) {
        self.active = None;
    }

    pub fn live_width(&self, ui_scale: f32, window_width: f32) -> Option<f32> {
        self.active.map(|drag| clamp_sidebar_width(drag.live_width_px, ui_scale, window_width))
    }
}

fn marker(k: f32) -> Div {
    h_flex().flex_none().size(px(20. * k)).justify_center()
}

/// Collapse multiline input to its first line and cap shaped graphemes so an
/// untrimmed paragraph never wraps or balloons a fixed-height virtual row.
/// Scrollable row area above the bottom band. The landscape has no top edge of its
/// own, so rows continuing below the fold fade into its sky instead of being cut off.
/// The fade sits below the scrollbar and clears at the end so the last row stays crisp.
fn list_area(id: &'static str, scroll: &ScrollHandle, list: AnyElement, fade_out: bool, theme: Theme) -> ScrollArea {
    let k = theme.ui_scale;
    let bg = theme.colors.sidebar_bg;
    let handle = scroll.clone();
    let fade = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (_, shown) = scroll_fade_factors(f32::from(-handle.offset().y), f32::from(handle.max_offset().y), LIST_FADE_RAMP * k);
            if shown > 0. {
                let height = px(LIST_FADE_H * k).min(bounds.size.height);
                let strip = Bounds::new(point(bounds.left(), bounds.bottom() - height), size(bounds.size.width, height));
                let gradient = linear_gradient(180., linear_color_stop(bg.opacity(0.), 0.), linear_color_stop(bg, 1.));
                window.paint_quad(fill(strip, gradient.opacity(shown)));
            }
        },
    )
    .absolute()
    .inset_0();
    let content = div().absolute().inset_0().child(list).when(fade_out, |d| d.child(fade));
    ScrollArea::new(id, scroll, content).flex_1().min_h_0()
}

fn single_line(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    match line.grapheme_indices(true).nth(MAX_LABEL_GRAPHEMES) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line.to_owned(),
    }
}

fn same_surface(a: Hsla, b: Hsla) -> bool {
    let (a, b) = (Rgba::from(a), Rgba::from(b));
    (a.r - b.r).abs() < 0.008 && (a.g - b.g).abs() < 0.008 && (a.b - b.b).abs() < 0.008 && (a.a - b.a).abs() < 0.008
}

/// Preserve the theme's `muted` token whenever it already clears 4.5:1 on
/// `surface`; otherwise pull it minimally toward `primary` (`c.text`) locally.
fn legible_secondary_ink(muted: Hsla, primary: Hsla, surface: Hsla) -> Hsla {
    if contrast_ratio(muted, surface) >= AA_NORMAL_TEXT || contrast_ratio(primary, surface) <= contrast_ratio(muted, surface) {
        return muted;
    }
    if contrast_ratio(primary, surface) <= AA_INK_FLOOR {
        return primary;
    }
    let base = over(surface, muted);
    let goal = over(surface, primary);
    let (mut lo, mut hi, mut best) = (0.0_f32, 1.0_f32, goal);
    for _ in 0..12 {
        let mid = 0.5 * (lo + hi);
        let candidate = over(base, goal.opacity(mid));
        if contrast_ratio(candidate, surface) >= AA_INK_FLOOR {
            best = candidate;
            hi = mid;
        } else {
            lo = mid;
        }
    }
    best
}

/// Nudge `preferred` toward `extreme` just enough to clear `target` contrast on `bg`.
fn ensure_contrast(preferred: Hsla, extreme: Hsla, bg: Hsla, target: f32) -> Hsla {
    if contrast_ratio(preferred, bg) >= target || contrast_ratio(extreme, bg) <= contrast_ratio(preferred, bg) {
        return preferred;
    }
    if contrast_ratio(extreme, bg) <= target {
        return extreme;
    }
    let base = over(bg, preferred);
    let goal = over(bg, extreme);
    let (mut lo, mut hi, mut best) = (0.0_f32, 1.0_f32, goal);
    for _ in 0..16 {
        let mid = 0.5 * (lo + hi);
        let candidate = over(base, goal.opacity(mid));
        if contrast_ratio(candidate, bg) >= target {
            best = candidate;
            hi = mid;
        } else {
            lo = mid;
        }
    }
    best
}

/// Resolve an ink color along `surface -> pole -> extreme` that lands at `target`
/// WCAG contrast on `surface`, preserving `pole`'s hue while softening it toward
/// `surface` when `pole` already exceeds `target`.
fn reach_contrast(surface: Hsla, pole: Hsla, extreme: Hsla, target: f32) -> Hsla {
    if contrast_ratio(pole, surface) >= target {
        let goal = over(surface, pole);
        let (mut lo, mut hi, mut best) = (0.0_f32, 1.0_f32, goal);
        for _ in 0..16 {
            let mid = 0.5 * (lo + hi);
            let candidate = over(surface, goal.opacity(mid));
            if contrast_ratio(candidate, surface) >= target {
                best = candidate;
                hi = mid;
            } else {
                lo = mid;
            }
        }
        best
    } else {
        ensure_contrast(pole, extreme, surface, target)
    }
}

/// Format a dock tooltip label with an optional trailing keybinding using the same
/// spacing convention as header history tooltips.
fn dock_tooltip(label: &str, shortcut: Option<&str>) -> SharedString {
    match shortcut.filter(|s| !s.is_empty()) {
        Some(keys) => format!("{label}    {keys}").into(),
        None => label.to_owned().into(),
    }
}

/// Surface, icon, chip, and update-pill colors for the sidebar bottom tool dock,
/// adapting seamlessly between the extended landscape foreground shore and the
/// plain hairline-divided fallback used on short windows.
#[derive(Clone, Copy, Debug, PartialEq)]
struct DockTone {
    surface: Hsla,
    background: Option<Hsla>,
    icon: Hsla,
    hover_icon: Hsla,
    press_icon: Hsla,
    hover_bg: Hsla,
    press_bg: Hsla,
    update_bg: Hsla,
    update_hover_bg: Hsla,
    update_press_bg: Hsla,
    update_fg: Hsla,
    update_hover_fg: Hsla,
    update_press_fg: Hsla,
    update_dot: Hsla,
}

impl DockTone {
    fn resolve(on_landscape: bool, theme: Theme) -> Self {
        let c = theme.colors;
        if !on_landscape {
            let surface = c.input_bg;
            let extreme = if theme.dark { white(1.0) } else { black(1.0) };
            let text_solid = over(surface, c.text);
            let icon = legible_secondary_ink(c.muted, c.text, surface);
            let rest_cr = contrast_ratio(icon, surface);
            let (hover_icon, press_icon) = if contrast_ratio(text_solid, surface) + 0.5 < contrast_ratio(extreme, surface) {
                (c.text, over(text_solid, extreme.opacity(0.45)))
            } else {
                let press_cr = contrast_ratio(extreme, surface);
                let hover_target = rest_cr + (press_cr - rest_cr) * 0.62;
                (reach_contrast(surface, text_solid, extreme, hover_target), extreme)
            };
            let update_bg = c.accent.opacity(if theme.dark { 0.18 } else { 0.12 });
            let update_hover_bg = c.accent.opacity(if theme.dark { 0.26 } else { 0.20 });
            let update_press_bg = c.accent.opacity(if theme.dark { 0.34 } else { 0.28 });
            let update_surface = over(surface, update_bg);
            let update_hover_surface = over(surface, update_hover_bg);
            let update_press_surface = over(surface, update_press_bg);
            let update_target = AA_INK_FLOOR.max(rest_cr + 0.5);
            let update_base = ensure_contrast(c.accent, c.text, update_surface, update_target);
            let update_fg = ensure_contrast(update_base, extreme, update_surface, update_target);
            let update_hover_fg = ensure_contrast(update_fg, extreme, update_hover_surface, AA_INK_FLOOR);
            let update_press_fg = ensure_contrast(update_fg, extreme, update_press_surface, AA_INK_FLOOR);
            let update_dot = ensure_contrast(c.accent, update_fg, update_surface, AA_ICON_FLOOR);
            return Self {
                surface,
                background: None,
                icon,
                hover_icon,
                press_icon,
                hover_bg: c.hover,
                press_bg: c.pressed,
                update_bg,
                update_hover_bg,
                update_press_bg,
                update_fg,
                update_hover_fg,
                update_press_fg,
                update_dot,
            };
        }

        let palette = LandscapePalette::resolve(theme);
        let surface = palette.shore;
        let light_pole = if theme.dark { c.text } else { c.bg };
        let dark_pole = if theme.dark { c.bg } else { c.text };

        // Pick the ink polarity with larger WCAG contrast headroom against the shore
        // (mathematically guarantees >= 4.58:1 ceiling for every theme and accent).
        let use_light_ink = contrast_ratio(white(1.0), surface) >= contrast_ratio(black(1.0), surface);
        let (pole_raw, extreme) = if use_light_ink { (light_pole, white(1.0)) } else { (dark_pole, black(1.0)) };
        let pole = over(surface, pole_raw);

        // Three-step icon luminance ladder on the landscape shore:
        // - rest: muted so the four icons recede quietly into the landscape (>= 3:1);
        // - hover: clearly brighter with a visible yet subtle step;
        // - pressed: slightly brighter still for crisp tactile confirmation.
        let icon = reach_contrast(surface, pole, extreme, DOCK_REST_ICON_TARGET);
        let press_pref = over(pole, extreme.opacity(0.65));
        let press_icon = ensure_contrast(press_pref, extreme, surface, AA_INK_FLOOR);
        let rest_cr = contrast_ratio(icon, surface);
        let press_cr = contrast_ratio(press_icon, surface);
        let hover_target = rest_cr + (press_cr - rest_cr) * 0.64;
        let hover_icon = reach_contrast(surface, pole, extreme, hover_target);

        // Translucent hover/press chips deepen behind light ink and lift behind dark
        // ink so contrast strengthens rather than washes out on interaction.
        let (hover_bg, press_bg) = if use_light_ink {
            if relative_luminance(surface) >= 0.025 {
                if theme.dark {
                    (black(0.28), black(0.42))
                } else {
                    (black(0.16), black(0.26))
                }
            } else {
                // Near-black dark themes lift gently instead of blending black on black.
                (c.text.opacity(0.14), c.text.opacity(0.22))
            }
        } else {
            (c.bg.opacity(0.26), c.bg.opacity(0.40))
        };

        // Update indicator: brighter and more emphasized than the resting dock icons
        // so it draws the eye naturally without shouting, while guaranteeing >= 4.5:1
        // text contrast across every built-in theme and accent.
        let (update_bg, update_hover_bg, update_press_bg) = if use_light_ink {
            if relative_luminance(surface) >= 0.025 {
                if theme.dark {
                    (black(0.36), black(0.48), black(0.60))
                } else {
                    (black(0.24), black(0.34), black(0.44))
                }
            } else {
                (c.text.opacity(0.14), c.text.opacity(0.22), c.text.opacity(0.30))
            }
        } else {
            (c.bg.opacity(0.72), c.bg.opacity(0.84), c.bg.opacity(0.94))
        };
        let update_surface = over(surface, update_bg);
        let update_hover_surface = over(surface, update_hover_bg);
        let update_press_surface = over(surface, update_press_bg);
        let update_fg = ensure_contrast(over(pole, extreme.opacity(0.55)), extreme, update_surface, AA_INK_FLOOR);
        let update_hover_fg = ensure_contrast(over(pole, extreme.opacity(0.82)), extreme, update_hover_surface, AA_INK_FLOOR);
        let update_press_fg = ensure_contrast(extreme, extreme, update_press_surface, AA_INK_FLOOR);
        let update_dot = if contrast_ratio(palette.celestial, update_surface) >= 2.4 {
            palette.celestial
        } else {
            ensure_contrast(c.accent, update_fg, update_surface, AA_UI_ICON)
        };

        Self {
            surface,
            background: Some(surface),
            icon,
            hover_icon,
            press_icon,
            hover_bg,
            press_bg,
            update_bg,
            update_hover_bg,
            update_press_bg,
            update_fg,
            update_hover_fg,
            update_press_fg,
            update_dot,
        }
    }
}

/// Desk-level ink and focus wash for a section header (`Starred`, `Outline`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct GroupTone {
    fill: Option<Hsla>,
    title: Hsla,
    hover_title: Hsla,
    chevron: Hsla,
    action: Hsla,
    cursor_stroke: bool,
}

impl GroupTone {
    #[cfg(test)]
    fn resolve(cursor: bool, theme: Theme) -> Self {
        let c = theme.colors;
        Self::resolve_with_secondary(cursor, theme, legible_secondary_ink(c.muted, c.text, c.sidebar_bg))
    }

    fn resolve_with_secondary(cursor: bool, theme: Theme, idle_ink: Hsla) -> Self {
        let c = theme.colors;
        Self {
            fill: cursor.then_some(c.hover),
            title: if cursor { c.text } else { idle_ink },
            hover_title: c.text,
            chevron: if cursor { c.accent } else { c.muted },
            action: c.muted,
            cursor_stroke: cursor,
        }
    }
}

/// Four-tier paper-ink hierarchy for navigation rows:
/// - inactive rows sit directly on the recessed desk (`None`) in secondary ink;
/// - ancestors step up to primary ink and medium weight without a false page wash;
/// - keyboard focus (`cursor`) adds a soft desk wash, wakes ink to primary, and
///   paints a short stroke in the outer left margin;
/// - the open page (`current`) lifts onto an opaque paper tab flush with the
///   reading pane and carries an accent seal on its inner spine, without any
///   surrounding selection box.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PageTone {
    fill: Option<Hsla>,
    hover_fill: Option<Hsla>,
    hover_label: Hsla,
    press_fill: Hsla,
    press_label: Hsla,
    label: Hsla,
    weight: FontWeight,
    marker: Hsla,
    trailing_star: Option<Hsla>,
    dot_px: f32,
    bookmark_spine: bool,
    cursor_stroke: bool,
}

impl PageTone {
    #[cfg(test)]
    fn resolve(kind: RailMarker, current: bool, ancestor: bool, cursor: bool, theme: Theme) -> Self {
        let c = theme.colors;
        Self::resolve_with_secondary(kind, current, ancestor, cursor, theme, legible_secondary_ink(c.muted, c.text, c.sidebar_bg))
    }

    fn resolve_with_secondary(kind: RailMarker, current: bool, ancestor: bool, cursor: bool, theme: Theme, idle_ink: Hsla) -> Self {
        let c = theme.colors;
        let base_tab = current.then(|| {
            if same_surface(c.bg, c.sidebar_bg) {
                over(c.bg, c.row_selected)
            } else {
                over(c.bg, c.row_selected.opacity(if theme.dark { 0.48 } else { 0.28 }))
            }
        });
        let fill = match (base_tab, cursor) {
            (Some(base), true) => Some(over(base, c.hover)),
            (Some(base), false) => Some(base),
            (None, true) => Some(c.hover),
            (None, false) => None,
        };
        let hover_fill = (!current).then_some(if cursor { c.hover } else { c.hover.opacity(0.75) });
        let press_fill = base_tab.map_or(c.pressed, |base| over(base, c.pressed));
        let label = if current || ancestor || cursor { c.text } else { idle_ink };
        let weight = if current {
            FontWeight::SEMIBOLD
        } else if ancestor {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        };
        let base_marker = if current {
            c.accent
        } else if ancestor || cursor {
            c.text
        } else {
            c.muted
        };
        let marker = match kind {
            RailMarker::Home | RailMarker::Favourite | RailMarker::SavedSearch => base_marker,
            RailMarker::Tree(row) if !row.expandable && row.starred => {
                if current || ancestor || cursor {
                    c.star
                } else {
                    c.star.opacity(0.75)
                }
            }
            RailMarker::Tree(_) => base_marker,
        };
        let trailing_star = match kind {
            RailMarker::Tree(row) if row.expandable && row.starred => Some(if current {
                c.star
            } else if ancestor || cursor {
                c.text
            } else {
                c.muted
            }),
            _ => None,
        };
        let dot_px = if current {
            6.
        } else if ancestor || cursor {
            5.
        } else {
            4.
        };
        Self {
            fill,
            hover_fill,
            hover_label: c.text,
            press_fill,
            press_label: c.text,
            label,
            weight,
            marker,
            trailing_star,
            dot_px,
            bookmark_spine: current,
            cursor_stroke: cursor,
        }
    }
}

/// The guide, chevron hit area and label start share one horizontal grid.
/// Reserve five em for the name even when a trailing star is present. Deep
/// branches saturate together, so adding a star never moves a child sideways.
#[derive(Clone, Copy)]
pub struct SidebarRail {
    width: f32,
    scale: f32,
    step: f32,
    levels: usize,
    secondary_ink: Option<Hsla>,
}

pub type CreatePageHandler = Rc<dyn Fn(&mut Window, &mut App)>;

impl SidebarRail {
    pub fn new(width: f32, scale: f32) -> Self {
        // List inset, marker offset/slot, gap, name, gap/star, right inset and divider.
        let reserve = (8. + 6. + 20. + 4. + 65. + 4. + 14. + 16.) * scale + 1.;
        let budget = (width - reserve).max(0.);
        let step = (budget / 4.).clamp(13. * scale, 16. * scale);
        let levels = ((budget / step).floor() as usize).min(MAX_VISUAL_DEPTH);
        Self { width, scale, step, levels, secondary_ink: None }
    }

    /// Build a rail with `legible_secondary_ink` resolved once for the current sidebar render,
    /// avoiding repeated WCAG contrast binary searches across every visible row.
    pub fn for_theme(width: f32, theme: Theme) -> Self {
        let c = theme.colors;
        Self { secondary_ink: Some(legible_secondary_ink(c.muted, c.text, c.sidebar_bg)), ..Self::new(width, theme.ui_scale) }
    }

    /// Fixed outer height of one virtualized sidebar row (`control.large` plus vertical padding).
    pub fn item_height(theme: Theme) -> Pixels {
        theme.control.large + px(2. * theme.ui_scale)
    }

    /// Outer height of the Paper sidebar search box header (button + vertical padding).
    pub fn search_box_outer_height(theme: Theme) -> Pixels {
        let k = theme.ui_scale;
        px((32. * k).round() + 12. * k)
    }

    /// Fixed height of the bottom tool dock.
    pub fn dock_height(theme: Theme) -> Pixels {
        px((36. * theme.ui_scale).round())
    }

    fn secondary_ink(self, theme: Theme) -> Hsla {
        self.secondary_ink.unwrap_or_else(|| {
            let c = theme.colors;
            legible_secondary_ink(c.muted, c.text, c.sidebar_bg)
        })
    }

    fn visible_depth(self, depth: usize) -> usize {
        depth.min(self.levels)
    }

    fn inset(self, depth: usize) -> f32 {
        6. * self.scale + self.visible_depth(depth) as f32 * self.step
    }

    fn axis(self, depth: usize) -> f32 {
        (self.inset(depth) + 10. * self.scale - 0.5).round()
    }

    fn cursor_stroke(self) -> (f32, f32) {
        (self.scale, (2. * self.scale).round().max(2.))
    }

    fn spine_width(self) -> f32 {
        (2. * self.scale).round().max(2.)
    }

    fn group_pad_right(self) -> f32 {
        if self.levels == 0 {
            8. * self.scale
        } else {
            14. * self.scale
        }
    }

    fn page_pad_right(self) -> f32 {
        if self.levels == 0 {
            10. * self.scale
        } else {
            16. * self.scale
        }
    }

    fn guides(self, branch: Branch, height: Pixels) -> impl Iterator<Item = (f32, Pixels, Pixels)> {
        // The last child ends its rule at its baseline. Only a visible
        // expanded marker starts a new rule below its own baseline.
        let parents = (0..self.visible_depth(branch.depth)).map(move |level| {
            let bottom = if branch.next_depth <= level { height * 0.5 } else { px(0.) };
            (self.axis(level), px(0.), bottom)
        });
        parents.chain((branch.expanded && branch.depth < self.levels).then(|| (self.axis(branch.depth), height * 0.78, px(0.))))
    }

    fn line(self, inner: AnyElement, branch: Option<Branch>, cursor: bool, item_h: Pixels, theme: Theme) -> Div {
        let k = self.scale;
        let (cursor_left, cursor_w) = self.cursor_stroke();
        let mut line = div().relative().w_full().min_w_0().overflow_hidden().h(item_h).py(px(k)).child(inner);
        if let Some(branch) = branch {
            for (axis, top, bottom) in self.guides(branch, item_h) {
                line = line.child(div().absolute().left(px(axis)).top(top).bottom(bottom).w(px(1.)).bg(theme.colors.guide));
            }
        }
        line.when(cursor, |d| {
            // The paper tab denotes the open page on the inner spine. A short
            // outer-margin stroke identifies the keyboard cursor independently.
            d.child(
                div()
                    .absolute()
                    .left(px(cursor_left))
                    .top(item_h * 0.2)
                    .bottom(item_h * 0.2)
                    .w(px(cursor_w))
                    .rounded_full()
                    .bg(theme.colors.accent),
            )
        })
    }

    fn group_row(
        self,
        data: RailGroup,
        theme: Theme,
        create: Option<CreatePageHandler>,
        on_intent: impl Fn(GroupIntent, &mut Window, &mut App) + Clone + 'static,
    ) -> (Div, bool) {
        let RailGroup { id, title, collapsed, has_actions, cursor } = data;
        let k = self.scale;
        let tone = GroupTone::resolve_with_secondary(cursor, theme, self.secondary_ink(theme));
        let toggle = on_intent.clone();
        let glyph = if collapsed { "chevron-right" } else { "chevron-down" };
        let heading = h_flex()
            .id(id)
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .h_full()
            .gap(px(4. * k))
            .cursor_pointer()
            .text_size(theme.font_size.caption)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(tone.title)
            .when(!cursor, |d| {
                let hover_ink = tone.hover_title;
                d.hover(move |s| s.text_color(hover_ink)).active(move |s| s.text_color(hover_ink))
            })
            .child(marker(k).child(icon(glyph, f32::from(theme.control.icon_small), tone.chevron)))
            .child(div().truncate_line().child(single_line(title)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, cx| toggle(GroupIntent::ToggleGroup, window, cx));
        let action = |id: &'static str, glyph: &'static str, expand: bool| {
            let pick = on_intent.clone();
            IconButton::new(id, glyph)
                .control_size(ControlSize::Medium)
                .color(tone.action)
                .on_click(move |_, window, cx| pick(GroupIntent::ExpandAll(expand), window, cx))
        };
        let inner = h_flex()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .h(theme.control.large)
            .pl(px(6. * k))
            .pr(px(self.group_pad_right()))
            .gap(px(2. * k))
            .rounded_l(theme.radius.sm)
            .when_some(tone.fill, |d, fill| d.bg(fill))
            .child(heading)
            .when_some(create.filter(|_| has_actions), |d, create| {
                d.child(
                    h_flex()
                        .id("outline-sidebar-new-page")
                        .size(theme.control.medium)
                        .justify_center()
                        .rounded(theme.radius.sm)
                        .cursor_pointer()
                        .role(gpui::Role::Button)
                        .aria_label(crate::i18n::t!("shortcut.new-page"))
                        .hover(move |s| s.bg(theme.colors.hover))
                        .tooltip(|_, cx| cx.new(|_| HistoryTip(crate::i18n::t!("shortcut.new-page").into())).into())
                        .child(icon("plus", f32::from(theme.control.icon(ControlSize::Medium)), tone.action))
                        .on_click(move |_, window, cx| create(window, cx)),
                )
            })
            .when(has_actions && !collapsed, |d| {
                d.child(action("outline-sidebar-expand-all", "list-chevrons-up-down", true)).child(action(
                    "outline-sidebar-collapse-all",
                    "list-chevrons-down-up",
                    false,
                ))
            });
        (inner, tone.cursor_stroke)
    }

    /// The blank space after the title belongs to its hit area. The two actions remain independent.
    pub fn group(
        self,
        data: RailGroup,
        item_h: Pixels,
        theme: Theme,
        on_intent: impl Fn(GroupIntent, &mut App) + Clone + 'static,
    ) -> AnyElement {
        let (inner, cursor_stroke) = self.group_row(data, theme, None, move |intent, _window, cx| on_intent(intent, cx));
        self.line(inner.into_any_element(), None, cursor_stroke, item_h, theme).into_any_element()
    }

    fn page_row(
        self,
        page: RailPage,
        theme: Theme,
        on_intent: impl Fn(PageIntent, &mut Window, &mut App) + Clone + 'static,
    ) -> (Stateful<Div>, Option<Branch>, RailMarker, usize, bool) {
        let RailPage { key, position, label, marker: kind, current, ancestor, cursor } = page;
        let k = self.scale;
        let c = theme.colors;
        let tone = PageTone::resolve_with_secondary(kind, current, ancestor, cursor, theme, self.secondary_ink(theme));
        let mut branch = None;
        let leading = match kind {
            RailMarker::Home => marker(k).child(icon("house", 14. * k, tone.marker)).into_any_element(),
            RailMarker::Favourite => marker(k).child(icon("file-text", 13.5 * k, tone.marker)).into_any_element(),
            RailMarker::SavedSearch => marker(k).child(icon("search", 13.5 * k, tone.marker)).into_any_element(),
            RailMarker::Tree(row) => {
                branch = Some(row);
                if row.expandable {
                    let toggle = on_intent.clone();
                    let glyph = if row.expanded { "chevron-down" } else { "chevron-right" };
                    marker(k)
                        .id(("sidebar-toggle", position))
                        .rounded(theme.radius.sm)
                        .hover(|s| s.bg(c.hover))
                        .child(icon(glyph, f32::from(theme.control.icon_medium), tone.marker))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            toggle(PageIntent::Toggle, window, cx);
                        })
                        .into_any_element()
                } else if row.starred {
                    marker(k).child(icon("star", 13. * k, tone.marker)).into_any_element()
                } else {
                    marker(k).child(div().size(px(tone.dot_px * k)).rounded_full().bg(tone.marker)).into_any_element()
                }
            }
        };
        let depth = branch.map_or(0, |row| row.depth);
        // The bookmark is a flush paper tab sealed at the reading-pane spine.
        // Keyboard focus is a separate stroke in the outer margin, without a box.
        let inner = h_flex()
            .id(key)
            .relative()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .h(theme.control.large)
            .pl(px(self.inset(depth)))
            .pr(px(self.page_pad_right()))
            .gap(px(4. * k))
            .rounded_l(theme.radius.sm)
            .cursor_pointer()
            .text_color(tone.label)
            .font_weight(tone.weight)
            .when_some(tone.fill, |d, fill| d.bg(fill))
            .when_some(tone.hover_fill, |d, hover_bg| d.hover(move |s| s.bg(hover_bg).text_color(tone.hover_label)))
            .active(move |s| s.bg(tone.press_fill).text_color(tone.press_label))
            .child(leading)
            .child(div().flex_1().truncate_line().child(single_line(&label)))
            .when_some(tone.trailing_star, |d, star_ink| d.child(icon("star", 13. * k, star_ink)))
            .when(tone.bookmark_spine, |d| {
                d.child(
                    div()
                        .absolute()
                        .right_0()
                        .top(px((4. * k).round()))
                        .bottom(px((4. * k).round()))
                        .w(px(self.spine_width()))
                        .rounded_l(px(k.max(1.)))
                        .bg(c.accent),
                )
            })
            .on_click(move |_, window, cx| on_intent(PageIntent::Open, window, cx));
        (inner, branch, kind, position, tone.cursor_stroke)
    }

    pub fn page(
        self,
        page: RailPage,
        item_h: Pixels,
        theme: Theme,
        on_intent: impl Fn(PageIntent, &mut Window, &mut App) + Clone + 'static,
    ) -> AnyElement {
        let (inner, branch, kind, position, cursor_stroke) = self.page_row(page, theme, on_intent);
        // The non-interactive guide container scopes recurring projections.
        // Both the page and its chevron inherit the target key inside it.
        let line = self.line(inner.into_any_element(), branch, cursor_stroke, item_h, theme);
        match kind {
            RailMarker::Home => line.into_any_element(),
            RailMarker::Favourite => line.id(("sidebar-starred", position)).into_any_element(),
            RailMarker::SavedSearch => line.id(("sidebar-saved-search", position)).into_any_element(),
            RailMarker::Tree(_) => line.id(("sidebar-node", position)).into_any_element(),
        }
    }

    /// Render the recessed sidebar column and its virtualized scroll list.
    /// `rows` projects only the visible `Range<usize>` slice on demand; returning
    /// `Stateful<Div>` lets hosts attach focus tracking, key handlers or drawers.
    pub fn panel<R>(
        self,
        scroll: &UniformListScrollHandle,
        item_count: usize,
        theme: Theme,
        rows: impl Fn(Range<usize>, &App) -> R + 'static,
        on_intent: impl Fn(RailIntent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div>
    where
        R: IntoIterator<Item = RailRow>,
    {
        let rail = Self { secondary_ink: Some(self.secondary_ink(theme)), ..self };
        let k = rail.scale;
        let item_h = Self::item_height(theme);
        let on_intent = Rc::new(on_intent);
        let scroll_list = uniform_list("outline-sidebar-list", item_count, move |range, _window, cx| {
            let projected = rows(range.clone(), cx);
            range
                .zip(projected)
                .map(|(ix, row)| match row {
                    RailRow::Group(group) => {
                        let emit = Rc::clone(&on_intent);
                        let (inner, cursor_stroke) =
                            rail.group_row(group, theme, None, move |intent, window, cx| emit(RailIntent::Group(ix, intent), window, cx));
                        rail.line(inner.into_any_element(), None, cursor_stroke, item_h, theme).into_any_element()
                    }
                    RailRow::Page(page) => {
                        let emit = Rc::clone(&on_intent);
                        rail.page(page, item_h, theme, move |intent, window, cx| emit(RailIntent::Page(ix, intent), window, cx))
                    }
                })
                .collect::<Vec<AnyElement>>()
        })
        .absolute()
        .inset_0()
        // Leave the inner edge open: the active tab meets the reading pane.
        .pl(px(8. * k))
        .py(px(8. * k))
        .track_scroll(scroll);

        let base_scroll = scroll.0.borrow().base_handle.clone();
        div()
            .id("outline-sidebar")
            .relative()
            .flex_none()
            .w(px(rail.width.max(0.)))
            .h_full()
            .flex()
            .flex_col()
            .bg(theme.colors.sidebar_bg)
            .font_family(theme.fonts.ui)
            .text_size(theme.font_size.body)
            .text_color(theme.colors.text)
            .child(ScrollArea::new("outline-sidebar-bar", &base_scroll, scroll_list).flex_1().min_h_0())
    }

    /// Render the full Paper sidebar body: top search trigger (`Search & Jump ⌘K`),
    /// virtualized favorites + outline tree, optional pointer-transparent mountain
    /// landscape (hidden on short windows, never overlapping tree rows), and
    /// Prototype A bottom tool dock.
    pub fn panel_with_chrome<R>(
        self,
        scroll: &UniformListScrollHandle,
        item_count: usize,
        chrome: SidebarChrome,
        theme: Theme,
        rows: impl Fn(Range<usize>, &App) -> R + 'static,
        on_intent: impl Fn(RailIntent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div>
    where
        R: IntoIterator<Item = RailRow>,
    {
        self.panel_with_active_dock(scroll, item_count, chrome, None, theme, rows, on_intent)
    }

    /// Like [`Self::panel_with_chrome`], highlighting `active_dock` when an auxiliary
    /// page (such as Trash) shares the outline sidebar.
    #[allow(clippy::too_many_arguments)]
    pub fn panel_with_active_dock<R>(
        self,
        scroll: &UniformListScrollHandle,
        item_count: usize,
        chrome: SidebarChrome,
        active_dock: Option<DockIntent>,
        theme: Theme,
        rows: impl Fn(Range<usize>, &App) -> R + 'static,
        on_intent: impl Fn(RailIntent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div>
    where
        R: IntoIterator<Item = RailRow>,
    {
        self.panel_with_page_creation(scroll, item_count, chrome, active_dock, theme, None, rows, on_intent)
    }

    /// Opt in to a separate page-creation button without changing the group intent contract.
    #[allow(clippy::too_many_arguments)]
    pub fn panel_with_page_creation<R>(
        self,
        scroll: &UniformListScrollHandle,
        item_count: usize,
        chrome: SidebarChrome,
        active_dock: Option<DockIntent>,
        theme: Theme,
        create: Option<CreatePageHandler>,
        rows: impl Fn(Range<usize>, &App) -> R + 'static,
        on_intent: impl Fn(RailIntent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div>
    where
        R: IntoIterator<Item = RailRow>,
    {
        let rail = Self { secondary_ink: Some(self.secondary_ink(theme)), ..self };
        let k = rail.scale;
        let item_h = Self::item_height(theme);
        let idle_ink = rail.secondary_ink(theme);
        let on_intent = Rc::new(on_intent);

        let show_landscape = chrome.show_landscape;
        let dock_chrome = chrome.dock_chrome(active_dock);
        let on_search = Rc::clone(&on_intent);
        let search_box = div().flex_none().w_full().px(px(8. * k)).pt(px(8. * k)).pb(px(4. * k)).child(
            h_flex()
                .id("sidebar-search-trigger")
                .role(gpui::Role::Button)
                .aria_label(chrome.search_label)
                .w_full()
                .min_w_0()
                .h(px((32. * k).round()))
                .px(px(8. * k))
                .gap(px(6. * k))
                .rounded(theme.radius.md)
                .cursor_pointer()
                .text_size(theme.font_size.body)
                .text_color(idle_ink)
                .hover(move |s| s.bg(theme.colors.hover).text_color(theme.colors.text))
                .active(move |s| s.bg(theme.colors.pressed).text_color(theme.colors.text))
                .child(icon("search", (14. * k).round(), theme.colors.muted))
                .child(div().flex_1().min_w_0().truncate_line().child(chrome.search_label))
                .when_some(chrome.search_shortcut.filter(|s| !s.is_empty()), |d, shortcut| {
                    d.child(div().flex_none().text_size(theme.font_size.xs).text_color(theme.colors.muted).child(shortcut))
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_search(RailIntent::OpenSearch, window, cx);
                }),
        );

        let list_intent = Rc::clone(&on_intent);
        let scroll_list = uniform_list("outline-sidebar-list", item_count, move |range, _window, cx| {
            let projected = rows(range.clone(), cx);
            range
                .zip(projected)
                .map(|(ix, row)| match row {
                    RailRow::Group(group) => {
                        let emit = Rc::clone(&list_intent);
                        let (inner, cursor_stroke) = rail.group_row(group, theme, create.clone(), move |intent, window, cx| {
                            emit(RailIntent::Group(ix, intent), window, cx)
                        });
                        rail.line(inner.into_any_element(), None, cursor_stroke, item_h, theme).into_any_element()
                    }
                    RailRow::Page(page) => {
                        let emit = Rc::clone(&list_intent);
                        rail.page(page, item_h, theme, move |intent, window, cx| emit(RailIntent::Page(ix, intent), window, cx))
                    }
                })
                .collect::<Vec<AnyElement>>()
        })
        .absolute()
        .inset_0()
        // Leave the inner edge open: the active tab meets the reading pane.
        .pl(px(8. * k))
        .pt(px(4. * k))
        .pb(px(8. * k))
        .track_scroll(scroll);

        let dock_intent = Rc::clone(&on_intent);
        let bottom_band = rail.bottom_band(dock_chrome, theme, move |intent, window, cx| {
            dock_intent(RailIntent::Dock(intent), window, cx);
        });

        let base_scroll = scroll.0.borrow().base_handle.clone();
        div()
            .id("outline-sidebar")
            .relative()
            .flex_none()
            .w(px(rail.width.max(0.)))
            .h_full()
            .flex()
            .flex_col()
            .bg(theme.colors.sidebar_bg)
            .font_family(theme.fonts.ui)
            .text_size(theme.font_size.body)
            .text_color(theme.colors.text)
            .child(search_box)
            .child(list_area("outline-sidebar-bar", &base_scroll, scroll_list.into_any_element(), show_landscape, theme))
            .child(bottom_band)
    }

    /// Render a category section heading row (`Options`, `Integrations`, `App`) in the
    /// Paper sidebar's [`GroupTone`] ink. The whole row toggles the section. While
    /// `collapsed` is `None` (search results), the row is a plain label in the same place.
    pub fn section_heading(
        self,
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        collapsed: Option<bool>,
        theme: Theme,
        on_toggle: impl Fn(&mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let k = self.scale;
        let item_h = Self::item_height(theme);
        let tone = GroupTone::resolve_with_secondary(false, theme, self.secondary_ink(theme));
        let title = title.into();
        let inner = h_flex()
            .id(id)
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .h(theme.control.large)
            .pl(px(6. * k))
            .pr(px(self.group_pad_right()))
            .gap(px(4. * k))
            .text_size(theme.font_size.caption)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(tone.title)
            .child(marker(k).when_some(collapsed, |d, collapsed| {
                let glyph = if collapsed { "chevron-right" } else { "chevron-down" };
                d.child(icon(glyph, f32::from(theme.control.icon_small), tone.chevron))
            }))
            .child(div().truncate_line().child(single_line(&title)))
            .when(collapsed.is_some(), |d| {
                d.cursor_pointer()
                    .hover(move |s| s.text_color(tone.hover_title))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, cx| on_toggle(window, cx))
            });
        self.line(inner.into_any_element(), None, false, item_h, theme).into_any_element()
    }

    /// Render a navigation row (icon, label, optional trailing badge) using the Paper
    /// sidebar's [`PageTone`] flush paper tab, inner bookmark spine, and cursor stroke.
    #[allow(clippy::too_many_arguments)]
    pub fn nav_item(
        self,
        id: impl Into<ElementId>,
        icon_name: &'static str,
        label: impl Into<SharedString>,
        trailing: Option<AnyElement>,
        current: bool,
        cursor: bool,
        theme: Theme,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let k = self.scale;
        let c = theme.colors;
        let item_h = Self::item_height(theme);
        let label = label.into();
        let tone = PageTone::resolve_with_secondary(RailMarker::Home, current, false, cursor, theme, self.secondary_ink(theme));
        let leading = marker(k).child(icon(icon_name, 14. * k, tone.marker)).into_any_element();
        let inner = h_flex()
            .id(id)
            .relative()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .h(theme.control.large)
            .pl(px(self.inset(0)))
            .pr(px(self.page_pad_right()))
            .gap(px(4. * k))
            .rounded_l(theme.radius.sm)
            .cursor_pointer()
            .text_color(tone.label)
            .font_weight(tone.weight)
            .when_some(tone.fill, |d, fill| d.bg(fill))
            .when_some(tone.hover_fill, |d, hover_bg| d.hover(move |s| s.bg(hover_bg).text_color(tone.hover_label)))
            .active(move |s| s.bg(tone.press_fill).text_color(tone.press_label))
            .child(leading)
            .child(div().flex_1().truncate_line().child(single_line(&label)))
            .when_some(trailing, |d, t| d.child(t))
            .when(tone.bookmark_spine, |d| {
                d.child(
                    div()
                        .absolute()
                        .right_0()
                        .top(px((4. * k).round()))
                        .bottom(px((4. * k).round()))
                        .w(px(self.spine_width()))
                        .rounded_l(px(k.max(1.)))
                        .bg(c.accent),
                )
            })
            .on_click(move |_, window, cx| on_click(window, cx));
        self.line(inner.into_any_element(), None, tone.cursor_stroke, item_h, theme).into_any_element()
    }

    /// Render the shared Paper mountain landscape (when `chrome.show_landscape`) and
    /// Prototype A bottom tool dock.
    pub fn bottom_band(
        self,
        chrome: SidebarDockChrome,
        theme: Theme,
        on_dock: impl Fn(DockIntent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let k = self.scale;
        let on_dock = Rc::new(on_dock);
        let dock_tone = DockTone::resolve(chrome.show_landscape, theme);
        let btn_size = px((26. * k).round());
        let icon_size = px((14.5 * k).round());
        let active_dock = chrome.active;
        let dock_btn = |id: &'static str, glyph: &'static str, label: &'static str, shortcut: Option<String>, intent: DockIntent| {
            let emit = Rc::clone(&on_dock);
            let tip = dock_tooltip(label, shortcut.as_deref());
            let is_active = active_dock == Some(intent);
            h_flex()
                .id(id)
                .group(id)
                .role(gpui::Role::Button)
                .aria_label(label)
                .size(btn_size)
                .justify_center()
                .rounded(theme.radius.md)
                .cursor_pointer()
                .when(is_active, move |d| d.bg(dock_tone.hover_bg))
                .hover(move |s| s.bg(dock_tone.hover_bg))
                .active(move |s| s.bg(dock_tone.press_bg))
                .tooltip(move |_, cx| {
                    let text = tip.clone();
                    cx.new(|_| HistoryTip(text)).into()
                })
                .child(
                    svg()
                        .path(icon_path(glyph))
                        .size(icon_size)
                        .flex_none()
                        .text_color(if is_active { dock_tone.hover_icon } else { dock_tone.icon })
                        .id((ElementId::from(id), "icon"))
                        .group_hover(id, move |s| s.text_color(dock_tone.hover_icon))
                        .group_active(id, move |s| s.text_color(dock_tone.press_icon)),
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    emit(intent, window, cx);
                })
        };

        let show_update_badge = self.width >= 216. * k;
        let update_btn = chrome.update.map(|update| {
            let emit = Rc::clone(&on_dock);
            let tip = update.tooltip.clone();
            let glyph = match update.kind {
                DockUpdateKind::Available | DockUpdateKind::Downloading => "arrow-up-circle",
                DockUpdateKind::Installing => "refresh-cw",
                DockUpdateKind::Failed => "triangle-alert",
            };
            let badge = show_update_badge.then_some(update.badge).flatten().filter(|b| !b.is_empty());
            let has_badge = badge.is_some();
            let dot_size = px((4.5 * k).round().max(4.));
            let update_group = "sidebar-dock-update";
            let update_icon = div()
                .relative()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    svg()
                        .path(icon_path(glyph))
                        .size(px((13.5 * k).round()))
                        .flex_none()
                        .text_color(dock_tone.update_fg)
                        .id((ElementId::from(update_group), "icon"))
                        .group_hover(update_group, move |s| s.text_color(dock_tone.update_hover_fg))
                        .group_active(update_group, move |s| s.text_color(dock_tone.update_press_fg)),
                )
                .child(div().absolute().top(px(-1.)).right(px(-1.5)).size(dot_size).rounded_full().bg(dock_tone.update_dot));
            h_flex()
                .id(update_group)
                .group(update_group)
                .role(gpui::Role::Button)
                .aria_label(update.tooltip)
                .h(px((22. * k).round()))
                .when(has_badge, |d| d.px(px((7. * k).round())).gap(px((5. * k).round())))
                .when(!has_badge, |d| d.w(btn_size).justify_center())
                .rounded_full()
                .cursor_pointer()
                .bg(dock_tone.update_bg)
                .text_color(dock_tone.update_fg)
                .text_size(theme.font_size.xs)
                .font_weight(FontWeight::MEDIUM)
                .hover(move |s| s.bg(dock_tone.update_hover_bg).text_color(dock_tone.update_hover_fg))
                .active(move |s| s.bg(dock_tone.update_press_bg).text_color(dock_tone.update_press_fg))
                .tooltip(move |_, cx| {
                    let text = tip.clone();
                    cx.new(|_| HistoryTip(text)).into()
                })
                .child(update_icon)
                .when_some(badge, |d, text| d.child(div().truncate_line().child(text)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    emit(DockIntent::OpenUpdate, window, cx);
                })
        });

        let dock = h_flex()
            .id("outline-sidebar-dock")
            .flex_none()
            .w_full()
            .h(Self::dock_height(theme))
            .px(px(8. * k))
            .justify_between()
            .when_some(dock_tone.background, |d, bg| d.bg(bg))
            .when(!chrome.show_landscape, |d| d.border_t_1().border_color(theme.colors.divider))
            .child(
                h_flex()
                    .gap(px((3. * k).round()))
                    .child(dock_btn(
                        "sidebar-dock-settings",
                        "settings",
                        chrome.settings_label,
                        chrome.settings_shortcut,
                        DockIntent::OpenSettings,
                    ))
                    .child(dock_btn("sidebar-dock-trash", "trash-2", chrome.trash_label, chrome.trash_shortcut, DockIntent::OpenTrash))
                    .child(dock_btn("sidebar-dock-today", "calendar", chrome.today_label, chrome.today_shortcut, DockIntent::OpenToday))
                    .child(dock_btn(
                        "sidebar-dock-commands",
                        "command",
                        chrome.commands_label,
                        chrome.commands_shortcut,
                        DockIntent::OpenCommands,
                    )),
            )
            .children(update_btn);

        if chrome.show_landscape {
            v_flex().flex_none().w_full().child(SidebarLandscape::new(self.width)).child(dock).into_any_element()
        } else {
            dock.into_any_element()
        }
    }

    /// Render a Paper sidebar column with a custom top search slot and scrollable list
    /// (used by the Settings navigation sidebar) sharing the same recessed desk surface,
    /// mountain landscape, and bottom tool dock as [`Self::panel_with_chrome`].
    #[allow(clippy::too_many_arguments)]
    pub fn custom_panel(
        self,
        id: &'static str,
        search_slot: AnyElement,
        scroll_id: &'static str,
        scroll: &gpui::ScrollHandle,
        list: AnyElement,
        dock: SidebarDockChrome,
        theme: Theme,
        on_dock: impl Fn(DockIntent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        let rail = Self { secondary_ink: Some(self.secondary_ink(theme)), ..self };
        let k = rail.scale;
        let search_box = div().flex_none().w_full().px(px(8. * k)).pt(px(8. * k)).pb(px(4. * k)).child(search_slot);
        let show_landscape = dock.show_landscape;
        let bottom_band = rail.bottom_band(dock, theme, on_dock);
        div()
            .id(id)
            .relative()
            .flex_none()
            .w(px(rail.width.max(0.)))
            .h_full()
            .flex()
            .flex_col()
            .bg(theme.colors.sidebar_bg)
            .font_family(theme.fonts.ui)
            .text_size(theme.font_size.body)
            .text_color(theme.colors.text)
            .child(search_box)
            .child(list_area(scroll_id, scroll, list, show_landscape, theme))
            .child(bottom_band)
    }

    /// Column-resize hit target straddling the sidebar's inner divider.
    /// Single-press begins dragging; double-click resets to the default width.
    pub fn resize_handle(
        self,
        resizing: bool,
        theme: Theme,
        on_intent: impl Fn(ResizeIntent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        let width_px = self.width;
        div()
            .id("outline-sidebar-resize")
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(width_px - 3.))
            .w(px(6.))
            .cursor_col_resize()
            .flex()
            .justify_center()
            .child(
                div()
                    .w(px(2.))
                    .h_full()
                    .when(resizing, |d| d.bg(theme.colors.accent.opacity(0.6)))
                    .when(!resizing, |d| d.hover(|s| s.bg(theme.colors.accent.opacity(0.45)))),
            )
            .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                let intent = if ev.click_count >= 2 {
                    ResizeIntent::Reset
                } else {
                    ResizeIntent::Begin { start_x: f32::from(ev.position.x), width_px }
                };
                on_intent(intent, window, cx);
            })
    }
}

/// Wrap a fixed-width desktop sidebar column so it slides smoothly along the
/// left viewport edge (`visible_width` in `0..=full_width`) without changing
/// the sidebar's own layout width or causing label wrap/flicker.
pub fn wrap_sidebar_rail_motion(column: AnyElement, full_width: f32, visible_width: f32) -> AnyElement {
    let full = full_width.max(0.);
    let vis = visible_width.clamp(0., full);
    if (full - vis).abs() < 0.5 {
        return column;
    }
    div()
        .flex_none()
        .w(px(vis))
        .h_full()
        .overflow_hidden()
        .child(div().flex_none().w(px(full)).h_full().ml(px(vis - full)).child(column))
        .into_any_element()
}

/// Overlay drawer wrapper for narrow viewports: pairs the sidebar panel with a
/// dimmed [`Scrim`] and the `#outline-dismiss` close tab. Returns the outer
/// positioned [`Div`] so hosts can attach command/action handlers directly.
#[derive(Clone, Copy, Debug)]
pub struct SidebarDrawer {
    theme: Theme,
    progress: f32,
    drawer_width: f32,
}

impl SidebarDrawer {
    pub fn new(theme: Theme) -> Self {
        Self { theme, progress: 1.0, drawer_width: 0.0 }
    }

    /// Set eased slide & scrim progress (`0.0` hidden ..= `1.0` fully open) for
    /// a drawer of `drawer_width` logical pixels.
    pub fn with_progress(mut self, progress: f32, drawer_width: f32) -> Self {
        self.progress = progress.clamp(0.0, 1.0);
        self.drawer_width = drawer_width.max(0.0);
        self
    }

    fn slide_offset(self) -> Pixels {
        if self.progress >= 1.0 || self.drawer_width <= 0.0 {
            px(0.)
        } else {
            px(-self.drawer_width * (1.0 - self.progress))
        }
    }

    pub fn wrap(self, panel: AnyElement, focus: &FocusHandle, on_intent: impl Fn(&DrawerIntent, &mut Window, &mut App) + 'static) -> Div {
        let theme = self.theme;
        let offset = self.slide_offset();
        let scrim_bg = theme.colors.scrim.opacity(self.progress);
        let sliding_panel = if offset < px(0.) { div().flex_none().h_full().ml(offset).child(panel).into_any_element() } else { panel };
        let backdrop = div()
            .id("outline-dismiss")
            .relative()
            .h_full()
            .flex_1()
            .min_w_0()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                on_intent(&DrawerIntent::Dismiss, window, cx);
            })
            .child(
                div()
                    .absolute()
                    // A close tab attached to the paper edge, inside the
                    // guaranteed 48px dismissal strip even at 18px UI size.
                    .left_0()
                    .top(px(6. * theme.ui_scale))
                    .w(px(40.))
                    .h(px((34. * theme.ui_scale).clamp(32., 44.)))
                    .rounded_r(theme.radius.md)
                    .flex()
                    .justify_center()
                    .items_center()
                    .bg(theme.colors.sidebar_bg)
                    .child(icon("x", (15. * theme.ui_scale).clamp(14., 20.), theme.colors.text)),
            );
        div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .child(Scrim::new().track_focus(focus).justify_start().bg(scrim_bg).child(sliding_panel).child(backdrop))
    }

    /// Non-interactive exit presentation used while the narrow drawer slides out
    /// so Frame 0 of dismissal immediately restores focus and input to the outline.
    pub fn wrap_closing(self, panel: AnyElement) -> Div {
        let theme = self.theme;
        let offset = self.slide_offset();
        let scrim_bg = theme.colors.scrim.opacity(self.progress);
        div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .flex()
            .justify_start()
            .bg(scrim_bg)
            .child(div().flex_none().h_full().ml(offset).child(panel))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::sidebar_drawer_width;
    use crate::ui::theme::color::{ColorOverrides, Colors};
    use crate::ui::theme::{ThemeOptions, ThemeRegistry, ACCENTS, UI_SIZES};
    use gpui::{Refineable, Style};

    fn resolved<E: Styled>(mut el: E) -> Style {
        let mut style = Style::default();
        style.refine(el.style());
        style
    }

    fn composited_surface(desk: Hsla, fill: Option<Hsla>) -> Hsla {
        fill.map_or(desk, |overlay| over(desk, overlay))
    }

    #[test]
    fn sidebar_keeps_titles_visible_in_the_narrowest_tree() {
        for k in [11. / 13., 1., 18. / 13.] {
            for width in [
                MIN_SIDEBAR_WIDTH * k,
                sidebar_drawer_width(k, 320.).unwrap(),
                sidebar_drawer_width(k, 390.).unwrap(),
                clamp_sidebar_width(240. * k, k, 1280.),
            ] {
                let rail = SidebarRail::new(width, k);
                let (cursor_left, cursor_w) = rail.cursor_stroke();
                assert_eq!(rail.inset(0), 6. * k);
                assert!(cursor_left + cursor_w + 1.5 <= rail.inset(0));
                assert!(rail.levels >= 3);
                for depth in [0, 1, 2, 3, 4, 10, 80] {
                    let inset = rail.inset(depth);
                    assert!(inset + (8. + 20. + 4. + 65. + 4. + 14. + 16.) * k + 1. <= width + 0.001);
                    assert!((rail.axis(depth) + 0.5 - (inset + 10. * k)).abs() <= 0.501);
                }
            }
        }
    }

    #[test]
    fn guides_end_only_after_the_last_child_and_never_exceed_the_visible_rail() {
        let rail = SidebarRail::new(240., 1.);
        let row = Branch { depth: 2, next_depth: 1, expandable: true, expanded: false, starred: false };
        let h = px(30.);
        let mut ends = rail.guides(row, h);
        assert_eq!(ends.next(), Some((rail.axis(0), px(0.), px(0.))));
        assert_eq!(ends.next(), Some((rail.axis(1), px(0.), h * 0.5)));
        assert_eq!(ends.next(), None);

        let opened = Branch { expanded: true, next_depth: 3, ..row };
        let mut marks = rail.guides(opened, h);
        assert_eq!(marks.nth(1), Some((rail.axis(1), px(0.), px(0.))));
        assert_eq!(marks.next(), Some((rail.axis(2), h * 0.78, px(0.))));
        assert_eq!(marks.next(), None);
        let deep = Branch { depth: 80, next_depth: 81, ..opened };
        assert_eq!(rail.guides(deep, h).count(), rail.levels);
    }

    #[test]
    fn paper_ink_hierarchy_separates_desk_ancestors_focus_and_open_page_across_themes() {
        let registry = ThemeRegistry::builtin();
        let tree_leaf = RailMarker::Tree(Branch { depth: 2, next_depth: 2, expandable: false, expanded: false, starred: false });
        let tree_starred_branch = RailMarker::Tree(Branch { depth: 1, next_depth: 2, expandable: true, expanded: true, starred: true });
        let accent_names: Vec<&str> = std::iter::once("").chain(ACCENTS.iter().map(|(name, _, _)| *name)).collect();

        let assert_palette = |label_id: &str, theme: Theme, high_contrast: bool| {
            let c = theme.colors;
            let desk = c.sidebar_bg;
            let min_ratio = if high_contrast { AAA_HIGH_CONTRAST_TEXT } else { AA_NORMAL_TEXT };
            let muted_clears_aa = contrast_ratio(c.muted, desk) >= AA_NORMAL_TEXT;

            let group_idle = GroupTone::resolve(false, theme);
            let group_focus = GroupTone::resolve(true, theme);
            assert_eq!(group_idle.fill, None);
            assert!(!group_idle.cursor_stroke);
            assert_eq!(group_idle.title == c.muted, muted_clears_aa, "{label_id}: touch muted only when sub-AA");
            assert_ne!(group_idle.title, c.text, "{label_id}: idle heading stays quieter than primary ink");
            assert_eq!(group_focus.fill, Some(c.hover));
            assert!(group_focus.cursor_stroke);
            assert_eq!(group_focus.title, c.text);
            assert_eq!(group_focus.chevron, c.accent);
            assert!(contrast_ratio(group_idle.title, composited_surface(desk, group_idle.fill)) >= min_ratio, "{label_id}: group_idle");
            assert!(contrast_ratio(group_idle.hover_title, desk) >= min_ratio, "{label_id}: group_hover");
            assert!(contrast_ratio(group_focus.title, composited_surface(desk, group_focus.fill)) >= min_ratio, "{label_id}: group_focus");

            for kind in [RailMarker::Home, RailMarker::Favourite, tree_leaf, tree_starred_branch] {
                let idle = PageTone::resolve(kind, false, false, false, theme);
                let anc = PageTone::resolve(kind, false, true, false, theme);
                let anc_focus = PageTone::resolve(kind, false, true, true, theme);
                let focus = PageTone::resolve(kind, false, false, true, theme);
                let open = PageTone::resolve(kind, true, false, false, theme);
                let open_focus = PageTone::resolve(kind, true, false, true, theme);

                assert_eq!(idle.fill, None, "{label_id}: idle stays on desk");
                assert_eq!(anc.fill, None, "{label_id}: ancestor has no false current wash");
                assert_eq!(idle.label == c.muted, muted_clears_aa, "{label_id}: preserve passing muted ink");
                assert_ne!(idle.label, c.text, "{label_id}: idle row stays quieter than primary ink");
                assert_eq!(idle.weight, FontWeight::NORMAL);
                assert_eq!((anc.label, anc.weight), (c.text, FontWeight::MEDIUM));
                assert_eq!((anc_focus.label, anc_focus.weight), (c.text, FontWeight::MEDIUM));
                assert_eq!((focus.label, focus.weight), (c.text, FontWeight::NORMAL));
                assert_eq!((open.label, open.weight), (c.text, FontWeight::SEMIBOLD));

                assert!(!idle.bookmark_spine && !idle.cursor_stroke);
                assert!(!anc.bookmark_spine && !anc.cursor_stroke);
                assert!(!focus.bookmark_spine && focus.cursor_stroke);
                assert!(open.bookmark_spine && !open.cursor_stroke);
                assert!(open_focus.bookmark_spine && open_focus.cursor_stroke);

                let open_fill = open.fill.expect("open page lifts onto a paper tab");
                let open_focus_fill = open_focus.fill.expect("focused open page keeps a paper tab");
                let focus_fill = focus.fill.expect("keyboard cursor washes the focused row");
                assert!((open_fill.a - 1.).abs() < 1e-4, "{label_id}: paper tab is opaque");
                assert_ne!(open_fill, desk, "{label_id}: paper tab separates from desk");
                assert_ne!(open_fill, focus_fill, "{label_id}: open page and cursor wash differ");
                assert_ne!(open_fill, open_focus_fill, "{label_id}: cursor on open page deepens tab");
                if !theme.dark && !high_contrast {
                    assert!(relative_luminance(open_fill) > relative_luminance(desk), "{label_id}: light paper tab lifts above desk");
                }

                for (state_name, fg, bg) in [
                    ("page_idle", idle.label, composited_surface(desk, idle.fill)),
                    ("page_idle_hover", idle.hover_label, composited_surface(desk, idle.hover_fill)),
                    ("page_idle_press", idle.press_label, over(desk, idle.press_fill)),
                    ("page_ancestor", anc.label, composited_surface(desk, anc.fill)),
                    ("page_ancestor_focus", anc_focus.label, composited_surface(desk, anc_focus.fill)),
                    ("page_focus", focus.label, composited_surface(desk, focus.fill)),
                    ("page_focus_hover", focus.hover_label, composited_surface(desk, focus.hover_fill)),
                    ("page_open", open.label, composited_surface(desk, open.fill)),
                    ("page_open_press", open.press_label, over(desk, open.press_fill)),
                    ("page_open_focus", open_focus.label, composited_surface(desk, open_focus.fill)),
                    ("page_open_focus_press", open_focus.press_label, over(desk, open_focus.press_fill)),
                ] {
                    let ratio = contrast_ratio(fg, bg);
                    assert!(ratio >= min_ratio, "{label_id} ({state_name}): {ratio:.6} < {min_ratio}");
                }
            }
            let open_branch = PageTone::resolve(tree_starred_branch, true, false, false, theme);
            let idle_branch = PageTone::resolve(tree_starred_branch, false, false, false, theme);
            assert_eq!(open_branch.marker, c.accent);
            assert_eq!(open_branch.trailing_star, Some(c.star));
            assert_eq!(idle_branch.trailing_star, Some(c.muted));
        };

        for entry in registry.themes() {
            let high_contrast = entry.id.starts_with("high-contrast");
            for &accent in &accent_names {
                let theme = registry.resolve(&ThemeOptions { theme: entry.id, dark: entry.dark, accent, ..Default::default() });
                let id = format!("{}/{}", entry.id, if accent.is_empty() { "theme" } else { accent });
                assert_palette(&id, theme, high_contrast);
            }
        }
        for (id, base, dark) in [("derived-light", Theme::light(), false), ("derived-dark", Theme::dark(), true)] {
            let theme = Theme { colors: Colors::derive(dark, &ColorOverrides::default()), dark, ..base };
            assert_palette(id, theme, false);
        }

        // Precomputing secondary ink once per sidebar render must match per-row resolution bit-for-bit.
        for (id, dark) in [("flowie-light", false), ("flowie-dark", true), ("high-contrast-light", false), ("high-contrast-dark", true)] {
            let theme = registry.resolve(&ThemeOptions { theme: id, dark, ..Default::default() });
            let rail = SidebarRail::for_theme(240., theme);
            let ink = rail.secondary_ink(theme);
            assert_eq!(ink, legible_secondary_ink(theme.colors.muted, theme.colors.text, theme.colors.sidebar_bg));
            assert_eq!(GroupTone::resolve_with_secondary(false, theme, ink), GroupTone::resolve(false, theme));
            assert_eq!(
                PageTone::resolve_with_secondary(tree_leaf, false, false, false, theme, ink),
                PageTone::resolve(tree_leaf, false, false, false, theme)
            );
        }
    }

    #[test]
    fn rows_never_draw_selection_or_focus_boxes() {
        let registry = ThemeRegistry::builtin();
        let rail = SidebarRail::new(220., 1.);
        let item_h = px(30.);
        for (id, dark) in [("flowie-light", false), ("flowie-dark", true), ("high-contrast-light", false), ("high-contrast-dark", true)] {
            let theme = registry.resolve(&ThemeOptions { theme: id, dark, ..Default::default() });
            for cursor in [false, true] {
                let (group_inner, stroke) = rail.group_row(
                    RailGroup { id: "g", title: "Outline", collapsed: false, has_actions: true, cursor },
                    theme,
                    None,
                    |_, _, _| {},
                );
                let group_style = resolved(group_inner);
                assert_eq!(group_style.border_widths.top, px(0.).into());
                assert_eq!(group_style.border_widths.right, px(0.).into());
                assert_eq!(group_style.border_widths.bottom, px(0.).into());
                assert_eq!(group_style.border_widths.left, px(0.).into());
                assert_eq!(group_style.border_color, None);
                assert!(group_style.box_shadow.is_empty());

                let outer = resolved(rail.line(div().into_any_element(), None, stroke, item_h, theme));
                assert_eq!(outer.border_widths.top, px(0.).into());
                assert_eq!(outer.border_color, None);

                for (current, ancestor) in [(false, false), (false, true), (true, false)] {
                    let (page_inner, branch, _, _, page_stroke) = rail.page_row(
                        RailPage {
                            key: "p".into(),
                            position: 0,
                            label: "Paper".into(),
                            marker: RailMarker::Tree(Branch { depth: 1, next_depth: 0, expandable: true, expanded: false, starred: true }),
                            current,
                            ancestor,
                            cursor,
                        },
                        theme,
                        |_, _, _| {},
                    );
                    let style = resolved(page_inner);
                    assert_eq!(style.border_widths.top, px(0.).into(), "{id} current={current} cursor={cursor}");
                    assert_eq!(style.border_widths.right, px(0.).into());
                    assert_eq!(style.border_widths.bottom, px(0.).into());
                    assert_eq!(style.border_widths.left, px(0.).into());
                    assert_eq!(style.border_color, None);
                    assert!(style.box_shadow.is_empty());
                    // Flush right edge meets the reading pane; only the outer edge rounds.
                    assert_eq!(style.corner_radii.top_left, theme.radius.sm.into());
                    assert_eq!(style.corner_radii.bottom_left, theme.radius.sm.into());
                    assert_eq!(style.corner_radii.top_right, px(0.).into());
                    assert_eq!(style.corner_radii.bottom_right, px(0.).into());

                    let line_style = resolved(rail.line(div().into_any_element(), branch, page_stroke, item_h, theme));
                    assert_eq!(line_style.border_widths.top, px(0.).into());
                    assert_eq!(line_style.border_color, None);
                }
            }
        }
    }

    #[test]
    fn narrow_widths_clamp_depth_and_single_line_labels_without_breaking_clusters() {
        assert_eq!(single_line("First line\nSecond line"), "First line");
        assert_eq!(single_line("Title\r\nNote"), "Title");
        let cluster = "👩‍💻";
        assert_eq!(
            single_line(&format!("{}tail", cluster.repeat(MAX_LABEL_GRAPHEMES))),
            format!("{}…", cluster.repeat(MAX_LABEL_GRAPHEMES))
        );
        let cjk = "纸";
        assert_eq!(single_line(&cjk.repeat(MAX_LABEL_GRAPHEMES)), cjk.repeat(MAX_LABEL_GRAPHEMES));

        for ui_size in UI_SIZES {
            let k = ui_size as f32 / 13.;
            for width in [96. * k, 120. * k, 150. * k] {
                let rail = SidebarRail::new(width, k);
                assert_eq!(rail.levels, 0);
                assert_eq!(rail.inset(0), 6. * k);
                assert_eq!(rail.inset(12), 6. * k);
                assert_eq!(
                    rail.guides(Branch { depth: 4, next_depth: 4, expandable: true, expanded: true, starred: false }, px(30.)).count(),
                    0
                );
                let (cursor_left, cursor_w) = rail.cursor_stroke();
                assert!(cursor_left + cursor_w < rail.inset(0));
                assert!(rail.spine_width() + 4. * k < rail.page_pad_right());
            }
        }
    }

    #[test]
    fn dock_tone_maintains_legible_contrast_across_all_themes_and_accents() {
        let registry = ThemeRegistry::builtin();
        let accent_names: Vec<&str> = std::iter::once("").chain(ACCENTS.iter().map(|(name, _, _)| *name)).collect();

        let assert_dock = |label: &str, theme: Theme| {
            for on_landscape in [false, true] {
                let tone = DockTone::resolve(on_landscape, theme);
                let mode = if on_landscape { "landscape" } else { "fallback" };
                assert_eq!(tone.background.is_some(), on_landscape, "{label} ({mode}): background presence");

                let hover_surface = over(tone.surface, tone.hover_bg);
                let press_surface = over(tone.surface, tone.press_bg);
                let update_surface = over(tone.surface, tone.update_bg);
                let update_hover_surface = over(tone.surface, tone.update_hover_bg);
                let update_press_surface = over(tone.surface, tone.update_press_bg);

                let rest_cr = contrast_ratio(tone.icon, tone.surface);
                let hover_surface_cr = contrast_ratio(tone.hover_icon, hover_surface);
                let press_surface_cr = contrast_ratio(tone.press_icon, press_surface);
                let hover_shore_cr = contrast_ratio(tone.hover_icon, tone.surface);
                let press_shore_cr = contrast_ratio(tone.press_icon, tone.surface);
                let update_pill_cr = contrast_ratio(tone.update_fg, update_surface);

                assert!(rest_cr >= AA_UI_ICON, "{label} ({mode}) idle icon: {rest_cr:.3}");
                assert!(hover_surface_cr >= AA_UI_ICON, "{label} ({mode}) hover icon: {hover_surface_cr:.3}");
                assert!(press_surface_cr >= AA_UI_ICON, "{label} ({mode}) press icon: {press_surface_cr:.3}");
                assert!(
                    rest_cr < hover_shore_cr && hover_shore_cr < press_shore_cr,
                    "{label} ({mode}) icon contrast ordering: rest={rest_cr:.3} hover={hover_shore_cr:.3} press={press_shore_cr:.3}"
                );
                if on_landscape {
                    assert!(
                        rest_cr < hover_surface_cr && hover_surface_cr < press_surface_cr,
                        "{label} ({mode}) icon chip contrast ordering: rest={rest_cr:.3} hover={hover_surface_cr:.3} press={press_surface_cr:.3}"
                    );
                    let update_shore_cr = contrast_ratio(tone.update_fg, tone.surface);
                    assert!(
                        update_shore_cr > rest_cr,
                        "{label} ({mode}) update foreground must stand above rest icon on shore: update={update_shore_cr:.3} rest={rest_cr:.3}"
                    );
                }
                assert!(update_pill_cr >= AA_NORMAL_TEXT, "{label} ({mode}) update pill text: {update_pill_cr:.3}");
                assert!(
                    update_pill_cr > rest_cr,
                    "{label} ({mode}) update indicator contrast must exceed rest icon: update={update_pill_cr:.3} rest={rest_cr:.3}"
                );
                assert!(
                    contrast_ratio(tone.update_hover_fg, update_hover_surface) >= AA_NORMAL_TEXT,
                    "{label} ({mode}) update hover: {:.3}",
                    contrast_ratio(tone.update_hover_fg, update_hover_surface)
                );
                assert!(
                    contrast_ratio(tone.update_press_fg, update_press_surface) >= AA_NORMAL_TEXT,
                    "{label} ({mode}) update press: {:.3}",
                    contrast_ratio(tone.update_press_fg, update_press_surface)
                );
            }
        };

        for entry in registry.themes() {
            for &accent in &accent_names {
                let theme = registry.resolve(&ThemeOptions { theme: entry.id, dark: entry.dark, accent, ..Default::default() });
                let id = format!("{}/{}", entry.id, if accent.is_empty() { "theme" } else { accent });
                assert_dock(&id, theme);
            }
        }
        for (id, base, dark) in [("derived-light", Theme::light(), false), ("derived-dark", Theme::dark(), true)] {
            let theme = Theme { colors: Colors::derive(dark, &ColorOverrides::default()), dark, ..base };
            assert_dock(id, theme);
        }

        assert_eq!(dock_tooltip("Settings", Some("⌘,")), "Settings    ⌘,");
        assert_eq!(dock_tooltip("Trash", None), "Trash");
        assert_eq!(dock_tooltip("Trash", Some("")), "Trash");
    }

    #[test]
    fn resize_tracker_clamps_live_drag_and_commits_unscaled_logical_width() {
        let mut resize = SidebarResize::new();
        assert!(!resize.is_active());
        assert_eq!(resize.live_width(1.5, 1600.), None);
        assert_eq!(resize.update(300., 1.5, 1600.), None);
        assert_eq!(resize.finish(1.5), None);

        // Scale 1.5: min = 270px, max = 570px.
        resize.begin(360., 360.);
        assert!(resize.is_active());
        assert_eq!(resize.update(100., 1.5, 1600.), Some(270.));
        assert_eq!(resize.update(800., 1.5, 1600.), Some(570.));
        // Narrower desktop viewport caps live width at 40% of window width (40% of 900 = 360px).
        assert_eq!(resize.update(800., 1.5, 900.), Some(360.));
        assert_eq!(resize.live_width(1.5, 900.), Some(360.));
        assert_eq!(resize.finish(1.5), Some(240));
        assert!(!resize.is_active());

        resize.begin(240., 240.);
        resize.cancel();
        assert!(!resize.is_active());
        assert_eq!(resize.finish(1.), None);
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod layout_tests {
    use super::*;
    use crate::config::MIN_SIDEBAR_WIDTH;
    use crate::ui::styled::v_flex;
    use crate::ui::theme::{set_active_theme, ThemeOptions, ThemeRegistry};
    use gpui::{point, size, Context, ScrollHandle, TestAppContext};

    struct NarrowRailProbe {
        theme: Theme,
        list: ScrollHandle,
        width: f32,
        events: Vec<&'static str>,
    }

    impl NarrowRailProbe {
        fn item_h(&self) -> Pixels {
            SidebarRail::item_height(self.theme)
        }
    }

    impl Render for NarrowRailProbe {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            set_active_theme(self.theme, cx);
            window.set_rem_size(self.theme.rem_size());
            let k = self.theme.ui_scale;
            let rail = SidebarRail::for_theme(self.width, self.theme);
            let item_h = self.item_h();
            let entity = cx.weak_entity();
            let group_entity = entity.clone();
            let group = rail.group(
                RailGroup {
                    id: "outline-sidebar-outline-title",
                    title: "Outline Section With An Extraordinarily Long Localized Heading\nIgnored Second Line",
                    collapsed: false,
                    has_actions: true,
                    cursor: true,
                },
                item_h,
                self.theme,
                move |intent, cx| {
                    let _ = group_entity.update(cx, |this, _| match intent {
                        GroupIntent::ToggleGroup => this.events.push("group-toggle"),
                        GroupIntent::ExpandAll(true) => this.events.push("expand-all"),
                        GroupIntent::ExpandAll(false) => this.events.push("collapse-all"),
                    });
                },
            );
            let page_entity = entity.clone();
            let current_page = rail.page(
                RailPage {
                    key: "probe-current".into(),
                    position: 1,
                    label: "纸墨层级与窄宽度截断 Chapter One — A Very Long Multiword Page Title That Must Never Wrap\nTrailing Note".into(),
                    marker: RailMarker::Tree(Branch { depth: 3, next_depth: 0, expandable: true, expanded: true, starred: true }),
                    current: true,
                    ancestor: false,
                    cursor: false,
                },
                item_h,
                self.theme,
                move |intent, _, cx| {
                    let _ = page_entity.update(cx, |this, _| match intent {
                        PageIntent::Toggle => this.events.push("page-toggle"),
                        PageIntent::Open => this.events.push("page-open"),
                    });
                },
            );
            let focus_page = rail.page(
                RailPage {
                    key: "probe-favourite".into(),
                    position: 2,
                    label: "Starred Shortcut With UnbrokenSupercalifragilisticexpialidociousToken".into(),
                    marker: RailMarker::Favourite,
                    current: false,
                    ancestor: false,
                    cursor: true,
                },
                item_h,
                self.theme,
                move |intent, _, cx| {
                    let _ = entity.update(cx, |this, _| {
                        if matches!(intent, PageIntent::Open) {
                            this.events.push("fav-open");
                        }
                    });
                },
            );
            v_flex()
                .id("probe-sidebar")
                .track_scroll(&self.list)
                .w(px(self.width))
                .pl(px(8. * k))
                .bg(self.theme.colors.input_bg)
                .font_family(self.theme.fonts.ui)
                .text_size(self.theme.font_size.body)
                .child(group)
                .child(current_page)
                .child(focus_page)
        }
    }

    #[gpui::test]
    fn narrow_rail_truncates_groups_and_pages_inside_the_column_without_wrapping(cx: &mut TestAppContext) {
        let list = ScrollHandle::new();
        let theme = ThemeRegistry::builtin().resolve(&ThemeOptions { ui_size: 18, dark: false, ..Default::default() });
        let k = theme.ui_scale;
        let (view, cx) = cx.add_window_view(|_, _| NarrowRailProbe { theme, list: list.clone(), width: 160. * k, events: Vec::new() });
        cx.simulate_resize(size(px(390.), px(640.)));

        for width in [140. * k, MIN_SIDEBAR_WIDTH * k, 272.] {
            view.update(cx, |v, cx| {
                v.width = width;
                cx.notify();
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let expected_h = view.read_with(cx, |v, _| v.item_h());
            for ix in 0..3 {
                let b = list.bounds_for_item(ix).unwrap();
                assert!(f32::from(b.size.height - expected_h).abs() < 0.5, "row {ix} wrapped at width {width}: {:?}", b.size);
                assert!(f32::from(b.right()) <= width + 0.5, "row {ix} overflowed {width}: {:?}", b);
            }
        }

        // At minimum sidebar width (180 * k), verify truncated titles never cover trailing actions or leading chevrons.
        let width = MIN_SIDEBAR_WIDTH * k;
        view.update(cx, |v, cx| {
            v.width = width;
            v.events.clear();
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let rail = SidebarRail::new(width, k);
        let g = list.bounds_for_item(0).unwrap();
        let p = list.bounds_for_item(1).unwrap();
        let btn = theme.control.medium;
        let group_title_pt = point(g.left() + px(16. * k), g.center().y);
        let expand_all_pt = point(g.right() - px(rail.group_pad_right()) - btn * 1.5 - px(2. * k), g.center().y);
        let chevron_pt = point(p.left() + px(rail.inset(3) + 10. * k), p.center().y);
        let open_pt = point(p.left() + px(rail.inset(3) + 28. * k), p.center().y);

        for at in [group_title_pt, expand_all_pt, chevron_pt, open_pt] {
            cx.simulate_mouse_down(at, MouseButton::Left, Default::default());
            cx.simulate_mouse_up(at, MouseButton::Left, Default::default());
            cx.run_until_parked();
        }
        view.read_with(cx, |v, _| {
            assert_eq!(v.events, ["group-toggle", "expand-all", "page-toggle", "page-open"]);
        });
    }

    struct StandaloneSidebarHost {
        theme: Theme,
        scroll: UniformListScrollHandle,
        focus: gpui::FocusHandle,
        resize: SidebarResize,
        base_width: f32,
        group_collapsed: bool,
        branch_expanded: bool,
        current_ix: usize,
        cursor: Option<usize>,
        total_pages: usize,
        max_projected_slice: Rc<std::cell::Cell<usize>>,
        intents: Vec<RailIntent>,
        resets: usize,
    }

    impl StandaloneSidebarHost {
        fn item_count(&self) -> usize {
            if self.group_collapsed {
                1
            } else {
                2 + if self.branch_expanded { self.total_pages } else { 1 }
            }
        }
    }

    impl Render for StandaloneSidebarHost {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            set_active_theme(self.theme, cx);
            window.set_rem_size(self.theme.rem_size());
            let win_w = f32::from(window.viewport_size().width);
            let k = self.theme.ui_scale;
            let width = self.resize.live_width(k, win_w).unwrap_or(self.base_width);
            let rail = SidebarRail::for_theme(width, self.theme);
            let count = self.item_count();
            let collapsed = self.group_collapsed;
            let branch_expanded = self.branch_expanded;
            let current_ix = self.current_ix;
            let cursor = self.cursor;
            let max_slice = Rc::clone(&self.max_projected_slice);
            let entity = cx.weak_entity();
            let panel_entity = entity.clone();

            let panel = rail
                .panel(
                    &self.scroll,
                    count,
                    self.theme,
                    move |range, _cx| {
                        max_slice.set(max_slice.get().max(range.len()));
                        range
                            .map(|ix| match ix {
                                0 => RailRow::Group(RailGroup {
                                    id: "outline-sidebar-outline-title",
                                    title: "Outline",
                                    collapsed,
                                    has_actions: true,
                                    cursor: cursor == Some(0),
                                }),
                                1 => RailRow::Page(RailPage {
                                    key: "standalone-home".into(),
                                    position: 1,
                                    label: "Home".into(),
                                    marker: RailMarker::Home,
                                    current: current_ix == 1,
                                    ancestor: false,
                                    cursor: cursor == Some(1),
                                }),
                                2 => RailRow::Page(RailPage {
                                    key: "standalone-root-branch".into(),
                                    position: 2,
                                    label: "Architecture".into(),
                                    marker: RailMarker::Tree(Branch {
                                        depth: 0,
                                        next_depth: usize::from(branch_expanded),
                                        expandable: true,
                                        expanded: branch_expanded,
                                        starred: true,
                                    }),
                                    current: current_ix == 2,
                                    ancestor: current_ix > 2,
                                    cursor: cursor == Some(2),
                                }),
                                _ => RailRow::Page(RailPage {
                                    key: ("standalone-leaf", ix).into(),
                                    position: ix,
                                    label: format!("Section {ix}"),
                                    marker: RailMarker::Tree(Branch {
                                        depth: 1,
                                        next_depth: if ix + 1 < count { 1 } else { 0 },
                                        expandable: false,
                                        expanded: false,
                                        starred: false,
                                    }),
                                    current: current_ix == ix,
                                    ancestor: false,
                                    cursor: cursor == Some(ix),
                                }),
                            })
                            .collect::<Vec<_>>()
                    },
                    move |intent, _window, cx| {
                        let _ = panel_entity.update(cx, |this, cx| {
                            this.intents.push(intent);
                            match intent {
                                RailIntent::Group(0, GroupIntent::ToggleGroup) => this.group_collapsed = !this.group_collapsed,
                                RailIntent::Group(0, GroupIntent::ExpandAll(expand)) => this.branch_expanded = expand,
                                RailIntent::Page(2, PageIntent::Toggle) => this.branch_expanded = !this.branch_expanded,
                                RailIntent::Page(ix, PageIntent::Open) => this.current_ix = ix,
                                _ => {}
                            }
                            cx.notify();
                        });
                    },
                )
                .track_focus(&self.focus)
                .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _window, cx| {
                    let count = this.item_count();
                    match ev.keystroke.key.as_str() {
                        "down" => {
                            let next = this.cursor.map_or(0, |c| (c + 1).min(count.saturating_sub(1)));
                            this.cursor = Some(next);
                            cx.notify();
                        }
                        "enter" => {
                            if let Some(ix) = this.cursor.filter(|&ix| ix > 0) {
                                this.current_ix = ix;
                                this.intents.push(RailIntent::Page(ix, PageIntent::Open));
                                cx.notify();
                            }
                        }
                        _ => {}
                    }
                }));

            let handle_entity = entity;
            let handle = rail.resize_handle(self.resize.is_active(), self.theme, move |intent, _window, cx| {
                let _ = handle_entity.update(cx, |this, cx| {
                    match intent {
                        ResizeIntent::Begin { start_x, width_px } => this.resize.begin(start_x, width_px),
                        ResizeIntent::Reset => {
                            this.resize.cancel();
                            this.base_width = 240.;
                            this.resets += 1;
                        }
                    }
                    cx.notify();
                });
            });

            div()
                .relative()
                .size_full()
                .flex()
                .flex_row()
                .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, window, cx| {
                    if this.resize.is_active() && ev.pressed_button == Some(MouseButton::Left) {
                        let win_w = f32::from(window.viewport_size().width);
                        if this.resize.update(f32::from(ev.position.x), this.theme.ui_scale, win_w).is_some() {
                            cx.notify();
                        }
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _: &gpui::MouseUpEvent, _window, cx| {
                        if let Some(unscaled) = this.resize.finish(this.theme.ui_scale) {
                            this.base_width = unscaled as f32 * this.theme.ui_scale;
                            cx.notify();
                        }
                    }),
                )
                .child(panel)
                .child(div().flex_1().h_full())
                .child(handle)
        }
    }

    #[gpui::test]
    fn standalone_panel_virtualizes_slices_and_routes_focus_folding_keys_and_resize(cx: &mut TestAppContext) {
        let theme = Theme::light();
        let max_projected = Rc::new(std::cell::Cell::new(0));
        let max_probe = Rc::clone(&max_projected);
        let (view, cx) = cx.add_window_view(|window, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            StandaloneSidebarHost {
                theme,
                scroll: UniformListScrollHandle::new(),
                focus,
                resize: SidebarResize::new(),
                base_width: 240.,
                group_collapsed: false,
                branch_expanded: true,
                current_ix: 1,
                cursor: Some(1),
                total_pages: 120,
                max_projected_slice: max_probe,
                intents: Vec::new(),
                resets: 0,
            }
        });
        cx.simulate_resize(size(px(1000.), px(320.)));
        max_projected.set(0);
        cx.update(|window, cx| window.draw(cx).clear(cx));

        // 122 rows exist, yet virtualized `uniform_list` projects only the visible viewport slice (+ overscan).
        assert!(max_projected.get() > 0 && max_projected.get() < 30, "projected slice = {}", max_projected.get());

        // Keyboard focus + Down + Enter navigate purely through standalone UI state.
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        view.read_with(cx, |v, _| {
            assert_eq!(v.cursor, Some(2));
            assert_eq!(v.current_ix, 2);
            assert_eq!(v.intents.last(), Some(&RailIntent::Page(2, PageIntent::Open)));
        });

        // Click Collapse All action on the Outline header, then chevron to reopen the branch.
        let item_h = f32::from(SidebarRail::item_height(theme));
        let rail = SidebarRail::for_theme(240., theme);
        let btn = f32::from(theme.control.medium);
        let collapse_all_pt = point(px(240. - rail.group_pad_right() - btn * 0.5), px(8. + item_h * 0.5));
        cx.simulate_click(collapse_all_pt, Default::default());
        cx.run_until_parked();
        view.read_with(cx, |v, _| assert!(!v.branch_expanded));

        let chevron_pt = point(px(8. + rail.inset(0) + 10.), px(8. + item_h * 2.5));
        cx.simulate_click(chevron_pt, Default::default());
        cx.run_until_parked();
        view.read_with(cx, |v, _| assert!(v.branch_expanded));

        // Drag `#outline-sidebar-resize` from 240px to 300px, then double-click to reset.
        let drag_start = point(px(240.), px(120.));
        let drag_end = point(px(300.), px(120.));
        cx.simulate_mouse_down(drag_start, MouseButton::Left, Default::default());
        cx.simulate_mouse_move(drag_end, MouseButton::Left, Default::default());
        cx.simulate_mouse_up(drag_end, MouseButton::Left, Default::default());
        cx.run_until_parked();
        view.read_with(cx, |v, _| assert_eq!(v.base_width, 300.));

        let reset_at = point(px(300.), px(120.));
        cx.simulate_mouse_down(reset_at, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_up(reset_at, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_event(gpui::MouseDownEvent {
            position: reset_at,
            button: MouseButton::Left,
            modifiers: gpui::Modifiers::default(),
            click_count: 2,
            first_mouse: false,
        });
        cx.run_until_parked();
        view.read_with(cx, |v, _| {
            assert_eq!(v.base_width, 240.);
            assert_eq!(v.resets, 1);
        });
    }

    struct ChromeSidebarHost {
        theme: Theme,
        scroll: UniformListScrollHandle,
        width: f32,
        show_landscape: bool,
        update: Option<DockUpdate>,
        intents: Vec<RailIntent>,
    }

    impl Render for ChromeSidebarHost {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            set_active_theme(self.theme, cx);
            window.set_rem_size(self.theme.rem_size());
            let entity = cx.weak_entity();
            let rail = SidebarRail::for_theme(self.width, self.theme);
            let chrome = SidebarChrome {
                search_label: "Search & Jump",
                search_shortcut: Some("⌘K".into()),
                show_landscape: self.show_landscape,
                settings_label: "Settings",
                settings_shortcut: Some("⌘,".into()),
                trash_label: "Trash",
                trash_shortcut: None,
                today_label: "Today",
                today_shortcut: Some("⌘⇧T".into()),
                commands_label: "Command Palette",
                commands_shortcut: Some("⌘⇧K".into()),
                update: self.update.clone(),
            };
            rail.panel_with_chrome(
                &self.scroll,
                2,
                chrome,
                self.theme,
                move |range, _| {
                    range
                        .map(|ix| {
                            if ix == 0 {
                                RailRow::Page(RailPage {
                                    key: "fav-page".into(),
                                    position: 0,
                                    label: "Design Notes".into(),
                                    marker: RailMarker::Favourite,
                                    current: false,
                                    ancestor: false,
                                    cursor: false,
                                })
                            } else {
                                RailRow::Page(RailPage {
                                    key: "saved-q".into(),
                                    position: 1,
                                    label: "#design".into(),
                                    marker: RailMarker::SavedSearch,
                                    current: true,
                                    ancestor: false,
                                    cursor: false,
                                })
                            }
                        })
                        .collect::<Vec<_>>()
                },
                move |intent, _, cx| {
                    let _ = entity.update(cx, |this, cx| {
                        this.intents.push(intent);
                        cx.notify();
                    });
                },
            )
        }
    }

    #[gpui::test]
    fn panel_with_chrome_routes_search_saved_search_and_dock_without_overlapping_scroll(cx: &mut TestAppContext) {
        let theme = Theme::light();
        let (view, cx) = cx.add_window_view(|_, _| ChromeSidebarHost {
            theme,
            scroll: UniformListScrollHandle::new(),
            width: 240.,
            show_landscape: true,
            update: Some(DockUpdate {
                kind: DockUpdateKind::Available,
                badge: Some("1.3.0".into()),
                tooltip: "Flowie 1.3.0 is available".into(),
            }),
            intents: Vec::new(),
        });
        cx.simulate_resize(size(px(900.), px(720.)));
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let search_h = f32::from(SidebarRail::search_box_outer_height(theme));
        let dock_h = f32::from(SidebarRail::dock_height(theme));
        let item_h = f32::from(SidebarRail::item_height(theme));
        let art_h = crate::components::landscape::landscape_height(240.);

        // Scroll viewport sits strictly between search box and landscape + dock.
        let scroll_bounds = view.read_with(cx, |v, _| v.scroll.0.borrow().base_handle.bounds());
        assert!((f32::from(scroll_bounds.top()) - search_h).abs() < 1.5, "{scroll_bounds:?}");
        assert!((f32::from(scroll_bounds.bottom()) - (720. - dock_h - art_h)).abs() < 1.5, "{scroll_bounds:?}");

        // Click search box -> RailIntent::OpenSearch.
        cx.simulate_click(point(px(120.), px(search_h * 0.5)), Default::default());
        cx.run_until_parked();
        // Click saved search row (index 1) -> RailIntent::Page(1, PageIntent::Open).
        cx.simulate_click(point(px(120.), px(search_h + 4. + item_h * 1.5)), Default::default());
        cx.run_until_parked();
        // Left-aligned 4 icon buttons (8px inset, 26px buttons, 3px gaps):
        // centers at x = 21 (settings), 50 (trash), 79 (today), 108 (commands).
        let dock_y = px(720. - dock_h * 0.5);
        for x in [21., 50., 79., 108.] {
            cx.simulate_click(point(px(x), dock_y), Default::default());
            cx.run_until_parked();
        }
        // Right-end update pill click -> RailIntent::Dock(DockIntent::OpenUpdate).
        cx.simulate_click(point(px(210.), dock_y), Default::default());
        cx.run_until_parked();

        view.read_with(cx, |v, _| {
            assert_eq!(
                v.intents,
                vec![
                    RailIntent::OpenSearch,
                    RailIntent::Page(1, PageIntent::Open),
                    RailIntent::Dock(DockIntent::OpenSettings),
                    RailIntent::Dock(DockIntent::OpenTrash),
                    RailIntent::Dock(DockIntent::OpenToday),
                    RailIntent::Dock(DockIntent::OpenCommands),
                    RailIntent::Dock(DockIntent::OpenUpdate),
                ]
            );
        });

        // Hiding landscape expands the scroll viewport all the way down to the dock.
        view.update(cx, |v, cx| {
            v.show_landscape = false;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let expanded_bounds = view.read_with(cx, |v, _| v.scroll.0.borrow().base_handle.bounds());
        assert!((f32::from(expanded_bounds.bottom()) - (720. - dock_h)).abs() < 1.5, "{expanded_bounds:?}");
    }
}
