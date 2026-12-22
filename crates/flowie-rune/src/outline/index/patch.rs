//! A fully expanded, unfiltered Home has one row per physical item in order.
//! After a single edit only the changed branch and its parents need fresh
//! display data. Other pages and edits use the complete projection.
use super::{Navigation, RowIndex, RowView};
use crate::outline::{Heights, NavItem};
use flowie_core::{BlockKind, NodeId, Tree};
use flowie_doc::{api::Outline, numbering::Numbering};
use std::ops::Range;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub(super) struct Snapshot {
    instance: u64,
    revision: u64,
    structure: u64,
    content: u64,
}

impl Snapshot {
    pub(super) fn new(tree: &Tree) -> Self {
        Self { instance: tree.instance_id(), revision: tree.revision(), structure: tree.structure_rev(), content: tree.content_rev() }
    }
}

pub(crate) struct Revision {
    id: NodeId,
    old: Option<Range<usize>>,
    parent: Option<NodeId>,
}

impl RowIndex {
    /// Ordinary typing updates the visible text in place. Do not let an
    /// intervening fold, external edit or different document hide behind it.
    pub(crate) fn after_input(&mut self, tree: &Tree, edited: NodeId) {
        if let Some(old) = self.home
            && old.instance == tree.instance_id()
            && old.revision.checked_add(1) == Some(tree.revision())
            && old.structure == tree.structure_rev()
            && tree.recent_records_since(old.content).is_some_and(|mut ids| ids.next() == Some(edited) && ids.next().is_none())
        {
            self.home = Some(Snapshot::new(tree));
        }
    }

    /// Capture before the navigation table releases its old slots. A fold
    /// increases the general revision without a matching structural edit.
    pub(crate) fn revision(&self, doc: &Outline, items: &[NavItem], rows: &[RowView]) -> Option<Revision> {
        let old = self.home?;
        let tree = &doc.ws.tree;
        if tree.instance_id() != old.instance
            || old.revision.checked_add(1) != Some(tree.revision())
            || old.structure.checked_add(1) != Some(tree.structure_rev())
            || tree.has_mirrors()
            || doc.hide_completed()
            || rows.len() != items.len()
        {
            return None;
        }
        let mut changes = tree.recent_records_since(old.content)?;
        let id = changes.next()?;
        if changes.next().is_some() || id == flowie_core::ROOT {
            return None;
        }
        let at = self.positions.get(&id.to_string()).copied();
        let parent = at.and_then(|i| items[i].parent()).map(|p| items[p].node);
        Some(Revision { id, old: at.map(|i| i..items[i].end as usize), parent })
    }

    pub(crate) fn patch(
        &mut self,
        doc: &Outline,
        nav: &Navigation<'_>,
        rows: &mut Vec<RowView>,
        revision: Revision,
        heights: &mut Heights,
    ) -> Option<()> {
        let tree = &doc.ws.tree;
        let count = nav.items.len();
        if !nav.current || count != tree.len() {
            return None;
        }
        let Revision { id, old, parent } = revision;
        let new = nav.by_id.0.get(&id).map(|&i| i..nav.items[i].end as usize);
        let (start, end, tail) = match (old, new) {
            (Some(a), Some(b)) if a.len() == b.len() => (a.start.min(b.start), a.end.max(b.end), a.end.max(b.end)),
            (None, Some(b)) if b.len() == 1 => (b.start, b.end, b.start),
            (Some(a), None) if a.len() == 1 => (a.start, a.start, a.end),
            _ => return None,
        };
        // The numbering pass has state outside a moved branch. A large move
        // is also cheaper to handle with the ordinary streaming traversal.
        if end - start > 1024
            || rows.len().checked_sub(tail)? + end != count
            || rows.iter().any(|r| r.kind == "numbered" || r.image.is_some())
        {
            return None;
        }
        let read = |i| {
            let item: &NavItem = &nav.items[i];
            let node = tree.node(item.node);
            if (item.has_children && node.collapsed)
                || item.depth > u16::MAX as usize
                || matches!(node.kind, BlockKind::Numbered | BlockKind::Image)
            {
                return None;
            }
            Some(item.describe(doc, node, item.depth as u16, &mut Numbering::default()))
        };
        // Finish validation before changing any rows. A newly hidden child,
        // for example, must leave the old projection intact for the fallback.
        let replacements = (start..end).map(read).collect::<Option<Vec<_>>>()?;
        let mut parents = Vec::with_capacity(2);
        for p in parent.into_iter().chain([tree.parent(id)]) {
            if let Some(&i) = nav.by_id.0.get(&p)
                && !parents.iter().any(|&(at, _)| at == i)
            {
                parents.push((i, read(i)?));
            }
        }
        let len = rows.len();
        let rekey = count < len || (start..end.min(len)).any(|i| rows[i].node != nav.items[i].node);
        // Keep slot zero out of a shifted suffix: only it omits the heading gap.
        let suffix = (len - tail).min(count.min(len).saturating_sub(start.max(1)));
        heights.splice(len, count, start, suffix, rekey);
        rows.splice(start..tail, replacements);
        for (at, row) in parents {
            rows[at] = row;
            // Only the old and new ancestor chains can gain or lose tasks.
            // Distant parents should not invalidate all heights in between.
            let mut next = Some(at);
            while let Some(i) = next {
                heights.changed(i);
                next = nav.items[i].parent();
            }
        }
        self.clear();
        self.positions.share(nav.by_id, 0..count);
        self.positions.count = count;
        self.home = Some(Snapshot::new(tree));
        Some(())
    }
}
