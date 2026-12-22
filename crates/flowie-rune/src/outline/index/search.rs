//! Searching an ordinary page can use the same physical preorder as the
//! sidebar. Labels are abbreviated, so predicates always read the document.
use super::{Navigation, Query, RowIndex, RowView, Search, Seed, positions::PagePositions};
use crate::outline::NavItem;
use flowie_core::{Node, search::SearchScratch, tree::now_millis};
use flowie_doc::{api::Outline, numbering::Numbering};
use std::ops::Range;

struct Results<'a> {
    doc: &'a Outline,
    items: &'a [NavItem],
    depth: usize,
    next: usize,
    parents: Vec<usize>,
    numbering: Numbering,
    slots: Vec<u32>,
    rows: Vec<RowView>,
}

impl Results<'_> {
    fn push(&mut self, slot: usize, node: &Node) {
        let item = &self.items[slot];
        let depth = (item.depth - self.depth).min(u16::MAX as usize) as u16;
        let mut row = item.describe(self.doc, node, depth, &mut self.numbering);
        if row.has_children || self.doc.ws.tree.is_inline_query(node.id) {
            row.collapsed = true;
        }
        self.slots.push(slot as u32);
        self.rows.push(row);
    }

    fn hit(&mut self, slot: usize, node: &Node) -> usize {
        // Ancestors earlier than the last hit are shared by both branches
        // and have therefore already been emitted. Never include the zoom.
        let mut child = slot;
        while let Some(parent) = self.items[child].parent().filter(|&p| p >= self.next) {
            self.parents.push(parent);
            child = parent;
        }
        while let Some(parent) = self.parents.pop() {
            self.push(parent, self.doc.ws.tree.node(self.items[parent].node));
        }
        let index = self.rows.len();
        self.push(slot, node);
        self.next = slot + 1;
        index
    }

    fn index(&self, positions: &mut PagePositions, nav: &Navigation<'_>, range: Range<usize>) {
        // Decide after the scan: a very sparse filter shouldn't reserve a
        // reverse table as large as the entire document.
        if self.rows.len().saturating_mul(8) >= range.len() {
            positions.share(nav.by_id, range);
            for &slot in &self.slots {
                positions.push(slot as usize);
            }
        } else {
            positions.independent(self.rows.len());
            for row in &self.rows {
                positions.insert(row.node);
            }
        }
    }
}

impl RowIndex {
    pub(super) fn search_physical(
        &mut self,
        doc: &Outline,
        root: Option<&str>,
        nav: Navigation<'_>,
        range: Range<usize>,
        query: Query,
        previous: Option<Search>,
    ) -> Vec<RowView> {
        let mut out = Results {
            doc,
            items: nav.items,
            depth: nav.items.get(range.start).map_or(0, |item| item.depth),
            next: range.start,
            parents: Vec::new(),
            numbering: Numbering::default(),
            slots: Vec::new(),
            rows: Vec::new(),
        };
        let tree = &doc.ws.tree;
        let now = now_millis();
        let mut scratch = SearchScratch::default();
        let slots = if let Some(prev) = previous
            && prev.current(doc, root)
            && let Some(Seed::Slots(mut slots)) = prev.seed
            && query.is_refinement_of(&prev.query, doc.hide_completed())
        {
            // Only a previous match can survive a stricter query. Rebuild
            // ancestor roles on demand, including a match that became context.
            let delta = query.delta_against(&prev.query);
            slots.retain(|&slot| {
                let slot = slot as usize;
                let node = tree.node(nav.items[slot].node);
                if !delta.matches_with(node, now, &mut scratch) {
                    return false;
                }
                self.hits.push(out.hit(slot, node));
                true
            });
            slots
        } else {
            let hide = doc.hide_completed() && !query.wants_completed();
            let mut slots = Vec::new();
            let mut slot = range.start;
            while slot < range.end {
                let item = &nav.items[slot];
                let node = tree.node(item.node);
                if hide && node.completed {
                    slot = item.end as usize;
                    continue;
                }
                if query.matches_with(node, now, &mut scratch) {
                    self.hits.push(out.hit(slot, node));
                    slots.push(slot as u32);
                }
                slot += 1;
            }
            slots
        };
        out.index(&mut self.positions, &nav, range);
        if !query.has_changed_filter() {
            self.search = Some(Search::new(doc, root, query, Some(Seed::Slots(slots))));
        }
        out.rows
    }
}
