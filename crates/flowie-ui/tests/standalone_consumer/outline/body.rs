use std::collections::HashSet;
use std::ops::Range;

use gpui::{
    div, point, prelude::*, px, AnyElement, Bounds, Context, ElementInputHandler, EntityInputHandler, FocusHandle, FontWeight, MouseButton,
    MouseDownEvent, Pixels, Point, Render, ScrollHandle, TestAppContext, TextRun, UTF16Selection, Window,
};

use flowie_ui::components::outline::{
    disclosure_gap, fold_chevron_geometry, note_metrics, outline_checkbox_glyph, outline_disclosure, outline_dot, outline_editor_frame,
    outline_editor_placeholder, outline_empty_display_row, outline_marker, outline_marker_width, outline_note_slot, outline_plain_editor,
    outline_row, outline_row_content, outline_row_ink, OutlineContentStyle, OutlineDisclosureProps, OutlineDotStyle, OutlineGrid,
    OutlineMarkerProps, OutlinePlainEditorProps, OutlineRowProps, OUTLINE_MARKER_GAP,
};
use flowie_ui::config::LineSpacing;
use flowie_ui::text::editor::{caret_index_for_position, PilledText};
use flowie_ui::ui::styled::v_flex;
use flowie_ui::ui::theme::{ActiveTheme, Theme, ThemeOptions};

use crate::{click_and_draw, draw, init_default_theme, mount_view, resize_and_draw, set_window_theme, win};

#[derive(Clone, Copy, PartialEq, Eq)]
enum MemoryBodyKind {
    Heading,
    Bullet,
    Todo,
}

#[derive(Clone)]
struct MemoryBodyNode {
    id: usize,
    kind: MemoryBodyKind,
    text: String,
    note: Option<String>,
    completed: bool,
    children: Vec<MemoryBodyNode>,
}

#[derive(Clone)]
struct VisibleBodyRow {
    id: usize,
    depth: u16,
    kind: MemoryBodyKind,
    text: String,
    note: Option<String>,
    completed: bool,
    has_children: bool,
    expanded: bool,
    has_visible_child: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum RecordedBodyEvent {
    ToggleFold { id: usize, collapsed: bool },
    ToggleCheck { id: usize, completed: bool },
    StartEdit { id: usize, caret: usize },
    TextEdited { id: usize, text: String },
}

struct MemoryEditState {
    id: usize,
    sel: Range<usize>,
    marked: Option<Range<usize>>,
    painted_bounds: Option<Bounds<Pixels>>,
    painted_caret_y: Option<Pixels>,
    paint_count: usize,
}

fn utf8_from_utf16(text: &str, offset_utf16: usize) -> usize {
    let mut u16_count = 0usize;
    for (byte_ix, ch) in text.char_indices() {
        if u16_count >= offset_utf16 {
            return byte_ix;
        }
        u16_count += ch.len_utf16();
    }
    text.len()
}

fn utf8_to_utf16(text: &str, byte_offset: usize) -> usize {
    let end = text.floor_char_boundary(byte_offset.min(text.len()));
    text[..end].encode_utf16().count()
}

/// Pure in-memory outline body host exercising production `flowie_ui::components::outline`
/// row, fold chevron, checkbox marker, note, and inline plain-editor components without
/// any document store, tree crate, or platform host.
struct StandaloneOutlineConsumer {
    nodes: Vec<MemoryBodyNode>,
    collapsed: HashSet<usize>,
    selected: HashSet<usize>,
    editing: Option<MemoryEditState>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    events: Vec<RecordedBodyEvent>,
}

impl StandaloneOutlineConsumer {
    fn new(cx: &mut Context<Self>) -> Self {
        let nodes = vec![
            MemoryBodyNode {
                id: 1,
                kind: MemoryBodyKind::Heading,
                text: "架构设计纲要".to_owned(),
                note: Some("独立 UI 消费者展示模型".to_owned()),
                completed: false,
                children: vec![
                    MemoryBodyNode {
                        id: 2,
                        kind: MemoryBodyKind::Todo,
                        text: "验证勾选状态回流".to_owned(),
                        note: None,
                        completed: false,
                        children: Vec::new(),
                    },
                    MemoryBodyNode {
                        id: 3,
                        kind: MemoryBodyKind::Bullet,
                        text: "正文编辑与选区验证".to_owned(),
                        note: None,
                        completed: false,
                        children: vec![MemoryBodyNode {
                            id: 4,
                            kind: MemoryBodyKind::Bullet,
                            text: "三级嵌套子节点".to_owned(),
                            note: None,
                            completed: false,
                            children: Vec::new(),
                        }],
                    },
                ],
            },
            MemoryBodyNode {
                id: 5,
                kind: MemoryBodyKind::Todo,
                text: "顶层待办事项".to_owned(),
                note: None,
                completed: false,
                children: Vec::new(),
            },
            MemoryBodyNode { id: 6, kind: MemoryBodyKind::Bullet, text: String::new(), note: None, completed: false, children: Vec::new() },
        ];
        let mut selected = HashSet::new();
        selected.insert(4);
        Self {
            nodes,
            collapsed: HashSet::new(),
            selected,
            editing: None,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            events: Vec::new(),
        }
    }

    fn visible_rows(&self) -> Vec<VisibleBodyRow> {
        fn push(nodes: &[MemoryBodyNode], depth: u16, collapsed: &HashSet<usize>, out: &mut Vec<VisibleBodyRow>) {
            for node in nodes {
                let has_children = !node.children.is_empty();
                let expanded = has_children && !collapsed.contains(&node.id);
                out.push(VisibleBodyRow {
                    id: node.id,
                    depth,
                    kind: node.kind,
                    text: node.text.clone(),
                    note: node.note.clone(),
                    completed: node.completed,
                    has_children,
                    expanded,
                    has_visible_child: expanded,
                });
                if expanded {
                    push(&node.children, depth + 1, collapsed, out);
                }
            }
        }
        let mut rows = Vec::new();
        push(&self.nodes, 0, &self.collapsed, &mut rows);
        rows
    }

    fn find_node(&self, id: usize) -> Option<&MemoryBodyNode> {
        fn walk(nodes: &[MemoryBodyNode], id: usize) -> Option<&MemoryBodyNode> {
            for node in nodes {
                if node.id == id {
                    return Some(node);
                }
                if let Some(found) = walk(&node.children, id) {
                    return Some(found);
                }
            }
            None
        }
        walk(&self.nodes, id)
    }

    fn find_node_mut(&mut self, id: usize) -> Option<&mut MemoryBodyNode> {
        fn walk(nodes: &mut [MemoryBodyNode], id: usize) -> Option<&mut MemoryBodyNode> {
            for node in nodes {
                if node.id == id {
                    return Some(node);
                }
                if let Some(found) = walk(&mut node.children, id) {
                    return Some(found);
                }
            }
            None
        }
        walk(&mut self.nodes, id)
    }

    fn row_metrics(kind: MemoryBodyKind, theme: &Theme) -> (f32, f32, f32, f32, f32) {
        let spacing = LineSpacing::Normal;
        let metric = match kind {
            MemoryBodyKind::Heading => theme.content.h1,
            MemoryBodyKind::Bullet | MemoryBodyKind::Todo => theme.content.body,
        };
        let section_gap = if kind == MemoryBodyKind::Heading { (theme.content.h1.size * 0.45).round() } else { 0. };
        let line_h = spacing.scale_line_h(metric.line_height);
        let top_pad = metric.top_pad + section_gap;
        let bottom_pad = metric.top_pad;
        (metric.size, line_h, top_pad, bottom_pad, section_gap)
    }

    fn toggle_fold(&mut self, id: usize, cx: &mut Context<Self>) {
        let now_collapsed = if self.collapsed.remove(&id) {
            false
        } else {
            self.collapsed.insert(id);
            true
        };
        self.events.push(RecordedBodyEvent::ToggleFold { id, collapsed: now_collapsed });
        cx.notify();
    }

    fn toggle_check(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(node) = self.find_node_mut(id) {
            node.completed = !node.completed;
            let completed = node.completed;
            self.events.push(RecordedBodyEvent::ToggleCheck { id, completed });
            cx.notify();
        }
    }

    fn start_edit(&mut self, id: usize, caret: usize, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.find_node(id).map_or(0, |n| n.text.len());
        let snapped = self.find_node(id).map_or(0, |n| n.text.floor_char_boundary(caret.min(len)));
        self.selected.clear();
        self.editing =
            Some(MemoryEditState { id, sel: snapped..snapped, marked: None, painted_bounds: None, painted_caret_y: None, paint_count: 0 });
        window.focus(&self.focus, cx);
        self.events.push(RecordedBodyEvent::StartEdit { id, caret: snapped });
        cx.notify();
    }
}

impl EntityInputHandler for StandaloneOutlineConsumer {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let id = self.editing.as_ref()?.id;
        let text = &self.find_node(id)?.text;
        let start = utf8_from_utf16(text, range_utf16.start);
        let end = utf8_from_utf16(text, range_utf16.end);
        actual_range.replace(utf8_to_utf16(text, start)..utf8_to_utf16(text, end));
        Some(text[start..end].to_owned())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let edit = self.editing.as_ref()?;
        let text = &self.find_node(edit.id)?.text;
        Some(UTF16Selection { range: utf8_to_utf16(text, edit.sel.start)..utf8_to_utf16(text, edit.sel.end), reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let edit = self.editing.as_ref()?;
        let marked = edit.marked.as_ref()?;
        let text = &self.find_node(edit.id)?.text;
        Some(utf8_to_utf16(text, marked.start)..utf8_to_utf16(text, marked.end))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = self.editing.as_mut() {
            edit.marked = None;
            cx.notify();
        }
    }

    fn replace_text_in_range(&mut self, range_utf16: Option<Range<usize>>, new_text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let Some((id, sel, marked)) = self.editing.as_ref().map(|e| (e.id, e.sel.clone(), e.marked.clone())) else {
            return;
        };
        let Some(node) = self.find_node_mut(id) else {
            return;
        };
        let range = match range_utf16 {
            Some(r) => utf8_from_utf16(&node.text, r.start)..utf8_from_utf16(&node.text, r.end),
            None => marked.unwrap_or(sel),
        };
        node.text.replace_range(range.clone(), new_text);
        let caret = range.start + new_text.len();
        let updated = node.text.clone();
        if let Some(edit) = self.editing.as_mut() {
            edit.sel = caret..caret;
            edit.marked = None;
        }
        self.events.push(RecordedBodyEvent::TextEdited { id, text: updated });
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, sel, marked)) = self.editing.as_ref().map(|e| (e.id, e.sel.clone(), e.marked.clone())) else {
            return;
        };
        let Some(node) = self.find_node_mut(id) else {
            return;
        };
        let range = match range_utf16 {
            Some(r) => utf8_from_utf16(&node.text, r.start)..utf8_from_utf16(&node.text, r.end),
            None => marked.unwrap_or(sel),
        };
        node.text.replace_range(range.clone(), new_text);
        let marked_end = range.start + new_text.len();
        let updated = node.text.clone();
        if let Some(edit) = self.editing.as_mut() {
            edit.marked = (!new_text.is_empty()).then_some(range.start..marked_end);
            edit.sel = match new_selected_range_utf16 {
                Some(r) => {
                    let s = range.start + utf8_from_utf16(new_text, r.start);
                    let e = range.start + utf8_from_utf16(new_text, r.end);
                    s..e
                }
                None => marked_end..marked_end,
            };
        }
        self.events.push(RecordedBodyEvent::TextEdited { id, text: updated });
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(element_bounds)
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }
}

impl Render for StandaloneOutlineConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let col_w = f32::from(window.viewport_size().width);
        let grid = OutlineGrid::new(col_w, &theme.content);
        let (_, note_line_h) = note_metrics(LineSpacing::Normal, &theme.content);
        let rows = self.visible_rows();

        let mut list = v_flex()
            .id("consumer-outline-list")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .track_focus(&self.focus)
            .bg(theme.colors.bg)
            .font_family(theme.fonts.content)
            .text_color(theme.colors.text);

        for (ix, row) in rows.iter().enumerate() {
            let id = row.id;
            let (font_size, line_h, top_pad, bottom_pad, section_gap) = Self::row_metrics(row.kind, &theme);
            let marker_left = grid.row_left(row.depth);
            let is_selected = self.selected.contains(&id);
            let continuing_prev = is_selected && ix > 0 && self.selected.contains(&rows[ix - 1].id);
            let continuing_next = is_selected && ix + 1 < rows.len() && self.selected.contains(&rows[ix + 1].id);
            let is_editing = self.editing.as_ref().is_some_and(|e| e.id == id);

            let (chevron, gap) = if row.has_children {
                let (chevron_left, hit_width, glyph_size) = fold_chevron_geometry(marker_left, &theme.content);
                let gap = disclosure_gap(top_pad, line_h, hit_width);
                let el = outline_disclosure(
                    &theme,
                    OutlineDisclosureProps {
                        id: ("consumer-chevron", id).into(),
                        left: chevron_left,
                        top: top_pad,
                        width: hit_width,
                        height: line_h,
                        glyph_size,
                        expanded: row.expanded,
                        angle_deg: if row.expanded { 90. } else { 0. },
                        label: if row.expanded { "Collapse" } else { "Expand" },
                    },
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_fold(id, cx);
                    }),
                )
                .into_any_element();
                (Some(el), Some(gap))
            } else {
                (None, None)
            };

            let marker = if row.kind == MemoryBodyKind::Todo {
                outline_marker(
                    &theme,
                    OutlineMarkerProps {
                        id: ("consumer-checkbox", id).into(),
                        line_h,
                        top_offset: 0.,
                        align_end: false,
                        side_mirror_color: None,
                        unread: false,
                        checkbox_label: Some("Toggle task"),
                        checkbox_checked: row.completed,
                        glyph: outline_checkbox_glyph(&theme, row.completed),
                    },
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_check(id, cx);
                }))
                .into_any_element()
            } else {
                let dot_style = OutlineDotStyle {
                    size: if row.kind == MemoryBodyKind::Heading { 9. } else { 6. },
                    primary_ink: row.kind == MemoryBodyKind::Heading,
                    folded: row.has_children && !row.expanded,
                    mirror: false,
                    completed: row.completed,
                    active: is_editing,
                    hover_only: false,
                };
                outline_marker(
                    &theme,
                    OutlineMarkerProps {
                        id: ("consumer-bullet", id).into(),
                        line_h,
                        top_offset: 0.,
                        align_end: false,
                        side_mirror_color: None,
                        unread: false,
                        checkbox_label: None,
                        checkbox_checked: false,
                        glyph: outline_dot(theme, &theme.content, dot_style).into_any_element(),
                    },
                )
                .into_any_element()
            };

            let ink = outline_row_ink(&theme, row.completed, None, false, is_selected, false);
            let mut font = window.text_style().font();
            font.family = theme.fonts.content.into();
            if row.kind == MemoryBodyKind::Heading {
                font.weight = FontWeight::BOLD;
            }

            let text_el: AnyElement = if let Some(edit) = self.editing.as_ref().filter(|e| e.id == id) {
                let text_len = row.text.len();
                let shown = if row.text.is_empty() { " ".to_owned() } else { row.text.clone() };
                let run = TextRun {
                    len: shown.len(),
                    font: font.clone(),
                    color: ink,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let styled = PilledText::new(shown, vec![run], Vec::new(), theme.radius.sm);
                let layout = styled.layout().clone();
                let entity = cx.entity();
                let focus = self.focus.clone();
                let editor = outline_plain_editor(
                    OutlinePlainEditorProps {
                        content: styled.into_any_element(),
                        layout,
                        text_len,
                        sel: edit.sel.clone(),
                        caret: edit.sel.end,
                        caret_foot: Default::default(),
                        marked: edit.marked.clone(),
                        caret_color: theme.colors.caret,
                        sel_color: theme.colors.selection,
                        focus: focus.clone(),
                        reveal_caret: true,
                    },
                    move |_layout, bounds, caret_center_y, window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
                        entity.update(cx, |this, _| {
                            if let Some(e) = this.editing.as_mut() {
                                e.painted_bounds = Some(bounds);
                                e.painted_caret_y = caret_center_y;
                                e.paint_count += 1;
                            }
                        });
                    },
                );
                outline_editor_frame(editor, None).into_any_element()
            } else if row.text.is_empty() {
                let placeholder = outline_editor_placeholder(&theme, "Write a note…".into()).into_any_element();
                outline_empty_display_row(line_h, false, Some(placeholder))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.start_edit(id, 0, window, cx);
                        }),
                    )
                    .into_any_element()
            } else {
                let run = TextRun {
                    len: row.text.len(),
                    font: font.clone(),
                    color: ink,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let styled = PilledText::new(row.text.clone(), vec![run], Vec::new(), theme.radius.sm);
                let layout = styled.layout().clone();
                div()
                    .id(("consumer-row-text", id))
                    .w_full()
                    .cursor_text()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            let caret = match caret_index_for_position(&layout, ev.position) {
                                Ok(i) | Err(i) => i,
                            };
                            this.start_edit(id, caret, window, cx);
                        }),
                    )
                    .child(styled)
                    .into_any_element()
            };

            let note_el = row.note.as_ref().map(|note| {
                let note_ink = outline_row_ink(&theme, row.completed, None, true, is_selected, false);
                outline_note_slot(&theme, note_line_h, div().text_color(note_ink).child(note.clone()).into_any_element())
            });

            let content = outline_row_content(
                &theme,
                OutlineContentStyle {
                    font_size,
                    line_h,
                    bold: row.kind == MemoryBodyKind::Heading,
                    heading: row.kind == MemoryBodyKind::Heading,
                    quote_bar: false,
                    code_surface: false,
                },
            )
            .child(text_el)
            .children(note_el)
            .into_any_element();

            let branch_start = row.has_visible_child.then_some(top_pad + line_h * 0.5 + 8.);
            let active_thread_level = (is_selected || is_editing).then(|| row.depth.checked_sub(1)).flatten();
            let row_el = outline_row(OutlineRowProps {
                id: ("consumer-outline-row", id).into(),
                depth: row.depth,
                top_pad,
                bottom_pad,
                section_gap,
                grid,
                selected: is_selected,
                menu_target: false,
                continuing_prev,
                continuing_next,
                editing: is_editing,
                interactive: true,
                flash_k: None,
                clip_progress: 1.0,
                est_height: top_pad + line_h + bottom_pad,
                disclosure_gap: gap,
                branch_start,
                active_thread_level,
                drop_indicator: None,
                chevron,
                marker,
                content,
                theme: &theme,
            });
            list = list.child(row_el);
        }

        list
    }
}

#[gpui::test]
fn outline_body_consumer_renders_rows_handles_fold_check_and_editing(cx: &mut TestAppContext) {
    let theme = init_default_theme(cx);

    let (view, cx) = mount_view(cx, win(900., 640.), |_, cx| StandaloneOutlineConsumer::new(cx));

    let (scroll, initial_count) = view.read_with(cx, |v, _| (v.scroll.clone(), v.visible_rows().len()));
    assert_eq!(initial_count, 6);

    let grid = OutlineGrid::new(900., &theme.content);
    let marker_w = outline_marker_width(&theme.content);

    // 1. Click checkbox marker on row 1 (Todo id = 2, depth = 1) -> ToggleCheck backflow without entering edit mode.
    let todo_bounds = scroll.bounds_for_item(1).expect("todo child row bounds");
    let (_, todo_lh, todo_top, _, _) = StandaloneOutlineConsumer::row_metrics(MemoryBodyKind::Todo, &theme);
    let todo_marker_left = grid.row_left(1);
    let checkbox_pt = point(todo_bounds.left() + px(todo_marker_left + marker_w * 0.5), todo_bounds.top() + px(todo_top + todo_lh * 0.5));
    click_and_draw(cx, checkbox_pt);

    view.read_with(cx, |v, _| {
        assert!(v.find_node(2).expect("todo node").completed, "clicking checkbox must mark todo completed");
        assert!(v.editing.is_none(), "clicking checkbox must stop propagation and avoid entering edit mode");
    });

    // Click checkbox again to uncheck.
    click_and_draw(cx, checkbox_pt);

    view.read_with(cx, |v, _| {
        assert!(!v.find_node(2).expect("todo node").completed, "second checkbox click must restore unchecked state");
    });

    // 2. Click fold chevron on row 0 (Heading id = 1, depth = 0) -> ToggleFold collapses children without editing.
    let head_bounds = scroll.bounds_for_item(0).expect("heading row bounds");
    let (_, head_lh, head_top, _, _) = StandaloneOutlineConsumer::row_metrics(MemoryBodyKind::Heading, &theme);
    let (chev_left, chev_w, _) = fold_chevron_geometry(grid.row_left(0), &theme.content);
    let chevron_pt = point(head_bounds.left() + px(chev_left + chev_w * 0.5), head_bounds.top() + px(head_top + head_lh * 0.5));
    click_and_draw(cx, chevron_pt);

    view.read_with(cx, |v, _| {
        assert_eq!(v.visible_rows().len(), 3, "collapsing heading must hide its 3 descendant rows");
        assert!(v.editing.is_none(), "clicking fold chevron must stop propagation");
    });

    // Click fold chevron again to expand children back.
    click_and_draw(cx, chevron_pt);

    view.read_with(cx, |v, _| assert_eq!(v.visible_rows().len(), 6, "expanding heading must restore descendant rows"));

    // 3. Click text of row 2 (Bullet id = 3, depth = 1) -> enters editing state & paints `outline_plain_editor`.
    let bullet_bounds = scroll.bounds_for_item(2).expect("bullet row bounds");
    let (_, bullet_lh, bullet_top, _, _) = StandaloneOutlineConsumer::row_metrics(MemoryBodyKind::Bullet, &theme);
    let bullet_text_pt = point(
        bullet_bounds.left() + px(grid.row_left(1) + marker_w + OUTLINE_MARKER_GAP + 24.),
        bullet_bounds.top() + px(bullet_top + bullet_lh * 0.5),
    );
    click_and_draw(cx, bullet_text_pt);

    let paint_before = cx.update(|window, cx| {
        view.read_with(cx, |v, _| {
            assert!(v.focus.is_focused(window), "clicking row text must focus outline editor");
            let edit = v.editing.as_ref().expect("row must be in editing state");
            assert_eq!(edit.id, 3);
            let bounds = edit.painted_bounds.expect("outline_plain_editor must invoke on_painted with bounds");
            assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
            assert!(edit.painted_caret_y.is_some(), "outline_plain_editor must compute caret center y");
            assert!(edit.paint_count >= 1);
            edit.paint_count
        })
    });

    // 4. Exercise real editing input (replace + IME marked composition + non-empty selection paint).
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.replace_text_in_range(None, "（已编辑）", window, cx);
        });
    });
    cx.run_until_parked();
    draw(cx);

    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.replace_and_mark_text_in_range(None, "拼音", None, window, cx);
        });
    });
    cx.run_until_parked();
    draw(cx);

    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.unmark_text(window, cx);
            if let Some(edit) = v.editing.as_mut() {
                edit.sel = 0.."正文".len();
            }
            cx.notify();
        });
    });
    cx.run_until_parked();
    draw(cx);

    view.read_with(cx, |v, _| {
        let text = &v.find_node(3).expect("edited bullet").text;
        assert!(text.contains("（已编辑）"), "edited text must reflect replacement: {text}");
        assert!(text.contains("拼音"), "edited text must retain committed IME text: {text}");
        let edit = v.editing.as_ref().expect("still editing row 3");
        assert!(edit.paint_count > paint_before, "editor must repaint after text & selection updates");
        assert!(v.events.contains(&RecordedBodyEvent::ToggleCheck { id: 2, completed: true }));
        assert!(v.events.contains(&RecordedBodyEvent::ToggleCheck { id: 2, completed: false }));
        assert!(v.events.contains(&RecordedBodyEvent::ToggleFold { id: 1, collapsed: true }));
        assert!(v.events.contains(&RecordedBodyEvent::ToggleFold { id: 1, collapsed: false }));
        assert!(v.events.iter().any(|e| matches!(e, RecordedBodyEvent::StartEdit { id: 3, .. })));
        assert!(v.events.iter().any(|e| matches!(e, RecordedBodyEvent::TextEdited { id: 3, .. })));
    });

    // 5. Render the active body consumer in dark + narrow viewport to verify responsive grid & editor paint.
    set_window_theme(cx, ThemeOptions { dark: true, ui_size: 18, ..Default::default() });
    resize_and_draw(cx, win(360., 640.));
    view.read_with(cx, |v, _| {
        let first = v.scroll.bounds_for_item(0).expect("row 0 in narrow dark layout");
        assert!(first.size.width > px(0.) && first.size.width <= px(360.));
        let edit_bounds = v.editing.as_ref().and_then(|e| e.painted_bounds).expect("editor painted in dark narrow");
        assert!(edit_bounds.size.width > px(0.) && edit_bounds.size.width <= px(360.) && edit_bounds.size.height > px(0.));
    });
}

#[gpui::test]
fn outline_row_highlights_stay_inside_content_column_with_rounded_ends(cx: &mut TestAppContext) {
    use flowie_ui::components::outline::{outline_row_background, OutlineRowSurface};
    use flowie_ui::components::page_chrome::in_content_column;
    use flowie_ui::ui::theme::{DEFAULT_CONTENT_GUTTER, DEFAULT_CONTENT_WIDTH};
    use gpui::Background;

    struct ColumnRowHighlightHost {
        max_width: Option<f32>,
    }

    impl Render for ColumnRowHighlightHost {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let theme = cx.theme();
            let pane_w = f32::from(window.viewport_size().width);
            let col = theme.content_column(pane_w, self.max_width);
            let grid = OutlineGrid::new(col.column, &theme.content);
            let line_h = theme.content.body.line_height;
            let mk_row = |ix: usize, selected: bool, menu_target: bool, editing: bool, flash_k: Option<f32>, drop: Option<(f32, bool)>| {
                let marker = outline_marker(
                    &theme,
                    OutlineMarkerProps {
                        id: ("col-marker", ix).into(),
                        line_h,
                        top_offset: 0.,
                        align_end: false,
                        side_mirror_color: None,
                        unread: false,
                        checkbox_label: None,
                        checkbox_checked: false,
                        glyph: outline_dot(theme, &theme.content, OutlineDotStyle::default()).into_any_element(),
                    },
                )
                .into_any_element();
                let content =
                    outline_row_content(&theme, OutlineContentStyle { font_size: theme.content.body.size, line_h, ..Default::default() })
                        .child(div().child(format!("Row {ix}")))
                        .into_any_element();
                in_content_column(
                    self.max_width,
                    col.gutter,
                    outline_row(OutlineRowProps {
                        id: ("col-row", ix).into(),
                        depth: 0,
                        top_pad: 3.,
                        bottom_pad: 3.,
                        section_gap: 0.,
                        grid,
                        selected,
                        menu_target,
                        continuing_prev: false,
                        continuing_next: false,
                        editing,
                        interactive: true,
                        flash_k,
                        clip_progress: 1.0,
                        est_height: line_h + 6.,
                        disclosure_gap: None,
                        branch_start: None,
                        active_thread_level: None,
                        drop_indicator: drop,
                        chevron: None,
                        marker,
                        content,
                        theme: &theme,
                    })
                    .into_any_element(),
                )
            };
            let drop_left = grid.left(0);
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(mk_row(0, false, false, true, None, None))
                .child(mk_row(1, false, true, false, None, None))
                .child(mk_row(2, true, false, false, None, None))
                .child(mk_row(3, false, false, false, Some(1.0), Some((drop_left, true))))
        }
    }

    let theme = init_default_theme(cx);
    let surface = OutlineRowSurface::from_theme(&theme);
    let flash_bg = outline_row_background(surface, false, false, false, Some(1.0)).expect("flash bg");

    // 960px pane == DEFAULT_CONTENT_WIDTH (1200px window with 240px sidebar open): must still keep 28px side gutters.
    let (_view, vcx) = mount_view(cx, win(960., 360.), |_, _| ColumnRowHighlightHost { max_width: Some(DEFAULT_CONTENT_WIDTH) });
    for (pane_w, want_left, want_w) in [
        (960., DEFAULT_CONTENT_GUTTER, 960. - 2. * DEFAULT_CONTENT_GUTTER),
        (1280., (1280. - DEFAULT_CONTENT_WIDTH) * 0.5, DEFAULT_CONTENT_WIDTH),
    ] {
        resize_and_draw(vcx, win(pane_w, 360.));
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let scale = window.scale_factor();
            let spx = |p: gpui::Pixels| p.scale(scale);
            let min_band_w = spx(px(200.));
            let want_radius = spx(theme.radius.sm);
            let quads = window.painted_quads();
            // GPUI 0.3 `Style::paint` may split large rounded backgrounds into an inner masked quad
            // plus a rounded quad, so check every wide quad matching each row surface color.
            let wide_quads_for = |color: gpui::Hsla| -> Vec<&gpui::Quad> {
                quads
                    .iter()
                    .filter(|q| (q.background == Background::from(color) || q.border_color == color) && q.bounds.size.width > min_band_w)
                    .collect()
            };

            let editing_quads = wide_quads_for(surface.editing_bg);
            assert!(!editing_quads.is_empty(), "expected editing band quad");
            for q in &editing_quads {
                assert_eq!(q.bounds.left(), spx(px(want_left)), "{q:?}");
                assert_eq!(q.bounds.size.width, spx(px(want_w)), "{q:?}");
            }
            assert!(
                editing_quads.iter().any(|q| q.corner_radii.top_left == want_radius && q.corner_radii.bottom_right == want_radius),
                "expected rounded editing quad: {editing_quads:?}"
            );
            let col_left = editing_quads[0].bounds.left();
            let col_right = editing_quads[0].bounds.right();

            // Both `menu_target` (row 1) and `selected` (row 2) use `row_selected` and must match the editing band column bounds.
            let target_and_sel = wide_quads_for(surface.menu_target_bg);
            let distinct_tops: std::collections::BTreeSet<i32> = target_and_sel.iter().map(|q| (q.bounds.top().0).round() as i32).collect();
            assert_eq!(distinct_tops.len(), 2, "expected menu_target and selected row bands: {target_and_sel:?}");
            for top in &distinct_tops {
                let row_quads: Vec<_> = target_and_sel.iter().copied().filter(|q| (q.bounds.top().0).round() as i32 == *top).collect();
                for q in &row_quads {
                    assert_eq!(q.bounds.left(), col_left);
                    assert_eq!(q.bounds.right(), col_right);
                }
                assert!(
                    row_quads.iter().any(|q| q.corner_radii.top_left == want_radius && q.corner_radii.bottom_right == want_radius),
                    "expected rounded corners on row at y={top}: {row_quads:?}"
                );
            }

            // Flash highlight quad (row 3) shares the exact same column bounds and rounded ends.
            let flash_quads = wide_quads_for(flash_bg);
            assert!(!flash_quads.is_empty(), "expected flash band quad");
            for q in &flash_quads {
                assert_eq!(q.bounds.left(), col_left);
                assert_eq!(q.bounds.right(), col_right);
            }
            assert!(
                flash_quads.iter().any(|q| q.corner_radii.top_left == want_radius && q.corner_radii.bottom_right == want_radius),
                "expected rounded flash quad: {flash_quads:?}"
            );

            // Drag drop-indicator quad lies strictly inside the content column bounds.
            let drop_quad = quads
                .iter()
                .find(|q| q.background == Background::from(theme.colors.accent) && q.bounds.size.height == spx(px(2.)))
                .expect("drag drop-indicator quad");
            assert!(drop_quad.bounds.left() >= col_left);
            assert!(drop_quad.bounds.right() <= col_right);
        });
    }
}
