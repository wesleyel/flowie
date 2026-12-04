//! Node text/note editor rendering, IME `EntityInputHandler`, caret painting, and mouse selection.

use std::ops::Range;

use flowie_core::{markup, BlockKind, NodeId};
use flowie_doc::utf16::{from_utf16, to_utf16};
use flowie_math::math;
use gpui::{
    canvas, div, fill, point, prelude::*, px, AnyElement, App, Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler,
    FontWeight, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, StyledText, TextRun, UTF16Selection, Window,
};

use crate::i18n::t;
use crate::pages::{note_metrics, row_metrics_with, PageEvent};
use crate::platform;
use crate::text::editor::{caret_index_for_position, paint_selection, selection_bounds_in_layout};
use crate::text::rich::{self, Click, Piece, Style};
use crate::ui::theme::ActiveTheme;

use super::popover::PopoverKind;
use super::{NodePage, Target};

const MATH_SCALE: f32 = 1.1;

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
        self.render_node_text(id, target, window, cx)
    }

    pub fn render_node_text(&mut self, id: NodeId, target: Target, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let note = matches!(target, Target::Note(_));
        let spacing = self.config.read(cx).config().line_spacing;
        let (kind, raw, completed) = {
            let s = self.session.read(cx);
            let kind = s.ws.tree.node(id).kind;
            let node = s.ws.tree.node(s.ws.tree.source(id));
            let raw = if note { node.note.clone() } else { node.text.clone() };
            (kind, raw, node.completed)
        };
        let (mut font, mut color) = self.base_style(window, completed, cx);
        let heading = !note && matches!(kind, BlockKind::H1 | BlockKind::H2 | BlockKind::H3);
        if heading {
            font.weight = FontWeight::BOLD;
        }
        if note || (kind == BlockKind::Quote && !completed) {
            color = theme.colors.muted;
        }
        let (font_size, line_h) = if note {
            note_metrics(spacing, &theme.content)
        } else {
            let (fs, lh, _) = row_metrics_with(kind, spacing, &theme.content);
            (fs, lh)
        };
        let editing = self.edit.as_ref().is_some_and(|e| e.target == target);
        let terms = self.highlight_terms.clone();
        let code = !note && kind == BlockKind::Code;
        let style = Style { theme: &theme, font, color, completed: completed && !note, highlights: &terms, code };

        if editing {
            let pieces = rich::build(&raw, true, &style);
            let (text, runs) = match pieces.into_iter().next() {
                Some(Piece::Text { text, runs, .. }) => (text, runs),
                _ => (String::new(), Vec::new()),
            };
            let editor = self.editor_element(text, runs, theme.colors.caret, theme.colors.selection, cx);
            let formulas: Vec<(String, bool)> = if code {
                Vec::new()
            } else {
                markup::parse(&raw)
                    .into_iter()
                    .filter_map(|r| match r.kind {
                        markup::Kind::Math { source, display } => Some((raw[source].to_string(), display)),
                        _ => None,
                    })
                    .collect()
            };
            let preview = (!formulas.is_empty()).then(|| {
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
                    .children(formulas.into_iter().map(|(src, display)| {
                        math(src, display).font_size(px(theme.content.body.size * MATH_SCALE)).color(theme.colors.text)
                    }))
            });
            return self.editor_mouse(cx).child(editor).children(preview).into_any_element();
        }

        let pieces = rich::build(&raw, false, &style);
        let has_math = pieces.iter().any(|p| matches!(p, Piece::Math { .. }));
        let raw_len = raw.len();

        if !has_math {
            let Some(Piece::Text { text, runs, map, clicks }) = pieces.into_iter().next() else {
                return div()
                    .w_full()
                    .h(px(if note { 0. } else { line_h }))
                    .cursor_text()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            this.press_text(id, target, 0, None, ev, window, cx);
                        }),
                    )
                    .into_any_element();
            };
            let styled = StyledText::new(text).with_runs(runs);
            let layout = styled.layout().clone();
            let hover = (layout.clone(), clicks.clone());
            return div()
                .id((if note { "note-text" } else { "row-text" }, id.as_usize()))
                .w_full()
                .cursor_text()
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
                        let caret = match caret_index_for_position(&layout, ev.position) {
                            Ok(i) | Err(i) => i,
                        };
                        let raw_ix = rich::display_to_raw(&map, caret).min(raw_len);
                        this.press_text(id, target, raw_ix, click, ev, window, cx);
                    }),
                )
                .child(styled)
                .into_any_element();
        }

        let fs = px(font_size);
        let line_h_px = px(line_h);
        let ref_run = TextRun { len: 1, font: style.font.clone(), color, background_color: None, underline: None, strikethrough: None };
        let ref_line = window.text_system().layout_line(" ", fs, &[ref_run], None);
        let base_from_bottom = (line_h_px - ref_line.ascent - ref_line.descent) / 2. + ref_line.descent;
        let mfs = font_size * MATH_SCALE;
        let extra_depth = pieces
            .iter()
            .filter_map(|p| match p {
                Piece::Math { source, display: false } => {
                    flowie_math::layout(source, false).ok().map(|l| (px(l.depth * mfs) - base_from_bottom).max(px(0.)))
                }
                _ => None,
            })
            .fold(px(0.), Pixels::max);

        let mut children: Vec<AnyElement> = Vec::new();
        for piece in pieces {
            match piece {
                Piece::Text { text, runs, map, clicks } => {
                    let map = std::rc::Rc::new(map);
                    let clicks = std::rc::Rc::new(clicks);
                    for tok in rich::tokens(&text) {
                        let t_str = text[tok.clone()].to_string();
                        let start = tok.start;
                        let r = rich::slice_runs(&runs, tok);
                        let styled = StyledText::new(t_str).with_runs(r);
                        let layout = styled.layout().clone();
                        let (map, clicks) = (map.clone(), clicks.clone());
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
                                        let caret = start
                                            + match caret_index_for_position(&layout, ev.position) {
                                                Ok(i) | Err(i) => i,
                                            };
                                        let raw_ix = rich::display_to_raw(&map, caret).min(raw_len);
                                        this.press_text(id, target, raw_ix, click, ev, window, cx);
                                    }),
                                )
                                .child(div().h(line_h_px).child(styled))
                                .into_any_element(),
                        );
                    }
                }
                Piece::Math { source, display } => {
                    let el = math(source.clone(), display).font_size(px(mfs)).color(color);
                    if display {
                        children.push(div().w_full().flex().justify_center().py_1().child(el).into_any_element());
                    } else {
                        let pad = match flowie_math::layout(&source, false) {
                            Ok(layout) => (base_from_bottom + extra_depth - px(layout.depth * mfs)).max(px(0.)),
                            Err(_) => extra_depth,
                        };
                        children.push(div().pb(pad).px(px(1.)).child(el).into_any_element());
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
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    this.press_text(id, target, raw_len, None, ev, window, cx);
                }),
            )
            .children(children)
            .into_any_element()
    }

    fn press_text(
        &mut self,
        id: NodeId,
        target: Target,
        raw_ix: usize,
        click: Option<Click>,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        if ev.modifiers.shift {
            self.shift_click(id, cx);
            return;
        }
        match click {
            Some(Click::Tag(tag)) => {
                self.search_for(&tag, window, cx);
                return;
            }
            Some(Click::Link(url)) => {
                platform::host(cx).open_url(&url, cx);
                return;
            }
            Some(Click::Node(n)) => {
                if self.session.read(cx).ws.tree.contains(n) {
                    self.zoom_to(n, window, cx);
                } else {
                    cx.emit(PageEvent::Toast(t!("toast.bullet_deleted").to_string()));
                    cx.notify();
                }
                return;
            }
            Some(Click::Date(date)) => {
                self.search_for(&format!("date:{date}"), window, cx);
                return;
            }
            None => {}
        }
        self.begin_edit(target, raw_ix, false, cx);
        window.focus(&self.focus, cx);
        window.request_virtual_keyboard();
        window.notify_text_input_changed(&self.focus);
        let touch = platform::host(cx).capabilities().supports_touch_ui;
        let text = self.edit_text(cx);
        let sel = match ev.click_count {
            2 => word_range(&text, raw_ix),
            3.. => 0..text.len(),
            _ => raw_ix..raw_ix,
        };
        if let Some(edit) = self.edit.as_mut() {
            edit.sel = sel;
            edit.selecting_with_mouse = !touch;
        }
    }

    fn editor_mouse(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        div()
            .id("editor-text")
            .w_full()
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    window.request_virtual_keyboard();
                    if let Some(ix) = this.index_for_point(ev.position, cx) {
                        let touch = platform::host(cx).capabilities().supports_touch_ui;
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
                            e.selecting_with_mouse = !touch;
                        }
                        this.inline = None;
                        window.notify_text_selection_changed(&this.focus);
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.popover.close();
                    if let Some(Target::Text(id) | Target::Note(id)) = this.edit_target() {
                        let sel = this.edit.as_ref().map(|e| e.sel.clone()).unwrap_or(0..0);
                        if sel.is_empty() {
                            this.open_bullet_menu(id, ev.position, cx);
                        } else {
                            cx.emit(PageEvent::OpenFormatMenu { anchor: ev.position, node: id, sel });
                        }
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                let Some(ix) = this.index_for_point(ev.position, cx) else { return };
                let Some(e) = this.edit.as_mut() else { return };
                if !e.selecting_with_mouse {
                    return;
                }
                let anchor = if e.reversed { e.sel.end } else { e.sel.start };
                e.reversed = ix < anchor;
                e.sel = anchor.min(ix)..anchor.max(ix);
                cx.notify();
            }))
    }

    pub fn editor_element(
        &self,
        text: String,
        runs: Vec<TextRun>,
        caret_color: Hsla,
        sel_color: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(edit) = self.edit.as_ref() else { return div().into_any_element() };
        let (shown, runs) = if text.is_empty() {
            let mut run = runs.first().cloned().unwrap_or_else(|| TextRun {
                len: 0,
                font: gpui::font(cx.theme().fonts.content),
                color: caret_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            });
            run.len = " ".len();
            (" ".to_string(), vec![run])
        } else {
            (text.clone(), runs)
        };
        let styled = StyledText::new(shown).with_runs(runs);
        let layout = styled.layout().clone();
        let map = self.edit_map(cx);
        let sel = map.to_display(edit.sel.start)..map.to_display(edit.sel.end);
        let caret = map.to_display(edit.caret());
        let marked = edit.marked.as_ref().map(|m| map.to_display(m.start)..map.to_display(m.end));
        let text_len = text.len();
        let entity = cx.entity();
        let focus = self.focus.clone();
        div()
            .relative()
            .w_full()
            .child(styled)
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        let lh = layout.line_height();
                        let pos = |ix: usize| layout.position_for_index(ix.min(text_len));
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
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
                        entity.update(cx, |this, _| {
                            if let Some(e) = this.edit.as_mut() {
                                e.layout = Some(layout);
                                e.bounds = Some(bounds);
                            }
                        });
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element()
    }

    pub fn index_for_point(&self, p: Point<Pixels>, cx: &App) -> Option<usize> {
        let layout = self.edit.as_ref()?.layout.as_ref()?;
        let ix = match caret_index_for_position(layout, p) {
            Ok(i) | Err(i) => i,
        };
        let text = self.edit_text(cx);
        Some(self.edit_map(cx).to_raw(ix).min(text.len()))
    }

    pub fn link_at_point(&self, p: Point<Pixels>, cx: &App) -> Option<Range<usize>> {
        let layout = self.edit.as_ref()?.layout.as_ref()?;
        let ix = match layout.index_for_position(p) {
            Ok(i) => i,
            Err(_) => return None,
        };
        let map = self.edit_map(cx);
        map.atom_at_display(ix).or_else(|| map.atom_at_display(ix + 1))
    }

    fn char_index_for_point(&self, p: Point<Pixels>, cx: &App) -> Option<usize> {
        let layout = self.edit.as_ref()?.layout.as_ref()?;
        let ix = match layout.index_for_position(p) {
            Ok(i) | Err(i) => i,
        };
        let text = self.edit_text(cx);
        Some(self.edit_map(cx).to_raw(ix).min(text.len()))
    }

    fn range_to_utf16(&self, r: &Range<usize>, cx: &App) -> Range<usize> {
        let t = self.edit_text(cx);
        to_utf16(&t, r.start)..to_utf16(&t, r.end)
    }

    fn range_from_utf16(&self, r: &Range<usize>, cx: &App) -> Range<usize> {
        let t = self.edit_text(cx);
        from_utf16(&t, r.start)..from_utf16(&t, r.end)
    }

    /// Keeps the text input session while the edited row is scrolled out of the virtual list.
    /// Without it iOS drops the keyboard, the viewport grows, the row is painted again and the
    /// keyboard returns, endlessly. Must be painted before the list: the row's handler wins.
    pub(super) fn render_input_keepalive(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let editing = self.edit.is_some();
        let entity = cx.entity();
        let focus = self.focus.clone();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                if editing {
                    window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                }
            },
        )
        .absolute()
        .size_full()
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
        self.paste_clipboard_item(&item, cx);
    }

    fn replace_text_in_range(&mut self, range_utf16: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if range_utf16.is_none() && matches!(text, "\n" | "\r") && self.edit.as_ref().is_some_and(|e| e.marked.is_none()) {
            self.newline(window, cx);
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
        let range = self.range_from_utf16(&range_utf16, cx);
        let map = self.edit_map(cx);
        let layout = self.edit.as_ref()?.layout.as_ref()?;
        let lh = layout.line_height();
        let start = layout.position_for_index(map.to_display(range.start)).unwrap_or(element_bounds.origin);
        let end = layout.position_for_index(map.to_display(range.end)).unwrap_or(start);
        let right = if (end.y - start.y).abs() < px(1.) { end.x } else { start.x + px(1.) };
        Some(Bounds::from_corners(start, point(right.max(start.x + px(1.)), start.y + lh)))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let ix = self.char_index_for_point(p, cx)?;
        Some(to_utf16(&self.edit_text(cx), ix))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        let Some(layout) = self.edit.as_ref().and_then(|e| e.layout.as_ref()) else {
            return Vec::new();
        };
        let range = self.range_from_utf16(&range_utf16, cx);
        let map = self.edit_map(cx);
        let disp = map.to_display(range.start)..map.to_display(range.end);
        selection_bounds_in_layout(layout, disp, element_bounds)
    }

    fn set_selected_text_range(&mut self, range_utf16: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.is_none() {
            return;
        }
        let range = self.range_from_utf16(&range_utf16, cx);
        let map = self.edit_map(cx);
        let start = map.snap(range.start, false);
        let end = map.snap(range.end, true);
        if let Some(e) = self.edit.as_mut() {
            e.sel = start.min(end)..start.max(end);
            e.reversed = false;
            e.marked = None;
        }
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        self.edit.as_ref()?;
        let t = self.edit_text(cx);
        Some(to_utf16(&t, t.len()))
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.edit.is_some()
    }

    fn text_input_configuration(&mut self, _: &mut Window, _: &mut Context<Self>) -> gpui::TextInputConfiguration {
        gpui::TextInputConfiguration {
            autocapitalize: gpui::Autocapitalize::Sentences,
            autocorrect: true,
            suggestions: true,
            input_action: gpui::TextInputAction::Enter,
        }
    }
}

fn link_target(clicks: &[(Range<usize>, Click)], d: usize) -> Option<NodeId> {
    clicks.iter().find_map(|(r, c)| match c {
        Click::Node(n) if r.contains(&d) => Some(*n),
        _ => None,
    })
}

fn word_range(text: &str, ix: usize) -> Range<usize> {
    use unicode_segmentation::UnicodeSegmentation;
    for (i, w) in text.split_word_bound_indices() {
        if ix >= i && ix <= i + w.len() && !w.trim().is_empty() {
            return i..i + w.len();
        }
    }
    ix..ix
}
