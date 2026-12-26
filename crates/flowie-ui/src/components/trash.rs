//! Display-only Trash list chrome (`TrashLayout`, `TrashRowView`, `TrashList`).
//! Hosts own deleted entries, confirmation prompts, restore, and purge operations.

use std::rc::Rc;

use gpui::{div, prelude::*, px, App, FocusHandle, ScrollHandle, SharedString, Window};

use super::page_chrome::{in_content_column, render_auxiliary_title};
use super::{Button, ScrollArea};
use crate::config::LineSpacing;
use crate::ui::styled::{h_flex, v_flex};
use crate::ui::theme::ActiveTheme;

/// Typed interaction intent emitted by [`TrashList`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrashIntent {
    Restore(usize),
    DeleteForever(usize),
}

/// Plain projection of a single deleted subtree row in the Trash list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashRowView {
    pub title: SharedString,
    pub meta: SharedString,
}

/// Localized copy used by [`TrashList`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashCopy {
    pub retention: SharedString,
    pub empty: SharedString,
    pub restore: SharedString,
    pub delete_forever: SharedString,
}

/// Measure the actual reading column, not just the window. Reserve at
/// least sixteen content ems for identification and let whole actions wrap
/// rather than pushing the title off the page with large UI text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrashLayout {
    pub stacked: bool,
    pub actions_max: f32,
}

impl TrashLayout {
    pub const GAP: f32 = 20.;

    pub fn measure(width: f32, max_width: Option<f32>, pad: f32, content_size: f32, ui_size: f32) -> Self {
        let column = (width.min(max_width.unwrap_or(width)) - 2. * pad).max(0.);
        let alongside = column - 16. * content_size - Self::GAP;
        let stacked = alongside < 17. * ui_size;
        Self { stacked, actions_max: if stacked { column } else { alongside } }
    }
}

/// Display-only Trash page body rendered inside a reading column [`ScrollArea`].
pub struct TrashList<'a> {
    pub rows: &'a [TrashRowView],
    pub copy: TrashCopy,
    pub spacing: LineSpacing,
    pub max_width: Option<f32>,
}

impl TrashList<'_> {
    pub fn paint(
        self,
        window: &Window,
        scroll: &ScrollHandle,
        focus: &FocusHandle,
        cx: &App,
        on_intent: impl Fn(&TrashIntent, &mut Window, &mut App) + 'static,
    ) -> ScrollArea {
        self.paint_in_width(f32::from(window.viewport_size().width), window, scroll, focus, cx, on_intent)
    }

    /// Paint the Trash reading column against an explicit `available_width` (e.g.
    /// `main_pane` width when a desktop sidebar is open alongside the Trash page).
    pub fn paint_in_width(
        self,
        available_width: f32,
        _window: &Window,
        scroll: &ScrollHandle,
        focus: &FocusHandle,
        cx: &App,
        on_intent: impl Fn(&TrashIntent, &mut Window, &mut App) + 'static,
    ) -> ScrollArea {
        self.paint_page(available_width, None, scroll, focus, cx, on_intent)
    }

    /// A host that already labels its list can omit the page title. When there
    /// are no entries, lead with the empty state instead of repeating the title.
    pub fn paint_page(
        self,
        available_width: f32,
        title: Option<SharedString>,
        scroll: &ScrollHandle,
        focus: &FocusHandle,
        cx: &App,
        on_intent: impl Fn(&TrashIntent, &mut Window, &mut App) + 'static,
    ) -> ScrollArea {
        let theme = cx.theme();
        let col = theme.content_column(available_width, self.max_width);
        let body = theme.content.body;
        let layout = TrashLayout::measure(col.column, None, 0., body.size, f32::from(theme.font_size.body));
        let row_line_h = self.spacing.scale_line_h(body.line_height);
        let meta_line_h = self.spacing.scale_line_h(18. * theme.ui_scale);
        let row_pad_y = 10. + self.spacing.extra_row_pad();
        let action_h = if layout.stacked { theme.control.row().max(px(32.)) } else { theme.control.button() };
        let on_intent = Rc::new(on_intent);
        let restore_label = self.copy.restore;
        let delete_label = self.copy.delete_forever;

        let rows = self.rows.iter().enumerate().map(|(ix, entry)| {
            let on_restore = Rc::clone(&on_intent);
            let on_delete = Rc::clone(&on_intent);
            let description = v_flex()
                .min_w_0()
                .when(layout.stacked, |d| d.w_full())
                .when(!layout.stacked, |d| d.flex_1())
                .gap(px(2.))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .font_family(theme.fonts.content)
                        .text_size(px(body.size))
                        .line_height(px(row_line_h))
                        .whitespace_normal()
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(entry.title.clone()),
                )
                .child(
                    div()
                        .w_full()
                        .text_size(theme.font_size.caption)
                        .line_height(px(meta_line_h))
                        .text_color(theme.colors.muted)
                        .whitespace_normal()
                        .child(entry.meta.clone()),
                );

            let actions = h_flex()
                .flex_none()
                .max_w(px(layout.actions_max))
                .flex_wrap()
                .gap(px(8.))
                .when(layout.stacked, |d| d.w_full().justify_between())
                .child(
                    Button::secondary(("restore", ix), restore_label.clone())
                        .icon("rotate-ccw")
                        .h(action_h)
                        .when(layout.stacked, |b| b.px(px(6. * theme.ui_scale)))
                        .on_click(move |_, window, cx| on_restore(&TrashIntent::Restore(ix), window, cx)),
                )
                .child(
                    Button::destructive(("purge", ix), delete_label.clone())
                        .icon("trash-2")
                        .h(action_h)
                        .when(layout.stacked, |b| b.px(px(6. * theme.ui_scale)))
                        .on_click(move |_, window, cx| on_delete(&TrashIntent::DeleteForever(ix), window, cx)),
                );

            let row = if layout.stacked { v_flex().gap(px(8.)) } else { h_flex().gap(px(TrashLayout::GAP)) };
            // Tie the distant controls to their label without making the row a button.
            row.w_full()
                .flex_none()
                .py(px(row_pad_y))
                .border_t_1()
                .border_color(theme.colors.divider)
                .hover(|s| s.bg(theme.colors.hover))
                .child(description)
                .child(actions)
        });

        let heading = if self.rows.is_empty() { Some(self.copy.empty) } else { title };
        let column = v_flex()
            .w_full()
            .pt_4()
            .pb_8()
            .when_some(heading, |d, title| d.child(render_auxiliary_title(title, &theme)))
            .child(
                div()
                    .text_size(theme.font_size.caption)
                    .line_height(px(meta_line_h))
                    .text_color(theme.colors.muted)
                    .whitespace_normal()
                    .pb_3()
                    .child(self.copy.retention),
            )
            .children(rows);

        let page = div().id("trash").track_focus(focus).size_full().overflow_y_scroll().track_scroll(scroll).child(in_content_column(
            self.max_width,
            col.gutter,
            column.into_any_element(),
        ));

        ScrollArea::new("trash-bar", scroll, page).size_full()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trash_layout_moves_actions_below_both_lines_on_phones() {
        for width in [320., 390.] {
            for (body, ui) in [(12., 11.), (15., 13.), (24., 18.)] {
                let layout = TrashLayout::measure(width, Some(960.), 16., body, ui);
                assert!(layout.stacked);
                assert_eq!(layout.actions_max, width - 32.);
            }
        }
    }

    #[test]
    fn trash_layout_respects_the_column_cap_and_both_font_scales() {
        let wide = TrashLayout::measure(1280., Some(960.), 0., 24., 18.);
        assert!(!wide.stacked);
        assert_eq!(wide.actions_max + TrashLayout::GAP + 16. * 24., 960.);
        assert!(TrashLayout::measure(1280., Some(680.), 0., 24., 18.).stacked);
        assert!(!TrashLayout::measure(1280., Some(680.), 0., 24., 13.).stacked);
        assert!(!TrashLayout::measure(1280., Some(680.), 0., 15., 18.).stacked);
    }
}
