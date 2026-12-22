//! One depth step walks the live page. A projected mirror can own a fold,
//! but stepping into it must never change the original branch.
use super::{NodeId, ROOT, State, Tx};
use flowie_editor::page_model::{PageDepthStep, PageModel};

#[cfg(test)]
mod tests;

impl State {
    fn step_root(&self) -> Option<NodeId> {
        if self.blocked
            || self.trash
            || !self.filter.is_empty()
            || self.math.is_some()
            || self.guide.is_some()
            || self.slash.is_some()
            || self.find.is_some()
            || self.fields.values().any(rune::TextEdit::is_composing)
        {
            return None;
        }
        if let Some(id) = self.editing.as_deref()
            && let Some(field) = self.field_key.as_ref().and_then(|k| self.fields.get(k))
            && self.raw(id, self.note_mode) != Some(field.text.as_str())
        {
            return None;
        }
        let root = self.root.as_deref().map(str::parse).transpose().ok()?.unwrap_or(ROOT);
        PageModel::new(root).can_step_depth(&self.doc.ws.tree).then_some(root)
    }

    pub(crate) fn can_step_depth(&self) -> bool {
        self.step_root().is_some()
    }

    pub(crate) fn step_depth(&mut self, step: PageDepthStep, tx: &mut Tx) {
        let Some(root) = self.step_root() else { return };
        self.resume_saved_folds();
        let mut page = PageModel::new(root);
        if step == PageDepthStep::More && self.doc.ws.tree.has_mirrors() {
            page.virtual_rows.extend(self.rows.iter().map(|r| r.node).filter(|id| id.is_virtual()));
        }
        let hide = self.doc.hide_completed();
        if !page.step_depth(&mut self.doc.ws.tree, step, hide) {
            return;
        }
        let standalone = !self.doc.ws.in_transaction();
        if standalone {
            self.doc.ws.history.seal_all();
        }
        let hidden = if step == PageDepthStep::Less { self.remap_folded_selection() } else { None };
        self.finish_fold(hidden, tx);
        if standalone {
            self.doc.ws.history.seal_all();
        }
    }

    /// Map hidden rows to their first visible ancestor by occurrence. The
    /// same source may appear in Home and in multiple expanded mirrors.
    fn remap_folded_selection(&mut self) -> Option<NodeId> {
        if self.selected.is_empty() && self.editing.is_none() {
            return None;
        }
        let mut hidden = Vec::new();
        let tree = &self.doc.ws.tree;
        let mut i = 0;
        while i < self.rows.len() {
            let row = &self.rows[i];
            let end = self.branches[i].end;
            if end > i + 1 && tree.get(row.node).is_some_and(|node| node.collapsed) {
                hidden.push((i, end, row.node));
                i = end;
            } else {
                i += 1;
            }
        }
        let redirect = |id: &str| {
            let &i = self.row_by_id.get(id)?;
            let &(start, _, parent) = hidden.get(hidden.partition_point(|(_, end, _)| *end <= i))?;
            (start < i).then_some(parent)
        };
        let target = self.editing.as_deref().and_then(redirect);
        if !self.selected.is_empty() {
            for id in [&mut self.selection_anchor, &mut self.selection_head].into_iter().flatten() {
                if let Some(parent) = redirect(id) {
                    *id = parent.to_string();
                }
            }
            self.selected = self.selected.drain().map(|id| redirect(&id).map_or(id, |p| p.to_string())).collect();
        }
        target
    }
}
