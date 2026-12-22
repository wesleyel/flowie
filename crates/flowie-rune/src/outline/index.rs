//! Build the page and its reverse index together while the projection still
//! carries the original IDs. Only the UI-facing row needs a string key.
use flowie_core::{NodeId, NodeIdMap, Row, SearchRole, flatten::refine_filtered_rows, search::Query};
use flowie_doc::api::{Error, Outline, RowView};
use std::{collections::HashSet, sync::Arc};

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(crate) struct RowIndex {
    positions: NodeIdMap<usize>,
    hits: Vec<usize>,
    search: Option<Search>,
}

struct Search {
    stamp: (u64, u64),
    root: Option<String>,
    hide_completed: bool,
    query: Query,
    /// Only a complete, unexpanded result can seed the next keystroke.
    rows: Option<Vec<Row>>,
}

impl Search {
    fn current(&self, doc: &Outline, root: Option<&str>) -> bool {
        let tree = &doc.ws.tree;
        self.stamp == (tree.instance_id(), tree.revision()) && self.root.as_deref() == root && self.hide_completed == doc.hide_completed()
    }
}

impl RowIndex {
    pub(crate) fn clear(&mut self) {
        self.positions.clear();
        self.hits.clear();
        self.search = None;
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.positions.len()
    }

    pub(crate) fn get(&self, id: &str) -> Option<&usize> {
        // Rune's field and list keys use the exact canonical spelling. Don't
        // make a second identity for a UUID accepted by the external API.
        if id.len() != 32 || id.bytes().any(|b| b.is_ascii_uppercase()) {
            return None;
        }
        self.positions.get(&id.parse::<NodeId>().ok()?)
    }

    pub(crate) fn contains_key(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    /// A freshly resolved query includes unread imports and active templates,
    /// which can change without a tree revision.
    pub(crate) fn matches(&self, doc: &Outline, root: Option<&str>, query: &Query) -> Option<&[usize]> {
        let search = self.search.as_ref()?;
        (search.current(doc, root) && &search.query == query).then_some(self.hits.as_slice())
    }

    pub(crate) fn page(
        &mut self,
        doc: &mut Outline,
        root: Option<&str>,
        raw: Option<&str>,
        active: Option<&str>,
        expanded: Arc<HashSet<NodeId>>,
    ) -> Result<Vec<RowView>, Error> {
        let previous = self.search.take();
        self.clear();
        let query = raw.filter(|s| !s.trim().is_empty()).map(|s| doc.parse_query(s));
        let clean = active.is_none() && expanded.is_empty() && !doc.ws.tree.has_mirrors();
        let records = if clean
            && let Some(q) = query.as_ref()
            && let Some(prev) = previous.as_ref()
            && prev.current(doc, root)
            && let Some(rows) = prev.rows.as_deref()
            && q.is_refinement_of(&prev.query, doc.hide_completed())
        {
            refine_filtered_rows(&doc.ws.tree, rows, q, &prev.query, None)
        } else {
            doc.page_projection(root, query.clone(), active, expanded.clone())?
        };
        drop(previous);
        self.positions.reserve(records.len());
        let tree = &doc.ws.tree;
        let mut views = Vec::with_capacity(records.len());
        let mut can_cache = query.as_ref().is_some_and(|q| !q.is_empty() && !q.has_changed_filter());
        for (row, mut view) in doc.describe_rows(&records) {
            let index = views.len();
            self.positions.insert(row.id, index);
            if query.is_some() {
                // Navigation checks the displayed source, whereas a mirror
                // itself and a hidden-but-kept row can have a different role.
                can_cache &= !view.is_mirror && !(doc.hide_completed() && view.completed && active.is_some());
                if row.role == SearchRole::Match {
                    self.hits.push(index);
                }
                if view.has_children || tree.is_inline_query(row.id) {
                    view.collapsed = expanded.is_empty() || (!expanded.contains(&row.id) && !expanded.contains(&tree.source(row.id)));
                }
            }
            views.push(view);
        }
        if can_cache && let Some(query) = query {
            self.search = Some(Search {
                stamp: (tree.instance_id(), tree.revision()),
                root: root.map(str::to_owned),
                hide_completed: doc.hide_completed(),
                query,
                rows: (clean && records.len() == views.len()).then_some(records),
            });
        }
        Ok(views)
    }
}
