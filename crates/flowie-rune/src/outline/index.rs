//! Build the page and its reverse index together while the projection still
//! carries the original IDs. Only the UI-facing row needs a string key.
use super::{Navigation, RowView};
use crate::find::SearchView;
use flowie_core::{NodeId, Row, SearchRole, flatten::refine_filtered_rows, search::Query};
use flowie_doc::api::{Error, Outline};
use flowie_doc::numbering::Numbering;
#[cfg(test)]
use std::{collections::HashSet, sync::Arc};

mod page;
mod patch;
mod positions;
mod search;
pub(crate) use positions::Positions;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(crate) struct RowIndex {
    positions: positions::PagePositions,
    home: Option<patch::Snapshot>,
    hits: Vec<usize>,
    search: Option<Search>,
}

struct Search {
    stamp: (u64, u64),
    root: Option<String>,
    hide_completed: bool,
    query: Query,
    /// Only a complete, unexpanded result can seed the next keystroke.
    seed: Option<Seed>,
}

enum Seed {
    /// Only the matches, in document order. Their ancestors can be recovered
    /// from navigation even if they were folded before the search.
    Slots(Vec<u32>),
    /// The document fallback may lack a current physical navigation index.
    Rows(Vec<Row>),
}

impl Search {
    fn new(doc: &Outline, root: Option<&str>, query: Query, seed: Option<Seed>) -> Self {
        let tree = &doc.ws.tree;
        Self {
            stamp: (tree.instance_id(), tree.revision()),
            root: root.map(str::to_owned),
            hide_completed: doc.hide_completed(),
            query,
            seed,
        }
    }

    fn current(&self, doc: &Outline, root: Option<&str>) -> bool {
        let tree = &doc.ws.tree;
        self.stamp == (tree.instance_id(), tree.revision()) && self.root.as_deref() == root && self.hide_completed == doc.hide_completed()
    }
}

impl RowIndex {
    pub(crate) fn clear(&mut self) {
        self.positions.clear();
        self.home = None;
        self.hits.clear();
        self.search = None;
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.positions.count
    }

    pub(crate) fn get(&self, id: &str) -> Option<&usize> {
        self.positions.get(id)
    }

    pub(crate) fn contains_key(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    /// A deep link projects saved rows with a temporary fold override.
    /// Register virtual keys before describing descendants of a mirror.
    pub(crate) fn project_link(&mut self, doc: &mut Outline, root: NodeId, collapsed: bool, navigation: Navigation<'_>) -> Vec<RowView> {
        self.clear();
        let (records, virtuals) = flowie_core::flatten::flatten_outline(&doc.ws.tree, root, doc.hide_completed(), Some(collapsed));
        doc.ws.tree.add_virtuals(virtuals);
        self.positions.independent(records.len());
        let mut numbering = Numbering::default();
        let mut views = Vec::with_capacity(records.len());
        for row in records {
            let Some(data) = doc.describe_row(row, &mut numbering) else { continue };
            let item = navigation.by_id.0.get(&row.id).map(|&i| &navigation.items[i]);
            let mut view = RowView::materialize(item, data);
            if view.has_children || doc.ws.tree.is_inline_query(row.id) {
                view.collapsed = collapsed;
            }
            self.positions.insert(row.id);
            views.push(view);
        }
        views
    }

    /// A freshly resolved query includes unread imports and active templates,
    /// which can change without a tree revision.
    pub(crate) fn matches(&self, doc: &Outline, root: Option<&str>, query: &Query) -> Option<&[usize]> {
        let search = self.search.as_ref()?;
        (search.current(doc, root) && &search.query == query).then_some(self.hits.as_slice())
    }

    #[cfg(test)]
    fn page(
        &mut self,
        doc: &mut Outline,
        root: Option<&str>,
        raw: Option<&str>,
        active: Option<&str>,
        expanded: Arc<HashSet<NodeId>>,
    ) -> Result<Vec<RowView>, Error> {
        let context = SearchView { active, expanded: &expanded, sticky: &Arc::default() };
        self.project(doc, root, raw, context, Navigation { items: &[], by_id: &Positions::default(), current: false })
    }

    pub(crate) fn project(
        &mut self,
        doc: &mut Outline,
        root: Option<&str>,
        raw: Option<&str>,
        context: SearchView<'_>,
        navigation: Navigation<'_>,
    ) -> Result<Vec<RowView>, Error> {
        let SearchView { active, expanded, sticky } = context;
        let previous = self.search.take();
        self.clear();
        let query = raw.filter(|s| !s.trim().is_empty()).map(|s| doc.parse_query(s));
        // Completion, redo and switching the visibility preference can all
        // hide the last result. Its editor must not pin that row back.
        let active = active.filter(|id| {
            !doc.hide_completed()
                || query.as_ref().is_none_or(Query::wants_completed)
                || !id.parse().is_ok_and(|n| doc.ws.tree.contains(n) && doc.ws.tree.content(n).completed)
        });
        let scope = navigation.scope(doc, root);
        let clean = active.is_none() && expanded.is_empty() && sticky.is_empty() && !doc.ws.tree.has_mirrors();
        if let Some(range) = scope.clone() {
            match query {
                None => {
                    let (rows, local) = navigation.visible(doc, &mut self.positions, range);
                    if local && root.is_none() && !doc.hide_completed() && rows.len() == navigation.items.len() {
                        self.home = Some(patch::Snapshot::new(&doc.ws.tree));
                    }
                    return Ok(rows);
                }
                Some(q) if clean && !q.is_empty() => {
                    return Ok(self.search_physical(doc, root, navigation, range, q, previous));
                }
                _ => {}
            }
        }
        let records = if clean
            && let Some(q) = query.as_ref()
            && let Some(prev) = previous.as_ref()
            && prev.current(doc, root)
            && let Some(Seed::Rows(rows)) = &prev.seed
            && q.is_refinement_of(&prev.query, doc.hide_completed())
        {
            refine_filtered_rows(&doc.ws.tree, rows, q, &prev.query, None)
        } else {
            doc.page_projection_with_sticky(root, query.clone(), active, expanded.clone(), sticky.clone())?
        };
        drop(previous);
        let tree = &doc.ws.tree;
        let share = scope.as_ref().is_some_and(|range| records.len().saturating_mul(8) >= range.len());
        if let Some(range) = scope.as_ref().filter(|_| share) {
            self.positions.share(navigation.by_id, range.clone());
        } else {
            self.positions.independent(records.len());
        }
        let mut views = Vec::with_capacity(records.len());
        let mut can_cache = query.as_ref().is_some_and(|q| !q.is_empty() && !q.has_changed_filter());
        let mut numbering = Numbering::default();
        for &row in &records {
            let index = views.len();
            let slot = navigation.by_id.0.get(&row.id).copied();
            let mut view = if scope.is_some() {
                let slot = slot.expect("physical search item in navigation");
                if share {
                    self.positions.push(slot);
                } else {
                    self.positions.insert(row.id);
                }
                navigation.items[slot].describe(doc, tree.node(row.id), row.depth, &mut numbering)
            } else {
                let Some(data) = doc.describe_row(row, &mut numbering) else { continue };
                self.positions.insert(row.id);
                RowView::materialize(slot.map(|i| &navigation.items[i]), data)
            };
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
            let seed = (clean && records.len() == views.len()).then_some(Seed::Rows(records));
            self.search = Some(Search::new(doc, root, query, seed));
        }
        Ok(views)
    }
}
