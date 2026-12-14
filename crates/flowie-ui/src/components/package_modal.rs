//! Display-only share-package export and import confirmation sheets.
//!
//! The host owns `Package`, `ImportComparison`, `DocumentSession`, `ConfigStore`,
//! and `TextField` state, projects plain view models, and handles typed intents.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, App, Entity, FocusHandle, FontWeight, KeyDownEvent, Pixels, ScrollHandle, SharedString, Size, Window,
};

use super::{Button, CheckboxRow, Overline, PageTitle, Scrim, ScrollArea, Segment, Segmented, Sheet, TextField};
use crate::i18n::t;
use crate::ui::anim::MotionFrame;
use crate::ui::styled::{h_flex, v_flex, StyledExt};
use crate::ui::theme::{ActiveTheme, Theme};

pub const ACTION_GAP: f32 = 8.;
pub const CONFLICTS_SHOWN: usize = 6;
pub const PREVIEW_LINES: usize = 8;

/// Shared by the two package confirmations. The footer never scrolls with the
/// preview. On narrow update sheets, "Import a Copy" gets its own line, away
/// from the update button; cancelling stays at the leading edge.
#[derive(Clone, Copy)]
pub struct PackageLayout {
    pub width: Pixels,
    pub padding: Pixels,
    pub body_limit: Pixels,
    pub button: Pixels,
    pub compact: bool,
    pub separate_copy: bool,
    pub stack_pair: bool,
}

impl PackageLayout {
    pub fn measure(view: Size<Pixels>, scale: f32, can_update: bool) -> Self {
        let w = f32::from(view.width);
        let h = f32::from(view.height);
        let width = (w - 16.).max(0.).min((460. * scale).round().clamp(440., 600.));
        let small = w < 640. || h < 420.;
        let padding = if small { 12. } else { 20. };
        let inner = (width - 2. * padding - 2.).max(0.);
        let button = (28. * scale).round().max(if small { 40. } else { 30. });
        // Budget text plus padding for the longest English actions (including
        // "Import a Copy" as the primary action when an update is unavailable).
        let compact = inner < 320. * scale;
        let separate_copy = can_update && compact;
        let stack_pair = inner < 188. * scale;
        // Two strokes, two 8px outer gutters, then the divider and its insets.
        let rows = 1. + u8::from(separate_copy) as f32 + u8::from(stack_pair) as f32;
        let actions = rows * button + (rows - 1.) * ACTION_GAP;
        let chrome = 2. + 16. + padding * 2. + 1. + 2. * ACTION_GAP;
        Self {
            width: px(width),
            padding: px(padding),
            body_limit: px((h - chrome - actions).max(0.)),
            button: px(button),
            compact,
            separate_copy,
            stack_pair,
        }
    }

    pub fn content(self, id: &'static str, scroll: &ScrollHandle) -> gpui::Stateful<gpui::Div> {
        v_flex().id(id).min_w_0().w_full().track_scroll(scroll).max_h(self.body_limit).overflow_y_scroll().gap(px(10.)).pr(px(8.))
    }

    // The count belongs to the operation, not to the author's byline.
    // Keep the heading a single scroll item: export tabs to fields 1 and 2.
    pub fn heading(title: impl IntoElement, summary: impl Into<SharedString>, theme: &Theme) -> gpui::Div {
        h_flex()
            .flex_none()
            .flex_wrap()
            .justify_between()
            .gap_1()
            .child(title)
            .child(div().min_w_0().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(summary.into()))
    }

    pub fn actions(self, cancel: Button, copy: Option<Button>, confirm: Button, theme: &Theme) -> gpui::Div {
        let button = |b: Button| b.h(self.button).when(self.compact, |b| b.px(px(10.)));
        let (above, inline) = if self.separate_copy { (copy, None) } else { (None, copy) };
        let row = if self.stack_pair { v_flex() } else { h_flex() }
            .gap(px(ACTION_GAP))
            .child(button(cancel))
            .when(!self.stack_pair, |d| d.child(div().flex_1()))
            .when_some(inline, |d, copy| d.child(button(copy)))
            .child(button(confirm));
        v_flex()
            .flex_none()
            .divider_t(theme)
            .pt(px(ACTION_GAP))
            .gap(px(ACTION_GAP))
            .when_some(above, |d, copy| d.child(button(copy).self_start()))
            .child(row)
    }

    pub fn sheet(self, id: &'static str, area: ScrollArea, actions: gpui::Div) -> Sheet {
        Sheet::new(id).w(self.width).p(self.padding).v_flex().gap(px(ACTION_GAP)).child(area.min_h_0().min_w_0()).child(actions)
    }
}

fn package_scrim(
    focus: &FocusHandle,
    card: Sheet,
    on_close: impl Fn(&mut Window, &mut App) + 'static,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
) -> Scrim {
    let on_close = Rc::new(on_close);
    let close_key = Rc::clone(&on_close);
    Scrim::new()
        .track_focus(focus)
        .items_center()
        .on_left_mouse_down(move |_, window, cx| on_close(window, cx))
        .on_key_down(move |ev: &KeyDownEvent, window, cx| {
            if ev.keystroke.modifiers.modified() {
                return;
            }
            match ev.keystroke.key.as_str() {
                "escape" => {
                    cx.stop_propagation();
                    close_key(window, cx);
                }
                "enter" => {
                    cx.stop_propagation();
                    on_confirm(window, cx);
                }
                _ => {}
            }
        })
        .child(card)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageExportIntent {
    ToggleIncludeCompleted,
    OpenGeneralSettings,
    Confirm,
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageExportView {
    pub summary: SharedString,
    pub author_name: SharedString,
    pub has_completed: bool,
    pub include_completed: bool,
}

impl PackageExportView {
    pub fn paint(
        self,
        layout: PackageLayout,
        title_field: Entity<TextField>,
        desc_field: Entity<TextField>,
        scroll: &ScrollHandle,
        cx: &App,
        on_intent: impl Fn(&PackageExportIntent, &mut Window, &mut App) + 'static,
    ) -> Sheet {
        let theme = cx.theme();
        let emit = Rc::new(on_intent);
        let label = |txt: &'static str| {
            div().text_size(theme.font_size.caption).font_weight(FontWeight::MEDIUM).text_color(theme.colors.muted).child(txt)
        };

        let emit_author = Rc::clone(&emit);
        let author = h_flex()
            .flex_none()
            .flex_wrap()
            .justify_between()
            .gap_1()
            .text_size(theme.font_size.caption)
            .text_color(theme.colors.muted)
            .child(div().min_w_0().child(t!("package.export.author", name = self.author_name)))
            .child(
                Button::link("package-change-author", t!("package.export.change_author"))
                    .h(layout.button)
                    .on_click(move |_, window, cx| emit_author(&PackageExportIntent::OpenGeneralSettings, window, cx)),
            );

        let emit_completed = Rc::clone(&emit);
        let content = layout
            .content("package-export-content", scroll)
            .pl(px(4.))
            .py(px(4.))
            .child(PackageLayout::heading(PageTitle::new(t!("package.export.heading")).min_w_0(), self.summary, &theme))
            .child(v_flex().flex_none().gap_1().child(label(t!("package.export.title"))).child(title_field))
            .child(v_flex().flex_none().gap_1().child(label(t!("package.export.description"))).child(desc_field))
            .when(self.has_completed, |d| {
                d.child(
                    div().flex_none().child(
                        CheckboxRow::new("package-include-completed", self.include_completed, t!("package.export.include_completed"))
                            .on_click(move |_, window, cx| emit_completed(&PackageExportIntent::ToggleIncludeCompleted, window, cx)),
                    ),
                )
            })
            .child(author);

        let emit_cancel = Rc::clone(&emit);
        let cancel = Button::secondary("package-cancel", t!("package.export.cancel"))
            .on_click(move |_, window, cx| emit_cancel(&PackageExportIntent::Close, window, cx));
        let confirm = Button::primary("package-export", t!("package.export.export"))
            .on_click(move |_, window, cx| emit(&PackageExportIntent::Confirm, window, cx));
        let buttons = layout.actions(cancel, None, confirm, &theme);
        layout.sheet("package-export-card", ScrollArea::new("package-export-scroll", scroll, content), buttons)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_modal(
        self,
        layout: PackageLayout,
        focus: &FocusHandle,
        title_field: Entity<TextField>,
        desc_field: Entity<TextField>,
        scroll: &ScrollHandle,
        cx: &App,
        on_intent: impl Fn(&PackageExportIntent, &mut Window, &mut App) + 'static,
    ) -> Scrim {
        self.paint_modal_with_motion(layout, focus, title_field, desc_field, scroll, MotionFrame::SETTLED, cx, on_intent)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_modal_with_motion(
        self,
        layout: PackageLayout,
        focus: &FocusHandle,
        title_field: Entity<TextField>,
        desc_field: Entity<TextField>,
        scroll: &ScrollHandle,
        motion: MotionFrame,
        cx: &App,
        on_intent: impl Fn(&PackageExportIntent, &mut Window, &mut App) + 'static,
    ) -> Scrim {
        let emit = Rc::new(on_intent);
        let emit_paint = Rc::clone(&emit);
        let card = self
            .paint(layout, title_field, desc_field, scroll, cx, move |intent, window, cx| emit_paint(intent, window, cx))
            .motion(motion);
        let emit_close = Rc::clone(&emit);
        package_scrim(
            focus,
            card,
            move |window, cx| emit_close(&PackageExportIntent::Close, window, cx),
            move |window, cx| emit(&PackageExportIntent::Confirm, window, cx),
        )
        .motion(motion)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageImportIntent {
    PickParent,
    ToggleKeepCompletion,
    SetConflict { index: usize, take_theirs: bool },
    ImportCopy,
    Confirm,
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackagePreviewLine {
    pub depth: usize,
    pub text: SharedString,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageConflictView {
    pub key: usize,
    pub mine: SharedString,
    pub theirs: SharedString,
    pub take_theirs: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageImportView {
    pub title: SharedString,
    pub from: SharedString,
    pub summary: SharedString,
    pub description: Option<SharedString>,
    pub preview: Vec<PackagePreviewLine>,
    pub more_preview: usize,
    pub parent_label: SharedString,
    pub has_completed: bool,
    pub keep_completion: bool,
    pub already: bool,
    pub can_update: bool,
    pub note: Option<SharedString>,
    pub conflicts: Vec<PackageConflictView>,
    pub more_conflicts: usize,
}

fn render_preview(preview: &[PackagePreviewLine], more: usize, theme: &Theme) -> AnyElement {
    let lines = preview.iter().map(|line| {
        h_flex()
            .min_w_0()
            .gap(px(8.))
            .pl(px(line.depth as f32 * 16.))
            .child(div().flex_none().size(px(4.)).rounded_full().bg(theme.colors.faint))
            .child(div().flex_1().truncate_line().child(line.text.clone()))
    });
    v_flex()
        .gap(px(2.))
        .py_1()
        .children(lines)
        .when(more > 0, |d| d.child(div().pl(px(12.)).text_color(theme.colors.muted).child(t!("package.import.more", count = more))))
        .into_any_element()
}

fn render_conflicts(
    conflicts: &[PackageConflictView],
    more: usize,
    layout: PackageLayout,
    theme: &Theme,
    emit: &Rc<impl Fn(&PackageImportIntent, &mut Window, &mut App) + 'static>,
) -> AnyElement {
    let compare = |label: &'static str, text: SharedString| {
        div()
            .flex()
            .when(layout.compact, |d| d.flex_col())
            .when(!layout.compact, |d| d.gap_2())
            .child(div().flex_none().when(!layout.compact, |d| d.w(px(64. * theme.ui_scale))).text_color(theme.colors.muted).child(label))
            .child(div().min_w_0().text_size(theme.font_size.body).child(text))
    };
    let rows = conflicts.iter().enumerate().map(|(index, item)| {
        let key = item.key;
        let theirs_on = item.take_theirs;
        let choice = |label: &'static str, on: bool, pick_theirs: bool| {
            let emit = Rc::clone(emit);
            Segment::new(SharedString::from(format!("conflict-{key}-{pick_theirs}")), on)
                .h_auto()
                .min_h(layout.button)
                .px(px(8.))
                .when(layout.compact, |s| s.w_full())
                .label(label)
                .on_click(move |_, window, cx| emit(&PackageImportIntent::SetConflict { index, take_theirs: pick_theirs }, window, cx))
        };
        v_flex()
            .gap_1()
            .py_1()
            .child(compare(t!("package.update.mine"), item.mine.clone()))
            .child(compare(t!("package.update.theirs"), item.theirs.clone()))
            .child(
                Segmented::new()
                    .when(layout.compact, |s| s.w_full().flex_col().flex_nowrap().gap(px(4.)))
                    .child(choice(t!("package.update.keep_mine"), !theirs_on, false))
                    .child(choice(t!("package.update.take_theirs"), theirs_on, true)),
            )
    });
    v_flex()
        .gap_2()
        .divider_t(theme)
        .pt_2()
        .text_size(theme.font_size.caption)
        .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.colors.text).child(t!("package.update.conflicts_heading")))
        .children(rows)
        .when(more > 0, |d| d.child(div().text_color(theme.colors.muted).child(t!("package.update.more_conflicts", count = more))))
        .into_any_element()
}

impl PackageImportView {
    pub fn paint(
        self,
        layout: PackageLayout,
        scroll: &ScrollHandle,
        cx: &App,
        on_intent: impl Fn(&PackageImportIntent, &mut Window, &mut App) + 'static,
    ) -> Sheet {
        let theme = cx.theme();
        let emit = Rc::new(on_intent);
        let emit_parent = Rc::clone(&emit);
        let description = self.description.map(|desc| div().text_color(theme.colors.text).child(desc));
        let put_in = h_flex()
            .divider_t(&theme)
            .pt_2()
            .gap_2()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(t!("package.import.put_in")))
                    .child(div().font_weight(FontWeight::MEDIUM).child(self.parent_label)),
            )
            .child(
                Button::link("package-put-in", t!("package.import.change"))
                    .h(layout.button)
                    .on_click(move |_, window, cx| emit_parent(&PackageImportIntent::PickParent, window, cx)),
            );

        let note = self.note.map(|text| div().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(text));
        let conflicts = (!self.conflicts.is_empty()).then(|| render_conflicts(&self.conflicts, self.more_conflicts, layout, &theme, &emit));
        let preview = render_preview(&self.preview, self.more_preview, &theme);

        let emit_keep = Rc::clone(&emit);
        let body = v_flex()
            .min_w_0()
            .flex_none()
            .gap(px(10.))
            .child(PackageLayout::heading(Overline::new(t!("package.import.heading")).min_w_0(), self.summary, &theme))
            .child(PageTitle::new(self.title).hint(Some(self.from)))
            .when_some(description, |d, desc| d.child(desc))
            .child(preview)
            .child(put_in)
            .when(self.has_completed, |d| {
                d.child(
                    CheckboxRow::new("package-keep-completion", self.keep_completion, t!("package.import.keep_completion"))
                        .on_click(move |_, window, cx| emit_keep(&PackageImportIntent::ToggleKeepCompletion, window, cx)),
                )
            })
            .when_some(note, |d, n| d.child(n))
            .when_some(conflicts, |d, c| d.child(c));

        let content = layout.content("package-import-content", scroll).child(body);
        let primary_label = if self.can_update {
            t!("package.update.update")
        } else if self.already {
            t!("package.import.import_copy")
        } else {
            t!("package.import.import")
        };
        let emit_cancel = Rc::clone(&emit);
        let cancel = Button::secondary("package-import-cancel", t!("package.export.cancel"))
            .on_click(move |_, window, cx| emit_cancel(&PackageImportIntent::Close, window, cx));
        let copy = self.can_update.then(|| {
            let emit_copy = Rc::clone(&emit);
            Button::secondary("package-import-copy", t!("package.import.import_copy"))
                .on_click(move |_, window, cx| emit_copy(&PackageImportIntent::ImportCopy, window, cx))
        });
        let confirm =
            Button::primary("package-import", primary_label).on_click(move |_, window, cx| emit(&PackageImportIntent::Confirm, window, cx));
        let buttons = layout.actions(cancel, copy, confirm, &theme);
        layout.sheet("package-import-card", ScrollArea::new("package-import-scroll", scroll, content), buttons)
    }

    pub fn paint_modal(
        self,
        layout: PackageLayout,
        focus: &FocusHandle,
        scroll: &ScrollHandle,
        cx: &App,
        on_intent: impl Fn(&PackageImportIntent, &mut Window, &mut App) + 'static,
    ) -> Scrim {
        self.paint_modal_with_motion(layout, focus, scroll, MotionFrame::SETTLED, cx, on_intent)
    }

    pub fn paint_modal_with_motion(
        self,
        layout: PackageLayout,
        focus: &FocusHandle,
        scroll: &ScrollHandle,
        motion: MotionFrame,
        cx: &App,
        on_intent: impl Fn(&PackageImportIntent, &mut Window, &mut App) + 'static,
    ) -> Scrim {
        let emit = Rc::new(on_intent);
        let emit_paint = Rc::clone(&emit);
        let card = self.paint(layout, scroll, cx, move |intent, window, cx| emit_paint(intent, window, cx)).motion(motion);
        let emit_close = Rc::clone(&emit);
        package_scrim(
            focus,
            card,
            move |window, cx| emit_close(&PackageImportIntent::Close, window, cx),
            move |window, cx| emit(&PackageImportIntent::Confirm, window, cx),
        )
        .motion(motion)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::{DEFAULT_UI_SIZE, UI_SIZES};
    use gpui::size;

    #[test]
    fn copy_and_update_are_separated_at_maximum_ui_size() {
        let scale = f32::from(*UI_SIZES.end()) / DEFAULT_UI_SIZE;
        for w in [320., 390.] {
            let view = size(px(w), px(640.));
            let update = PackageLayout::measure(view, scale, true);
            let export = PackageLayout::measure(view, scale, false);
            assert_eq!(update.width, px(w - 16.));
            assert!(update.separate_copy && !update.stack_pair);
            assert!(!export.separate_copy && !export.stack_pair);
            assert_eq!(update.button, px(40.));
            assert_eq!(update.body_limit + update.button + px(ACTION_GAP), export.body_limit);
        }
    }

    #[test]
    fn preview_scrolls_before_the_confirmation_bar_leaves_the_window() {
        for (w, h) in [(320., 360.), (390., 320.), (640., 320.), (1280., 800.)] {
            for ui in UI_SIZES {
                for update in [false, true] {
                    let layout = PackageLayout::measure(size(px(w), px(h)), f32::from(ui) / DEFAULT_UI_SIZE, update);
                    let rows = if layout.separate_copy { 2. } else { 1. };
                    let footer = layout.button * rows + px((rows - 1.) * ACTION_GAP);
                    let frame = layout.padding * 2. + px(3. + 2. * ACTION_GAP);
                    assert!(!layout.stack_pair);
                    assert!(layout.body_limit >= px(140.));
                    assert!(layout.body_limit + footer + frame <= px(h - 16.));
                    assert!(layout.width <= px(w - 16.));
                    if w == 640. {
                        assert!(!layout.separate_copy);
                    }
                }
            }
        }
    }

    #[test]
    fn extremely_narrow_view_has_no_negative_body_budget() {
        let layout = PackageLayout::measure(size(px(240.), px(144.)), 18. / DEFAULT_UI_SIZE, true);
        assert!(layout.stack_pair && layout.separate_copy);
        assert_eq!(layout.body_limit, px(0.));
    }
}
