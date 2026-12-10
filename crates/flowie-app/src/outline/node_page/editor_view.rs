//! Node text/note editor rendering, IME `EntityInputHandler`, caret painting, and mouse selection.

use std::ops::Range;

use flowie_core::{markup, BlockKind, NodeId, SearchRole};
use flowie_doc::utf16::{from_utf16, to_utf16};
use gpui::{
    canvas, div, fill, point, prelude::*, px, AnyElement, App, Bounds, ClipboardItem, Context, EntityInputHandler, FontWeight, Hsla,
    MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, TextRun, UTF16Selection, Window,
};
use mathglyph::math;

use crate::page::{note_metrics, row_metrics_with, PageEvent};
use flowie_ui::command_schema::FormatMenuAllowsFormatting;
use flowie_ui::i18n::t;
use flowie_ui::platform;
use flowie_ui::text::editor::{caret_index_for_position, paint_selection, EditLayout, PilledText};
use flowie_ui::text::rich::{self, Click, EditMap, Piece, PillSpan, Style, MATH_SCALE};
use flowie_ui::text::segmented::SegmentedText;
use flowie_ui::ui::theme::ActiveTheme;

use super::popover::PopoverKind;
use super::{NodePage, Target};

impl NodePage {
    fn base_style(&self, window: &Window, completed: bool, cx: &App) -> (gpui::Font, Hsla) {
        let theme = cx.theme();
        let mut font = window.text_style().font();
        font.family = theme.fonts.content.into();
        let color = if completed { theme.colors.muted } else { theme.colors.text };
        (font, color)
    }

    pub fn render_text(&mut self, id: NodeId, note: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let target = if note { Target::Note(id) } else { Target::Text(id) };
        self.render_node_text_with_role(id, target, SearchRole::None, window, cx)
    }

    pub fn render_row_text(&mut self, id: NodeId, role: SearchRole, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.render_node_text_with_role(id, Target::Text(id), role, window, cx)
    }

    pub fn render_node_text(&mut self, id: NodeId, target: Target, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.render_node_text_with_role(id, target, SearchRole::None, window, cx)
    }

    fn render_node_text_with_role(
        &mut self,
        id: NodeId,
        target: Target,
        role: SearchRole,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let note = matches!(target, Target::Note(_));
        let (spacing, math_align) = {
            let cfg = self.config.read(cx).config();
            (cfg.line_spacing, cfg.math_align)
        };
        let (revision, kind, raw, completed) = {
            let s = self.session.read(cx);
            let node = s.ws.tree.content(id);
            let kind = node.kind;
            let raw = if note { node.note.clone() } else { node.text.clone() };
            (s.ws.tree.revision(), kind, raw, node.completed)
        };
        let is_title = !note && id == self.model.zoom;
        let is_image_caption = !note && !is_title && kind == BlockKind::Image;
        let is_journal_date_title = is_title && is_standalone_iso_date(&raw);
        let (mut font, mut color) = self.base_style(window, completed, cx);
        if is_title && kind == BlockKind::Code {
            font.family = theme.fonts.mono.into();
        }
        let heading =
            (is_title && kind != BlockKind::Code) || (!note && !is_title && matches!(kind, BlockKind::H1 | BlockKind::H2 | BlockKind::H3));
        if heading {
            font.weight = FontWeight::BOLD;
        }
        let ancestor = !note && !is_title && role == SearchRole::Ancestor;
        if note || ancestor || is_image_caption || (kind == BlockKind::Quote && !completed && !is_journal_date_title) {
            color = theme.colors.muted;
        }
        let (font_size, line_h) = if note || is_image_caption {
            note_metrics(spacing, &theme.content)
        } else if is_title {
            let fs = if kind == BlockKind::Code { (theme.content.title.size * 0.82).round() } else { theme.content.title.size };
            (fs, theme.content.title.line_height)
        } else {
            let (fs, lh, _) = row_metrics_with(kind, spacing, &theme.content);
            (fs, lh)
        };
        let editing_sel = self.edit.as_ref().filter(|e| e.target == target).map(|e| e.sel.clone());
        let terms = self.model.highlight_terms.clone();
        let code = !note && kind == BlockKind::Code;
        let today = (!note && kind == BlockKind::Todo && !completed).then(flowie_core::search::today);
        let style = Style {
            theme: &theme,
            font: font.clone(),
            color,
            completed: completed && !note,
            highlights: &terms,
            code,
            overdue_before: today.as_deref(),
        };

        let show_capture_placeholder = self.compact_capture && !note && raw.is_empty() && self.model.rows.len() <= 1;
        let capture_placeholder = || {
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_color(theme.colors.faint)
                .child(t!("quick_capture.placeholder"))
        };

        if let Some(sel) = editing_sel {
            let rich::EditView { mut pieces, map, preview } = rich::build_edit(&raw, &sel, &style);
            if is_journal_date_title {
                strip_journal_title_date_pill(&mut pieces, color, terms.is_empty(), theme.colors.search_hit);
            }
            if let Some(e) = self.edit.as_mut() {
                e.cached_map = Some((revision, sel, code, map.clone()));
            }
            let has_folded_math = pieces.iter().any(|p| matches!(p, Piece::Math { .. }));
            let editor = if !has_folded_math {
                let (text, runs, pills) = match pieces.pop() {
                    Some(Piece::Text { text, runs, pills, .. }) => (text, runs, pills),
                    _ => (String::new(), Vec::new(), Vec::new()),
                };
                self.editor_element(text, runs, pills, map, theme.colors.caret, theme.colors.selection, cx)
            } else {
                let line_h_px = window.pixel_snap(px(line_h));
                let focused = self.focus.is_focused(window);
                self.segmented_editor_element(
                    pieces,
                    map,
                    raw.len(),
                    font,
                    px(font_size),
                    line_h_px,
                    color,
                    math_align,
                    theme.colors.caret,
                    theme.colors.selection,
                    focused,
                    cx,
                )
            };
            // Live preview of the formula(s) being edited; malformed LaTeX renders with red fragments
            // and a hoverable warning badge exposing the captured `ParseError`.
            let strip = (!preview.is_empty()).then(|| {
                let items: Vec<AnyElement> = preview
                    .into_iter()
                    .enumerate()
                    .map(|(ix, (src, display))| {
                        let (laid, diagnostics, hard_error) = match rich::layout_math_tolerant(&src, display) {
                            Ok(tol) => (Ok(tol.layout), tol.diagnostics, None),
                            Err(e) => (Err(e.clone()), std::sync::Arc::from([]), Some(gpui::SharedString::from(e))),
                        };
                        let math_src: gpui::SharedString = src.into();
                        let badge = self.render_math_warning_badge(
                            ("preview-math-warn", id.as_usize() ^ (ix << 8)),
                            Some(id),
                            math_src.clone(),
                            display,
                            diagnostics,
                            hard_error,
                            true,
                            cx,
                        );
                        let math_el = math(math_src, display)
                            .font_size(px(theme.content.body.size * MATH_SCALE))
                            .color(theme.colors.text)
                            .with_layout(laid);
                        div().flex().items_center().gap(px(4.)).child(math_el).children(badge).into_any_element()
                    })
                    .collect();
                div()
                    .mt(px(2.))
                    .mb(px(2.))
                    .px_2()
                    .py(px(4.))
                    .rounded_md()
                    .bg(theme.colors.code_bg)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_4()
                    .children(items)
            });
            return div()
                .w_full()
                .child(self.editor_mouse(cx).relative().when(show_capture_placeholder, |d| d.child(capture_placeholder())).child(editor))
                .children(strip)
                .into_any_element();
        }

        // Clicks map through the same folded view the editor opens with, so a
        // point lands where it would on an already-edited row.
        let (mut pieces, folded) = rich::build_display(&raw, &style);
        if is_journal_date_title {
            strip_journal_title_date_pill(&mut pieces, color, terms.is_empty(), theme.colors.search_hit);
        }
        let has_math = pieces.iter().any(|p| matches!(p, Piece::Math { .. }));
        let raw_len = raw.len();

        let reading_mode = self.reading_mode;
        if !has_math {
            let Some(Piece::Text { text, runs, map, clicks, pills }) = pieces.into_iter().next() else {
                return div()
                    .relative()
                    .w_full()
                    .h(px(if note { 0. } else { line_h }))
                    .when(!reading_mode, |d| d.cursor_text())
                    .when(reading_mode, |d| d.cursor_default())
                    .when(show_capture_placeholder, |d| d.child(capture_placeholder()))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            this.press_text(id, target, 0, None, None, ev, window, cx);
                        }),
                    )
                    .into_any_element();
            };
            let styled = PilledText::new(text, runs, pills, theme.radius.sm);
            let layout = styled.layout().clone();
            let map = std::rc::Rc::new(map);
            let hover = (layout.clone(), clicks.clone());
            let right_layout = layout.clone();
            let right_map = map.clone();
            return div()
                .id((if note { "note-text" } else { "row-text" }, id.as_usize()))
                .w_full()
                .when(!reading_mode, |d| d.cursor_text())
                .when(reading_mode, |d| d.cursor_default())
                .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                    let link = match hover.0.index_for_position(ev.position) {
                        Ok(d) => link_target(&hover.1, d),
                        Err(_) => None,
                    };
                    this.popover_hover_at(link.map(PopoverKind::Link), ev.position, cx);
                }))
                .on_hover(cx.listener(|this, hovered: &bool, window, cx| {
                    if !*hovered {
                        this.popover_hover_at(None, window.mouse_position(), cx);
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        let (d, inside) = match layout.index_for_position(ev.position) {
                            Ok(i) => (i, true),
                            Err(i) => (i, false),
                        };
                        let click = inside.then(|| clicks.iter().find(|(r, _)| r.contains(&d)).map(|(_, c)| c.clone())).flatten();
                        let raw_hit = inside.then(|| rich::display_to_raw(&map, d).min(raw_len));
                        let caret = match caret_index_for_position(&layout, ev.position) {
                            Ok(i) | Err(i) => i,
                        };
                        let raw_ix = folded.snap_nearest(rich::display_to_raw(&map, caret).min(raw_len));
                        this.press_text(id, target, raw_ix, raw_hit, click, ev, window, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        if let Ok(d) = right_layout.index_for_position(ev.position) {
                            let raw_hit = rich::display_to_raw(&right_map, d).min(raw_len);
                            if this.try_open_capsule_menu_at_raw(id, target, raw_hit, ev.position, window, cx) {
                                cx.stop_propagation();
                            }
                        }
                    }),
                )
                .child(styled)
                .into_any_element();
        }

        let folded = std::rc::Rc::new(folded);

        let fs = px(font_size);
        let line_h_px = px(line_h);
        let ref_run = TextRun { len: 1, font: style.font.clone(), color, background_color: None, underline: None, strikethrough: None };
        let ref_line = window.text_system().layout_line(" ", fs, &[ref_run], None);
        let base_from_bottom = (line_h_px - ref_line.ascent - ref_line.descent) / 2. + ref_line.descent;
        let mfs = font_size * MATH_SCALE;
        enum ResolvedPiece {
            Text {
                text: String,
                runs: Vec<TextRun>,
                map: Vec<(usize, usize, usize)>,
                clicks: Vec<(Range<usize>, Click)>,
                pills: Vec<PillSpan>,
            },
            Math {
                source: gpui::SharedString,
                display: bool,
                raw_range: Range<usize>,
                laid: Result<std::sync::Arc<mathglyph::MathLayout>, String>,
                diagnostics: std::sync::Arc<[mathglyph::RepairDiagnostic]>,
            },
        }
        let resolved: Vec<ResolvedPiece> = pieces
            .into_iter()
            .map(|p| match p {
                Piece::Text { text, runs, map, clicks, pills } => ResolvedPiece::Text { text, runs, map, clicks, pills },
                Piece::Math { source, display, raw_range, layout, diagnostics } => {
                    let (laid, diagnostics) = match layout {
                        Some(l) => (Ok(l), diagnostics),
                        None => match rich::layout_math_tolerant(&source, display) {
                            Ok(tol) => (Ok(tol.layout), tol.diagnostics),
                            Err(e) => (Err(e), std::sync::Arc::from([])),
                        },
                    };
                    ResolvedPiece::Math { source, display, raw_range, laid, diagnostics }
                }
            })
            .collect();
        let extra_depth = resolved
            .iter()
            .filter_map(|p| match p {
                ResolvedPiece::Math { display: false, laid: Ok(l), .. } => Some((px(l.depth * mfs) - base_from_bottom).max(px(0.))),
                _ => None,
            })
            .fold(px(0.), Pixels::max);

        let mut children: Vec<AnyElement> = Vec::new();
        for piece in resolved {
            match piece {
                ResolvedPiece::Text { text, runs, map, clicks, pills } => {
                    let map = std::rc::Rc::new(map);
                    let clicks = std::rc::Rc::new(clicks);
                    for tok in rich::tokens_preserving_pills(&text, &pills) {
                        let t_str = text[tok.clone()].to_string();
                        let start = tok.start;
                        let r = rich::slice_runs(&runs, tok.clone());
                        let p = rich::slice_pills(&pills, tok);
                        let styled = PilledText::new(t_str, r, p, theme.radius.sm);
                        let layout = styled.layout().clone();
                        let (map, clicks, folded) = (map.clone(), clicks.clone(), folded.clone());
                        let right_layout = layout.clone();
                        let right_map = map.clone();
                        let hover = (layout.clone(), clicks.clone());
                        children.push(
                            div()
                                .id((if note { "note-token" } else { "row-token" }, id.as_usize() ^ start))
                                .pb(extra_depth)
                                .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                                    let link = match hover.0.index_for_position(ev.position) {
                                        Ok(i) => link_target(&hover.1, start + i),
                                        Err(_) => None,
                                    };
                                    this.popover_hover_at(link.map(PopoverKind::Link), ev.position, cx);
                                }))
                                .on_hover(cx.listener(|this, hovered: &bool, window, cx| {
                                    if !*hovered {
                                        this.popover_hover_at(None, window.mouse_position(), cx);
                                    }
                                }))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                        let (d, inside) = match layout.index_for_position(ev.position) {
                                            Ok(i) => (start + i, true),
                                            Err(i) => (start + i, false),
                                        };
                                        let click =
                                            inside.then(|| clicks.iter().find(|(r, _)| r.contains(&d)).map(|(_, c)| c.clone())).flatten();
                                        let raw_hit = inside.then(|| rich::display_to_raw(&map, d).min(raw_len));
                                        let caret = start
                                            + match caret_index_for_position(&layout, ev.position) {
                                                Ok(i) | Err(i) => i,
                                            };
                                        let raw_ix = folded.snap_nearest(rich::display_to_raw(&map, caret).min(raw_len));
                                        this.press_text(id, target, raw_ix, raw_hit, click, ev, window, cx);
                                    }),
                                )
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                        if let Ok(i) = right_layout.index_for_position(ev.position) {
                                            let raw_hit = rich::display_to_raw(&right_map, start + i).min(raw_len);
                                            if this.try_open_capsule_menu_at_raw(id, target, raw_hit, ev.position, window, cx) {
                                                cx.stop_propagation();
                                            }
                                        }
                                    }),
                                )
                                .child(div().h(line_h_px).child(styled))
                                .into_any_element(),
                        );
                    }
                }
                ResolvedPiece::Math { source, display, raw_range, laid, diagnostics } => {
                    let pad = if display {
                        px(0.)
                    } else {
                        match &laid {
                            Ok(layout) => (base_from_bottom + extra_depth - px(layout.depth * mfs)).max(px(0.)),
                            Err(_) => extra_depth,
                        }
                    };
                    let hard_error = laid.as_ref().err().map(|e| gpui::SharedString::from(e.clone()));
                    let warn_badge = self.render_math_warning_badge(
                        (if note { "note-math-warn" } else { "row-math-warn" }, id.as_usize() ^ raw_range.start),
                        Some(id),
                        source.clone(),
                        display,
                        diagnostics,
                        hard_error,
                        true,
                        cx,
                    );
                    let math_bounds = std::rc::Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
                    let mb_record = math_bounds.clone();
                    let el = div()
                        .relative()
                        .child(math(source, display).font_size(px(mfs)).color(color).with_layout(laid))
                        .child(canvas(move |b, _, _| mb_record.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full());
                    let click_math = cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        let b = math_bounds.get();
                        let raw_ix = if ev.position.x - b.origin.x < b.size.width * 0.5 { raw_range.start } else { raw_range.end };
                        this.press_text(id, target, raw_ix.min(raw_len), None, None, ev, window, cx);
                    });
                    if display {
                        let row = div()
                            .id((if note { "note-math" } else { "row-math" }, id.as_usize() ^ raw_range.start))
                            .w_full()
                            .flex()
                            .py_1()
                            .on_mouse_down(MouseButton::Left, click_math)
                            .child(div().flex().items_center().gap(px(6.)).child(el).children(warn_badge));
                        let row = match math_align {
                            flowie_ui::config::MathAlign::Center => row.justify_center(),
                            flowie_ui::config::MathAlign::Left => row.justify_start(),
                        };
                        children.push(row.into_any_element());
                    } else {
                        // A full line tall with the formula at its foot, so `pad` puts the math
                        // baseline on the text baseline even on a line with no text to set it.
                        let math_hit = div()
                            .id((if note { "note-math" } else { "row-math" }, id.as_usize() ^ raw_range.start))
                            .min_h(line_h_px)
                            .flex()
                            .flex_col()
                            .justify_end()
                            .pb(pad)
                            .px(px(1.))
                            .on_mouse_down(MouseButton::Left, click_math)
                            .child(el);
                        if let Some(badge) = warn_badge {
                            children.push(
                                div()
                                    .flex()
                                    .items_end()
                                    .gap(px(1.))
                                    .child(math_hit)
                                    .child(div().pb(extra_depth).h(line_h_px).flex().items_center().child(badge))
                                    .into_any_element(),
                            );
                        } else {
                            children.push(math_hit.into_any_element());
                        }
                    }
                }
            }
        }
        div()
            .w_full()
            .text_size(fs)
            .line_height(line_h_px)
            .flex()
            .flex_wrap()
            .items_end()
            .when(!reading_mode, |d| d.cursor_text())
            .when(reading_mode, |d| d.cursor_default())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    this.press_text(id, target, raw_len, None, None, ev, window, cx);
                }),
            )
            .children(children)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn press_text(
        &mut self,
        id: NodeId,
        target: Target,
        raw_ix: usize,
        raw_hit: Option<usize>,
        click: Option<Click>,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        if !self.reading_mode && ev.modifiers.shift {
            self.shift_click(id, cx);
            return;
        }
        if !self.reading_mode && ev.modifiers.alt {
            if let Some(cap) = raw_hit.and_then(|hit| self.capsule_for_raw(target, hit, cx)) {
                self.begin_edit(target, cap.raw_range.start, false, cx);
                window.focus(&self.focus, cx);
                if let Some(edit) = self.edit.as_mut() {
                    edit.sel = cap.raw_range;
                    edit.reversed = false;
                    edit.selecting_with_mouse = false;
                }
                return;
            }
        }
        match click {
            Some(Click::Tag(tag)) if !self.compact_capture => {
                self.search_for(&tag, window, cx);
                return;
            }
            Some(Click::Link(url)) => {
                platform::host(cx).open_url(&url, cx);
                return;
            }
            Some(Click::Node(n)) if !self.compact_capture => {
                self.open_internal_link(n, window, cx);
                return;
            }
            Some(Click::Date(date)) if !self.compact_capture => {
                self.search_for(&format!("date:{date}"), window, cx);
                return;
            }
            _ => {}
        }
        if self.reading_mode {
            window.focus(&self.focus, cx);
            return;
        }
        self.begin_edit(target, raw_ix, false, cx);
        window.focus(&self.focus, cx);
        let text = self.edit_text(cx);
        let sel = match ev.click_count {
            2 => word_range(&text, raw_ix),
            3.. => 0..text.len(),
            _ => raw_ix..raw_ix,
        };
        if let Some(edit) = self.edit.as_mut() {
            edit.sel = sel;
            edit.selecting_with_mouse = true;
            edit.mouse_anchor = Some(raw_ix);
            edit.selected_atom_on_press = None;
        }
    }

    fn editor_mouse(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        div()
            .id("editor-text")
            .w_full()
            .cursor_text()
            .on_hover(cx.listener(|this, hovered: &bool, window, cx| {
                if !*hovered {
                    this.popover_hover_at(None, window.mouse_position(), cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    let cap = this.capsule_at_edit_point(ev.position, cx);
                    if ev.modifiers.secondary(cx) && cap.as_ref().is_some_and(|c| this.can_activate_capsule(c)) {
                        this.activate_capsule(cap.as_ref().unwrap(), window, cx);
                        cx.stop_propagation();
                        return;
                    }
                    if let Some(cap) = cap {
                        if !ev.modifiers.shift {
                            if matches!(cap.kind, super::capsule::CapsuleKind::InternalLink { .. }) {
                                this.popover_hover_at(None, ev.position, cx);
                                this.capsule_menu = None;
                                this.alias_editor = None;
                                if ev.click_count >= 2 {
                                    this.open_alias_editor(cap, ev.position, window, cx);
                                } else if let Some(e) = this.edit.as_mut() {
                                    e.sel = cap.raw_range.clone();
                                    e.reversed = false;
                                    e.marked = None;
                                    e.selecting_with_mouse = true;
                                    e.mouse_anchor = Some(cap.raw_range.start);
                                    e.selected_atom_on_press = Some(cap.raw_range);
                                }
                                this.close_inline();
                                this.reveal_input_caret = true;
                                cx.stop_propagation();
                                cx.notify();
                                return;
                            }
                            if ev.click_count == 2 && matches!(cap.kind, super::capsule::CapsuleKind::ExternalLink { bare: false, .. }) {
                                this.popover_hover_at(None, ev.position, cx);
                                this.capsule_menu = None;
                                this.open_alias_editor(cap, ev.position, window, cx);
                                this.close_inline();
                                cx.stop_propagation();
                                cx.notify();
                                return;
                            }
                            if ev.click_count == 2 {
                                if let Some(e) = this.edit.as_mut() {
                                    e.sel = cap.raw_range.clone();
                                    e.reversed = false;
                                    e.marked = None;
                                    e.selecting_with_mouse = true;
                                    e.mouse_anchor = Some(cap.raw_range.start);
                                    e.selected_atom_on_press = None;
                                }
                                this.capsule_menu = None;
                                this.alias_editor = None;
                                this.close_inline();
                                this.reveal_input_caret = true;
                                cx.stop_propagation();
                                cx.notify();
                                return;
                            }
                        }
                    }
                    if let Some(ix) = this.index_for_point(ev.position, cx) {
                        let text = this.edit_text(cx);
                        let link = this.link_at_point(ev.position, cx);
                        if let Some(e) = this.edit.as_mut() {
                            if ev.click_count >= 2 {
                                e.sel = match (ev.click_count, link) {
                                    (2, Some(link)) => link,
                                    (2, None) => word_range(&text, ix),
                                    _ => 0..text.len(),
                                };
                                e.reversed = false;
                            } else if ev.modifiers.shift {
                                let anchor = if e.reversed { e.sel.end } else { e.sel.start };
                                e.reversed = ix < anchor;
                                e.sel = anchor.min(ix)..anchor.max(ix);
                            } else {
                                e.sel = ix..ix;
                                e.reversed = false;
                            }
                            e.marked = None;
                            e.selecting_with_mouse = true;
                            e.mouse_anchor = Some(ix);
                            e.selected_atom_on_press = None;
                        }
                        this.capsule_menu = None;
                        this.alias_editor = None;
                        this.close_inline();
                        this.reveal_input_caret = true;
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.popover.close();
                    if let Some(cap) = this.capsule_at_edit_point(ev.position, cx) {
                        let allow_capsule_menu = this.edit.as_ref().is_none_or(|e| e.sel.is_empty() || e.sel == cap.raw_range);
                        if allow_capsule_menu {
                            if let Some(e) = this.edit.as_mut() {
                                e.sel = cap.raw_range.clone();
                                e.reversed = false;
                                e.marked = None;
                            }
                            this.open_capsule_menu(cap, ev.position, window, cx);
                            return;
                        }
                    }
                    if this.compact_capture {
                        return;
                    }
                    if let Some(Target::Text(id) | Target::Note(id)) = this.edit_target() {
                        let sel = this.edit.as_ref().map(|e| e.sel.clone()).unwrap_or(0..0);
                        if sel.is_empty() {
                            this.open_bullet_menu(id, ev.position, cx);
                        } else {
                            let allow_formatting = this.edit_allows_inline_formatting(cx);
                            cx.set_global(FormatMenuAllowsFormatting(allow_formatting));
                            cx.emit(PageEvent::OpenFormatMenu { anchor: ev.position, node: id, sel });
                        }
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                let selecting = this.edit.as_ref().is_some_and(|e| e.selecting_with_mouse);
                if !selecting {
                    let hover_id = if this.inline.is_none() && this.alias_editor.is_none() && this.capsule_menu.is_none() {
                        match this.capsule_at_edit_point(ev.position, cx) {
                            Some(super::capsule::CapsuleSpan {
                                kind: super::capsule::CapsuleKind::InternalLink { target, .. }, ..
                            }) => Some(target),
                            _ => None,
                        }
                    } else {
                        None
                    };
                    this.popover_hover_at(hover_id.map(PopoverKind::Link), ev.position, cx);
                    return;
                }
                let Some(ix) = this.index_for_point(ev.position, cx) else { return };
                let Some(e) = this.edit.as_mut() else { return };
                if let Some(atom) = e.selected_atom_on_press.clone() {
                    if atom.start <= ix && ix <= atom.end {
                        e.sel = atom;
                        e.reversed = false;
                    } else if ix < atom.start {
                        e.sel = ix..atom.end;
                        e.reversed = true;
                    } else {
                        e.sel = atom.start..ix;
                        e.reversed = false;
                    }
                } else {
                    let anchor = e.mouse_anchor.unwrap_or(if e.reversed { e.sel.end } else { e.sel.start });
                    e.reversed = ix < anchor;
                    e.sel = anchor.min(ix)..anchor.max(ix);
                }
                cx.notify();
            }))
    }

    pub fn editor_element(
        &self,
        text: String,
        runs: Vec<TextRun>,
        pills: Vec<PillSpan>,
        map: EditMap,
        caret_color: Hsla,
        sel_color: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(edit) = self.edit.as_ref() else { return div().into_any_element() };
        let (shown, runs, pills) = if text.is_empty() {
            let mut run = runs.first().cloned().unwrap_or_else(|| TextRun {
                len: 0,
                font: gpui::font(cx.theme().fonts.content),
                color: caret_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            });
            run.len = " ".len();
            (" ".to_string(), vec![run], Vec::new())
        } else {
            (text.clone(), runs, pills)
        };
        let styled = PilledText::new(shown, runs, pills, cx.theme().radius.sm);
        let layout = styled.layout().clone();
        let sel = map.to_display(edit.sel.start)..map.to_display(edit.sel.end);
        let caret = map.to_display(edit.caret());
        let marked = edit.marked.as_ref().map(|m| map.to_display(m.start)..map.to_display(m.end));
        let text_len = text.len();
        let typewriter = self.config.read(cx).config().typewriter_mode;
        let reveal_layout = (self.reveal_input_caret && !typewriter).then(|| layout.clone());
        let entity = cx.entity();
        let focus = self.focus.clone();
        div()
            .relative()
            .w_full()
            .child(styled)
            .child(
                canvas(
                    move |_, window, _| {
                        if let Some(layout) = reveal_layout {
                            if let Some(point) = layout.position_for_index(caret.min(text_len)) {
                                window.request_autoscroll(Bounds::new(point, gpui::size(px(1.), layout.line_height())));
                            }
                        }
                    },
                    move |bounds, _, window, cx| {
                        let lh = layout.line_height();
                        let pos = |ix: usize| layout.position_for_index(ix.min(text_len));
                        let caret_center_y = pos(caret).map(|p| p.y + lh * 0.5);
                        if !sel.is_empty() {
                            if let (Some(a), Some(b)) = (pos(sel.start), pos(sel.end)) {
                                paint_selection(a, b, lh, bounds, sel_color, window);
                            }
                        }
                        if let Some(m) = &marked {
                            if let (Some(a), Some(b)) = (pos(m.start), pos(m.end)) {
                                paint_selection(a, b, lh, bounds, sel_color.opacity(0.5), window);
                            }
                        }
                        if sel.is_empty() && focus.is_focused(window) {
                            if let Some(p) = pos(caret) {
                                window.paint_quad(fill(
                                    Bounds::new(point(p.x - px(0.5), p.y + lh * 0.12), gpui::size(px(2.), lh * 0.76)),
                                    caret_color,
                                ));
                            }
                        }
                        let reveal = entity.update(cx, |this, _| {
                            let reveal = std::mem::take(&mut this.reveal_input_caret);
                            if let Some(e) = this.edit.as_mut() {
                                e.layout = Some(EditLayout::Plain { layout, bounds });
                                e.bounds = Some(bounds);
                            }
                            reveal
                        });
                        if reveal && typewriter {
                            if let Some(cy) = caret_center_y {
                                let target = entity.clone();
                                window.defer(cx, move |window, cx| {
                                    target.update(cx, |this, cx| {
                                        this.align_caret_typewriter(cy, window, cx);
                                    });
                                });
                            }
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn segmented_editor_element(
        &self,
        pieces: Vec<Piece>,
        map: EditMap,
        raw_len: usize,
        font: gpui::Font,
        font_size: Pixels,
        line_height: Pixels,
        text_color: Hsla,
        math_align: flowie_ui::config::MathAlign,
        caret_color: Hsla,
        sel_color: Hsla,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(edit) = self.edit.as_ref() else { return div().into_any_element() };
        let sel_raw = edit.sel.clone();
        let marked_raw = edit.marked.clone();
        let caret_raw = edit.caret();
        let entity = cx.entity();
        let typewriter = self.config.read(cx).config().typewriter_mode;
        let autoscroll = self.reveal_input_caret && !typewriter;
        let radius = cx.theme().radius.sm;
        let show_caret = sel_raw.is_empty() && focused;
        let map_for_paint = map.clone();
        SegmentedText::new(
            pieces,
            map,
            raw_len,
            font,
            font_size,
            line_height,
            text_color,
            math_align,
            radius,
            sel_raw,
            marked_raw,
            caret_raw,
            caret_color,
            sel_color,
            show_caret,
            autoscroll,
            move |seg, bounds, window, cx| {
                let caret_center_y = seg.position_for_raw(caret_raw, &map_for_paint).map(|(pt, lh)| pt.y + lh * 0.5);
                let reveal = entity.update(cx, |this, _| {
                    let reveal = std::mem::take(&mut this.reveal_input_caret);
                    if let Some(e) = this.edit.as_mut() {
                        e.layout = Some(EditLayout::Segmented(seg));
                        e.bounds = Some(bounds);
                    }
                    reveal
                });
                if reveal && typewriter {
                    if let Some(cy) = caret_center_y {
                        let target = entity.clone();
                        window.defer(cx, move |window, cx| {
                            target.update(cx, |this, cx| {
                                this.align_caret_typewriter(cy, window, cx);
                            });
                        });
                    }
                }
            },
        )
        .into_any_element()
    }

    pub fn index_for_point(&self, p: Point<Pixels>, cx: &App) -> Option<usize> {
        let layout = self.edit.as_ref()?.layout.as_ref()?;
        let raw_len = self.edit_text(cx).len();
        Some(layout.index_for_point(p, true, &self.edit_map(cx), raw_len))
    }

    pub fn link_at_point(&self, p: Point<Pixels>, cx: &App) -> Option<Range<usize>> {
        let layout = self.edit.as_ref()?.layout.as_ref()?;
        layout.link_at_point(p, &self.edit_map(cx))
    }

    fn char_index_for_point(&self, p: Point<Pixels>, cx: &App) -> Option<usize> {
        let layout = self.edit.as_ref()?.layout.as_ref()?;
        let raw_len = self.edit_text(cx).len();
        Some(layout.index_for_point(p, false, &self.edit_map(cx), raw_len))
    }

    fn range_to_utf16(&self, r: &Range<usize>, cx: &App) -> Range<usize> {
        let t = self.edit_text(cx);
        to_utf16(&t, r.start)..to_utf16(&t, r.end)
    }

    fn range_from_utf16(&self, r: &Range<usize>, cx: &App) -> Range<usize> {
        let t = self.edit_text(cx);
        from_utf16(&t, r.start)..from_utf16(&t, r.end)
    }
}

impl EntityInputHandler for NodePage {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.edit.as_ref()?;
        let range = self.range_from_utf16(&range_utf16, cx);
        actual_range.replace(self.range_to_utf16(&range, cx));
        Some(self.edit_text(cx)[range].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, cx: &mut Context<Self>) -> Option<UTF16Selection> {
        let e = self.edit.as_ref()?;
        let sel = e.sel.clone();
        let reversed = e.reversed;
        Some(UTF16Selection { range: self.range_to_utf16(&sel, cx), reversed })
    }

    fn marked_text_range(&self, _: &mut Window, cx: &mut Context<Self>) -> Option<Range<usize>> {
        let m = self.edit.as_ref()?.marked.clone()?;
        Some(self.range_to_utf16(&m, cx))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        if let Some(e) = self.edit.as_mut() {
            e.marked = None;
        }
    }

    fn paste(&mut self, item: ClipboardItem, _: &mut Window, cx: &mut Context<Self>) {
        if self.reading_mode {
            return;
        }
        self.paste_clipboard_item(&item, cx);
    }

    fn replace_text_in_range(&mut self, range_utf16: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        if self.reading_mode {
            return;
        }
        let Some(e) = self.edit.as_ref() else { return };
        let range =
            range_utf16.as_ref().map(|r| self.range_from_utf16(r, cx)).or_else(|| e.marked.clone()).unwrap_or_else(|| e.sel.clone());
        self.replace_edit_text(range, text, false, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.reading_mode {
            return;
        }
        let Some(e) = self.edit.as_ref() else { return };
        let range =
            range_utf16.as_ref().map(|r| self.range_from_utf16(r, cx)).or_else(|| e.marked.clone()).unwrap_or_else(|| e.sel.clone());
        self.replace_edit_text(range.clone(), new_text, true, cx);
        if let Some(sel) = new_selected_range_utf16 {
            let start = range.start + from_utf16(new_text, sel.start);
            let end = range.start + from_utf16(new_text, sel.end);
            if let Some(e) = self.edit.as_mut() {
                e.sel = start..end;
            }
        }
        if new_text.is_empty() {
            if let Some(e) = self.edit.as_mut() {
                e.marked = None;
            }
        }
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.edit.as_ref()?.layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16, cx);
        let _ = self.ensure_edit_map(cx);
        let layout = self.edit.as_ref()?.layout.clone()?;
        let map = self.edit_map(cx);
        let (start, lh) = layout.position_for_raw(range.start, &map).unwrap_or((element_bounds.origin, layout.base_line_height()));
        let end = layout.position_for_raw(range.end, &map).map_or(start, |(p, _)| p);
        let right = if (end.y - start.y).abs() < px(1.) { end.x } else { start.x + px(1.) };
        Some(Bounds::from_corners(start, point(right.max(start.x + px(1.)), start.y + lh)))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        self.edit.as_ref()?.layout.as_ref()?;
        let _ = self.ensure_edit_map(cx);
        let ix = self.char_index_for_point(p, cx)?;
        Some(to_utf16(&self.edit_text(cx), ix))
    }
}

fn link_target(clicks: &[(Range<usize>, Click)], d: usize) -> Option<NodeId> {
    clicks.iter().find_map(|(r, c)| match c {
        Click::Node(n) if r.contains(&d) => Some(*n),
        _ => None,
    })
}

pub(super) fn is_standalone_iso_date(raw: &str) -> bool {
    flowie_core::journal::is_date(raw.trim())
}

fn strip_journal_title_date_pill(pieces: &mut [Piece], color: Hsla, clear_all_pills: bool, search_hit: Hsla) {
    for piece in pieces {
        if let Piece::Text { runs, clicks, pills, .. } = piece {
            if clear_all_pills {
                pills.clear();
            } else {
                pills.retain(|p| p.bg == search_hit);
            }
            clicks.retain(|(_, c)| !matches!(c, Click::Date(_)));
            for run in runs {
                run.color = color;
            }
        }
    }
}

/// The word at raw offset `ix` for a double-click. A click beside markup
/// (`|**bold**`, `bold**|`) selects the word the markup wraps, not a `*`.
pub(super) fn word_range(text: &str, ix: usize) -> Range<usize> {
    use unicode_segmentation::UnicodeSegmentation;
    let markers: Vec<Range<usize>> = markup::parse(text).into_iter().filter(|r| r.kind == markup::Kind::Marker).map(|r| r.range).collect();
    let is_markup = |r: &Range<usize>| markers.iter().any(|m| m.start <= r.start && r.end <= m.end);
    let words: Vec<Range<usize>> =
        text.split_word_bound_indices().filter(|(_, w)| !w.trim().is_empty()).map(|(i, w)| i..i + w.len()).collect();
    let touches = |r: &Range<usize>| r.start <= ix && ix <= r.end;
    if let Some(r) = words.iter().find(|r| touches(r) && !is_markup(r)) {
        return r.clone();
    }
    let Some(k) = words.iter().position(touches) else { return ix..ix };
    // Walk across touching markup, rightward then leftward, to the word it wraps.
    let wrapped = |dir: isize| {
        let mut j = k;
        loop {
            let next = j.checked_add_signed(dir).filter(|&n| n < words.len())?;
            if words[j.min(next)].end != words[j.max(next)].start {
                return None;
            }
            j = next;
            if !is_markup(&words[j]) {
                return Some(words[j].clone());
            }
        }
    };
    wrapped(1).or_else(|| wrapped(-1)).unwrap_or_else(|| words[k].clone())
}
