//! Keep the physical preorder and reverse map in sync across a single
//! structural change. Reuse unmodified labels, lazy IDs and width measurements.
//! Any gap in the document's change history uses the full traversal.
use super::{NavItem, Positions};
use flowie_core::{
    NodeId, NodeIdMap, ROOT, Tree,
    markup::{plain_text, plain_text_cow},
};
use std::{ops::Range, rc::Rc};

#[cfg(test)]
mod tests;

impl NavItem {
    pub(crate) fn sync_order(items: &mut Vec<Self>, positions: &mut Positions, tree: &Tree, before: Option<(u64, u64, u64)>) {
        if let Some((instance, structure, content)) = before
            && instance == tree.instance_id()
            && structure.checked_add(1) == Some(tree.structure_rev())
            && !tree.has_mirrors()
            && let Some(slots) = Rc::get_mut(&mut positions.0)
            && let Some(change) = Change::plan(items, slots, tree, content)
        {
            change.apply(items, slots, tree);
            return;
        }

        let mut stack: Vec<_> = tree.children(ROOT).iter().rev().map(|&id| (id, 0usize)).collect();
        items.clear();
        items.reserve(tree.len());
        let slots = positions.reset(tree.len());
        while let Some((id, depth)) = stack.pop() {
            let node = tree.node(id);
            let source = if node.mirror == ROOT { node } else { tree.get(node.mirror).unwrap_or(node) };
            let children = tree.children(id);
            let title = plain_text(source.text.lines().next().unwrap_or(""));
            slots.insert(id, items.len());
            items.push(Self::from_node(id, title, depth, children.len()));
            stack.extend(children.iter().rev().map(|&child| (child, depth + 1)));
        }
        Self::set_ends(items);
    }
}

struct Change {
    id: NodeId,
    old: Option<Range<usize>>,
    // Insertion point after removing the old branch, plus its new depth.
    dest: Option<(usize, usize)>,
    old_parent: NodeId,
    labels: Vec<NodeId>,
}

impl Change {
    fn plan(items: &[NavItem], slots: &NodeIdMap<usize>, tree: &Tree, content: u64) -> Option<Self> {
        // A split can also change the original line and its backlinks.
        // Do not guess which item moved in a batch with several candidates.
        let labels: Vec<_> = tree.recent_records_since(content)?.take(33).collect();
        if labels.len() > 32 || labels.contains(&ROOT) {
            return None;
        }
        let mut changed = labels.iter().copied().filter(|id| tree.contains(*id) != slots.contains_key(id));
        let id = match (changed.next(), changed.next()) {
            (Some(id), None) => id,
            (None, None) if labels.len() == 1 => labels[0],
            _ => return None,
        };
        let old = slots.get(&id).map(|&i| i..items[i].end as usize);
        let old_parent = old.as_ref().and_then(|r| items[r.start].parent()).map_or(ROOT, |i| items[i].node);
        let present = tree.contains(id);
        if items.len() - usize::from(old.is_some()) + usize::from(present) != tree.len() {
            return None;
        }
        // Newly reachable descendants and orphan adoption need a traversal.
        if (!present && old.as_ref().is_none_or(|r| r.len() != 1)) || (old.is_none() && !tree.children(id).is_empty()) {
            return None;
        }
        let dest = if present {
            let parent = tree.parent(id);
            let (first, depth) = if parent == ROOT {
                (0, 0)
            } else {
                let parent = *slots.get(&parent)?;
                (parent + 1, items[parent].depth + 1)
            };
            let mut at = match tree.prev_sibling(id) {
                Some(prev) => items[*slots.get(&prev)?].end as usize,
                None => first,
            };
            if let Some(range) = &old {
                if at >= range.end {
                    at -= range.len();
                } else if at > range.start {
                    return None;
                }
            }
            Some((at, depth))
        } else {
            None
        };
        Some(Self { id, old, dest, old_parent, labels })
    }

    fn apply(self, items: &mut Vec<NavItem>, slots: &mut NodeIdMap<usize>, tree: &Tree) {
        let id = self.id;
        let new_parent = tree.parent(id);
        let mut siblings = None;
        match (self.old, self.dest) {
            (None, Some((at, depth))) => {
                items.insert(at, NavItem::from_node(id, String::new(), depth, 0));
                // Updating the table in bucket order avoids a random lookup
                // for every row following a split near the top of a long page.
                if at + 1 < items.len() {
                    for i in slots.values_mut().filter(|i| **i >= at) {
                        *i += 1;
                    }
                }
                slots.insert(id, at);
            }
            (Some(old), None) => {
                items.remove(old.start);
                slots.remove(&id);
                if old.start < items.len() {
                    for i in slots.values_mut().filter(|i| **i > old.start) {
                        *i -= 1;
                    }
                }
            }
            (Some(old), Some((at, depth))) => {
                let base = items[old.start].depth;
                let length = old.len();
                let affected = old.start.min(at)..old.end.max(at + length);
                if at < old.start {
                    items[affected.clone()].rotate_right(length);
                } else if at > old.start {
                    items[affected.clone()].rotate_left(length);
                }
                if depth != base {
                    for item in &mut items[at..at + length] {
                        item.depth = item.depth - base + depth;
                    }
                } else if self.old_parent == new_parent {
                    // Both ends lie between siblings of the same parent.
                    // Ancestors still cover exactly the same interval.
                    siblings = Some(affected.clone());
                }
                if at != old.start {
                    for i in affected {
                        slots.insert(items[i].node, i);
                    }
                }
            }
            (None, None) => unreachable!("validated change"),
        }
        for parent in [self.old_parent, new_parent] {
            if let Some(&slot) = slots.get(&parent) {
                let children = tree.children(parent).len();
                items[slot].has_children = children != 0;
                items[slot].child_count = children as u32;
            }
        }
        for label in self.labels {
            if let Some(&slot) = slots.get(&label) {
                items[slot].rename(&plain_text_cow(tree.node(label).text.lines().next().unwrap_or("")));
            }
        }
        if let Some(range) = siblings {
            NavItem::set_ends_in(items, range);
        } else {
            NavItem::set_ends(items);
        }
    }
}
