//! Compact Paper single-row floating formatting toolbar anchored to an active text selection.

use std::rc::Rc;

use gpui::{
    anchored, deferred, div, point, prelude::*, px, size, AnyElement, App, Bounds, ElementId, Pixels, Point, Render, SharedString, Size,
    Window,
};

use crate::components::controls::Shortcut;
use crate::ui::anim::{apply_enter_motion, MotionAxis, MotionFrame};
use crate::ui::icons::{VisualIcon, VisualIconSlot, SM};
use crate::ui::styled::{h_flex, StyledExt, Surface};
use crate::ui::theme::{ActiveTheme, Theme};

/// Minimum clear distance between the toolbar card and window/viewport edges.
pub const TOOLBAR_EDGE_MARGIN: Pixels = px(8.);
/// Vertical clearance between the selected text bounding box and the floating toolbar.
pub const TOOLBAR_SELECTION_GAP: Pixels = px(8.);

/// Deterministic layout metrics for [`selection_format_toolbar`] so anchor placement
/// knows exact card dimensions prior to deferred layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectionToolbarMetrics {
    pub pad: Pixels,
    pub cell: Pixels,
    pub item_gap: Pixels,
    pub group_pad: Pixels,
    pub divider_h: Pixels,
    pub size: Size<Pixels>,
}

impl SelectionToolbarMetrics {
    pub fn compute<T>(ui_scale: f32, items: &[SelectionToolbarItem<T>]) -> Self {
        let s = ui_scale.max(0.75);
        let pad = px((3.0 * s).round());
        let cell = px((26.0 * s).round());
        let item_gap = px((2.0 * s).round());
        let group_pad = px((4.0 * s).round());
        let divider_h = px((14.0 * s).round());
        let border = px(2.0);

        let mut width = border + pad * 2.0;
        for (ix, item) in items.iter().enumerate() {
            if ix > 0 {
                if item.group_break_before {
                    width += group_pad * 2.0 + px(1.0);
                } else {
                    width += item_gap;
                }
            }
            width += cell;
        }
        let height = border + pad * 2.0 + cell;
        Self { pad, cell, item_gap, group_pad, divider_h, size: size(width, height) }
    }
}

/// Resolved window-space position and orientation of the selection formatting toolbar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectionToolbarPlacement {
    pub origin: Point<Pixels>,
    pub bounds: Bounds<Pixels>,
    pub above: bool,
}

impl SelectionToolbarPlacement {
    /// Place a toolbar of `bar_size` relative to `sel_bounds` within `viewport`.
    ///
    /// - Prefers positioning above `sel_bounds` when `top >= safe_top.max(TOOLBAR_EDGE_MARGIN)`.
    /// - Flips below `sel_bounds` when space above is insufficient.
    /// - Clamps horizontally inside `[TOOLBAR_EDGE_MARGIN, viewport.width - TOOLBAR_EDGE_MARGIN]`.
    /// - Never overlaps `sel_bounds`; returns `None` when `sel_bounds` is scrolled outside the
    ///   visible `[top_limit, bottom_limit]` band or when no non-occluding slot fits.
    pub fn resolve(
        sel_bounds: Bounds<Pixels>,
        viewport: Size<Pixels>,
        safe_top: Pixels,
        safe_bottom: Pixels,
        bar_size: Size<Pixels>,
    ) -> Option<Self> {
        Self::resolve_lines(sel_bounds, sel_bounds, viewport, safe_top, safe_bottom, bar_size)
    }

    /// [`Self::resolve`] for a selection over several lines: the toolbar centers on the selected
    /// part of the line it sits next to, `first` when above and `last` when below.
    pub fn resolve_lines(
        first: Bounds<Pixels>,
        last: Bounds<Pixels>,
        viewport: Size<Pixels>,
        safe_top: Pixels,
        safe_bottom: Pixels,
        bar_size: Size<Pixels>,
    ) -> Option<Self> {
        if viewport.width <= px(0.) || viewport.height <= px(0.) || bar_size.width <= px(0.) || bar_size.height <= px(0.) {
            return None;
        }
        let top_limit = safe_top.max(TOOLBAR_EDGE_MARGIN);
        let bottom_limit = safe_bottom.min(viewport.height - TOOLBAR_EDGE_MARGIN);
        if last.bottom() <= top_limit || first.top() >= bottom_limit {
            return None;
        }

        let above_y = (first.top() - TOOLBAR_SELECTION_GAP - bar_size.height).round();
        let below_y = (last.bottom() + TOOLBAR_SELECTION_GAP).round();

        let (y, above) = if above_y >= top_limit {
            (above_y, true)
        } else if below_y + bar_size.height <= bottom_limit {
            (below_y, false)
        } else {
            return None;
        };

        let desired_x = if above { first } else { last }.center().x - bar_size.width * 0.5;
        let x = if viewport.width <= bar_size.width + TOOLBAR_EDGE_MARGIN * 2.0 {
            ((viewport.width - bar_size.width) * 0.5).max(px(0.)).round()
        } else {
            let max_x = viewport.width - TOOLBAR_EDGE_MARGIN - bar_size.width;
            desired_x.clamp(TOOLBAR_EDGE_MARGIN, max_x).round()
        };

        let origin = point(x, y);
        Some(Self { origin, bounds: Bounds::new(origin, bar_size), above })
    }
}

/// One inline formatting button slot in [`selection_format_toolbar`].
#[derive(Clone, Debug)]
pub struct SelectionToolbarItem<T> {
    pub id: ElementId,
    pub token: T,
    pub icon: VisualIcon,
    pub label: SharedString,
    pub shortcut: Option<String>,
    /// The bare key that picks this item, shown in the cell's corner.
    pub key: Option<&'static str>,
    pub active: bool,
    pub enabled: bool,
    pub group_break_before: bool,
}

struct ToolbarTooltip {
    label: SharedString,
    shortcut: Option<String>,
}

impl Render for ToolbarTooltip {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .gap_2()
            .px_2()
            .py_1()
            .bg(theme.colors.elevated)
            .rounded(theme.radius.sm)
            .border_1()
            .border_color(theme.colors.border)
            .shadow(theme.popover_shadow())
            .text_size(theme.font_size.caption)
            .text_color(theme.colors.text)
            .child(self.label.clone())
            .when_some(self.shortcut.clone(), |d, keys| d.child(Shortcut::new(keys, theme.colors.muted)))
    }
}

fn toolbar_cell<T: Clone + 'static>(
    theme: &Theme,
    cell_size: Pixels,
    item: SelectionToolbarItem<T>,
    on_pick: Rc<dyn Fn(T, &mut Window, &mut App)>,
) -> AnyElement {
    let icon_color = if !item.enabled {
        if item.active {
            theme.colors.accent.opacity(0.48)
        } else {
            theme.colors.faint
        }
    } else if item.active {
        theme.colors.accent
    } else {
        theme.colors.text.opacity(0.84)
    };

    let label = item.label.clone();
    let tip_label = item.label;
    let tip_shortcut = item.shortcut;
    let token = item.token;
    let active = item.active;
    let enabled = item.enabled;
    let key = item.key;
    let key_color = theme.colors.muted;

    let mut cell = h_flex()
        .id(item.id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .aria_toggled(active.into())
        .relative()
        .flex_none()
        .size(cell_size)
        .justify_center()
        .rounded(theme.radius.sm)
        .when(active && enabled, |d| d.bg(theme.colors.row_selected))
        .when(active && !enabled, |d| d.bg(theme.colors.row_selected.opacity(0.45)))
        .when(enabled && active, |d| {
            d.cursor_pointer().hover(|s| s.bg(theme.colors.control_selected)).active(|s| s.bg(theme.colors.pressed))
        })
        .when(enabled && !active, |d| d.cursor_pointer().hover(|s| s.bg(theme.colors.hover)).active(|s| s.bg(theme.colors.pressed)))
        .when(!enabled, |d| d.cursor_default())
        .child(VisualIconSlot::new(item.icon).size(SM).color(icon_color))
        .when_some(key, |d, key| {
            d.child(
                div()
                    .absolute()
                    .bottom(px(1.))
                    .right(px(2.))
                    .text_size(theme.font_size.caption * 0.75)
                    .line_height(gpui::relative(1.))
                    .text_color(key_color)
                    .child(key),
            )
        })
        // The key sits where the underline would be.
        .when(active && key.is_none(), |d| {
            let bar_color = if enabled { theme.colors.accent } else { theme.colors.accent.opacity(0.4) };
            d.child(
                div()
                    .absolute()
                    .bottom(px(2.))
                    .left(gpui::relative(0.24))
                    .right(gpui::relative(0.24))
                    .h(px(2.))
                    .rounded_full()
                    .bg(bar_color),
            )
        })
        .tooltip(move |_, cx| cx.new(|_| ToolbarTooltip { label: tip_label.clone(), shortcut: tip_shortcut.clone() }).into())
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation());

    if enabled {
        cell = cell.on_click(move |_, window, cx| on_pick(token.clone(), window, cx));
    }

    cell.into_any_element()
}

/// Render the floating selection formatting toolbar as a deferred overlay at `placement`.
pub fn selection_format_toolbar<T: Clone + 'static>(
    theme: &Theme,
    metrics: SelectionToolbarMetrics,
    placement: SelectionToolbarPlacement,
    motion: MotionFrame,
    items: Vec<SelectionToolbarItem<T>>,
    on_pick: impl Fn(T, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let on_pick: Rc<dyn Fn(T, &mut Window, &mut App)> = Rc::new(on_pick);
    let mut row = h_flex()
        .id("selection-format-toolbar")
        .occlude()
        .surface(theme, Surface::Overlay)
        .p(metrics.pad)
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation());

    for (ix, item) in items.into_iter().enumerate() {
        if ix > 0 {
            if item.group_break_before {
                row = row
                    .child(h_flex().flex_none().px(metrics.group_pad).child(div().w(px(1.)).h(metrics.divider_h).bg(theme.colors.divider)));
            } else {
                row = row.child(div().flex_none().w(metrics.item_gap));
            }
        }
        row = row.child(toolbar_cell(theme, metrics.cell, item, on_pick.clone()));
    }

    // Offset away from `sel_bounds` during the initial entrance frames so motion never
    // encroaches on the selected text lines.
    let axis = if placement.above { MotionAxis::YDown } else { MotionAxis::YUp };
    let animated = apply_enter_motion(div().child(row), motion, axis);

    deferred(anchored().position(placement.origin).child(animated)).with_priority(2).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_items() -> Vec<SelectionToolbarItem<usize>> {
        vec![
            SelectionToolbarItem {
                id: "b".into(),
                token: 0,
                icon: VisualIcon::Svg("bold"),
                label: "Bold".into(),
                shortcut: Some("⌘B".into()),
                key: None,
                active: true,
                enabled: true,
                group_break_before: false,
            },
            SelectionToolbarItem {
                id: "i".into(),
                token: 1,
                icon: VisualIcon::Svg("italic"),
                label: "Italic".into(),
                shortcut: Some("⌘I".into()),
                key: None,
                active: false,
                enabled: true,
                group_break_before: false,
            },
            SelectionToolbarItem {
                id: "s".into(),
                token: 2,
                icon: VisualIcon::Svg("strikethrough"),
                label: "Strikethrough".into(),
                shortcut: None,
                key: None,
                active: false,
                enabled: true,
                group_break_before: false,
            },
            SelectionToolbarItem {
                id: "h".into(),
                token: 3,
                icon: VisualIcon::Svg("highlighter"),
                label: "Highlight".into(),
                shortcut: None,
                key: None,
                active: false,
                enabled: true,
                group_break_before: true,
            },
            SelectionToolbarItem {
                id: "c".into(),
                token: 4,
                icon: VisualIcon::Svg("code"),
                label: "Inline Code".into(),
                shortcut: None,
                key: None,
                active: false,
                enabled: false,
                group_break_before: false,
            },
            SelectionToolbarItem {
                id: "l".into(),
                token: 5,
                icon: VisualIcon::Svg("link"),
                label: "Link".into(),
                shortcut: Some("⌘K".into()),
                key: None,
                active: false,
                enabled: true,
                group_break_before: true,
            },
        ]
    }

    #[test]
    fn placement_prefers_above_flips_below_clamps_narrow_windows_and_never_occludes() {
        let bar = SelectionToolbarMetrics::compute(1.0, &sample_items()).size;
        assert_eq!(bar, size(px(188.), px(34.)));

        let viewport = size(px(960.), px(700.));
        let safe_top = px(48.);
        let safe_bottom = px(692.);

        // 1. Mid-page selection places toolbar centered above with full 8px clearance.
        let mid_sel = Bounds::new(point(px(240.), px(200.)), size(px(100.), px(24.)));
        let mid = SelectionToolbarPlacement::resolve(mid_sel, viewport, safe_top, safe_bottom, bar).expect("mid placement");
        assert!(mid.above);
        assert_eq!(mid.bounds.bottom(), mid_sel.top() - TOOLBAR_SELECTION_GAP);
        assert_eq!(mid.origin.x, px(196.));

        // 2. Top-of-page selection right under the 48px header flips cleanly below without overlapping.
        let top_sel = Bounds::new(point(px(240.), px(56.)), size(px(100.), px(24.)));
        let flipped = SelectionToolbarPlacement::resolve(top_sel, viewport, safe_top, safe_bottom, bar).expect("flipped placement");
        assert!(!flipped.above);
        assert_eq!(flipped.bounds.top(), top_sel.bottom() + TOOLBAR_SELECTION_GAP);

        // 3. Multi-line selection near top flips below the entire multi-line block without occluding any line.
        let multi_top = Bounds::new(point(px(80.), px(56.)), size(px(520.), px(72.)));
        let multi_p = SelectionToolbarPlacement::resolve(multi_top, viewport, safe_top, safe_bottom, bar).expect("multi placement");
        assert!(!multi_p.above);
        assert!(multi_p.bounds.top() >= multi_top.bottom() + TOOLBAR_SELECTION_GAP);

        // 4. Narrow window clamps left and right edges inside 8px margins without overflowing.
        let narrow_vp = size(px(320.), px(560.));
        let left_sel = Bounds::new(point(px(12.), px(180.)), size(px(30.), px(24.)));
        let left_p = SelectionToolbarPlacement::resolve(left_sel, narrow_vp, safe_top, px(552.), bar).expect("narrow left");
        assert_eq!(left_p.bounds.left(), TOOLBAR_EDGE_MARGIN);
        assert!(left_p.bounds.right() <= narrow_vp.width - TOOLBAR_EDGE_MARGIN);

        let right_sel = Bounds::new(point(px(280.), px(180.)), size(px(30.), px(24.)));
        let right_p = SelectionToolbarPlacement::resolve(right_sel, narrow_vp, safe_top, px(552.), bar).expect("narrow right");
        assert_eq!(right_p.bounds.right(), narrow_vp.width - TOOLBAR_EDGE_MARGIN);
        assert!(right_p.bounds.left() >= TOOLBAR_EDGE_MARGIN);

        // No placement should escape into a protected header/footer when the list is tiny.
        let cramped = Bounds::new(point(px(90.), px(140.)), size(px(80.), px(24.)));
        assert!(SelectionToolbarPlacement::resolve(cramped, viewport, px(128.), px(180.), bar).is_none());

        // A wrapped selection centers on the line beside the toolbar, not on the text column.
        let first = Bounds::new(point(px(500.), px(200.)), size(px(100.), px(24.)));
        let last = Bounds::new(point(px(80.), px(248.)), size(px(300.), px(24.)));
        let lines = SelectionToolbarPlacement::resolve_lines(first, last, viewport, safe_top, safe_bottom, bar).expect("lines");
        assert!(lines.above);
        assert_eq!(lines.bounds.center().x, first.center().x);
        let below = SelectionToolbarPlacement::resolve_lines(first, last, viewport, px(190.), safe_bottom, bar).expect("lines below");
        assert_eq!(below.bounds.top(), last.bottom() + TOOLBAR_SELECTION_GAP);
        assert_eq!(below.bounds.center().x, last.center().x);

        // 5. Selection scrolled completely out of the visible list band is suppressed.
        let offscreen_above = Bounds::new(point(px(120.), px(10.)), size(px(80.), px(24.)));
        assert!(SelectionToolbarPlacement::resolve(offscreen_above, viewport, safe_top, safe_bottom, bar).is_none());
        let offscreen_below = Bounds::new(point(px(120.), px(695.)), size(px(80.), px(24.)));
        assert!(SelectionToolbarPlacement::resolve(offscreen_below, viewport, safe_top, safe_bottom, bar).is_none());
    }
}
