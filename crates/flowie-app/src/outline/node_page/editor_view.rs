//! Node text/note editor rendering, IME `EntityInputHandler`, caret painting, and mouse selection.

use std::ops::Range;

use flowie_core::{markup, BlockKind, NodeId, SearchRole};
use flowie_doc::utf16::{from_utf16, to_utf16};
use gpui::{
    div, point, prelude::*, px, AnyElement, App, Bounds, ClipboardItem, Context, EntityInputHandler, FontWeight, Hsla, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, TextRun, UTF16Selection, Window,
};

use crate::page::{note_metrics, row_metrics_with, FormatMenuAllowsFormatting, PageEvent};
use flowie_ui::components::outline::{
    outline_editor_frame, outline_editor_placeholder, outline_empty_display_row, outline_plain_editor, outline_row_ink,
    OutlinePlainEditorProps,
};
use flowie_ui::i18n::t;
use flowie_ui::platform;
use flowie_ui::text::display::{render_rich_pieces_with, MathDisplayLayout, RichDisplayOptions, RichMathClick};
use flowie_ui::text::editor::{caret_index_for_position, EditLayout, PilledText, PILL_OUTER_GAP};
use flowie_ui::text::rich::{self, Click, EditMap, Piece, PillSpan, Style};
use flowie_ui::text::segmented::SegmentedText;
use flowie_ui::ui::anim::{Channel, PRESET};
use flowie_ui::ui::theme::ActiveTheme;

use super::popover::PopoverKind;
use super::{NodePage, Target};

impl NodePage {
    pub fn render_text(&mut self, id: NodeId, note: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let target = if note { Target::Note(id) } else { Target::Text(id) };
        self.render_node_text_with_role(id, target, SearchRole::None, false, window, cx)
    }

    pub fn render_node_text(&mut self, id: NodeId, target: Target, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.render_node_text_with_role(id, target, SearchRole::None, false, window, cx)
    }

    pub(super) fn render_node_text_with_role(
        &mut self,
        id: NodeId,
        target: Target,
        role: SearchRole,
        selected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let note = matches!(target, Target::Note(_));
        let (spacing, math_align) = {
            let cfg = self.config.read(cx).config();
            (cfg.line_spacing, cfg.math_align)
        };
        let editing_sel = self.edit.as_ref().filter(|e| e.target == target).map(|e| e.sel.clone());
        let preedit_text = self.edit.as_ref().filter(|e| e.target == target).and_then(|e| e.preedit.as_ref().map(|p| p.text.clone()));
        let (revision, kind, raw, completed) = {
            let s = self.session.read(cx);
            let node = s.ws.tree.content(id);
            let kind = node.kind;
            let raw = match preedit_text {
                Some(text) => text,
                None if note => node.note.clone(),
                None => node.text.clone(),
            };
            (s.ws.tree.revision(), kind, raw, node.completed)
        };
        let is_title = !note && id == self.model.zoom;
        let is_image_caption = !note && !is_title && kind == BlockKind::Image;
        let is_journal_date_title = is_title && is_standalone_iso_date(&raw);
        let mut font = window.text_style().font();
        let heading =
            (is_title && kind != BlockKind::Code) || (!note && !is_title && matches!(kind, BlockKind::H1 | BlockKind::H2 | BlockKind::H3));
        if is_title && kind == BlockKind::Code {
            font.family = theme.fonts.mono.into();
        } else if heading {
            font.weight = FontWeight::BOLD;
            font = theme.heading_font(font);
        } else {
            font.family = theme.fonts.content.into();
        }
        let ancestor = !note && !is_title && role == SearchRole::Ancestor;
        let (font_size, line_h) = if note || is_image_caption {
            note_metrics(spacing, &theme.content)
        } else if is_title {
            let fs = if kind == BlockKind::Code { (theme.content.title.size * 0.82).round() } else { theme.content.title.size };
            (fs, theme.content.title.line_height)
        } else {
            let (fs, lh, _) = row_metrics_with(kind, spacing, &theme.content);
            (fs, lh)
        };
        let editing_focused_note = note && editing_sel.is_some() && self.focus.is_focused(window);
        let is_secondary = note || ancestor || is_image_caption || (kind == BlockKind::Quote && !completed && !is_journal_date_title);
        let color = outline_row_ink(
            &theme,
            completed,
            self.anims.t(id, Channel::Complete).map(|t| PRESET.curve.sample(t)),
            is_secondary,
            selected,
            editing_focused_note,
        );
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
        let capture_placeholder = || outline_editor_placeholder(&theme, t!("quick_capture.placeholder").into());

        if editing_sel.is_some() {
            let display_sel = self.edit.as_ref().filter(|e| e.target == target).map(super::Edit::display_sel).unwrap_or_default();
            let panel_open_here = self
                .capsule_panel
                .as_ref()
                .is_some_and(|p| p.capsule.target == target && !matches!(p.capsule.kind, super::capsule::CapsuleKind::Image { .. }))
                || self.math_bar.as_ref().is_some_and(|b| b.capsule.target == target);
            let live_math = self.live_math_preview(cx).filter(|_| self.math_bar.as_ref().is_some_and(|b| b.capsule.target == target));
            let folded_sel = (raw.len() + 1)..(raw.len() + 1);
            let build_sel = if panel_open_here { &folded_sel } else { &display_sel };
            let rich::EditView { mut pieces, map, .. } = rich::build_edit_with_math(&raw, build_sel, &style, live_math.as_ref());
            if is_journal_date_title {
                strip_journal_title_date_pill(&mut pieces, color, terms.is_empty(), theme.colors.search_hit);
            }
            if let Some(e) = self.edit.as_mut() {
                let preedit_rev = e.preedit.as_ref().map_or(0, |p| p.rev);
                e.cached_map = (!panel_open_here).then(|| (revision, preedit_rev, display_sel, code, map.clone()));
            }
            let has_folded_math = pieces.iter().any(|p| matches!(p, Piece::Math { .. }));
            let has_pills = pieces.iter().any(|p| matches!(p, Piece::Text { pills, .. } if !pills.is_empty()));
            let editor = if !has_folded_math && !has_pills {
                let (text, runs, pills) = match pieces.pop() {
                    Some(Piece::Text { text, runs, pills, .. }) => (text, runs, pills),
                    _ => (String::new(), Vec::new(), Vec::new()),
                };
                self.editor_element(revision, text, runs, pills, map, raw.len(), theme.colors.caret, theme.colors.selection, cx)
            } else {
                let line_h_px = window.pixel_snap(px(line_h));
                let focused = self.focus.is_focused(window);
                self.segmented_editor_element(
                    revision,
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
            return outline_editor_frame(
                self.editor_mouse(cx)
                    .relative()
                    .when(show_capture_placeholder, |d| d.child(capture_placeholder()))
                    .child(editor)
                    .into_any_element(),
                None,
            )
            .into_any_element();
        }

        // Clicks map through the same folded view the editor opens with, so a
        // point lands where it would on an already-edited row.
        let (mut pieces, folded) = rich::build_display(&raw, &style);
        if is_journal_date_title {
            strip_journal_title_date_pill(&mut pieces, color, terms.is_empty(), theme.colors.search_hit);
        }
        let has_math = pieces.iter().any(|p| matches!(p, Piece::Math { .. }));
        let has_pills = pieces.iter().any(|p| matches!(p, Piece::Text { pills, .. } if !pills.is_empty()));
        let raw_len = raw.len();

        let reading_mode = self.reading_mode;
        if !has_math && !has_pills {
            let Some(Piece::Text { text, runs, map, clicks, pills }) = pieces.into_iter().next() else {
                let placeholder = show_capture_placeholder.then(|| capture_placeholder().into_any_element());
                return outline_empty_display_row(if note { 0. } else { line_h }, reading_mode, placeholder)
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
                        let raw_hit = if inside { rich::glyph_to_raw(&map, d) } else { None };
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
                            let Some(raw_hit) = rich::glyph_to_raw(&right_map, d) else { return };
                            if this.try_open_capsule_panel_at_raw(target, raw_hit, ev.position, window, cx) {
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
        let page = cx.entity();
        let children = render_rich_pieces_with(
            pieces,
            &RichDisplayOptions {
                font: &style.font,
                font_size,
                line_h,
                color,
                pill_radius: theme.radius.sm,
                math_layout: MathDisplayLayout::BaselineAligned { align: math_align },
            },
            window,
            |tok| {
                let start = tok.start;
                let layout = tok.layout;
                let map = tok.map;
                let clicks = tok.clicks;
                let leading_icon_pad = tok.leading_icon_pad;
                let trailing_pill_pad = tok.trailing_pill_pad;
                let last_glyph_offset = tok.last_glyph_offset;
                let caret_layout = layout.clone();
                let hit_disp = move |pos: Point<Pixels>| -> (usize, bool) {
                    let b = layout.bounds();
                    if pos.y >= b.top() && pos.y <= b.bottom() {
                        if leading_icon_pad > px(0.) && pos.x >= b.left() - leading_icon_pad + PILL_OUTER_GAP && pos.x < b.left() {
                            return (start, true);
                        }
                        if trailing_pill_pad > px(0.) && pos.x > b.right() && pos.x <= b.right() + trailing_pill_pad - PILL_OUTER_GAP {
                            return (start + last_glyph_offset, true);
                        }
                    }
                    match layout.index_for_position(pos) {
                        Ok(i) => (start + i, true),
                        Err(i) => (start + i, false),
                    }
                };
                let folded = folded.clone();
                let hit_move = hit_disp.clone();
                let hit_left = hit_disp.clone();
                let hit_right = hit_disp;
                let right_map = map.clone();
                let hover_clicks = clicks.clone();
                let page_move = page.clone();
                let page_hover = page.clone();
                let page_left = page.clone();
                let page_right = page.clone();
                div()
                    .id((if note { "note-token" } else { "row-token" }, id.as_usize() ^ start))
                    .pb(tok.extra_depth)
                    .on_mouse_move(move |ev: &MouseMoveEvent, _, app| {
                        let (d, inside) = hit_move(ev.position);
                        let link = if inside { link_target(&hover_clicks, d) } else { None };
                        page_move.update(app, |this, cx| {
                            this.popover_hover_at(link.map(PopoverKind::Link), ev.position, cx);
                        });
                    })
                    .on_hover(move |hovered: &bool, window, app| {
                        if !*hovered {
                            let pos = window.mouse_position();
                            page_hover.update(app, |this, cx| {
                                this.popover_hover_at(None, pos, cx);
                            });
                        }
                    })
                    .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, app| {
                        let (d, inside) = hit_left(ev.position);
                        let click = inside.then(|| clicks.iter().find(|(r, _)| r.contains(&d)).map(|(_, c)| c.clone())).flatten();
                        let raw_hit = if inside { rich::glyph_to_raw(&map, d) } else { None };
                        let caret = start
                            + match caret_index_for_position(&caret_layout, ev.position) {
                                Ok(i) | Err(i) => i,
                            };
                        let raw_ix = folded.snap_nearest(rich::display_to_raw(&map, caret).min(raw_len));
                        page_left.update(app, |this, cx| {
                            this.press_text(id, target, raw_ix, raw_hit, click, ev, window, cx);
                        });
                    })
                    .on_mouse_down(MouseButton::Right, move |ev: &MouseDownEvent, window, app| {
                        let (d, inside) = hit_right(ev.position);
                        if inside {
                            let Some(raw_hit) = rich::glyph_to_raw(&right_map, d) else { return };
                            let opened = page_right
                                .update(app, |this, cx| this.try_open_capsule_panel_at_raw(target, raw_hit, ev.position, window, cx));
                            if opened {
                                app.stop_propagation();
                            }
                        }
                    })
                    .child(tok.element)
                    .into_any_element()
            },
            |math| {
                self.render_math_warning_badge(
                    (if note { "note-math-warn" } else { "row-math-warn" }, id.as_usize() ^ math.raw_range.start),
                    Some(id),
                    math.source.clone(),
                    math.display,
                    math.diagnostics.clone(),
                    math.hard_error.clone(),
                    true,
                    cx,
                )
            },
            |math| {
                let page = page.clone();
                let math_start = math.raw_range.start;
                Some(RichMathClick {
                    id: (if note { "note-math" } else { "row-math" }, id.as_usize() ^ math_start).into(),
                    on_click: Box::new(move |raw_ix, ev, window, app| {
                        page.update(app, |this, cx| {
                            if ev.button == MouseButton::Right {
                                if !this.try_dismiss_capsule_panel(window, cx) {
                                    cx.stop_propagation();
                                    return;
                                }
                                if let Some(cap) = this
                                    .capsule_for_raw(target, math_start, cx)
                                    .filter(|c| matches!(c.kind, super::capsule::CapsuleKind::Math { .. }))
                                {
                                    this.open_math_context_menu(cap, ev.position, false, cx);
                                    cx.stop_propagation();
                                }
                                return;
                            }
                            this.press_text(id, target, raw_ix.min(raw_len), Some(math_start), None, ev, window, cx);
                        });
                    }),
                })
            },
        );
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
        if !self.try_dismiss_capsule_panel(window, cx) {
            return;
        }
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
            Some(Click::Node(id)) if !self.compact_capture => {
                if let Ok(n) = id.parse::<NodeId>() {
                    self.open_internal_link(n, window, cx);
                }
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
        if ev.click_count == 1 {
            if let Some(cap) = raw_hit
                .and_then(|hit| self.capsule_for_raw(target, hit, cx))
                .filter(|c| matches!(c.kind, super::capsule::CapsuleKind::Math { .. }))
            {
                self.open_math_bar(cap, window, cx);
                return;
            }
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
            edit.mouse_dragged = false;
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
                    if !this.try_dismiss_capsule_panel(window, cx) {
                        cx.stop_propagation();
                        return;
                    }
                    let cap = this.capsule_at_edit_point(ev.position, cx);
                    if let Some(cap) = cap.filter(|_| !ev.modifiers.shift) {
                        if ev.modifiers.alt {
                            this.commit_composition(cx);
                            this.popover_hover_at(None, ev.position, cx);
                            this.capsule_panel = None;
                            if ev.click_count >= 2 {
                                this.open_capsule_panel(cap, ev.position, window, cx);
                            } else if let Some(e) = this.edit.as_mut() {
                                let atomic = matches!(
                                    cap.kind,
                                    super::capsule::CapsuleKind::InternalLink { .. } | super::capsule::CapsuleKind::Math { .. }
                                );
                                e.sel = cap.raw_range.clone();
                                e.reversed = false;
                                e.marked = None;
                                e.selecting_with_mouse = true;
                                e.mouse_dragged = false;
                                e.mouse_anchor = Some(cap.raw_range.start);
                                e.selected_atom_on_press = atomic.then_some(cap.raw_range);
                            }
                            this.close_inline();
                            this.reveal_input_caret = true;
                            cx.stop_propagation();
                            cx.notify();
                            return;
                        }
                        // Clicking any rendered capsule while editing opens its inline popover or bottom math bar.
                        this.commit_composition(cx);
                        this.popover_hover_at(None, ev.position, cx);
                        if matches!(cap.kind, super::capsule::CapsuleKind::Math { .. }) {
                            this.open_math_bar(cap, window, cx);
                        } else {
                            this.open_capsule_panel(cap, ev.position, window, cx);
                        }
                        cx.stop_propagation();
                        return;
                    }
                    if let Some(ix) = this.index_for_point(ev.position, cx) {
                        this.commit_composition(cx);
                        let text = this.edit_text(cx);
                        let ix = text.floor_char_boundary(ix.min(text.len()));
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
                            e.mouse_dragged = false;
                            e.mouse_anchor = Some(ix);
                            e.selected_atom_on_press = None;
                        }
                        this.capsule_panel = None;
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
                    if let Some(cap) =
                        this.capsule_at_edit_point(ev.position, cx).filter(|c| matches!(c.kind, super::capsule::CapsuleKind::Math { .. }))
                    {
                        let same_bar =
                            this.math_bar.as_ref().is_some_and(|b| b.capsule.target == cap.target && b.capsule.raw_range == cap.raw_range);
                        if same_bar || this.try_dismiss_capsule_panel(window, cx) {
                            this.open_math_context_menu(cap, ev.position, same_bar, cx);
                        }
                        return;
                    }
                    if !this.try_dismiss_capsule_panel(window, cx) {
                        return;
                    }
                    if let Some(cap) = this.capsule_at_edit_point(ev.position, cx) {
                        let allow_panel = this.edit.as_ref().is_none_or(|e| e.sel.is_empty() || e.sel == cap.raw_range);
                        if allow_panel {
                            this.commit_composition(cx);
                            if let Some(e) = this.edit.as_mut() {
                                e.sel = cap.raw_range.clone();
                                e.reversed = false;
                                e.marked = None;
                            }
                            this.open_capsule_panel(cap, ev.position, window, cx);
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
                    let hover_id = if this.inline.is_none() && this.capsule_panel.is_none() && this.math_bar.is_none() {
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
                    if !e.sel.is_empty() {
                        e.mouse_dragged = true;
                    }
                }
                cx.notify();
            }))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn editor_element(
        &self,
        revision: u64,
        text: String,
        runs: Vec<TextRun>,
        pills: Vec<PillSpan>,
        map: EditMap,
        raw_len: usize,
        caret_color: Hsla,
        sel_color: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(edit) = self.edit.as_ref() else { return div().into_any_element() };
        let theme = cx.theme();
        let text_len = text.len();
        let (shown, runs, pills) = if text.is_empty() {
            let mut run = runs.first().cloned().unwrap_or_else(|| TextRun {
                len: 0,
                font: gpui::font(theme.fonts.content),
                color: caret_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            });
            run.len = " ".len();
            (" ".to_string(), vec![run], Vec::new())
        } else {
            (text, runs, pills)
        };
        let styled = PilledText::new(shown, runs, pills, theme.radius.sm);
        let layout = styled.layout().clone();
        let panel_open_here = self
            .capsule_panel
            .as_ref()
            .is_some_and(|p| p.capsule.target == edit.target && !matches!(p.capsule.kind, super::capsule::CapsuleKind::Image { .. }))
            || self.math_bar.as_ref().is_some_and(|b| b.capsule.target == edit.target);
        let sel = if panel_open_here { 0..0 } else { map.to_display(edit.sel.start)..map.to_display(edit.sel.end) };
        let caret = map.to_display(edit.caret());
        let marked = edit.marked.as_ref().map(|m| map.to_display(m.start)..map.to_display(m.end));
        let typewriter = self.config.read(cx).config().typewriter_mode;
        let reveal_caret = self.reveal_input_caret && !typewriter;
        let entity = cx.entity();
        let layout_map = map.clone();
        outline_plain_editor(
            OutlinePlainEditorProps {
                content: styled.into_any_element(),
                layout,
                text_len,
                sel,
                caret,
                marked,
                caret_color,
                sel_color,
                focus: self.focus.clone(),
                reveal_caret,
            },
            move |layout, bounds, caret_center_y, window, cx| {
                let (reveal, refresh_toolbar) = entity.update(cx, |this, _| {
                    let reveal = std::mem::take(&mut this.reveal_input_caret);
                    let mut refresh_toolbar = false;
                    if let Some(e) = this.edit.as_mut() {
                        let changed = e.layout_rev != Some(revision) || e.bounds != Some(bounds);
                        e.layout = Some(EditLayout::Plain { layout, bounds });
                        e.layout_map = Some(layout_map);
                        e.layout_raw_len = raw_len;
                        e.layout_rev = Some(revision);
                        e.bounds = Some(bounds);
                        refresh_toolbar = changed
                            && !e.sel.is_empty()
                            && !e.selecting_with_mouse
                            && !this.selection_toolbar.is_dismissed(e.target, &e.sel);
                    }
                    (reveal, refresh_toolbar)
                });
                if refresh_toolbar {
                    let target = entity.clone();
                    window.defer(cx, move |_, cx| {
                        target.update(cx, |_, cx| cx.notify());
                    });
                }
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
    }

    #[allow(clippy::too_many_arguments)]
    fn segmented_editor_element(
        &self,
        revision: u64,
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
        let panel_open_here = self
            .capsule_panel
            .as_ref()
            .is_some_and(|p| p.capsule.target == edit.target && !matches!(p.capsule.kind, super::capsule::CapsuleKind::Image { .. }))
            || self.math_bar.as_ref().is_some_and(|b| b.capsule.target == edit.target);
        let sel_raw = if panel_open_here { 0..0 } else { edit.sel.clone() };
        let marked_raw = edit.marked.clone();
        let caret_raw = edit.caret();
        let entity = cx.entity();
        let typewriter = self.config.read(cx).config().typewriter_mode;
        let autoscroll = self.reveal_input_caret && !typewriter;
        let radius = cx.theme().radius.sm;
        let show_caret = sel_raw.is_empty() && focused;
        let map_for_paint = map.clone();
        let layout_map = map.clone();
        let active_math = self.active_math_ring(cx);
        let mut el = SegmentedText::new(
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
                let (reveal, refresh_toolbar) = entity.update(cx, |this, _| {
                    let reveal = std::mem::take(&mut this.reveal_input_caret);
                    let mut refresh_toolbar = false;
                    if let Some(e) = this.edit.as_mut() {
                        let changed = e.layout_rev != Some(revision) || e.bounds != Some(bounds);
                        e.layout = Some(EditLayout::Segmented(seg));
                        e.layout_map = Some(layout_map);
                        e.layout_raw_len = raw_len;
                        e.layout_rev = Some(revision);
                        e.bounds = Some(bounds);
                        refresh_toolbar = changed
                            && !e.sel.is_empty()
                            && !e.selecting_with_mouse
                            && !this.selection_toolbar.is_dismissed(e.target, &e.sel);
                    }
                    (reveal, refresh_toolbar)
                });
                if refresh_toolbar {
                    let target = entity.clone();
                    window.defer(cx, move |_, cx| {
                        target.update(cx, |_, cx| cx.notify());
                    });
                }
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
        );
        if let Some((range, border, bg)) = active_math {
            el = el.with_active_math(range, border, bg);
        }
        el.into_any_element()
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
        let e = self.edit.as_ref()?;
        let layout = e.layout.as_ref()?;
        if let Some(map) = e.layout_map.as_ref() {
            return Some(layout.index_for_point(p, false, map, e.layout_raw_len));
        }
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
        let range = range.start..range.end.max(range.start);
        actual_range.replace(self.range_to_utf16(&range, cx));
        Some(self.edit_text(cx)[range].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, cx: &mut Context<Self>) -> Option<UTF16Selection> {
        let e = self.edit.as_ref()?;
        let sel = e.sel.clone();
        let reversed = e.reversed;
        Some(UTF16Selection { range: self.range_to_utf16(&sel, cx), reversed })
    }

    fn set_selected_text_range(&mut self, range_utf16: Range<usize>, _: &mut Window, cx: &mut Context<Self>) {
        // System selection gestures move the browser's input mirror without a
        // key or mouse event. GPUI has already mapped this range to the document.
        if self.reading_mode || self.edit.is_none() || self.math_bar.is_some() || self.is_composing() {
            return;
        }
        let range = self.range_from_utf16(&range_utf16, cx);
        let map = self.ensure_edit_map(cx);
        let selection = if range.is_empty() {
            let caret = map.snap_nearest(range.start);
            caret..caret
        } else {
            // A text-system selection must not split a link, formula or hidden syntax.
            map.snap(range.start, false)..map.snap(range.end, true)
        };
        let Some(edit) = self.edit.as_mut() else { return };
        if edit.sel != selection {
            edit.sel = selection;
            edit.reversed = false;
            self.close_inline();
            self.reveal_input_caret = true;
            cx.notify();
        }
    }

    fn marked_text_range(&self, _: &mut Window, cx: &mut Context<Self>) -> Option<Range<usize>> {
        let m = self.edit.as_ref()?.marked.clone()?;
        Some(self.range_to_utf16(&m, cx))
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        !self.reading_mode && self.edit.is_some()
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition(cx);
    }

    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading_mode {
            return;
        }
        self.cancel_composition(Some(window), cx);
        self.paste_clipboard_item(&item, cx);
    }

    fn replace_text_in_range(&mut self, range_utf16: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading_mode {
            return;
        }
        if self.math_bar.is_some() {
            self.forward_text_to_math_bar(text, window, cx);
            return;
        }
        let Some(e) = self.edit.as_ref() else { return };
        let range =
            range_utf16.as_ref().map(|r| self.range_from_utf16(r, cx)).or_else(|| e.marked.clone()).unwrap_or_else(|| e.sel.clone());
        if text == "$" && self.should_trigger_math_bar_on_dollar(range_utf16.as_ref(), &range, cx) {
            self.open_new_math_bar(false, range.start..range.start, String::new(), true, window, cx);
            return;
        }
        self.replace_edit_text(range, text, false, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.reading_mode {
            return;
        }
        if self.math_bar.is_some() {
            self.forward_mark_to_math_bar(new_text, new_selected_range_utf16, window, cx);
            return;
        }
        let Some((target, has_composition, marked, sel)) =
            self.edit.as_ref().map(|e| (e.target, e.marked.is_some() || e.preedit.is_some(), e.marked.clone(), e.sel.clone()))
        else {
            return;
        };
        let old = self.edit_text(cx);
        let explicit_range = range_utf16.as_ref().map(|r| {
            let r = self.range_from_utf16(r, cx);
            let s = old.floor_char_boundary(r.start.min(old.len()));
            let e = old.floor_char_boundary(r.end.min(old.len())).max(s);
            s..e
        });
        let range = explicit_range.clone().or(marked.clone()).unwrap_or(sel);
        let range_start = old.floor_char_boundary(range.start.min(old.len()));
        let range_end = old.floor_char_boundary(range.end.min(old.len())).max(range_start);
        let range = range_start..range_end;
        let clean_new = self.sanitize_edit_input(target, &old, &range, new_text, false, cx);
        if clean_new.is_empty() {
            // An empty setMarkedText with no active composition must preserve any existing
            // selection and caret rather than deleting selected text or jumping to offset 0.
            if !has_composition && (range_utf16.is_none() || range.is_empty()) {
                return;
            }
            // If composing and the caller sent an explicit empty range while marked text
            // exists elsewhere, cancel composition rather than committing leftover pinyin.
            if has_composition && explicit_range.as_ref().is_some_and(|r| marked.as_ref() != Some(r) && r.is_empty()) {
                self.cancel_composition(Some(window), cx);
                return;
            }
        }
        self.replace_edit_text(range, &clean_new, true, cx);
        if let Some(sel) = new_selected_range_utf16 {
            if !clean_new.is_empty() {
                let text = self.edit_text(cx);
                let base = self.edit.as_ref().and_then(|e| e.marked.as_ref().map(|m| m.start)).unwrap_or(range_start);
                let start = text.floor_char_boundary((base + from_utf16(&clean_new, sel.start)).min(text.len()));
                let end = text.floor_char_boundary((base + from_utf16(&clean_new, sel.end)).min(text.len())).max(start);
                if let Some(e) = self.edit.as_mut() {
                    e.sel = start..end;
                    e.reversed = false;
                    e.cached_map = None;
                }
            }
        }
        if clean_new.is_empty() {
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
        let (layout, layout_map, layout_raw_len) = {
            let e = self.edit.as_ref()?;
            (e.layout.clone()?, e.layout_map.clone(), e.layout_raw_len)
        };
        let range = self.range_from_utf16(&range_utf16, cx);
        let map = match layout_map {
            Some(m) => std::borrow::Cow::Owned(m),
            None => std::borrow::Cow::Borrowed(self.ensure_edit_map(cx)),
        };
        let pos_for = |raw_ix: usize| -> Option<(Point<Pixels>, Pixels)> {
            match &layout {
                EditLayout::Plain { layout: tl, .. } => {
                    if layout_raw_len == 0 {
                        return tl.position_for_index(0).map(|p| (p, tl.line_height()));
                    }
                    let disp = map.to_display(raw_ix.min(layout_raw_len)).min(tl.len());
                    let disp = tl.text().floor_char_boundary(disp);
                    tl.position_for_index(disp).map(|p| (p, tl.line_height()))
                }
                EditLayout::Segmented(seg) => seg.position_for_raw(raw_ix.min(layout_raw_len), &map),
            }
        };
        let (start, lh) = pos_for(range.start).unwrap_or((element_bounds.origin, layout.base_line_height()));
        let end = pos_for(range.end).map_or(start, |(p, _)| p);
        let right = if (end.y - start.y).abs() < px(1.) { end.x } else { start.x + px(1.) };
        Some(Bounds::from_corners(start, point(right.max(start.x + px(1.)), start.y + lh)))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        self.edit.as_ref()?.layout.as_ref()?;
        let ix = self.char_index_for_point(p, cx)?;
        Some(to_utf16(&self.edit_text(cx), ix))
    }
}

fn link_target(clicks: &[(Range<usize>, Click)], d: usize) -> Option<NodeId> {
    clicks.iter().find_map(|(r, c)| match c {
        Click::Node(id) if r.contains(&d) => id.parse::<NodeId>().ok(),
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
                for p in pills.iter_mut() {
                    p.icon = None;
                }
            }
            clicks.retain(|(_, c)| !matches!(c, Click::Date(_)));
            for run in runs {
                run.color = color;
                run.underline = None;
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
