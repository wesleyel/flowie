//! Search results keep their identity when a star is toggled. In particular,
//! pressing Return after saving must still open the highlighted page.
use std::collections::HashSet;

use super::{
    El, FIELD, LIMIT, Palette, ResultItem, State, Target, Tx, bullet, changed, clickable, icon, icon_button, label, result_items, row,
};

pub(super) fn items(s: &State, query: &str) -> Vec<ResultItem> {
    let mut results = Vec::new();
    let mut seen = HashSet::new();
    let needle = query.to_lowercase();
    let mut add = |raw: &str, saved: bool| {
        let q = raw.trim();
        if q.is_empty() || !q.to_lowercase().contains(&needle) || !seen.insert(q.to_owned()) {
            return;
        }
        results.push(ResultItem {
            key: format!("palette-search-{q}"),
            title: q.to_owned(),
            detail: if saved { s.tr("Saved search", "已收藏的搜索") } else { s.tr("Recent search", "最近搜索") }.into(),
            glyph: if saved { "search" } else { "clock" },
            target: Target::Search(q.to_owned()),
        });
    };
    for q in s.doc.saved_searches() {
        add(&q, true);
    }
    if !query.is_empty() {
        results.extend(s.doc.search(query, LIMIT as u32).into_iter().map(|b| bullet(s, b)));
        return results;
    }
    for q in s.prefs.recent_searches.iter().take(12) {
        add(q, false);
    }
    // Recent navigation may include deleted pages or pages also present in
    // quick find. A key must occur at most once in the result list.
    let mut pages = HashSet::new();
    results.extend(
        s.recent
            .iter()
            .take(12)
            .filter_map(|id| s.doc.bullet(id).ok())
            .chain(s.doc.quick_find("", &[], 16))
            .filter(|b| pages.insert(b.id.clone()))
            .take(16)
            .map(|b| bullet(s, b)),
    );
    results
}

fn toggle(s: &mut State, query: &str, tx: &mut Tx) {
    if s.overlay.query.is_composing() {
        return;
    }
    let cursor = s.overlay.cursor;
    let selected = result_items(s).get(cursor).map(|r| r.key.clone());
    s.toggle_saved_search(query);
    s.overlay.results.take();
    let new = result_items(s);
    s.overlay.cursor =
        new.iter().position(|item| Some(&item.key) == selected.as_ref()).unwrap_or_else(|| cursor.min(new.len().saturating_sub(1)));
    tx.focus(FIELD, false);
}

pub(super) fn input_star(s: &State, p: Palette, touch: bool) -> El {
    let (name, glyph) = s.search_star(&s.overlay.query.text);
    icon_button("palette-save", name, glyph, p, touch).preserve_focus_on_press(true).on_press(|s: &mut State, tx: &mut Tx| {
        let query = s.overlay.query.text.clone();
        toggle(s, &query, tx);
    })
}

pub(super) fn row_star(s: &State, p: Palette, query: &str, index: usize, touch: bool) -> El {
    let (name, glyph) = s.search_star(query);
    let query = query.to_owned();
    crate::chrome::control(&format!("palette-star-{index}"), name, glyph, p, touch)
        .preserve_focus_on_press(true)
        .on_press(move |s: &mut State, tx: &mut Tx| toggle(s, &query, tx))
}

pub(super) fn global_button(s: &State, p: Palette, small: bool) -> El {
    let name = s.tr("Search all pages", "搜索所有页面");
    let button = clickable(
        row()
            .key("palette-all")
            .role("button")
            .label(name)
            .help(name)
            .h(36.)
            .center_y()
            .px(10.)
            .gap(6.)
            .radius(crate::styles::CONTROL_RADIUS),
        p,
    )
    .child(icon("search", 15., p.accent))
    .on_press(|s: &mut State, tx: &mut Tx| {
        if !s.overlay.query.is_composing() {
            s.search_outline(s.overlay.query.text.trim().to_owned(), tx);
        }
    });
    if small { button } else { button.child(label(name, 13., 500., p.accent)) }
}

pub(super) fn clear_button(s: &State, p: Palette) -> El {
    let name = s.tr("Clear search history", "清空搜索历史");
    clickable(
        row().key("palette-clear-history").role("button").label(name).h(36.).center_y().px(10.).radius(crate::styles::CONTROL_RADIUS),
        p,
    )
    .child(label(name, 13., 500., p.muted))
    .on_press(|s: &mut State, tx: &mut Tx| {
        s.clear_search_history();
        changed(s, tx);
        tx.focus(FIELD, false);
    })
}
