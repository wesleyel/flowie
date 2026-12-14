//! Virtualized inline completion popover (`/`, `#tag`, `@mention`, `[[link`) (`flowie-ui`).
//!
//! Owns [`InlineFrame`] viewport placement, [`PaperRow`] item rendering, the
//! virtualized `uniform_list` inside [`ScrollArea`], and floating [`Popover`]
//! placement. Callers supply the item projection for the visible slice and
//! handle item pick intents.

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    div, point, prelude::*, px, uniform_list, AnyElement, App, FontWeight, MouseButton, Pixels, Point, ScrollHandle, SharedString, Size,
    UniformListScrollHandle, Window,
};

use crate::components::menu::place;
use crate::components::{PaperRow, Popover, ScrollArea, VisualIcon, VisualIconSlot};
use crate::ui::anim::{MotionAxis, MotionFrame};
use crate::ui::icons::MD;
use crate::ui::styled::StyledExt;
use crate::ui::theme::ActiveTheme;

/// A fixed-height index on whichever side of the insertion line has room.
/// The title gets the flexible track; abbreviations and shortcuts share a capped margin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InlineFrame {
    pub origin: Point<Pixels>,
    pub width: Pixels,
    pub inset: Pixels,
    pub height: Pixels,
    pub row: Pixels,
    pub detail: Pixels,
}

impl InlineFrame {
    pub fn measure(view: Size<Pixels>, anchor: Point<Pixels>, line: Pixels, scale: f32, count: usize, slash: bool) -> Self {
        let edge = px(8.);
        let gap = px(4.);
        let width = (view.width - edge * 2.).max(px(0.)).min(px((if slash { 324. } else { 300. }) * scale));
        let inset = px((5. * scale).round());
        let chrome = (inset + px(1.)) * 2.;
        let row = px((31. * scale).round());
        let desired = row * count.min(10) as f32;
        let above = anchor.y - gap - edge;
        let below = view.height - edge - (anchor.y + line + gap);
        let upward = below < desired + chrome && above > below;
        let available = if upward { above } else { below };
        let rows = (f32::from(available - chrome) / f32::from(row)).floor().max(1.);
        let height = desired.min(row * rows).min((view.height - edge * 2. - chrome).max(px(0.)));
        let y = if upward { anchor.y - gap - chrome - height } else { anchor.y + line + gap };
        let x = (anchor.x - px(8.)).min(view.width - edge - width).max(edge);
        let y = y.min(view.height - edge - chrome - height).max(edge);
        let tracks = (width - chrome - px(32. * scale + MD)).max(px(0.));
        Self { origin: point(x, y), width, inset, height, row, detail: tracks * 0.36 }
    }
}

/// Pure presentation view model for one row in the inline completion popover.
#[derive(Clone, Debug)]
pub struct InlineCompletionItem {
    pub icon: VisualIcon,
    /// Optional muted path prefix rendered immediately before `label` (e.g. `#parent/`).
    pub prefix: SharedString,
    pub label: SharedString,
    pub detail: SharedString,
    /// Visual nesting depth (`0` for top-level items, up to `4` for hierarchical tags).
    pub indent: u8,
}

/// Layout and scroll-handle configuration for [`inline_completion_popover`].
pub struct InlineCompletionProps {
    pub frame: InlineFrame,
    pub count: usize,
    pub selected: usize,
    pub list_handle: UniformListScrollHandle,
    pub bar_handle: ScrollHandle,
}

/// Render a single row inside the inline completion list.
pub fn inline_completion_row(
    ix: usize,
    item: &InlineCompletionItem,
    selected: bool,
    row_height: Pixels,
    detail_width: Pixels,
    cx: &App,
    on_pick: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = cx.theme();
    let ink = if selected { theme.colors.accent } else { theme.colors.muted };
    let indent_px = px((item.indent.min(4) as f32) * 12. * theme.ui_scale);
    let title = if item.prefix.is_empty() {
        div().flex_1().truncate_line().child(item.label.clone())
    } else {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .overflow_hidden()
            .child(div().flex_none().text_color(theme.colors.muted).child(item.prefix.clone()))
            .child(div().flex_1().truncate_line().child(item.label.clone()))
    };
    let row = PaperRow::new(("inline", ix), selected)
        .w_full()
        .h(row_height)
        .when(item.indent > 0, |row| row.child(div().flex_none().w(indent_px)))
        .child(VisualIconSlot::new(item.icon).size(MD).color(ink))
        .child(title)
        .when(!item.detail.is_empty(), |row| {
            row.child(
                div()
                    .flex_none()
                    .max_w(detail_width)
                    .truncate_line()
                    .text_size(theme.font_size.xs)
                    .font_weight(FontWeight::NORMAL)
                    .text_color(theme.colors.muted)
                    .child(item.detail.clone()),
            )
        });
    div()
        .w_full()
        .h(row_height)
        .child(row)
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            on_pick(window, cx);
        })
        .into_any_element()
}

/// Render the virtualized inline completion popover with a lazy per-range item projection.
///
/// `items_for_range` is invoked only for the visible slice reported by `uniform_list`,
/// returning one [`InlineCompletionItem`] per index in `visible`.
pub fn inline_completion_popover(
    props: InlineCompletionProps,
    items_for_range: impl Fn(Range<usize>, &mut App) -> Vec<InlineCompletionItem> + 'static,
    on_pick: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    inline_completion_popover_with_motion(props, MotionFrame::SETTLED, items_for_range, on_pick)
}

/// Like [`inline_completion_popover`], applying sampled Paper entrance [`MotionFrame`].
pub fn inline_completion_popover_with_motion(
    props: InlineCompletionProps,
    motion: MotionFrame,
    items_for_range: impl Fn(Range<usize>, &mut App) -> Vec<InlineCompletionItem> + 'static,
    on_pick: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let frame = props.frame;
    let selected = props.selected;
    let handle = props.list_handle;
    handle.0.borrow_mut().base_handle = props.bar_handle.clone();
    let on_pick = Rc::new(on_pick);
    let list = uniform_list("inline-list", props.count, move |visible, _, app| {
        let items = items_for_range(visible.clone(), app);
        visible
            .zip(items)
            .map(|(ix, item)| {
                let pick = on_pick.clone();
                inline_completion_row(ix, &item, ix == selected, frame.row, frame.detail, app, move |window, cx| {
                    pick(ix, window, cx);
                })
            })
            .collect::<Vec<_>>()
    })
    .absolute()
    .inset_0()
    .track_scroll(&handle);
    let area = ScrollArea::new("inline-bar", &props.bar_handle, list).flex_none().h(frame.height);
    // menu::place adds two pixels on both axes before snapping to the window.
    let at = frame.origin - point(px(2.), px(2.));
    place(at, Popover::new("inline-popup").motion(motion, MotionAxis::YDown).w(frame.width).p(frame.inset).child(area))
}

/// Convenience wrapper around [`inline_completion_popover`] backed by an in-memory item slice.
pub fn inline_completion_popover_items(
    props: InlineCompletionProps,
    items: Rc<[InlineCompletionItem]>,
    on_pick: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    inline_completion_popover(props, move |visible, _| items[visible].to_vec(), on_pick)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    #[test]
    fn inline_frame_avoids_the_caret_and_leaves_the_title_most_of_the_line() {
        for (w, h) in [(320., 640.), (390., 844.), (640., 320.), (1280., 800.)] {
            for scale in [1., 18. / 13.] {
                for slash in [true, false] {
                    for y in [20., h / 2., h - 42.] {
                        let origin = point(px(w - 12.), px(y));
                        let view = size(px(w), px(h));
                        let f = InlineFrame::measure(view, origin, px(26.), scale, 140, slash);
                        let bottom = f.origin.y + f.height + (f.inset + px(1.)) * 2.;
                        assert!(f.origin.x >= px(8.) && f.origin.x + f.width <= px(w - 8.));
                        assert!(f.origin.y >= px(8.) && bottom <= px(h - 8.));
                        assert!(bottom <= origin.y || f.origin.y >= origin.y + px(26.));
                        assert!(f.height >= f.row && f.height <= f.row * 10.);
                        let space = f.width - (f.inset + px(1.)) * 2. - px(32. * scale + MD);
                        assert!(f.detail * 2. < space);
                        let single = InlineFrame::measure(view, origin, px(26.), scale, 1, slash);
                        assert_eq!(single.height, single.row);
                    }
                }
            }
        }
    }
}
