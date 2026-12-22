//! Undo follows the occurrence the user edited. The same physical record can
//! be visible as an original and through several mirrors on the same page.
use super::{Caret, NodeId, ROOT, State, Tx, to_utf16};

#[cfg(test)]
mod tests;

impl State {
    /// A completion hides every occurrence of its source, including their
    /// descendants. Use the old visible order before the projection changes.
    pub(super) fn completion_caret(&self, before: Caret, source: NodeId) -> Option<Caret> {
        let tree = &self.doc.ws.tree;
        let Some(&at) = self.row_by_id.get(&before.node.to_string()) else { return Some(before) };
        let same = |i: usize| self.rows[i].id.parse().is_ok_and(|id| tree.source(id) == source);
        // A checkbox can belong to an ancestor of the active editor. Walk
        // only its displayed ancestry, since a mirror's physical one differs.
        let hiding_branch = |index: usize| {
            let mut i = index;
            loop {
                if same(i) {
                    return Some(i);
                }
                if self.rows[i].depth == 0 {
                    return None;
                }
                i = self.branches[..i].iter().rposition(|branch| branch.end > i)?;
            }
        };
        let Some(mut left) = hiding_branch(at) else { return Some(before) };
        let mut right = self.branches[left].end;
        while right < self.rows.len() && same(right) {
            right = self.branches[right].end;
        }
        if let Some(next) = self.rows.get(right) {
            return Some(Caret::text(next.id.parse().ok()?, 0));
        }
        // The preceding row might itself be the last child of a mirror
        // that has just disappeared. Skip the whole hidden branch.
        while let Some(i) = left.checked_sub(1) {
            if let Some(hidden) = hiding_branch(i) {
                left = hidden;
            } else {
                return Some(Caret::text(self.rows[i].id.parse().ok()?, 0));
            }
        }
        None
    }

    /// Rune sends the text change before the subsequent selection change.
    /// Keep the previous focus endpoint (including the direction of a range).
    pub(crate) fn remember_input_caret(&mut self) {
        let Some(node) = self.editing.as_deref().and_then(|id| id.parse().ok()) else { return };
        let Some(edit) = self.field_key.as_ref().and_then(|key| self.fields.get(key)) else { return };
        if !edit.is_composing() {
            self.input_caret = Some(Caret { node, offset: edit.focus, in_note: self.note_mode });
        }
    }

    /// A fold can hide the active editor. Record both endpoints before the
    /// projection drops the child, including its note flag and virtual ID.
    pub(super) fn finish_fold(&mut self, hidden_by: Option<NodeId>, tx: &mut Tx) {
        self.remember_input_caret();
        let ws = &mut self.doc.ws;
        let parent = hidden_by.map(|id| Caret::text(id, ws.tree.content(id).text.len()));
        ws.commit_with_imports(self.input_caret, parent.or(self.input_caret), None);
        self.finish_caret(parent, tx);
    }

    pub(super) fn finish_structure(&mut self, before: Option<Caret>, after: Option<Caret>, tx: &mut Tx) {
        self.finish_caret(after, tx);
        // A fresh sibling has only a physical ID until the next projection.
        // Remember its exact occurrence so redo also works after moving away.
        if let (Some(from), Some(to)) = (before, after)
            && from.node.is_virtual()
            && !to.node.is_virtual()
            && let Some(row) = self.editing.as_deref().and_then(|id| id.parse().ok())
        {
            let ws = &mut self.doc.ws;
            ws.history.settle_mirror_caret(&ws.tree, from, to, row);
        }
    }

    pub(super) fn restore_history(&mut self, caret: Option<Caret>, tx: &mut Tx) {
        let Some(caret) = caret else {
            // A batch edit need not set a caret. Preserve its selection.
            return self.finish_caret(None, tx);
        };
        tx.instant();
        self.settle();
        self.clear_selection();
        let id = caret.node.to_string();
        // Redo may have just recreated a virtual row or unfolded its mirror.
        // Project first so ancestry of the source cannot redirect that row.
        self.refresh_for_edit(true, Some(&id));
        self.persist();
        let tree = &self.doc.ws.tree;
        if !tree.contains(caret.node) {
            tx.blur();
            return;
        }
        let root = self.root.as_deref().and_then(|id| id.parse().ok()).map_or(ROOT, |node| tree.source(node));
        let target = if root != ROOT && tree.source(caret.node) == root {
            self.root.clone()
        } else if self.row_by_id.contains_key(&id) {
            Some(id)
        } else {
            if self.trash || !tree.is_ancestor(root, caret.node) {
                let parent = tree.parent(caret.node);
                self.history_page((parent != ROOT).then(|| parent.to_string()), tx);
            }
            self.visible_target(&id, None, None)
        };
        if let Some(row) = target
            && let Some(raw) = self.raw(&row, caret.in_note)
        {
            let offset = to_utf16(raw, raw.floor_char_boundary(caret.offset.min(raw.len()))) as u32;
            self.focus(&row, caret.in_note, Some((offset, offset)), tx);
        } else {
            tx.blur();
        }
    }
}
