//! In-page filtering lives in the header. It uses the same query language as the
//! outline, but never navigates away or records a history item per keystroke.
use crate::{
    State,
    chrome::{Metrics, action, control},
    overlays::{Action, Panel},
    styles::{Palette, font, icon},
};
use flowie_core::NodeId;
use flowie_doc::api::FocusView;
use rune::{Align, El, EnterKeyHint, InputMode, Key, KeyEvent, TextEdit, TextHighlight, Tx, row, text, text_input};
use std::{collections::HashSet, sync::Arc};

const FIELD: &str = "find-query";
mod searches;
mod sticky;
pub(crate) use sticky::SearchView;

pub(crate) struct Find {
    pub(crate) input: TextEdit,
    origin: crate::state::Location,
    old_expanded: Arc<HashSet<NodeId>>,
    old_sticky: Arc<HashSet<NodeId>>,
    caret: Option<FocusView>,
    note: bool,
}

fn next_hit(hits: &[usize], current: Option<usize>, forward: bool) -> Option<usize> {
    if forward {
        let next = current.map_or(0, |i| hits.partition_point(|&hit| hit <= i));
        hits.get(next).or_else(|| hits.first()).copied()
    } else {
        let end = current.map_or(hits.len(), |i| hits.partition_point(|&hit| hit < i));
        hits[..end].last().or_else(|| hits.last()).copied()
    }
}

impl State {
    pub(crate) fn find_here(&mut self, tx: &mut Tx) {
        tx.instant();
        if self.trash {
            self.open(Panel::Search, tx);
            return;
        }
        if self.find.is_none() {
            let mut input = TextEdit::new(&self.filter);
            input.set_selection(0, input.text.len());
            let start = Find {
                input,
                origin: self.here(),
                old_expanded: self.search_expanded.clone(),
                old_sticky: self.search_sticky.clone(),
                caret: self.current_focus(),
                note: self.note_mode,
            };
            self.settle();
            self.drawer = false;
            self.clear_selection();
            self.toast = None;
            self.find = Some(start);
        }
        tx.focus(FIELD, false);
    }

    pub(crate) fn update_find(&mut self, tx: &mut Tx) {
        tx.instant();
        let Some(search) = self.find.as_ref() else { return };
        let input = &search.input;
        if input.is_composing() || input.text.trim() == self.filter {
            return;
        }
        self.filter = input.text.trim().to_owned();
        self.reading_match = None;
        self.search_expanded = Arc::default();
        self.search_sticky = Arc::default();
        self.refresh(false);
        self.page_scroll = 0.;
        tx.scroll_to_instant("page-scroll", 0., 0.);
    }

    pub(crate) fn cancel_find(&mut self, tx: &mut Tx) {
        tx.instant();
        let Some(f) = self.find.take() else { return };
        self.filter = f.origin.filter;
        self.search_expanded = f.old_expanded;
        self.search_sticky = f.old_sticky;
        self.refresh(false);
        tx.blur();
        if let Some(at) = f.caret {
            self.focus(&at.id, f.note, Some((at.start, at.end)), tx);
        } else {
            self.restore_scroll(f.origin.scroll, f.origin.anchor, tx);
        }
    }

    fn keep_filter(&mut self, tx: &mut Tx) {
        if self.find.as_ref().is_none_or(|f| f.input.is_composing()) {
            return;
        }
        self.update_find(tx);
        let Some(f) = self.find.take() else { return };
        if self.filter == f.origin.filter {
            if self.remember_search(&f.input.text) {
                self.save_preferences();
            }
            tx.blur();
            return;
        }
        self.filter_from(self.filter.clone(), f.origin, tx);
    }

    /// Skip unmatched ancestors and explicitly opened children. A row's
    /// searchable content can be owned by the source of a mirror.
    pub(crate) fn jump_match(&mut self, forward: bool, tx: &mut Tx) {
        if self.filter.is_empty() || self.rows.is_empty() {
            return;
        }
        let query = self.doc.parse_query(&self.filter);
        let current = self
            .editing
            .as_ref()
            .or(self.selection_head.as_ref())
            .or(self.reading_match.as_ref())
            .and_then(|id| self.row_by_id.get(id))
            .copied();
        if let Some(hits) = self.row_by_id.matches(&self.doc, self.root.as_deref(), &query) {
            if let Some(index) = next_hit(hits, current, forward) {
                let id = self.rows[index].id.clone();
                self.focus(&id, false, Some((0, 0)), tx);
            }
            return;
        }
        // Live edits, time-relative filters and metadata changes can invalidate
        // search roles without rebuilding the rows currently on screen.
        let tree = &self.doc.ws.tree;
        let now = flowie_core::tree::now_millis();
        let mut scratch = flowie_core::search::SearchScratch::default();
        let n = self.rows.len();
        let start = current.unwrap_or(if forward { n - 1 } else { 0 });
        for step in 1..=n {
            let i = if forward { (start + step) % n } else { (start + n - step) % n };
            let row = &self.rows[i];
            let Ok(id) = row.id.parse() else { continue };
            let Some(source) = tree.get(tree.source(id)) else { continue };
            if query.matches_with(source, now, &mut scratch) {
                let id = row.id.clone();
                self.focus(&id, false, Some((0, 0)), tx);
                return;
            }
        }
    }

    // Search always shows matching rows and their ancestors. The disclosure
    // adds nearby context without changing saved folds or the undo journal.
    pub(crate) fn search_fold<'a>(&mut self, ids: impl IntoIterator<Item = &'a str>, collapsed: bool, tx: &mut Tx) {
        let tree = &self.doc.ws.tree;
        let expanded = Arc::make_mut(&mut self.search_expanded);
        let mut changed = false;
        for id in ids {
            let Ok(node) = id.parse() else { continue };
            if !tree.contains(node) {
                continue;
            }
            let source = tree.source(node);
            if !tree.has_children(source) && !tree.is_inline_query(node) {
                continue;
            }
            if collapsed {
                changed |= expanded.remove(&node);
                changed |= expanded.remove(&source);
            } else {
                changed |= expanded.insert(node);
            }
        }
        if changed {
            tx.instant();
            self.refresh(false);
        }
    }

    pub(crate) fn find_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        if self.find.as_ref().is_none_or(|f| f.input.is_composing()) {
            return false;
        }
        if e.key == Key::Escape {
            self.cancel_find(tx);
            return true;
        }
        match Action::from_event(self, e, tx) {
            Some(action @ (Action::FindNext | Action::FindPrevious)) if !self.filter.is_empty() => {
                self.keep_filter(tx);
                self.jump_match(action == Action::FindNext, tx);
            }
            Some(Action::FindHere) => {
                if let Some(f) = &mut self.find {
                    f.input.set_selection(0, f.input.text.len())
                }
                tx.focus(FIELD, false);
            }
            Some(action @ (Action::Search | Action::Commands)) => {
                self.cancel_find(tx);
                self.open(if action == Action::Commands { Panel::Commands } else { Panel::Search }, tx)
            }
            _ if e.key == Key::Enter && e.mods.is_empty() => self.keep_filter(tx),
            _ => return false,
        }
        true
    }
}

pub(crate) fn bar(s: &State, f: &Find, p: Palette, m: Metrics) -> El {
    let tight = m.width < 320.;
    let name = s.tr("Find on this page", "在当前页查找");
    let query = text_input(&f.input, font(15., 450.))
        .key(FIELD)
        .role("searchbox")
        .label(name)
        .autofocus()
        .single_line()
        .input_mode(InputMode::Search)
        .enter_key_hint(EnterKeyHint::Done)
        .placeholder(name, p.muted)
        .color(p.text)
        .caret(p.accent, p.tint)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .h(39.)
        .align_y(Align::Center)
        .on_edit_opt(|s: &mut State| s.find.as_mut().map(|f| &mut f.input))
        .on_input_key(|s: &mut State, ev, _| s.find.as_ref().and_then(|f| crate::edit::composing_key(&f.input, ev)).unwrap_or(false))
        .on_input_change(State::update_find)
        .on_submit(State::keep_filter);
    let mut group = row()
        .w_full()
        .max_w(if tight { m.width } else { m.reading })
        .center_y()
        .gap(if tight { 3. } else { 8. })
        .radius(crate::styles::CONTROL_RADIUS)
        .border(1., p.accent.alpha(0.40))
        .fill(p.paper)
        .pl(if tight { 7. } else { 13. })
        .pr(2.)
        .children((!tight).then(|| icon("list-filter", 17., p.accent)))
        .child(query);
    if m.width >= 450. && !s.filter.is_empty() {
        let n = s.rows.len();
        let count = if s.prefs.zh { format!("显示 {n} 行") } else { format!("{n} visible") };
        group = group.child(text(count).role("status").font(font(13., 450.)).color(p.muted));
    }
    let apply = s.tr("Apply", "筛选");
    let height = if m.touch { 44. } else { 34. };
    if m.width >= 280. && !f.input.is_composing() && !f.input.text.trim().is_empty() && !s.blocked {
        let (name, glyph) = s.search_star(&f.input.text);
        group = group.child(control("find-save", name, glyph, p, m.touch).preserve_focus_on_press(true).on_press(
            |s: &mut State, tx: &mut Tx| {
                let Some(f) = &s.find else { return };
                if !f.input.is_composing() {
                    let query = f.input.text.clone();
                    s.toggle_saved_search(&query);
                    tx.focus(FIELD, false);
                }
            },
        ));
    }
    group = group
        .child(
            action(row().key("find-apply").min_w(44.).h(height).center().px(5.).radius(crate::styles::CONTROL_RADIUS), apply, p)
                .child(text(apply).font(font(14., 560.)).color(p.accent))
                .on_press(State::keep_filter),
        )
        .child(control("find-cancel", s.tr("Cancel", "取消"), "x", p, m.touch).on_press(State::cancel_find));
    row().key("find-header").w_full().h(crate::window::HEADER_HEIGHT).px(if tight { 5. } else { m.gutter }).center().child(group)
}

/// Match presentation uses the raw UTF-8 offsets of the input. Predicate-only
/// queries still filter the outline, without painting pieces of their syntax.
pub(crate) fn emphasize(mut field: El, raw: &str, query: &str, p: Palette) -> El {
    let folded = raw.to_ascii_lowercase();
    let mut left = 30;
    for word in query.split_whitespace().take(8) {
        let word = word.trim_matches('"');
        if word.is_empty() || word.starts_with('-') || word.contains(':') {
            continue;
        }
        for (at, part) in folded.match_indices(&word.to_ascii_lowercase()) {
            field = field.text_highlight(TextHighlight::new(at..at + part.len(), p.accent.alpha(0.18)).radius(3.));
            left -= 1;
            if left == 0 {
                return field;
            }
        }
    }
    field
}
