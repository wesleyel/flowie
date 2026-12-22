//! The sidebar is already a preorder traversal of every physical row.
//! Reuse it for ordinary pages, skipping whole folded or completed subtrees.
//! The document remains responsible for mirror traversal and search roles.
use super::{Navigation, RowView, positions::PagePositions};
use crate::outline::NavItem;
use flowie_core::{BlockKind, Node, NodeId, ROOT, Row, SearchRole};
use flowie_doc::{
    api::{Outline, RowRef},
    numbering::Numbering,
};
use std::ops::Range;

impl Navigation<'_> {
    pub(super) fn scope(&self, doc: &Outline, root: Option<&str>) -> Option<Range<usize>> {
        if !self.current || doc.ws.tree.has_mirrors() {
            return None;
        }
        let Some(root) = root else { return Some(0..self.items.len()) };
        let id = root.parse::<NodeId>().ok()?;
        if id == ROOT {
            return Some(0..self.items.len());
        }
        let slot = *self.by_id.0.get(&id)?;
        Some(slot + 1..self.items[slot].end as usize)
    }

    pub(super) fn visible(&self, doc: &Outline, positions: &mut PagePositions, scope: Range<usize>) -> Vec<RowView> {
        let mut views = Vec::new();
        let mut numbers = Numbering::default();
        let mut slot = scope.start;
        positions.share(self.by_id, scope.clone());
        let Some(first) = self.items.get(slot) else { return views };
        while slot < scope.end {
            let item = &self.items[slot];
            let node = doc.ws.tree.node(item.node);
            if doc.hide_completed() && node.completed {
                slot = item.end as usize;
                continue;
            }
            let depth = (item.depth - first.depth) as u16;
            if views.len() == views.capacity() {
                // Don't reserve the whole document just to show folded
                // roots. Never grow past the number of rows still possible.
                views.reserve_exact(views.capacity().max(64).min(scope.end - slot));
            }
            views.push(item.describe(doc, node, depth, &mut numbers));
            positions.push(slot);
            slot = if node.collapsed || depth == u16::MAX { item.end as usize } else { slot + 1 };
        }
        views
    }
}

impl NavItem {
    /// A physical item already knows its child count. Read the current
    /// record once, including fold flags which have an independent lifetime.
    pub(super) fn describe(&self, doc: &Outline, node: &Node, depth: u16, numbers: &mut Numbering) -> RowView {
        let row = if matches!(node.kind, BlockKind::Numbered | BlockKind::Image) {
            let row = Row { id: node.id, depth, role: SearchRole::None };
            doc.describe_row(row, numbers).expect("physical row belongs to this document")
        } else {
            RowRef {
                id: node.id,
                depth,
                source: node,
                collapsed: node.collapsed,
                child_count: self.child_count as usize,
                is_mirror: false,
                number: 0,
                image: None,
            }
        };
        RowView::materialize(Some(self), row)
    }
}
