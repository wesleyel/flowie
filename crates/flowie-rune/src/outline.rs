//! Document rows bind Rune inputs only when active. Event handlers capture
//! stable node IDs so zooming or reordering never redirects an edit.
mod bands;
mod grid;
mod heights;
mod index;
mod key;
mod navigation;
mod row;
#[cfg(test)]
mod tests;

use crate::{
    Prefs, State,
    chrome::{Metrics, action, control},
    edit::field,
    overlays::Panel,
    styles::{Palette, font, icon},
};
use flowie_doc::api::TrashView;
use grid::{BASE, Grid};
pub(crate) use heights::Heights;
pub(crate) use index::{Positions, RowIndex};
pub(crate) use row::{NavItem, Navigation, RowView};
use rune::{El, GrowthSpec, KeyEvent, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text, text_input};
use std::rc::Rc;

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
    pub tasks: u32,
    pub checked: u32,
}
pub(crate) fn branches(rows: &[RowView]) -> Vec<BranchInfo> {
    let mut data = vec![BranchInfo::default(); rows.len()];
    for (i, r) in rows.iter().enumerate().rev() {
        let mut end = i + 1;
        let task = r.kind == "todo";
        let mut tasks = u32::from(task);
        let mut checked = u32::from(task && r.completed);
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

// Match the desktop outline's type scale. Round the line box independently
// of the face size so wrapped text, guides and marker centres stay aligned.
fn scaled(base: f32, size: f32, height: f32, weight: f32) -> TextStyle {
    let scale = base / BASE;
    font((size * scale * 2.).round() * 0.5, weight).lh((height * scale).round())
}

fn title_font(f: f32, narrow: bool) -> TextStyle {
    if narrow { scaled(f, 24., 32., 670.) } else { scaled(f, 26., 34., 670.) }
}

fn body_font(r: &RowView, f: f32) -> TextStyle {
    match r.kind.as_str() {
        "h1" => scaled(f, 22., 32., 700.),
        "h2" => scaled(f, 18.5, 28., 700.),
        "h3" => scaled(f, 16.5, 26., 660.),
        "code" => scaled(f, 13., 21., 400.).family(rune::Family::Mono),
        _ => scaled(f, BASE, 24., 400.),
    }
}

fn row_height(prefs: &Prefs, lead: f32) -> f32 {
    if prefs.compact { lead.max(24.) } else { (lead + (6. * prefs.font_size / BASE).round()).max(28.) }
}

pub(crate) fn body_height(prefs: &Prefs) -> f32 {
    row_height(prefs, scaled(prefs.font_size, BASE, 24., 400.).line_height)
}

fn editor(s: &State, p: Palette, m: Metrics, id: &str, raw: &str, kind: Field<'_>, room: f32) -> El {
    let note = matches!(kind, Field::Note);
    let title = matches!(kind, Field::Title);
    let row = match kind {
        Field::Text(r) => Some(r),
        _ => None,
    };
    let code = row.is_some_and(|r| r.kind == "code");
    let completed = row.is_some_and(|r| r.completed);
    let key = field(id, note);
    let active = s.field_key.as_deref() == Some(&key);
    let live = active && s.pressed_markup.as_deref() != Some(&key);
    let f = s.prefs.font_size;
    let style = match kind {
        Field::Title => title_font(f, m.narrow),
        Field::Note => scaled(f, 13., 20., 400.),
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
    if !code
        && ((!active && raw.contains('$')) || crate::formula::previewing(s, id, note))
        && let Some(preview) = crate::formula::preview(s, id, raw, note, style, p, completed, room)
    {
        return preview;
    }
    if s.reading_mode {
        // Static text keeps selection, copy and link hit tests. There is
        // no textbox to activate via a tap, Tab or an accessibility action.
        let empty_title = title && raw.is_empty();
        let mut line = text(if empty_title { placeholder } else { raw }.to_owned())
            .key(key)
            .w_full()
            .min_h(style.line_height)
            .font(style)
            .color(if empty_title { p.faint } else { ink })
            .wrap()
            .selectable(true);
        if !s.filter.is_empty() && !title {
            line = crate::find::emphasize(line, raw, &s.filter, p);
        }
        return if code { line } else { crate::markup::decorate(s, line, raw, p, completed) };
    }
    // A mounted but unfocused field needs only its view snapshot. Move that
    // snapshot into Rune instead of copying its source into a second buffer.
    let model = s.fields.get(&key);
    let input = match model {
        Some(edit) => text_input(edit, style),
        None => El::text_input_owned(TextEdit::new(raw), style),
    };
    let bind: Rc<str> = id.into();
    let source = model.map_or(raw, |e| e.text.as_str());
    let input = if !code && (source.contains("](") || source.contains('#')) {
        crate::markup::inline_gesture(input, Rc::clone(&bind), note, live)
    } else {
        input
    };
    let activate = Rc::clone(&bind);
    let change = Rc::clone(&bind);
    let press = Rc::clone(&bind);
    let submit = Rc::clone(&bind);
    let input = input
        .key(key)
        .label(label)
        .w_full()
        .min_h(style.line_height)
        .color(ink)
        .placeholder(placeholder, p.faint)
        .caret_color(p.accent)
        .return_inserts_newline(note)
        .on_edit_opt(move |s: &mut State| s.bind_field(&bind, note))
        .on_focus_change(move |s: &mut State, on, tx| {
            if on {
                s.activate(&activate, note);
                s.follow_caret(tx);
            }
        })
        .on_input_selection(State::selection_changed)
        .on_input_copy(State::copy_field)
        .on_input_paste(State::paste_field)
        .on_input_change(move |s: &mut State, tx: &mut Tx| s.input_changed(&change, note, tx))
        .on_input_key(move |s: &mut State, e: &KeyEvent, tx: &mut Tx| s.on_field_key(&press, note, e, tx))
        .on_submit(move |s: &mut State, tx: &mut Tx| if note { s.focus(&submit, false, None, tx) } else { s.enter(&submit, tx) });
    let input = if !s.filter.is_empty() && !title && !active { crate::find::emphasize(input, raw, &s.filter, p) } else { input };
    if code {
        input
    } else if live && let Some(edit) = model {
        // Rune rebuilds the field's rich links when installing formula pills.
        // Attach the explicit tag targets after the last such rebuild.
        let input = if edit.text.contains('$') {
            crate::formula::decorate_input(s, input, id, note, style.size, p, completed, room)
        } else {
            input
        };
        crate::markup::live(s, input, edit, p, completed)
    } else {
        crate::markup::decorate(s, input, raw, p, completed)
    }
}

pub(crate) fn checkbox(p: Palette, checked: bool, body_size: f32) -> El {
    let side = (16. * body_size / BASE).round();
    let square = el().size(side, side).radius(side * 0.23).center();
    if checked {
        square.fill(p.accent).child(icon("check", side * 0.8, if p.dark { p.paper } else { rune::Color::WHITE }))
    } else {
        square.fill(p.rail).border(1., p.text.alpha(if p.dark { 0.26 } else { 0.14 }))
    }
}

fn marker(s: &State, r: &RowView, p: Palette, m: Metrics, grid: Grid, h: f32, hot: bool) -> El {
    let scale = s.prefs.font_size / BASE;
    let id: Rc<str> = r.id.as_str().into();
    let hold = Rc::clone(&id);
    let is_task = r.kind == "todo";
    let is_number = r.kind == "numbered";
    let hide = matches!(r.kind.as_str(), "paragraph" | "quote");
    let label = if is_task { s.tr("Toggle done", "切换完成状态") } else { s.tr("Open as page", "作为页面打开") };
    let mut btn = action(el().key(format!("marker-{id}")).center().w(grid.marker).h(h).radius(4.), label, p)
        .hover_group()
        .hover_fill(rune::Color::TRANSPARENT)
        .on_long_press(move |s: &mut State, _, tx: &mut Tx| s.select(&hold, false, tx))
        .on_press(move |s: &mut State, tx: &mut Tx| {
            let mods = tx.mods();
            if mods.cmd || mods.shift || !s.selected.is_empty() {
                s.select(&id, mods.shift, tx)
            } else if is_task {
                s.toggle_completed(&id, tx)
            } else {
                s.go(Some(id.to_string()), tx)
            }
        });
    if is_task {
        btn = btn.role("checkbox").checked(r.completed).child(checkbox(p, r.completed, s.prefs.font_size).group_fill(if r.completed {
            p.accent.alpha(0.8)
        } else {
            p.selected
        }));
    } else if is_number {
        btn = btn.justify_end().pr(1.).child(text(format!("{}.", r.number)).font(scaled(s.prefs.font_size, 13., 21., 400.)).color(p.muted));
    } else if r.is_mirror {
        btn = btn.child(icon("copy", (13. * scale).round(), p.accent));
    } else if !hide || hot || r.has_children {
        let color = if r.completed { p.faint } else { p.muted };
        let dot = (6. * scale).round();
        let ring = (17. * scale).round();
        let mut halo = el().size(ring, ring).radius(ring * 0.5).center();
        if r.has_children && r.collapsed {
            halo = halo.fill(p.selected);
        }
        btn = btn.child(halo.group_fill(p.selected).child(el().size(dot, dot).radius(dot * 0.5).fill(color).group_fill(p.accent)));
    }
    if r.is_mirror && (is_task || is_number) {
        // A mirror still needs its own identity when the slot is occupied.
        let x = grid.marker + (grid.gap - 4.) * 0.5;
        btn = btn.child(el().pin(Some(x), Some(h * 0.5), None, None).size(4., 4.).radius(2.).border(1., p.accent).inert());
    }
    crate::reorder::grip(btn, s, r, p, m)
}
fn fold(s: &State, r: &RowView, p: Palette, grid: Grid, h: f32) -> El {
    let el = el().w(grid.fold).h(h).center().radius(4.);
    if !r.has_children {
        return el.key("fold-space");
    }
    let collapsed = r.collapsed;
    let hint = if collapsed { s.tr("Expand", "展开") } else { s.tr("Collapse", "折叠") };
    let id = r.id.clone();
    let glyph = (13. * s.prefs.font_size / BASE).round().min(18.);
    // Touch hits are wider than their glyph. Bring the glyph back towards
    // the parent guide without encroaching on the marker's hit box.
    let shift = (grid.axis() - grid.step - grid.fold * 0.5).clamp(0., (grid.fold - glyph) * 0.5);
    action(el.key(format!("fold-{id}")).expanded(!collapsed), hint, p)
        .pl(shift * 2.)
        .child(icon(if collapsed { "chevron-right" } else { "chevron-down" }, glyph, p.muted))
        .on_press(move |s: &mut State, tx: &mut Tx| s.collapse(&id, !collapsed, tx))
}

#[derive(Clone, Copy)]
enum Summary {
    Children(u32),
    Progress { track: bool },
}

/// The estimator and the mounted editor must agree on the space reserved
/// for progress and fixed-size media, including deeply indented touch rows.
fn summary_space(s: &State, r: &RowView, i: usize, m: Metrics, room: f32) -> Option<(Summary, f32)> {
    let spare = room - 6. * s.prefs.font_size;
    if !r.has_children || spare < 40. {
        return None;
    }
    let digits = |n: u32| (n.checked_ilog10().unwrap_or(0) + 1) as f32;
    if r.collapsed {
        let n = r.child_count;
        let width = 32. + digits(n) * 9.;
        return (n > 0 && width <= spare).then_some((Summary::Children(n), width));
    }
    let meta = s.branches.get(i)?;
    if meta.tasks < 2 || r.depth > 1 || m.reading < 330. {
        return None;
    }
    let count = 32. + (digits(meta.checked) + digits(meta.tasks)) * 9.;
    // A vertical keyboard/viewport resize should not rewrap the document.
    let track = m.width >= 590. && count + 83. <= spare;
    (count <= spare).then_some((Summary::Progress { track }, count + if track { 83. } else { 0. }))
}

fn summary(s: &State, r: &RowView, i: usize, p: Palette, space: (Summary, f32), h: f32) -> El {
    let (kind, width) = space;
    let id = r.id.clone();
    if let Summary::Children(n) = kind {
        let label = if s.prefs.zh { format!("展开 {n} 个子条目") } else { format!("Show {n} child items") };
        return action(row().key(format!("show-{id}")).center_y().size(width, h).px(7.).gap(4.).radius(4.), &label, p)
            .child(icon("layers-2", 13., p.faint))
            .child(text(n.to_string()).font(font(12.5, 520.)).color(p.muted))
            .on_press(move |s: &mut State, tx: &mut Tx| s.collapse(&id, false, tx));
    }
    let meta = &s.branches[i];
    let mut status = row().key(format!("progress-{id}")).center_y().size(width, h).px(8.).gap(9.).role("status").label(if s.prefs.zh {
        format!("{} 项待办，已完成 {} 项", meta.tasks, meta.checked)
    } else {
        format!("{} of {} done", meta.checked, meta.tasks)
    });
    if matches!(kind, Summary::Progress { track: true }) {
        let w = 74.;
        let track = el()
            .w(w)
            .h(4.)
            .radius(2.)
            .fill(p.selected)
            .child(el().w(w * meta.checked as f32 / meta.tasks as f32).h(4.).fill(p.accent).radius(2.));
        status = status.child(track);
    }
    status.child(text(format!("{} / {}", meta.checked, meta.tasks)).font(font(12.5, 540.)).color(if meta.tasks == meta.checked {
        p.accent
    } else {
        p.muted
    }))
}

fn row_controls(s: &State, r: &RowView, p: Palette, m: Metrics, grid: Grid, h: f32, hot: bool) -> El {
    let context: Rc<str> = r.id.as_str().into();
    let after = Rc::clone(&context);
    let more = control(&format!("row-more-{}", r.id), s.tr("Item actions", "条目操作"), "more", p, m.touch)
        .size(grid.action, h)
        .on_press(move |s: &mut State, tx: &mut Tx| s.open(Panel::Row(context.to_string()), tx));
    let mut buttons = row().key("row-tools").center_y().h(h);
    if m.width > 680. && s.reading_mode {
        buttons = buttons.child(el().size(grid.action, h));
    } else if m.width > 680. {
        buttons = buttons.child(
            control(&format!("insert-{}", r.id), s.tr("Insert below", "在下方插入"), "plus", p, m.touch)
                .size(grid.action, h)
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

/// Adjacent rows share a square edge, including neighbours outside the
/// virtual viewport. Separate runs each retain their own rounded ends.
fn selection_corners(s: &State, i: usize) -> [f32; 4] {
    let edge = |r: Option<&RowView>| if r.is_some_and(|r| s.selected.contains(&r.id)) { 0. } else { 5. };
    let top = edge(i.checked_sub(1).map(|j| &s.rows[j]));
    let bottom = edge(s.rows.get(i + 1));
    [top, top, bottom, bottom]
}

fn guides(mut line: El, grid: Grid, r: &RowView, p: Palette, active: bool, center: f32, branch: Option<f32>, size: f32) -> El {
    let depth = r.depth.min(grid.last);
    let guide = |d: u16, start: f32, end: Option<f32>| {
        let ink = if active && d + 1 == depth { p.accent.alpha(0.46) } else { p.line };
        let x = grid.axis() + grid.offset(d) - 0.5;
        let segment = el().inert().a11y_hidden().w(1.).fill(ink);
        if let Some(end) = end {
            segment.pin(Some(x), Some(start), None, None).h((end - start).max(0.))
        } else {
            segment.pin(Some(x), Some(start), None, Some(0.))
        }
    };
    for d in 0..depth {
        if d + 1 == depth && r.has_children {
            let gap = (7. * size / BASE).round().min(9.);
            line = line.child(guide(d, 0., Some(center - gap))).child(guide(d, center + gap, None).key("guide-lower"));
        } else {
            line = line.child(guide(d, 0., None));
        }
    }
    // Continue under a wrapped parent or a note only if the next visible
    // row really descends into it. Filters can hide all of its children.
    if let Some(start) = branch
        && depth < grid.last
    {
        line = line.child(guide(depth, start, None).key("guide-branch"));
    }
    line
}

struct RowLayout {
    font: TextStyle,
    h: f32,
    top: f32,
    section_gap: f32,
    room: f32,
    summary_space: Option<(Summary, f32)>,
}

fn row_layout(s: &State, r: &RowView, m: Metrics, grid: Grid, i: usize, query: bool) -> RowLayout {
    let title = matches!(r.kind.as_str(), "h1" | "h2" | "h3");
    let size = s.prefs.font_size;
    let font = body_font(r, size);
    let lead = font.line_height;
    let first = if query { crate::query::chip_height(size, m.touch) } else { lead };
    let h = row_height(&s.prefs, lead).max(if m.touch { 44. } else { first });
    // Heading spacing is part of the row. Margins would cut through a
    // selection and its ancestor guides.
    let section_gap = if title && i > 0 { (size * if s.prefs.compact { 0.2 } else { 0.5 }).round() } else { 0. };
    let top = (h - first) * 0.5;
    let padding = match r.kind.as_str() {
        "code" => 20.,
        "quote" => 12.,
        _ => 0.,
    };
    let available = grid.body_width(r.depth) - padding;
    let summary_space = summary_space(s, r, i, m, available);
    let room = available - summary_space.map_or(0., |(_, width)| width);
    RowLayout { font, h, top, section_gap, room, summary_space }
}

fn item(s: &State, r: &RowView, p: Palette, m: Metrics, i: usize) -> El {
    let active = s.editing.as_deref() == Some(r.id.as_str());
    let selected = s.selected.contains(&r.id);
    let hot = active || s.hover.as_deref() == Some(&r.id);
    let title = matches!(r.kind.as_str(), "h1" | "h2" | "h3");
    let size = s.prefs.font_size;
    let grid = m.outline_grid(size);
    let query = crate::query::view(s, r, p, m);
    let RowLayout { h, top, section_gap, room, summary_space, .. } = row_layout(s, r, m, grid, i, query.is_some());
    // Guide counts change on indent, filtering and folding. Keep the editing
    // subtree's path independent of those inert siblings, including during IME.
    let mut body = col().key("row-body").min_w(0.).grow(1.).shrink().pt(top).pb(top);
    if r.kind == "code" {
        body = body.radius(5.).fill(if selected { p.text.alpha(0.04) } else { p.rail }).px(10.);
    }
    if r.kind == "quote" {
        body = body.pl(12.).child(el().pin(Some(0.), Some(4.), None, Some(4.)).w(2.5).radius(1.).fill(p.selected));
    }
    if let Some(info) = &r.image {
        body = body.child(crate::picture::picture(s, &r.id, info, p, room).key("picture").mb(6.));
    }
    let main = query.map(|q| q.key("inline-query")).unwrap_or_else(|| editor(s, p, m, &r.id, &r.text, Field::Text(r), room));
    body = body.child(main);
    if !r.note.is_empty() || active && s.note_mode {
        body = body.child(editor(s, p, m, &r.id, &r.note, Field::Note, room).mt(2.));
    }

    let id: Rc<str> = r.id.as_str().into();
    let hover = Rc::clone(&id);
    let measured = Rc::clone(&id);
    // Keep the mounted tree item addressable by its full ID. Only the
    // virtualizer's wrapper needs the packed key.
    let line = row().key(if s.virtualized() { r.id.clone() } else { s.row_key(&id) });
    let mut line = line
        .on_layout_tx(move |s: &mut State, [_, y, _, h], tx| {
            let index = if s.rows.get(i).is_some_and(|r| r.id == measured.as_ref()) {
                Some(i)
            } else {
                s.row_by_id.get(measured.as_ref()).copied()
            };
            if index.is_some_and(|i| s.heights.measured(i, y, h)) {
                tx.instant();
            } else {
                tx.live_only();
            }
        })
        .w_full()
        .role("treeitem")
        .level(u32::from(r.depth) + 1)
        .focus_selected(selected)
        .pt(section_gap)
        .on_hover_change(move |s: &mut State, on, _| {
            if on {
                s.hover = Some(hover.to_string());
            } else if s.hover.as_deref() == Some(hover.as_ref()) {
                s.hover = None;
            }
        })
        .on_secondary_press(move |s: &mut State, _, tx: &mut Tx| s.open(Panel::Row(id.to_string()), tx));
    if selected {
        line = line.corners(selection_corners(s, i)).fill(p.tint);
    } else if active || s.reading_match.as_deref() == Some(r.id.as_str()) {
        line = line.radius(5.).fill(p.accent.alpha(if p.dark { 0.075 } else { 0.036 }));
    }
    if r.has_children {
        line = line.expanded(!r.collapsed);
    }
    let branch = s.rows.get(i + 1).filter(|next| next.depth > r.depth).map(|_| section_gap + h);
    line = guides(line, grid, r, p, active, section_gap + h * 0.5, branch, size);
    let mut disclosure = fold(s, r, p, grid, h);
    if title && r.has_children {
        disclosure = crate::reorder::grip(disclosure, s, r, p, m);
    }
    line =
        line.child(disclosure.ml(grid.offset(r.depth)).mr(2.)).child(marker(s, r, p, m, grid, h, hot || selected)).child(body.ml(grid.gap));
    if let Some(space) = summary_space {
        line = line.child(summary(s, r, i, p, space, h));
    }
    if !m.narrow {
        line = line.child(row_controls(s, r, p, m, grid, h, hot));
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
        .children((!s.reading_mode).then_some(button))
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
    let size = s.prefs.font_size;
    let grid = m.outline_grid(size);
    let mut paper = m.column().min_h((m.height - 60.).max(0.)).pt(if small { 12. } else { (m.height * 0.036).clamp(18., 42.) });
    let inset = if m.narrow || s.trash { 8. } else { grid.text_start() };
    let room = (m.reading - inset - 8.).max(48.);
    let title = match &s.root {
        Some(id) if !s.trash => editor(s, p, m, id, s.title_raw(), Field::Title, room),
        _ => text(s.title()).font(title_font(size, m.narrow)).color(p.text).w_full(),
    };
    let mut section = col().key("page-title").w_full().pl(inset).pr(8.).pb(if small { 12. } else { 18. }).child(title);
    if let Some(id) = &s.root
        && (!s.page_text(true).is_empty() || s.note_mode && s.editing == s.root)
    {
        section = section.child(editor(s, p, m, id, s.page_text(true), Field::Note, room).mt(7.));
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
        let (keys, heights) = s.heights.prepare(s, m, grid);
        let document = s.doc.ws.tree.instance_id();
        let mut rows = col().key("lines").role("tree").label(s.tr("Outline", "大纲")).w_full();
        if s.virtualized() {
            let layout = s.heights.bands(s.rows.len());
            if layout.version().is_some() {
                rows = rows.instant_changes();
            }
            rows = rows
                .growth(GrowthSpec::default())
                .virtual_rows_key_with(
                    layout.count(),
                    body_height(&s.prefs).max(if m.touch { 44. } else { 0. }),
                    move |s: &State, i, emit| emit(key::VirtualKey::new(s.rows[layout.range(i).start].node).as_str()),
                    move |s: &State, i| layout.build(s, p, m, i),
                )
                .virtual_rows_version((document, keys, layout.version()))
                .virtual_rows_append_only()
                .virtual_row_heights(move |s: &State, i| s.heights.sum(layout.range(i)))
                .virtual_row_heights_version((document, heights, layout.version()));
        } else {
            for (i, r) in s.rows.iter().enumerate() {
                rows = rows.child(item(s, r, p, m, i));
            }
        }
        paper = paper.child(rows);
        let footer = if s.prefs.typewriter_mode { crate::typewriter::footer(m.height) } else { 44. };
        if s.reading_mode {
            paper = paper.child(el().w_full().min_h(44.).grow(1.));
        } else if s.filter.is_empty() {
            let placeholder = s.tr("Start writing, or type / for commands", "直接书写，或输入 / 查看命令");
            let mut area = col()
                .key("add-item")
                .role("button")
                .label(s.tr("Write here", "在此书写"))
                .w_full()
                .cursor(rune::Cursor::Text)
                .grow(1.)
                .min_h(footer)
                .pt(if m.touch { 10. } else { 6. })
                .on_press(State::write_here);
            if s.rows.is_empty() {
                let dot = (6. * size / BASE).round();
                area = area.child(
                    row()
                        .center_y()
                        .gap(grid.gap)
                        .pl(grid.fold + 2.)
                        .child(el().w(grid.marker).center().child(el().size(dot, dot).radius(dot * 0.5).fill(p.faint)))
                        .child(text(placeholder).font(scaled(size, BASE, 24., 400.)).color(p.faint).shrink().wrap()),
                );
            }
            paper = paper.child(area);
        } else if s.prefs.typewriter_mode {
            paper = paper.child(el().h(footer));
        }
        if s.filter.is_empty()
            && let Some(group) = references(s, p)
        {
            paper = paper.child(group);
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
        .on_layout_tx(|s: &mut State, [_, y, _, h], tx| {
            s.heights.viewport(y, h);
            tx.live_only();
        })
        .on_scroll_offset_state(|s: &mut State, pos, tx| {
            s.page_scroll = pos.offset[1];
            tx.live_only();
        })
        .child(col().w_full().items_center().px(m.gutter).child(paper))
}
