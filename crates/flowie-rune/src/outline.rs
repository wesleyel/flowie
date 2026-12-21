//! Document rows bind Rune inputs only when active. Event handlers capture
//! stable node IDs so zooming or reordering never redirects an edit.
use crate::{
    State,
    chrome::{Metrics, action, control},
    edit::field,
    overlays::Panel,
    styles::{Palette, font, icon},
};
use flowie_doc::api::{RowView, TrashView};
use rune::{El, GrowthSpec, KeyEvent, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text, text_input};

#[derive(Clone, Copy)]
enum Field<'a> {
    Title,
    Text(&'a RowView),
    Note,
}

/// Sibling boundaries and aggregate counts are computed once per structural edit.
/// Moving the pointer along a deep branch should never rescan its descendants.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BranchInfo {
    pub end: usize,
    pub tasks: usize,
    pub checked: usize,
}
pub(crate) fn branches(rows: &[RowView]) -> Vec<BranchInfo> {
    let mut data = vec![BranchInfo::default(); rows.len()];
    for (i, r) in rows.iter().enumerate().rev() {
        let mut end = i + 1;
        let task = r.kind == "todo";
        let mut tasks = usize::from(task);
        let mut checked = usize::from(task && r.completed);
        while end < rows.len() && rows[end].depth > r.depth {
            let child = data[end];
            tasks += child.tasks;
            checked += child.checked;
            end = child.end;
        }
        data[i] = BranchInfo { end, tasks, checked };
    }
    data
}
fn editor(s: &State, p: Palette, m: Metrics, id: &str, raw: &str, kind: Field<'_>) -> El {
    let note = matches!(kind, Field::Note);
    let title = matches!(kind, Field::Title);
    let row = match kind {
        Field::Text(r) => Some(r),
        _ => None,
    };
    let code = row.is_some_and(|r| r.kind == "code");
    let completed = row.is_some_and(|r| r.completed);
    let key = field(id, note);
    let fallback;
    let edit = match s.fields.get(&key) {
        Some(e) => e,
        None => {
            fallback = TextEdit::new(raw);
            &fallback
        }
    };
    let active = s.field_key.as_deref() == Some(&key);
    let f = s.prefs.font_size;
    let style = match kind {
        Field::Title => font(f + if m.narrow { 10. } else { 14. }, 670.),
        Field::Note => font(f - 2., 420.),
        Field::Text(r) => body_font(r, f),
    };
    let ink = if completed {
        p.faint
    } else if note || row.is_some_and(|r| r.kind == "quote") {
        p.muted
    } else {
        p.text
    };
    let label = if title {
        s.tr("Page title", "页面标题")
    } else if note {
        s.tr("Note", "备注")
    } else {
        s.tr("Outline item", "大纲条目")
    };
    let placeholder = if title {
        s.tr("Untitled", "未命名")
    } else if note {
        s.tr("Add a note…", "添加备注…")
    } else if code {
        s.tr("Code", "代码")
    } else if active {
        s.tr("Write or type /", "开始书写，或输入 /")
    } else {
        ""
    };
    if !active && !code && raw.contains('$') {
        let indentation = row.map_or(0., |r| f32::from(r.depth) * if m.narrow { 19. } else { 26. });
        let w = (m.reading - indentation - if m.narrow { 66. } else { 118. }).max(110.);
        if let Some(preview) = crate::formula::preview(s, id, raw, note, style, p, completed, w) {
            return preview;
        }
    }
    let bind = id.to_owned();
    let activate = id.to_owned();
    let change = id.to_owned();
    let press = id.to_owned();
    let submit = id.to_owned();
    let input = text_input(edit, style)
        .key(key.clone())
        .label(label)
        .w_full()
        .min_h(style.line_height)
        .color(ink)
        .placeholder(placeholder, p.faint)
        .caret_color(p.accent)
        .return_inserts_newline(note)
        .on_edit_opt(move |s: &mut State| s.bind_field(&bind, note))
        .on_focus_change(move |s: &mut State, on, _| {
            if on {
                s.activate(&activate, note)
            }
        })
        .on_input_selection(State::selection_changed)
        .on_input_change(move |s: &mut State, tx: &mut Tx| s.input_changed(&change, note, tx))
        .on_input_key(move |s: &mut State, e: &KeyEvent, tx: &mut Tx| s.on_field_key(&press, note, e, tx))
        .on_submit(move |s: &mut State, tx: &mut Tx| if note { s.focus(&submit, false, None, tx) } else { s.enter(&submit, tx) });
    let input = if !s.filter.is_empty() && !title && !active { crate::find::emphasize(input, raw, &s.filter, p) } else { input };
    if !code && (!active || s.pressed_markup.as_deref() == Some(&key)) {
        crate::markup::decorate(s, input, raw, p, completed)
    } else {
        input
    }
}
fn body_font(r: &RowView, f: f32) -> TextStyle {
    match r.kind.as_str() {
        "h1" => font(f + 9., 660.),
        "h2" => font(f + 4., 630.),
        "h3" => font(f + 1., 610.),
        "code" => font(f - 1., 420.).family(rune::Family::Mono),
        _ => font(f, 430.),
    }
}

fn marker(s: &State, r: &RowView, p: Palette, m: Metrics, h: f32, hot: bool) -> El {
    let w = if m.touch { 36. } else { 26. };
    let id = r.id.clone();
    let hold = id.clone();
    let is_task = r.kind == "todo";
    let is_number = r.kind == "numbered";
    let hide = matches!(r.kind.as_str(), "paragraph" | "h1" | "h2" | "h3" | "code" | "quote");
    let label = if is_task { s.tr("Toggle done", "切换完成状态") } else { s.tr("Open as page", "作为页面打开") };
    let mut btn = action(el().key(format!("marker-{id}")).center().w(w).h(h).radius(8.), label, p)
        .on_long_press(move |s: &mut State, _, tx: &mut Tx| s.select(&hold, false, tx))
        .on_press(move |s: &mut State, tx: &mut Tx| {
            let mods = tx.mods();
            if mods.cmd || mods.shift || !s.selected.is_empty() {
                s.select(&id, mods.shift, tx)
            } else if is_task {
                s.toggle_completed(&id, tx)
            } else {
                s.go(Some(id.clone()), tx)
            }
        });
    if is_task {
        let box_el = el().size(16., 16.).radius(4.).center();
        let mark = if r.completed {
            box_el.fill(p.accent).child(icon("check", 13., if p.dark { p.paper } else { rune::Color::WHITE }))
        } else {
            box_el.border(1.35, p.faint)
        };
        btn = btn.child(mark);
    } else if is_number {
        btn = btn.child(text(format!("{}.", r.number)).font(font(14., 520.)).color(p.muted));
    } else if r.is_mirror {
        btn = btn.child(icon("copy", 14., p.accent));
    } else if !hide || hot || r.has_children {
        let color = if hot || r.collapsed {
            p.accent
        } else if r.completed {
            p.faint
        } else {
            p.muted
        };
        let mut dot = el().size(14., 14.).radius(7.).center();
        if r.has_children && r.collapsed {
            dot = dot.fill(p.tint);
        }
        btn = btn.child(dot.child(el().size(5.5, 5.5).radius(3.).fill(color)));
    }
    crate::reorder::grip(btn, s, r, p, m)
}
fn fold(s: &State, r: &RowView, p: Palette, m: Metrics, h: f32) -> El {
    let el = el().w(if m.touch { 30. } else { 21. }).h(h).center().radius(7.);
    if !r.has_children {
        return el;
    }
    let collapsed = r.collapsed;
    let hint = if collapsed { s.tr("Expand", "展开") } else { s.tr("Collapse", "折叠") };
    let id = r.id.clone();
    action(el.key(format!("fold-{id}")).expanded(!collapsed), hint, p)
        .child(icon(if collapsed { "chevron-right" } else { "chevron-down" }, 14., p.faint))
        .on_press(move |s: &mut State, tx: &mut Tx| s.collapse(&id, !collapsed, tx))
}

fn summary(s: &State, r: &RowView, i: usize, p: Palette, m: Metrics, h: f32) -> Option<El> {
    let meta = s.branches.get(i)?;
    if !r.has_children {
        return None;
    }
    let id = r.id.clone();
    if r.collapsed {
        let n = if let Ok(node) = id.parse() {
            let tree = &s.doc.ws.tree;
            tree.children(tree.source(node)).len()
        } else {
            0
        };
        if n == 0 {
            return None;
        }
        let label = if s.prefs.zh { format!("展开 {n} 个子条目") } else { format!("Show {n} child items") };
        return Some(
            action(row().key(format!("show-{id}")).center_y().h(h).px(9.).gap(5.).radius(9.), &label, p)
                .child(icon("layers-2", 13., p.faint))
                .child(text(n.to_string()).font(font(12.5, 520.)).color(p.muted))
                .on_press(move |s: &mut State, tx: &mut Tx| s.collapse(&id, false, tx)),
        );
    }
    if meta.tasks < 2 || r.depth > 1 || m.reading < 330. {
        return None;
    }
    let mut status = row().key(format!("progress-{id}")).center_y().h(h).px(8.).gap(9.).role("status").label(if s.prefs.zh {
        format!("{} 项待办，已完成 {} 项", meta.tasks, meta.checked)
    } else {
        format!("{} of {} done", meta.checked, meta.tasks)
    });
    if !m.compact() {
        let w = 74.;
        let track = el()
            .w(w)
            .h(4.)
            .radius(2.)
            .fill(p.selected)
            .child(el().w(w * meta.checked as f32 / meta.tasks as f32).h(4.).fill(p.accent).radius(2.));
        status = status.child(track);
    }
    Some(status.child(text(format!("{} / {}", meta.checked, meta.tasks)).font(font(12.5, 540.)).color(if meta.tasks == meta.checked {
        p.accent
    } else {
        p.muted
    })))
}

fn row_controls(s: &State, r: &RowView, p: Palette, m: Metrics, h: f32, hot: bool) -> El {
    let context = r.id.clone();
    let after = r.id.clone();
    let more = control(&format!("row-more-{}", r.id), s.tr("Item actions", "条目操作"), "more", p, m.touch)
        .h(h)
        .on_press(move |s: &mut State, tx: &mut Tx| s.open(Panel::Row(context.clone()), tx));
    let mut buttons = row().center_y().h(h);
    if m.width > 680. {
        buttons = buttons.child(
            control(&format!("insert-{}", r.id), s.tr("Insert below", "在下方插入"), "plus", p, m.touch)
                .h(h)
                .on_press(move |s: &mut State, tx: &mut Tx| s.insert_after(&after, tx)),
        );
    }
    buttons.child(more).opacity(if hot {
        1.
    } else if m.touch {
        0.55
    } else {
        0.
    })
}

fn item(s: &State, r: &RowView, p: Palette, m: Metrics, i: usize) -> El {
    let active = s.editing.as_deref() == Some(r.id.as_str());
    let selected = s.selected.contains(&r.id);
    let hot = active || selected || s.hover.as_deref() == Some(&r.id);
    let title = matches!(&*r.kind, "h1" | "h2" | "h3");
    let step = m.step();
    let depth = (m.offset(r.depth) / step).round() as usize;
    let lead = body_font(r, s.prefs.font_size).line_height;
    let h = lead.max(if m.touch {
        44.
    } else if s.prefs.compact {
        27.
    } else {
        34.
    });
    let top = (h - lead) * 0.5;
    let mut body = col().min_w(0.).grow(1.).shrink().pt(top).pb(top);
    if r.kind == "code" {
        body = body.radius(9.).fill(p.rail).px(12.).py(10.);
    }
    if r.kind == "quote" {
        body = body.pl(12.).child(el().pin(Some(0.), Some(4.), None, Some(4.)).w(2.5).radius(1.).fill(p.selected));
    }
    if let Some(info) = &r.image {
        let room = (m.reading - step * depth as f32 - 96.).max(48.);
        body = body.child(crate::picture::picture(s, info, p, room).mb(6.));
    }
    let main = editor(s, p, m, &r.id, &r.text, Field::Text(r));
    body = body.child(main);
    if !r.note.is_empty() || active && s.note_mode {
        body = body.child(editor(s, p, m, &r.id, &r.note, Field::Note).mt(3.));
    }

    let hover = r.id.clone();
    let id = r.id.clone();
    let mut line = row()
        .key(format!("item-{id}"))
        .w_full()
        .radius(8.)
        .on_hover_change(move |s: &mut State, on, _| {
            if on {
                s.hover = Some(hover.clone());
            } else if s.hover.as_ref() == Some(&hover) {
                s.hover = None;
            }
        })
        .on_secondary_press(move |s: &mut State, _, tx: &mut Tx| s.open(Panel::Row(id.clone()), tx));
    if title && i > 0 {
        line = line.mt(if s.prefs.compact {
            9.
        } else if m.narrow {
            16.
        } else {
            24.
        });
    }
    if selected {
        line = line.fill(p.tint);
    } else if active {
        line = line.fill(p.accent.alpha(if p.dark { 0.075 } else { 0.036 }));
    }
    if depth > 0 {
        line = line.child(el().w(m.offset(r.depth)));
        for d in 0..depth {
            let x = m.axis() + step * d as f32;
            let strong = active && d + 1 == depth;
            let guide = |start: f32, end: Option<f32>| {
                let part = el().pin(Some(x), Some(start), None, None).w(if strong { 1.5 } else { 1. }).fill(if strong {
                    p.accent.alpha(0.55)
                } else {
                    p.line
                });
                if let Some(height) = end { part.h(height) } else { part.pin(Some(x), Some(start), None, Some(0.)) }
            };
            // The disclosure lives on the preceding guide. Leave the mark legible
            // and let the guide continue through wrapped text and notes below it.
            if d + 1 == depth && !title && r.has_children {
                line = line.child(guide(0., Some((h * 0.5 - 9.).max(0.)))).child(guide(h * 0.5 + 9., None));
            } else {
                line = line.child(guide(0., None));
            }
        }
    }
    let mark = marker(s, r, p, m, h, hot);
    if m.narrow {
        if title && r.has_children {
            let disclosure = crate::reorder::grip(fold(s, r, p, m, h).w(36.), s, r, p, m);
            line = line.child(disclosure);
        } else {
            line = line.child(mark);
        }
        line = line.child(body.ml(3.).mr(5.));
        if !title && r.has_children {
            // Reserve precisely one marker column per row. A parent and a leaf
            // at the same level must keep the same text origin on small screens.
            let disclosure = fold(s, r, p, m, h);
            if depth > 0 {
                let x = m.offset(r.depth) - step + m.axis() - 14.;
                line = line.child(disclosure.w(28.).pin(Some(x), Some(0.), None, None));
            } else if !r.collapsed {
                line = line.child(disclosure.w(40.));
            }
        }
    } else {
        if title && r.has_children {
            let drag = crate::reorder::grip(fold(s, r, p, m, h).w(26.), s, r, p, m);
            line = line.child(el().w(22.)).child(drag);
        } else {
            line = line.child(fold(s, r, p, m, h)).child(mark);
        }
        line = line.child(body.ml(7.));
    }
    if let Some(summary) = summary(s, r, i, p, m, h) {
        line = line.child(summary);
    }
    if !m.narrow {
        line = line.child(row_controls(s, r, p, m, h, hot));
    }
    crate::reorder::destination(line, s, r, p, m)
}

fn removed(s: &State, r: &TrashView, p: Palette, m: Metrics) -> El {
    let date = chrono::DateTime::from_timestamp_millis(r.deleted_at)
        .map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string())
        .unwrap_or_default();
    let count = if s.prefs.zh { format!("{} 条", r.count) } else { format!("{} items", r.count) };
    let title = if r.text.is_empty() { s.tr("Untitled", "未命名") } else { &r.text };
    let id = r.id.clone();
    let button = control(&format!("restore-{id}"), s.tr("Restore", "还原"), "rotate-ccw", p, m.touch)
        .on_press(move |s: &mut State, tx: &mut Tx| s.restore(&id, tx));
    row()
        .center_y()
        .w_full()
        .radius(10.)
        .px(8.)
        .py(8.)
        .gap(12.)
        .hover_fill(p.hover)
        .child(icon("file-text", 18., p.muted))
        .child(
            col()
                .min_w(0.)
                .grow(1.)
                .gap(2.)
                .child(text(title.to_string()).font(font(16., 480.)).color(p.text).truncate())
                .child(text(format!("{date}   ·   {count}")).font(font(13., 440.)).color(p.muted)),
        )
        .child(button)
}

fn references(s: &State, p: Palette) -> Option<El> {
    let links = s.doc.backlinks(s.root.as_deref()?).ok()?;
    if links.is_empty() {
        return None;
    }
    let mut group = col().w_full().pt(24.).gap(3.).child(el().w_full().h(1.).fill(p.line));
    group = group.child(text(s.tr("Linked mentions", "反向链接")).font(font(14., 570.)).color(p.muted).pt(12.).pb(6.));
    for link in links {
        let target = link.target;
        let title = flowie_core::markup::plain_text(&link.text);
        let cell = action(row().center_y().key(format!("mention-{}", link.id)).w_full().h(38.).px(8.).gap(10.).radius(8.), &title, p)
            .child(icon(if link.mirror { "copy" } else { "link" }, 16., p.muted))
            .child(text(title).font(font(15., 450.)).color(p.text).truncate().shrink())
            .on_press(move |s: &mut State, tx: &mut Tx| s.go(target.clone(), tx));
        group = group.child(cell);
    }
    Some(group)
}

pub(crate) fn content(s: &State, p: Palette, m: Metrics) -> El {
    let small = m.compact() || s.prefs.compact;
    let mut paper = m.column().min_h((m.height - 60.).max(0.)).pt(if small { 16. } else { (m.height * 0.055).clamp(26., 70.) });
    let title = match &s.root {
        Some(id) if !s.trash => editor(s, p, m, id, s.title_raw(), Field::Title),
        _ => text(s.title()).font(font(if m.narrow { 26. } else { 30. }, 660.)).color(p.text).w_full(),
    };
    let mut section =
        col().key("page-title").w_full().pl(if m.narrow { 6. } else { 28. }).pr(8.).pb(if small { 18. } else { 30. }).child(title);
    if let Some(id) = &s.root
        && (!s.page_text(true).is_empty() || s.note_mode && s.editing == s.root)
    {
        section = section.child(editor(s, p, m, id, s.page_text(true), Field::Note).mt(7.));
    }
    paper = paper.child(section);
    if !s.filter.is_empty() && s.find.is_none() {
        paper = paper.child(
            row()
                .key("filter")
                .center_y()
                .gap(8.)
                .pl(12.)
                .pr(4.)
                .radius(12.)
                .fill(p.tint)
                .mb(10.)
                .child(icon("list-filter", 16., p.accent))
                .child(
                    action(
                        row().key("change-filter").center_y().grow(1.).min_w(0.).h(if m.touch { 44. } else { 33. }).radius(8.),
                        s.tr("Edit filter", "编辑筛选条件"),
                        p,
                    )
                    .child(text(s.filter.clone()).font(font(15., 500.)).color(p.accent).truncate().grow(1.).min_w(0.))
                    .on_press(State::find_here),
                )
                .child(
                    control("clear-filter", s.tr("Clear filter", "清除筛选"), "x", p, m.touch)
                        .on_press(|s: &mut State, tx: &mut Tx| s.apply_filter(String::new(), tx)),
                ),
        );
    }
    let hint = |en, zh| text(s.tr(en, zh)).font(font(15., 420.)).color(p.muted).w_full().wrap().px(16.).py(10.);
    if s.trash {
        if s.trashed.is_empty() {
            paper = paper.child(hint("Trash is empty.", "回收站为空。"));
        }
        for r in &s.trashed {
            paper = paper.child(removed(s, r, p, m));
        }
    } else {
        if s.rows.is_empty() && !s.filter.is_empty() {
            paper = paper.child(hint("No matching items on this page.", "当前页没有匹配的条目。"));
        }
        let mut rows = col().key("lines").w_full();
        if s.virtualized() {
            rows = rows
                .growth(GrowthSpec::default())
                .virtual_rows(
                    s.rows.len(),
                    if m.touch { 44. } else { 35. },
                    |s: &State, i| s.rows[i].id.as_str().into(),
                    move |s: &State, i| item(s, &s.rows[i], p, m, i),
                )
                .virtual_rows_version(s.layout_revision);
        } else {
            for (i, r) in s.rows.iter().enumerate() {
                rows = rows.child(item(s, r, p, m, i));
            }
        }
        paper = paper.child(rows);
        if s.filter.is_empty() {
            let placeholder = s.tr("Start writing, or type / for commands", "直接书写，或输入 / 查看命令");
            let mut area = col()
                .key("add-item")
                .role("button")
                .label(s.tr("Write here", "在此书写"))
                .w_full()
                .cursor(rune::Cursor::Text)
                .grow(1.)
                .min_h(44.)
                .pt(if m.touch { 10. } else { 6. })
                .on_press(State::write_here);
            if s.rows.is_empty() {
                area = area.child(
                    row()
                        .center_y()
                        .gap(if m.touch { 14. } else { 16. })
                        .pl(if m.narrow { 15. } else { 31. })
                        .child(el().size(6., 6.).radius(3.).fill(p.faint))
                        .child(text(placeholder).font(font(s.prefs.font_size, 420.)).color(p.faint).shrink().wrap()),
                );
            }
            paper = paper.child(area);
            if let Some(group) = references(s, p) {
                paper = paper.child(group);
            }
        }
    }
    col()
        .key("page-scroll")
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_edge_fade(10.)
        .on_scroll_offset_state(|s: &mut State, pos, tx| {
            s.page_scroll = pos.offset[1];
            tx.live_only();
        })
        .child(col().w_full().items_center().px(m.gutter).child(paper))
}
