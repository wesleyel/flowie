//! An inline search is an ordinary editable outline row. Its read view
//! substitutes a chip and a page of hits for the stored expression.
use crate::{
    State,
    chrome::{Metrics, action, control},
    outline::{RowView, checkbox},
    overlays::Panel,
    styles::{Palette, font, icon},
};
use flowie_core::{BlockKind, NodeId, ROOT, markup, tree::now_millis};
use flowie_doc::utf16::to_utf16;
use rune::{El, Tx, col, el, row, text};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

mod model;
#[cfg(test)]
mod tests;
use model::{Cache, PAGE_SIZE};

#[derive(Default)]
pub(crate) struct Queries {
    cache: RefCell<Cache>,
    clock: Cell<Option<(u64, u64, bool)>>,
    // Two copies of a search may show different pages.
    pages: HashMap<NodeId, (String, usize)>,
}

impl Queries {
    // Virtual rows may be built after the root view returns. Check the
    // document's query index, never the entire list on every frame.
    fn timed(&self, tree: &flowie_core::Tree) -> bool {
        let version = (tree.instance_id(), tree.revision());
        if let Some((id, rev, timed)) = self.clock.get()
            && (id, rev) == version
        {
            return timed;
        }
        let timed = tree.inline_query_sources().any(|id| {
            let raw = &tree.content(id).text;
            if !raw.contains(':') {
                return false;
            }
            let lower = raw.to_ascii_lowercase();
            ["changed:", ":today", ":tomorrow", ":yesterday"].iter().any(|part| lower.contains(part))
        });
        self.clock.set(Some((version.0, version.1, timed)));
        timed
    }

    pub(crate) fn schedule(&self, tree: &flowie_core::Tree, cx: &rune::Cx<State>) {
        if self.timed(tree) {
            let now = cx.unix_ms();
            cx.wake_at_unix(now.saturating_add(model::TIME_BUCKET - now.rem_euclid(model::TIME_BUCKET)));
        }
    }

    pub(crate) fn retain(&mut self, tree: &flowie_core::Tree) {
        self.pages
            .retain(|&id, (expr, _)| tree.is_inline_query(id) && markup::parse_inline_query(&tree.content(id).text) == Some(expr.as_str()));
    }
}

fn snippet(s: &State, id: NodeId) -> String {
    if id == ROOT {
        return s.tr("Home", "首页").into();
    }
    let node = s.doc.ws.tree.content(id);
    for raw in [&node.text, &node.note] {
        let plain = markup::plain_text_cow(raw);
        if let Some(line) = plain.lines().map(str::trim).find(|line| !line.is_empty()) {
            return line.to_owned();
        }
    }
    s.tr("Untitled", "未命名").into()
}

fn locate(s: &mut State, id: NodeId, tx: &mut Tx) {
    let tree = &s.doc.ws.tree;
    let Some(node) = tree.get(id) else { return };
    let parent = node.parent;
    let key = id.to_string();
    if parent == ROOT || tree.has_children(id) || (s.doc.hide_completed() && node.completed) {
        s.go(Some(key), tx);
    } else {
        s.go(Some(parent.to_string()), tx);
        s.focus(&key, false, None, tx);
    }
}

#[derive(Clone, Copy)]
struct Task {
    document: u64,
    id: NodeId,
    checked: bool,
}

impl Task {
    fn toggle(self, s: &mut State, tx: &mut Tx) {
        let tree = &s.doc.ws.tree;
        if tree.instance_id() != self.document
            || !tree.contains(self.id)
            || !tree.get(self.id).is_some_and(|node| node.mirror == ROOT && node.kind == BlockKind::Todo && node.completed == self.checked)
        {
            return;
        }
        // The target can live on another page, outside s.rows.
        let result = s.doc.set_completed(&self.id.to_string(), !self.checked);
        s.finish_edit(result, tx);
    }
}

fn hit(s: &State, owner: NodeId, id: NodeId, p: Palette, touch: bool, source: Option<&str>) -> El {
    let tree = &s.doc.ws.tree;
    let node = tree.node(id);
    let size = (s.prefs.font_size - 2.).max(12.);
    let height = if touch { 44. } else { (size * 1.6 + 4.).round() };
    let marker = el().size(if touch { 44. } else { height }, height).center();
    let title = snippet(s, id);
    let marker = if node.kind == BlockKind::Todo {
        let task = Task { document: tree.instance_id(), id, checked: node.completed };
        let name = if node.completed { s.tr("Reopen task", "重新打开待办") } else { s.tr("Complete task", "完成待办") };
        action(marker.key(format!("query-check-{owner}-{id}")).radius(4.), name, p)
            .role("checkbox")
            .description(title.clone())
            .checked(node.completed)
            .preserve_focus_on_press(true)
            .child(checkbox(p, node.completed, s.prefs.font_size))
            .on_press(move |s: &mut State, tx: &mut Tx| task.toggle(s, tx))
    } else {
        marker.child(el().size(5., 5.).radius(2.5).fill(p.muted))
    };
    let mut link =
        action(row().key(format!("query-hit-{owner}-{id}")).h(height).min_w(0.).grow(1.).center_y().gap(8.).px(3.).radius(4.), &title, p)
            .child(text(title).font(font(size, 400.)).color(if node.completed { p.faint } else { p.text }).grow(1.).min_w(0.).truncate())
            .on_press(move |s: &mut State, tx: &mut Tx| locate(s, id, tx));
    if let Some(label) = source {
        link =
            link.child(text(label.to_owned()).font(font(size - 1., 400.)).color(p.muted).max_w(148.).truncate().help_when_truncated(label));
    }
    row().w_full().min_w(0.).center_y().child(marker).child(link)
}

fn footer(s: &State, owner: NodeId, expr: &str, page: usize, total: usize, p: Palette, touch: bool) -> El {
    let pages = total.div_ceil(PAGE_SIZE);
    let turn = |next: bool| {
        let (name, glyph, hint, disabled) = if next {
            ("next", "chevron-right", s.tr("Next results", "下一页结果"), page + 1 >= pages)
        } else {
            ("prev", "chevron-left", s.tr("Previous results", "上一页结果"), page == 0)
        };
        let expr = expr.to_string();
        control(&format!("query-{name}-{owner}"), hint, glyph, p, touch)
            .disabled(disabled)
            .opacity(if disabled { 0.38 } else { 1. })
            .on_press(move |s: &mut State, tx: &mut Tx| {
                let page = if next { page + 1 } else { page.saturating_sub(1) };
                s.queries.pages.insert(owner, (expr.clone(), page));
                s.layout_revision = s.layout_revision.wrapping_add(1);
                tx.instant();
                let key = if s.virtualized() { s.row_key(&owner.to_string()) } else { format!("query-{owner}") };
                tx.scroll_into_view_in("page-scroll", key);
            })
    };
    let first = page * PAGE_SIZE + 1;
    let end = ((page + 1) * PAGE_SIZE).min(total);
    let caption = format!("{first}–{end} / {total}");
    let expr = expr.to_owned();
    let search = action(
        row().key(format!("query-all-{owner}")).h(if touch { 44. } else { 32. }).min_w(0.).grow(1.).center_y().gap(5.).px(4.).radius(4.),
        s.tr("Search the whole notebook", "在全库搜索中查看"),
        p,
    )
    .child(icon("search", 13., p.muted))
    .child(text(caption).font(font(12., 450.)).color(p.muted).min_w(0.).shrink().truncate())
    .on_press(move |s: &mut State, tx: &mut Tx| {
        s.open(Panel::Search, tx);
        s.overlay.search_for(&expr);
    });
    row().w_full().center_y().child(search).child(turn(false)).child(turn(true))
}

pub(crate) fn chip_height(body_size: f32, touch: bool) -> f32 {
    let size = (body_size - 2.).max(12.);
    if touch { 40. } else { (size * 1.5 + 4.).round().max(24.) }
}

fn chip(s: &State, r: &RowView, expr: &str, total: usize, p: Palette, touch: bool) -> El {
    let id = r.id.clone();
    let edit = id.clone();
    let collapsed = r.collapsed;
    let label = if expr.is_empty() { s.tr("Enter a query", "输入查询条件") } else { expr };
    let size = (s.prefs.font_size - 2.).max(12.);
    let height = chip_height(s.prefs.font_size, touch);
    let hint = if collapsed { s.tr("Show results", "展开搜索结果") } else { s.tr("Hide results", "收起搜索结果") };
    let fold = action(el().key(format!("query-fold-{id}")).size(if touch { 40. } else { height }, height).center().radius(6.), hint, p)
        .expanded(!collapsed)
        .child(icon("search", 13., p.muted))
        .on_press(move |s: &mut State, tx: &mut Tx| s.collapse(&id, !collapsed, tx));
    let mut change = action(
        row().key(format!("query-{edit}")).h(height).min_w(0.).shrink().center_y().gap(5.).pr(8.).radius(5.),
        if s.reading_mode { hint } else { s.tr("Edit inline search", "编辑内联搜索") },
        p,
    )
    .description(label)
    .child(text(label.to_owned()).color(p.text).font(font(size, 420.)).min_w(0.).shrink().truncate().help_when_truncated(label))
    .on_press(move |s: &mut State, tx: &mut Tx| {
        if s.reading_mode {
            s.collapse(&edit, !collapsed, tx);
        } else if tx.mods().shift || tx.mods().cmd || !s.selected.is_empty() {
            s.select(&edit, tx.mods().shift, tx);
        } else if let Some(raw) = s.raw(&edit, false) {
            let at = to_utf16(raw, raw.rfind("}}").unwrap_or(raw.len())) as u32;
            s.focus(&edit, false, Some((at, at)), tx);
        }
    });
    if !expr.is_empty() {
        change = change.child(text(format!("· {total}")).font(font(size - 1., 400.)).color(p.muted));
    }
    let pill = row().center_y().min_w(0.).shrink().radius(6.).border(1., p.selected).fill(p.rail).child(fold).child(change);
    row().w_full().child(pill)
}

pub(crate) fn view(s: &State, r: &RowView, p: Palette, m: Metrics) -> Option<El> {
    if r.kind == "code" || (!s.note_mode && s.editing.as_ref() == Some(&r.id)) {
        return None;
    }
    let expr = markup::parse_inline_query(&r.text)?;
    let owner = r.id.parse().ok()?;
    let ids = s.queries.cache.borrow_mut().resolve(&s.doc, owner, expr, now_millis());
    let header = chip(s, r, expr, ids.len(), p, m.touch);
    if r.collapsed || expr.is_empty() {
        return Some(header);
    }
    let page = s.queries.pages.get(&owner).filter(|(q, _)| q == expr).map_or(0, |(_, n)| *n).min(ids.len().saturating_sub(1) / PAGE_SIZE);
    let mut results = col()
        .key(format!("query-results-{owner}"))
        .w_full()
        .min_w(0.)
        .mt(3.)
        .pb(3.)
        .pl(3.)
        .child(el().pin(Some(0.), Some(0.), None, Some(0.)).w(1.).fill(p.line));
    if ids.is_empty() {
        results = results.child(text(s.tr("No matches", "没有符合条件的条目")).font(font(13., 400.)).color(p.muted).px(7.).py(3.).wrap());
    }
    let wide = m.outline_grid(s.prefs.font_size).body_width(r.depth) > 380.;
    let mut previous = None;
    for &id in ids.iter().skip(page * PAGE_SIZE).take(PAGE_SIZE) {
        let parent = s.doc.ws.tree.parent(id);
        let label = (wide && previous != Some(parent)).then(|| snippet(s, parent));
        previous = Some(parent);
        results = results.child(hit(s, owner, id, p, m.touch, label.as_deref()));
    }
    if ids.len() > PAGE_SIZE {
        results = results.child(footer(s, owner, expr, page, ids.len(), p, m.touch));
    }
    Some(col().w_full().min_w(0.).child(header).child(results))
}
