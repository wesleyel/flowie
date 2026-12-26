//! Display-only templates manager sheet with filter header, template rows,
//! and inline rename/abbreviation editor.
//!
//! The host owns `DocumentSession`, `TextField` entities, selection, and
//! filtering, projects `TemplateItemView` rows, and handles `TemplateIntent`.

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, App, Entity, FocusHandle, FontWeight, MouseButton, Pixels, ScrollHandle, SharedString, Size, Window,
};

use super::search::{command_title_excerpt, display_columns, match_line, title_excerpt, RowInk, SearchResultKind};
use super::{Button, IconButton, Overline, PaperRow, Scrim, ScrollArea, Sheet, TextField, VisualIcon, VisualIconSlot};
use crate::i18n::t;
use crate::ui::anim::MotionFrame;
use crate::ui::icons::MD;
use crate::ui::styled::{h_flex, v_flex, StyledExt};
use crate::ui::theme::{ActiveTheme, ControlSize, Theme, DEFAULT_UI_SIZE};

/// A template abbreviation can be typed with or without its trigger.
pub fn template_query(raw: &str) -> String {
    raw.trim().trim_start_matches(['/', '、']).to_lowercase()
}

const META_FRACTION: f32 = 0.48;

/// The list and its in-place editor share one width budget. The input
/// fields and source actions must never compete for the same last column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TemplateLayout {
    pub top: Pixels,
    pub width: Pixels,
    pub inset: Pixels,
    pub bar: Pixels,
    pub input: Pixels,
    pub row: Pixels,
    pub body_limit: Pixels,
    pub stacked: bool,
    pub scale: f32,
}

impl TemplateLayout {
    pub fn measure(view: Size<Pixels>, scale: f32) -> Self {
        let w = f32::from(view.width);
        let h = f32::from(view.height);
        let edge = if w < 420. { 8. } else { 16. };
        let width = (w - 2. * edge).max(0.).min((576. * scale).round());
        let stacked = width < 448. * scale;
        let short = h < 420. * scale;
        let top = if short { 8. } else { (h / 9.).round().min(96.) };
        let inset = ((if stacked { 6. } else { 9. }) * scale).round();
        let bar = (29. * scale).round();
        let input = ((if short { 34. } else { 42. }) * scale).round();
        let row = ((if stacked { 76. } else { 46. }) * scale).round();
        let free = h - top - 2. * inset - bar - input - 15.;
        let lines = (free / row).floor().clamp(1., 9.);
        Self {
            top: px(top),
            width: px(width),
            inset: px(inset),
            bar: px(bar),
            input: px(input),
            row: px(row),
            body_limit: px((row * lines).min(free.max(0.))),
            stacked,
            scale,
        }
    }

    fn text_columns(self) -> usize {
        // Keep the match ahead of the shortcut and the three actions. Stacked rows put those below.
        let mut lane = f32::from(self.width - self.inset * 2.) / self.scale - 18.; // PaperRow padding
        if !self.stacked {
            lane -= MD + 7. + 4. + f32::from(self.width) * META_FRACTION / self.scale;
        }
        (lane / (DEFAULT_UI_SIZE * 0.65)).floor().max(8.) as usize
    }

    fn abbreviation_columns(self, theme: &Theme, warning: Option<&str>) -> usize {
        let k = self.scale;
        let lane = if self.stacked {
            f32::from(self.width - self.inset * 2.) - 2. - 18. * k // sheet border and row padding
        } else {
            f32::from(self.width) * META_FRACTION
        };
        let actions = 3. * f32::from(theme.control.height(ControlSize::Large)) + 4. * k;
        let gaps = (1 + usize::from(self.stacked) + usize::from(warning.is_some())) as f32 * 5. * k;
        let column_px = f32::from(theme.font_size.xs) * 0.62; // same column estimate as search metadata
        let columns = ((lane - actions - gaps) / column_px).floor() as usize;
        columns.saturating_sub(warning.map_or(0, display_columns))
    }

    pub fn editor_height(self, conflict: bool) -> Pixels {
        // Source line, field row(s), actions, 5px gaps and 6px padding.
        let lines = if self.stacked { 3. } else { 2. };
        let height = 12. + 18. + lines * (28. + 5.) + if conflict { 23. } else { 0. };
        px((height * self.scale).ceil())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateItemView {
    pub key: usize,
    pub title: SharedString,
    pub source: SharedString,
    pub abbr: SharedString,
    pub duplicate: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateEditorConflict {
    pub abbr: SharedString,
    pub name: SharedString,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateEditorView {
    pub index: usize,
    pub source: SharedString,
    pub conflict: Option<TemplateEditorConflict>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateIntent {
    FocusQuery,
    Jump(usize),
    BeginEdit(usize),
    Remove(usize),
    SaveEdit,
    CancelEdit,
    Dismiss,
}

pub struct TemplatesSheet {
    pub items: Vec<TemplateItemView>,
    pub total_count: usize,
    pub selected: usize,
    pub editing: Option<TemplateEditorView>,
}

impl TemplatesSheet {
    pub fn paint(
        self,
        layout: TemplateLayout,
        query_field: Entity<TextField>,
        name_field: Entity<TextField>,
        abbr_field: Entity<TextField>,
        scroll: &ScrollHandle,
        cx: &App,
        on_intent: impl Fn(&TemplateIntent, &mut Window, &mut App) + 'static,
    ) -> Sheet {
        let emit = Rc::new(on_intent);
        let term = template_query(query_field.read(cx).text());
        let terms: &[String] = if term.is_empty() { &[] } else { std::slice::from_ref(&term) };
        let header = paint_header(self.items.len(), self.selected, self.editing.is_some(), layout, query_field, cx, &emit);
        let body = paint_list(
            &self.items,
            self.total_count,
            self.selected,
            self.editing,
            terms,
            layout,
            name_field,
            abbr_field,
            scroll,
            cx,
            &emit,
        );
        Sheet::new("templates-card").v_flex().mt(layout.top).w(layout.width).p(layout.inset).child(header).child(body)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_modal(
        self,
        layout: TemplateLayout,
        focus: &FocusHandle,
        query_field: Entity<TextField>,
        name_field: Entity<TextField>,
        abbr_field: Entity<TextField>,
        scroll: &ScrollHandle,
        cx: &App,
        on_intent: impl Fn(&TemplateIntent, &mut Window, &mut App) + 'static,
    ) -> Scrim {
        self.paint_modal_with_motion(layout, focus, query_field, name_field, abbr_field, scroll, MotionFrame::SETTLED, cx, on_intent)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_modal_with_motion(
        self,
        layout: TemplateLayout,
        focus: &FocusHandle,
        query_field: Entity<TextField>,
        name_field: Entity<TextField>,
        abbr_field: Entity<TextField>,
        scroll: &ScrollHandle,
        motion: MotionFrame,
        cx: &App,
        on_intent: impl Fn(&TemplateIntent, &mut Window, &mut App) + 'static,
    ) -> Scrim {
        let emit = Rc::new(on_intent);
        let emit_paint = Rc::clone(&emit);
        let card = self
            .paint(layout, query_field, name_field, abbr_field, scroll, cx, move |intent, window, cx| emit_paint(intent, window, cx))
            .motion(motion);
        Scrim::new()
            .motion(motion)
            .track_focus(focus)
            .items_start()
            .on_left_mouse_down(move |_, window, cx| emit(&TemplateIntent::Dismiss, window, cx))
            .child(card)
    }
}

fn paint_header(
    count: usize,
    selected: usize,
    is_editing: bool,
    layout: TemplateLayout,
    query_field: Entity<TextField>,
    cx: &App,
    emit: &Rc<impl Fn(&TemplateIntent, &mut Window, &mut App) + 'static>,
) -> gpui::Div {
    let theme = cx.theme();
    let k = layout.scale;
    let emit_dismiss = Rc::clone(emit);
    let bar = h_flex()
        .h(layout.bar)
        .pl(px(9. * k))
        .gap_2()
        .child(Overline::new(t!("templates.title")).truncate_line().text_size(theme.font_size.caption))
        .when(count > 1, |d| {
            d.child(div().truncate_line().text_size(theme.font_size.xs).text_color(theme.colors.muted).child(format!(
                "{} / {}",
                selected + 1,
                count
            )))
        })
        .child(div().flex_1())
        .when(!layout.stacked && count > 0 && !is_editing, |d| {
            d.child(div().truncate_line().text_size(theme.font_size.xs).text_color(theme.colors.muted).child(t!("templates.hint")))
        })
        .child(
            IconButton::tool("templates-dismiss", "x").on_click(move |_, window, cx| emit_dismiss(&TemplateIntent::Dismiss, window, cx)),
        );

    let emit_focus = Rc::clone(emit);
    let search = h_flex()
        .h(layout.input)
        .px(px(9. * k))
        .gap(px(7. * k))
        .text_size(if layout.stacked { theme.font_size.body } else { theme.font_size.heading })
        .cursor_text()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| emit_focus(&TemplateIntent::FocusQuery, window, cx))
        .child(VisualIconSlot::new("search").size(MD).color(theme.colors.accent))
        .child(div().flex_1().min_w_0().child(query_field));

    v_flex().flex_none().child(bar).child(search).child(div().h(px(1.)).mx(layout.inset).mb(px(4.)).bg(theme.colors.divider))
}

fn abbreviation_label(abbr: &str, terms: &[String], columns: usize) -> (String, Vec<Range<usize>>) {
    if terms.is_empty() {
        return (format!("/{abbr}"), Vec::new());
    }
    // Fit the bounded preview first so a leading ellipsis cannot replace the slash.
    let (mut text, mut hits) = command_title_excerpt(abbr.to_owned(), terms, columns.saturating_sub(1));
    text.insert(0, '/');
    for hit in &mut hits {
        hit.start += 1;
        hit.end += 1;
    }
    (text, hits)
}

fn paint_line(
    item: &TemplateItemView,
    ix: usize,
    selected: bool,
    terms: &[String],
    layout: TemplateLayout,
    cx: &App,
    emit: &Rc<impl Fn(&TemplateIntent, &mut Window, &mut App) + 'static>,
) -> AnyElement {
    let theme = cx.theme();
    let k = layout.scale;
    let key = item.key;
    let ink = RowInk::resolve(theme, SearchResultKind::Node { starred: false }, selected, false);
    let line = |label: &SharedString| {
        if terms.is_empty() {
            return div().truncate_line().child(label.clone());
        }
        let (text, hits) = title_excerpt(label, terms, layout.text_columns());
        match_line(text, hits, ink.hit)
    };
    let title = v_flex().min_w_0().when(!layout.stacked, |d| d.flex_1()).child(line(&item.title).line_height(px(19. * k))).child(
        line(&item.source)
            .line_height(px(16. * k))
            .text_size(theme.font_size.caption)
            .font_weight(FontWeight::NORMAL)
            .text_color(theme.colors.muted),
    );

    let emit_edit = Rc::clone(emit);
    let emit_jump = Rc::clone(emit);
    let emit_remove = Rc::clone(emit);
    let actions = h_flex()
        .flex_none()
        .gap(px(2. * k))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(IconButton::tool(("tpl-edit", key), "notebook-pen").on_click(move |_, window, cx| {
            cx.stop_propagation();
            emit_edit(&TemplateIntent::BeginEdit(ix), window, cx);
        }))
        .child(IconButton::tool(("tpl-jump", key), "corner-down-right").on_click(move |_, window, cx| {
            cx.stop_propagation();
            emit_jump(&TemplateIntent::Jump(ix), window, cx);
        }))
        .child(IconButton::tool(("tpl-remove", key), "trash-2").on_click(move |_, window, cx| {
            cx.stop_propagation();
            emit_remove(&TemplateIntent::Remove(ix), window, cx);
        }));

    let warning = item.duplicate.then(|| t!("templates.abbr_duplicate"));
    let meta = h_flex()
        .min_w_0()
        .gap(px(5. * k))
        .font_weight(FontWeight::NORMAL)
        .text_size(theme.font_size.xs)
        .when(!layout.stacked, |d| d.max_w(layout.width * META_FRACTION))
        .when(!item.abbr.is_empty(), |d| {
            let (text, hits) = abbreviation_label(&item.abbr, terms, layout.abbreviation_columns(&theme, warning));
            let color = if item.duplicate { theme.colors.danger } else { theme.colors.accent };
            d.child(match_line(text, hits, ink.hit).min_w_0().font_family(theme.fonts.mono).text_color(color))
        })
        .when_some(warning, |d, message| d.child(div().flex_none().text_color(theme.colors.danger).child(message)))
        .when(layout.stacked, |d| d.child(div().flex_1()))
        .child(actions);

    let emit_row = Rc::clone(emit);
    PaperRow::new(("tpl-row", key), selected)
        .h(layout.row)
        .w_full()
        .when(!layout.stacked, |d| d.child(VisualIconSlot::new(VisualIcon::Svg("layout-template")).size(MD).color(theme.colors.muted)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .gap(px(4. * k))
                .when(layout.stacked, |d| d.v_flex())
                .when(!layout.stacked, |d| d.h_flex())
                .child(title)
                .child(meta),
        )
        .on_click(move |_, window, cx| emit_row(&TemplateIntent::Jump(ix), window, cx))
        .into_any_element()
}

fn paint_editor(
    key: usize,
    editor: TemplateEditorView,
    layout: TemplateLayout,
    name_field: Entity<TextField>,
    abbr_field: Entity<TextField>,
    cx: &App,
    emit: &Rc<impl Fn(&TemplateIntent, &mut Window, &mut App) + 'static>,
) -> AnyElement {
    let theme = cx.theme();
    let k = layout.scale;
    let fields = div()
        .gap(px(5. * k))
        .when(layout.stacked, |d| d.v_flex())
        .when(!layout.stacked, |d| d.h_flex())
        .child(div().min_w_0().when(!layout.stacked, |d| d.flex_1()).child(name_field))
        .child(
            h_flex()
                .min_w_0()
                .when(!layout.stacked, |d| d.w(px(159. * k)))
                .gap_1()
                .child(div().text_color(theme.colors.muted).child("/"))
                .child(div().min_w_0().flex_1().child(abbr_field)),
        );

    let emit_cancel = Rc::clone(emit);
    let emit_save = Rc::clone(emit);
    let buttons = h_flex()
        .justify_end()
        .gap(px(5. * k))
        .child(
            Button::plain("tpl-cancel", t!("templates.cancel"))
                .control_size(ControlSize::Large)
                .on_click(move |_, window, cx| emit_cancel(&TemplateIntent::CancelEdit, window, cx)),
        )
        .child(
            Button::primary("tpl-save", t!("templates.save"))
                .control_size(ControlSize::Large)
                .on_click(move |_, window, cx| emit_save(&TemplateIntent::SaveEdit, window, cx)),
        );

    v_flex()
        .id(("tpl-edit-row", key))
        .flex_none()
        .w_full()
        .h(layout.editor_height(editor.conflict.is_some()))
        .px(px(9. * k))
        .py(px(6. * k))
        .gap(px(5. * k))
        .rounded(theme.radius.md)
        .bg(theme.colors.hover)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .truncate_line()
                .text_size(theme.font_size.caption)
                .line_height(px(18. * k))
                .text_color(theme.colors.muted)
                .child(editor.source),
        )
        .child(fields)
        .when_some(editor.conflict, |d, conflict| {
            d.child(
                div()
                    .truncate_line()
                    .text_size(theme.font_size.caption)
                    .line_height(px(18. * k))
                    .text_color(theme.colors.danger)
                    .child(t!("templates.abbr_conflict", abbr = conflict.abbr, name = conflict.name)),
            )
        })
        .child(buttons)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn paint_list(
    items: &[TemplateItemView],
    total_count: usize,
    selected: usize,
    editing: Option<TemplateEditorView>,
    terms: &[String],
    layout: TemplateLayout,
    name_field: Entity<TextField>,
    abbr_field: Entity<TextField>,
    scroll: &ScrollHandle,
    cx: &App,
    emit: &Rc<impl Fn(&TemplateIntent, &mut Window, &mut App) + 'static>,
) -> AnyElement {
    if items.is_empty() {
        let theme = cx.theme();
        let message = if total_count == 0 { t!("templates.empty") } else { t!("templates.no_matches") };
        return div()
            .id("templates-empty")
            .w_full()
            .max_h(layout.body_limit)
            .overflow_y_scroll()
            .px(px(9. * layout.scale))
            .py(px(11. * layout.scale))
            .line_height(px(18. * layout.scale))
            .text_size(theme.font_size.caption)
            .text_color(theme.colors.muted)
            .child(div().w_full().child(message))
            .into_any_element();
    }

    let mut editing = editing;
    let mut height = px(0.);
    let rows: Vec<AnyElement> = items
        .iter()
        .enumerate()
        .map(|(ix, item)| {
            if editing.as_ref().is_some_and(|ed| ed.index == ix) {
                let ed = editing.take().expect("editing checked above");
                let expanded = layout.editor_height(ed.conflict.is_some());
                // Filtering may move a still-open editor to a different index.
                // Only follow its expansion while that row is selected.
                if selected == ix && scroll.bounds_for_item(ix).is_none_or(|b| b.size.height != expanded) {
                    scroll.scroll_to_item(ix);
                }
                height += expanded;
                paint_editor(item.key, ed, layout, name_field.clone(), abbr_field.clone(), cx, emit)
            } else {
                height += layout.row;
                paint_line(item, ix, ix == selected, terms, layout, cx, emit)
            }
        })
        .collect();

    let list = v_flex().id("templates-list").absolute().inset_0().overflow_y_scroll().track_scroll(scroll).children(rows);
    ScrollArea::new("templates-bar", scroll, list).flex_none().h(height.min(layout.body_limit)).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_abbr_hit_marks_only_the_matching_clusters_after_the_slash() {
        for (abbr, query, expected) in [
            ("weekly", "、WEEKLY", "weekly"),
            ("weekly", "/EeK", "eek"),
            ("纪要", "纪", "纪"),
            ("e\u{301}lan", "e", "e\u{301}"),
            ("👨‍👩‍👧‍👦", "/👨", "👨‍👩‍👧‍👦"),
        ] {
            let (text, hits) = abbreviation_label(abbr, &[template_query(query)], 20);
            assert_eq!(text, format!("/{abbr}"));
            assert_eq!(hits.len(), 1, "{query}: {text}");
            assert_eq!(&text[hits[0].clone()], expected);
        }
        for query in ["", "/", "、", "纪要"] {
            let (text, hits) = abbreviation_label("weekly", &[template_query(query)], 20);
            assert_eq!(text, "/weekly");
            assert!(hits.is_empty());
        }
    }

    #[test]
    fn template_abbr_hit_keeps_the_tail_in_the_shortcut_lane() {
        use super::super::search::command_result_label;

        let terms = [template_query("/归档")];
        for lead in [117, 118, 119, 132] {
            for tail in ["甲", "乙", "👨‍👩‍👧‍👦", "e\u{301}"] {
                let raw = format!("{}归档{tail}", "文".repeat(lead));
                let preview = command_result_label(&raw, &terms);
                let (text, hits) = abbreviation_label(&preview, &terms, 12);
                assert!(text.starts_with("/…") && text.ends_with(tail), "{text}");
                assert!(display_columns(&text) <= 12, "{text}");
                assert_eq!(&text[hits[0].clone()], "归档");
            }
        }
    }

    #[test]
    fn template_abbr_hit_leaves_room_for_duplicate_warnings_and_all_three_actions() {
        use crate::ui::theme::{ThemeOptions, ThemeRegistry};

        let terms = [template_query("、归档")];
        let abbr = format!("{}归档甲", "文👨‍👩‍👧‍👦".repeat(16));
        for (width, ui_size) in [(1280., 13), (480., 13), (360., 16)] {
            let theme = ThemeRegistry::builtin().resolve(&ThemeOptions { ui_size, ..Default::default() });
            let layout = TemplateLayout::measure(gpui::size(px(width), px(800.)), theme.ui_scale);
            for warning in [None, Some("重复"), Some("duplicate")] {
                let columns = layout.abbreviation_columns(&theme, warning);
                let (text, hits) = abbreviation_label(&abbr, &terms, columns);
                assert!(display_columns(&text) <= columns, "{width}px: {text} exceeds {columns} columns");
                assert_eq!(&text[hits[0].clone()], "归档");
                assert!(text.ends_with('甲'));
                if warning.is_some() {
                    assert!(columns < layout.abbreviation_columns(&theme, None));
                }
            }
        }
    }

    #[test]
    fn template_excerpt_keeps_the_matching_source_or_ancestor_before_the_actions() {
        let source = format!("{}帆影 · 冬季计划 › 橘灯书屋 › 周三校读", "雨落在檐下".repeat(16));
        for width in [360., 480., 1280.] {
            let layout = TemplateLayout::measure(gpui::size(px(width), px(800.)), 1.);
            let budget = layout.text_columns();
            for query in ["帆影", "冬季", "橘灯"] {
                let (text, hits) = title_excerpt(&source, &[query.to_owned()], budget);
                assert_eq!(&text[hits[0].clone()], query);
                assert!(super::super::search::display_columns(&text[..hits[0].end]) <= budget);
            }
        }
    }

    #[test]
    fn template_layout_preserves_an_editable_row_in_narrow_portrait() {
        for (w, h) in [(1280., 800.), (390., 844.), (320., 640.), (400., 320.), (320., 240.)] {
            for k in [1., 18. / 13.] {
                let layout = TemplateLayout::measure(gpui::size(px(w), px(h)), k);
                assert!(layout.width <= px(w - 16.));
                assert_eq!(layout.stacked, w <= 400.);
                let bottom = layout.top + layout.inset * 2. + layout.bar + layout.input + px(7.) + layout.body_limit;
                assert!(bottom <= px(h - 8.));
                assert!(layout.body_limit >= layout.row);
                assert!(layout.editor_height(true) > layout.editor_height(false));
                if h >= 640. {
                    assert!(layout.body_limit >= layout.editor_height(true));
                    assert!(layout.body_limit >= layout.row * 4.);
                }
            }
        }
    }
}
