//! Row selection keeps two visible IDs. The fixed anchor and moving head
//! survive reordering, while the set also supports noncontiguous picks.
use super::{Key, KeyEvent, Mods, NodeId, State, Tx, api};
use std::collections::HashMap;

// Indent and outdent change the virtual key of a row inside a mirror.
// Match only within the same occurrence, never a second mirror or the source.
fn aliases<'a>(
    rows: &'a [crate::outline::RowView],
    root: Option<&'a str>,
    tree: &'a flowie_core::Tree,
) -> impl Iterator<Item = ((&'a str, NodeId), &'a str)> {
    let mut mirrors: Vec<(u16, &str)> = Vec::new();
    rows.iter().filter_map(move |row| {
        while mirrors.last().is_some_and(|(depth, _)| *depth >= row.depth) {
            mirrors.pop();
        }
        let parent = mirrors.last().map(|&(_, id)| id).or(root);
        if row.is_mirror {
            mirrors.push((row.depth, &row.id));
        }
        let parent = parent?;
        let id = row.id.parse::<NodeId>().ok()?;
        id.is_virtual().then(|| ((parent, tree.resolve(id)), row.id.as_str()))
    })
}

impl State {
    pub(crate) fn clear_selection(&mut self) {
        self.selected.clear();
        self.selection_head = None;
        self.selection_anchor = None;
        self.touch_more = false;
    }

    pub(crate) fn retain_selection(&mut self, previous: &[crate::outline::RowView]) {
        if self.selected.is_empty() {
            return;
        }
        let tree = &self.doc.ws.tree;
        if self
            .selected
            .iter()
            .any(|id| !self.row_by_id.contains_key(id) && id.parse::<NodeId>().is_ok_and(|node| node.is_virtual() && tree.contains(node)))
        {
            let root = self.root.as_deref();
            let missing: HashMap<_, _> = aliases(previous, root, tree)
                .filter(|&(_, key)| self.selected.contains(key) && !self.row_by_id.contains_key(key))
                .collect();
            for (alias, key) in aliases(&self.rows, root, tree) {
                let Some(&old) = missing.get(&alias) else { continue };
                self.selected.insert(key.to_owned());
                if self.selection_anchor.as_deref() == Some(old) {
                    self.selection_anchor = Some(key.to_owned());
                }
                if self.selection_head.as_deref() == Some(old) {
                    self.selection_head = Some(key.to_owned());
                }
            }
        }
        self.selected.retain(|id| self.row_by_id.contains_key(id));
        if self.selected.is_empty() {
            self.clear_selection();
            return;
        }
        if self.selected_index(self.selection_anchor.as_ref()).is_none() {
            self.selection_anchor = self.rows.iter().find(|r| self.selected.contains(&r.id)).map(|r| r.id.clone());
        }
        if self.selected_index(self.selection_head.as_ref()).is_none() {
            self.selection_head = self.rows.iter().rev().find(|r| self.selected.contains(&r.id)).map(|r| r.id.clone());
        }
    }

    pub(crate) fn select_all_rows(&mut self, tx: &mut Tx) {
        if self.reading_mode {
            return;
        }
        self.settle();
        self.selected = self.rows.iter().map(|r| r.id.clone()).collect();
        self.selection_anchor = self.rows.first().map(|r| r.id.clone());
        self.selection_head = self.rows.last().map(|r| r.id.clone());
        tx.blur();
    }

    fn selected_index(&self, id: Option<&String>) -> Option<usize> {
        self.row_by_id.get(id.filter(|&id| self.selected.contains(id))?).copied()
    }

    fn set_range(&mut self, anchor: usize, head: usize) {
        self.selection_anchor = Some(self.rows[anchor].id.clone());
        self.selection_head = Some(self.rows[head].id.clone());
        self.selected.clear();
        self.selected.extend(self.rows[anchor.min(head)..=anchor.max(head)].iter().map(|r| r.id.clone()));
    }

    pub(crate) fn select(&mut self, id: &str, extend: bool, tx: &mut Tx) {
        if self.reading_mode {
            return;
        }
        let editing = self.editing.clone();
        self.find = None;
        self.settle();
        tx.blur();
        let Some(&head) = self.row_by_id.get(id) else { return };
        if extend {
            let anchor = self
                .selected_index(self.selection_anchor.as_ref())
                .or_else(|| editing.as_ref().and_then(|id| self.row_by_id.get(id).copied()))
                .unwrap_or(head);
            self.set_range(anchor, head);
        } else {
            let anchor = if self.selected.remove(id) {
                self.selected
                    .iter()
                    .filter_map(|k| self.row_by_id.get(k))
                    .min_by_key(|i| (i.abs_diff(head), **i))
                    .map(|&i| self.rows[i].id.clone())
            } else {
                self.selected.insert(id.into());
                Some(id.into())
            };
            self.selection_head.clone_from(&anchor);
            self.selection_anchor = anchor;
        }
    }

    pub(super) fn reveal_row(&self, id: &str, tx: &mut Tx) {
        tx.scroll_into_view_in("page-scroll", self.row_key(id));
    }

    /// New siblings have real IDs even when the user is looking at a mirror.
    /// Rebuild the visible key under the same occurrence of the parent.
    pub(super) fn virtual_parent(&self, id: &str) -> Option<NodeId> {
        if !id.parse::<NodeId>().ok()?.is_virtual() {
            return None;
        }
        let i = *self.row_by_id.get(id)?;
        let depth = self.rows[i].depth;
        let parent = self.rows[..i].iter().rev().find(|r| r.depth < depth).map(|r| &r.id).or(self.root.as_ref())?;
        parent.parse().ok()
    }

    pub(super) fn select_created(&mut self, ids: Vec<String>) {
        self.selection_anchor = ids.first().cloned();
        self.selection_head = ids.last().cloned();
        self.selected = ids.into_iter().collect();
    }

    pub(super) fn duplicate_selected(&mut self, ids: &[String]) -> Result<api::EditOutcome, api::Error> {
        let roots = self.doc.block_roots(ids, None)?;
        let out = self.doc.duplicate_many(&roots)?;
        if !out.ids.is_empty() {
            let copies = roots
                .iter()
                .zip(out.ids)
                .map(|(src, copy)| {
                    if let Some(parent) = self.virtual_parent(src)
                        && let Ok(real) = copy.parse()
                    {
                        return flowie_core::tree::virtual_id(parent, real).to_string();
                    }
                    copy
                })
                .collect();
            self.select_created(copies);
        }
        Ok(out.outcome)
    }

    pub(super) fn select_from_editor(&mut self, id: &str, up: bool, tx: &mut Tx) {
        let head = self.adjacent(id, up).filter(|next| self.root.as_ref() != Some(next)).unwrap_or_else(|| id.to_owned());
        self.select(&head, true, tx);
        self.reveal_row(&head, tx);
    }

    fn page_row(&self, index: usize, down: bool) -> usize {
        self.heights
            .page_target(index, down)
            .unwrap_or_else(|| if down { (index + 1).min(self.rows.len() - 1) } else { index.saturating_sub(1) })
    }

    pub(super) fn page_from_editor(&mut self, id: &str, down: bool, extend: bool, tx: &mut Tx) {
        let Some(&start) = self.row_by_id.get(id) else { return };
        let target = self.page_row(start, down);
        let head = self.rows[target].id.clone();
        if extend {
            self.select(&head, true, tx);
            self.reveal_row(&head, tx);
        } else {
            let column = self.current_focus().map_or(0, |f| f.start);
            self.focus(&head, false, Some((column, column)), tx);
        }
    }

    fn move_selection(&mut self, key: &Key, shift: bool, tx: &mut Tx) {
        let Some(head) = self
            .selected_index(self.selection_head.as_ref())
            .or_else(|| self.selected.iter().filter_map(|id| self.row_by_id.get(id)).min().copied())
        else {
            return;
        };
        let target = match key {
            Key::Up if head > 0 => head - 1,
            Key::Down if head + 1 < self.rows.len() => head + 1,
            Key::Home => 0,
            Key::End => self.rows.len() - 1,
            Key::PageUp | Key::PageDown => self.page_row(head, *key == Key::PageDown),
            Key::Enter => {
                self.focus(&self.rows[head].id.clone(), false, None, tx);
                return;
            }
            _ => return,
        };
        let anchor = if shift { self.selected_index(self.selection_anchor.as_ref()).unwrap_or(head) } else { target };
        self.set_range(anchor, target);
        self.reveal_row(&self.rows[target].id, tx);
    }

    // Resolve roots before folding so selected descendants keep their saved
    // state. One journal step covers every branch, including inline searches.
    pub(crate) fn fold_selected(&mut self, collapsed: bool, tx: &mut Tx) {
        let ids: Vec<_> = self.selected.iter().cloned().collect();
        let roots = match self.doc.block_roots(&ids, self.root.as_deref()) {
            Ok(roots) => roots,
            Err(err) => {
                self.error = Some(err.to_string());
                return;
            }
        };
        if !self.filter.is_empty() {
            self.search_fold(roots.iter().map(String::as_str), collapsed, tx);
            return;
        }
        self.resume_saved_folds();
        let ws = &mut self.doc.ws;
        let before = ws.tree.revision();
        for id in roots.iter().filter_map(|s| s.parse().ok()) {
            if ws.tree.has_children(ws.tree.source(id)) || ws.tree.is_inline_query(id) {
                ws.tree.set_collapsed(id, collapsed);
            }
        }
        if ws.tree.revision() != before {
            ws.commit_with_imports(None, None, None);
            self.finish_caret(None, tx);
        }
    }

    pub(super) fn selection_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        match e.key {
            Key::Backspace | Key::Delete if e.mods.is_empty() => self.selected_action("delete", tx),
            Key::Up | Key::Down | Key::Home | Key::End | Key::PageUp | Key::PageDown | Key::Enter
                if tx.focused().is_none() && (e.mods.is_empty() || e.mods == Mods::SHIFT) =>
            {
                self.move_selection(&e.key, e.mods.shift, tx);
            }
            _ => return false,
        }
        true
    }
}
