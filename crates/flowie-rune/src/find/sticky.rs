//! Structural edits in a filter can turn one matching line into two
//! non-matches. Keep those rows in context until the search or page changes.
use super::{Arc, HashSet, NodeId, State};
use flowie_core::ROOT;

#[cfg(test)]
mod tests;

pub(crate) struct SearchView<'a> {
    pub(crate) active: Option<&'a str>,
    pub(crate) expanded: &'a Arc<HashSet<NodeId>>,
    pub(crate) sticky: &'a Arc<HashSet<NodeId>>,
}

impl State {
    pub(crate) fn clear_search_context(&mut self) {
        if !self.search_expanded.is_empty() {
            self.search_expanded = Arc::default();
        }
        if !self.search_sticky.is_empty() {
            self.search_sticky = Arc::default();
        }
    }

    pub(crate) fn retain_search_context(&mut self) {
        if self.trash || self.filter.trim().is_empty() {
            self.clear_search_context();
        } else if !self.search_sticky.is_empty() {
            // A retained row bypasses the completed-subtree filter. Release
            // it on completion or removal, including changes made elsewhere
            // to the source of a mirror. Real hits still follow the query.
            let tree = &self.doc.ws.tree;
            Arc::make_mut(&mut self.search_sticky).retain(|&id| tree.contains(id) && !tree.content(id).completed);
        }
    }

    pub(crate) fn keep_search_row(&mut self, id: NodeId, expand_parent: bool) {
        if self.filter.is_empty() {
            return;
        }
        let tree = &self.doc.ws.tree;
        // A virtual child gets a new key when reparented. Resolve the row
        // identity, not the content source of a distinct mirror record.
        let row = tree.resolve(id);
        let root = self.root.as_deref().and_then(|s| s.parse().ok()).unwrap_or(ROOT);
        let floor = tree.source(root);
        if row == ROOT || row == root || row == floor || !tree.contains(row) {
            return;
        }
        Arc::make_mut(&mut self.search_sticky).insert(row);
        if expand_parent {
            let parent = tree.parent(row);
            if parent != ROOT && parent != floor {
                Arc::make_mut(&mut self.search_expanded).insert(parent);
            }
        }
    }

    /// A batch can include selected descendants or rows already at the
    /// page boundary. Only roots that actually moved need to be retained.
    pub(crate) fn search_parents<'a>(&self, ids: impl IntoIterator<Item = &'a str>) -> Vec<(NodeId, NodeId)> {
        if self.filter.is_empty() {
            return Vec::new();
        }
        let tree = &self.doc.ws.tree;
        ids.into_iter().filter_map(|id| id.parse().ok()).map(|id| (id, tree.parent(id))).collect()
    }

    pub(crate) fn retain_reparented(&mut self, previous: Vec<(NodeId, NodeId)>, outdent: bool) {
        for (id, parent) in previous {
            if self.doc.ws.tree.parent(id) != parent {
                self.keep_search_row(id, !outdent);
            }
        }
    }

    /// Undo removes a split's second half from the tree and the search
    /// context. Only pin the redo caret if this step recreated its row.
    pub(crate) fn retain_recreated_row(&mut self, id: NodeId) {
        let real = self.doc.ws.tree.resolve(id);
        if self.doc.ws.history.undo_changes().iter().any(|c| c.id == real && matches!(c.edit, flowie_core::tree::Edit::Create { .. })) {
            self.keep_search_row(real, true);
        }
    }
}
