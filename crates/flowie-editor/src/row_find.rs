//! Finding and splicing a page's flattened rows against the tree, without flattening it again.

use std::ops::Range;

use flowie_core::search::{OutlineCursor, Query, SearchScratch};
use flowie_core::tree::Tree;
use flowie_core::{NodeId, NodeIdMap, NodeIdSet, Row, SearchRole, ROOT};

pub fn sample_indices(len: usize, max_samples: usize) -> impl Iterator<Item = usize> {
    let step = len.div_ceil(max_samples.max(1)).max(1);
    (0..len).step_by(step)
}

/// The one splice between two sequences, excluding their matching prefix and suffix.
pub fn changed_ranges<T, U>(old: &[T], new: &[U], same: impl Fn(&T, &U) -> bool) -> (Range<usize>, Range<usize>) {
    let start = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
    let suffix = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| same(a, b)).count();
    (start..old.len() - suffix, start..new.len() - suffix)
}

#[inline]
pub(crate) fn child_at_depth(tree: &Tree, row: Row, target_depth: usize) -> NodeId {
    let mut cur = row.id;
    for _ in target_depth..(row.depth as usize) {
        if cur == ROOT || cur.is_virtual() {
            return ROOT;
        }
        cur = tree.parent(cur);
    }
    cur
}

pub(crate) fn ancestor_chain_below(tree: &Tree, zoom: NodeId, id: NodeId) -> Option<Vec<NodeId>> {
    if id.is_virtual() || zoom.is_virtual() || !tree.contains(id) {
        return None;
    }
    let mut chain = Vec::new();
    let mut cur = id;
    while cur != zoom {
        if cur == ROOT || cur.is_virtual() {
            return None;
        }
        chain.push(cur);
        cur = tree.parent(cur);
    }
    chain.reverse();
    if chain[..chain.len().saturating_sub(1)].iter().any(|&a| tree.node(a).mirror != ROOT) {
        return None;
    }
    Some(chain)
}

pub(crate) fn find_live_row_in_search(rows: &[Row], tree: &Tree, zoom: NodeId, id: NodeId) -> Option<usize> {
    if id.is_virtual() || zoom.is_virtual() {
        return None;
    }
    let chain = ancestor_chain_below(tree, zoom, id)?;
    let mut range = 0..rows.len();
    for (lvl, &curr) in chain.iter().enumerate() {
        let key = (tree.node(curr).rank.as_str(), curr);
        let pos = range.start
            + rows[range.clone()].partition_point(|&r| {
                let c = child_at_depth(tree, r, lvl);
                (tree.node(c).rank.as_str(), c) < key
            });
        if pos >= range.end || rows[pos].id != curr {
            return None;
        }
        if lvl + 1 == chain.len() {
            return Some(pos);
        }
        let end = pos + 1 + rows[pos + 1..range.end].partition_point(|&r| child_at_depth(tree, r, lvl) == curr);
        range = (pos + 1)..end;
    }
    None
}

#[inline]
fn old_parent_of(tree: &Tree, id: NodeId, old_positions: &NodeIdMap<(NodeId, String)>) -> Option<NodeId> {
    if let Some(&(p, _)) = old_positions.get(&id) {
        return Some(p);
    }
    tree.record(id).map(|n| n.parent)
}

#[inline]
fn old_rank_of<'a>(tree: &'a Tree, id: NodeId, old_positions: &'a NodeIdMap<(NodeId, String)>) -> Option<&'a str> {
    if let Some((_, r)) = old_positions.get(&id) {
        return Some(r.as_str());
    }
    tree.record(id).map(|n| n.rank.as_str())
}

#[inline]
fn old_child_at_depth(tree: &Tree, row: Row, target_depth: usize, old_positions: &NodeIdMap<(NodeId, String)>) -> Option<NodeId> {
    let mut cur = row.id;
    for _ in target_depth..(row.depth as usize) {
        if cur == ROOT || cur.is_virtual() {
            return None;
        }
        cur = old_parent_of(tree, cur, old_positions)?;
    }
    Some(cur)
}

fn old_ancestor_chain_below(
    tree: &Tree,
    zoom: NodeId,
    id: NodeId,
    old_positions: &NodeIdMap<(NodeId, String)>,
) -> Result<Option<Vec<NodeId>>, OldPositionsIncomplete> {
    if id.is_virtual() || zoom.is_virtual() || id == zoom {
        return Ok(None);
    }
    let mut chain = Vec::new();
    let mut cur = id;
    while cur != zoom {
        if cur == ROOT || cur.is_virtual() {
            return Ok(None);
        }
        if chain.len() > 128 {
            return Err(OldPositionsIncomplete);
        }
        chain.push(cur);
        let Some(p) = old_parent_of(tree, cur, old_positions) else {
            return Err(OldPositionsIncomplete);
        };
        cur = p;
    }
    chain.reverse();
    Ok(Some(chain))
}

/// The pre-edit positions don't cover a bullet on the path being searched, so the old order
/// can't be replayed and the caller has to fall back to a full scan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OldPositionsIncomplete;

pub(crate) fn find_live_row_by_old_pos(
    rows: &[Row],
    tree: &Tree,
    zoom: NodeId,
    id: NodeId,
    old_positions: &NodeIdMap<(NodeId, String)>,
) -> Result<Option<usize>, OldPositionsIncomplete> {
    let Some(chain) = old_ancestor_chain_below(tree, zoom, id, old_positions)? else {
        return Ok(None);
    };
    let mut range = 0..rows.len();
    for (lvl, &curr) in chain.iter().enumerate() {
        let Some(curr_rank) = old_rank_of(tree, curr, old_positions) else {
            return Err(OldPositionsIncomplete);
        };
        let key = (curr_rank, curr);
        let mut bail = false;
        let pos = range.start
            + rows[range.clone()].partition_point(|&r| {
                let Some(c) = old_child_at_depth(tree, r, lvl, old_positions) else {
                    bail = true;
                    return false;
                };
                let Some(rk) = old_rank_of(tree, c, old_positions) else {
                    bail = true;
                    return false;
                };
                (rk, c) < key
            });
        if bail {
            return Err(OldPositionsIncomplete);
        }
        if pos >= range.end || rows[pos].id != curr {
            return Ok(None);
        }
        if lvl + 1 == chain.len() {
            return Ok(Some(pos));
        }
        let end = pos
            + 1
            + rows[pos + 1..range.end].partition_point(|&r| {
                let Some(c) = old_child_at_depth(tree, r, lvl, old_positions) else {
                    bail = true;
                    return false;
                };
                c == curr
            });
        if bail {
            return Err(OldPositionsIncomplete);
        }
        range = (pos + 1)..end;
    }
    Ok(None)
}

pub(crate) fn visible_chain_under_zoom(tree: &Tree, zoom: NodeId, id: NodeId, hide_completed: bool) -> Option<Vec<NodeId>> {
    if id == zoom || id.is_virtual() || zoom.is_virtual() || !tree.contains(id) {
        return None;
    }
    let node = tree.node(id);
    if node.mirror != ROOT || (hide_completed && node.completed) {
        return None;
    }
    let mut chain = vec![id];
    let mut cur = node.parent;
    while cur != zoom {
        if cur == ROOT || cur.is_virtual() || !tree.contains(cur) {
            return None;
        }
        let anc = tree.node(cur);
        if anc.mirror != ROOT || anc.collapsed || (hide_completed && anc.completed) {
            return None;
        }
        chain.push(cur);
        cur = anc.parent;
    }
    chain.reverse();
    Some(chain)
}

pub(crate) fn collect_visible_children_capped(
    tree: &Tree,
    parent: NodeId,
    start_depth: u16,
    hide_completed: bool,
    limit: usize,
) -> Option<Vec<Row>> {
    let kids = tree.children(parent);
    if kids.is_empty() {
        return Some(Vec::new());
    }
    let mut out = Vec::with_capacity(kids.len().min(limit));
    let mut stack: Vec<(NodeId, u16)> = Vec::with_capacity(kids.len() + 16);
    for &c in kids.iter().rev() {
        stack.push((c, start_depth));
    }
    while let Some((nid, depth)) = stack.pop() {
        let node = tree.node(nid);
        if node.mirror != ROOT {
            return None;
        }
        if hide_completed && node.completed {
            continue;
        }
        if out.len() >= limit {
            return None;
        }
        out.push(Row { id: nid, depth, role: SearchRole::None });
        if node.collapsed {
            continue;
        }
        let child_list = tree.children(nid);
        if !child_list.is_empty() {
            let next_d = depth.checked_add(1)?;
            for &c in child_list.iter().rev() {
                stack.push((c, next_d));
            }
        }
    }
    Some(out)
}

/// Binary-search insertion point for `chain` among the `rows` left without the `excluded` spans
/// (sorted and apart). The position counts only the rows that are left.
pub fn find_insert_pos_excluding(rows: &[Row], excluded: &[Range<usize>], tree: &Tree, chain: &[NodeId]) -> Option<usize> {
    let virt_len = rows.len() - excluded.iter().map(|r| r.len()).sum::<usize>();
    let phys = |v: usize| excluded.iter().fold(v, |at, r| if at < r.start { at } else { at + r.len() });
    let mut lo = 0usize;
    let mut hi = virt_len;
    let last = chain.len().checked_sub(1)?;
    for (lvl, &curr) in chain.iter().enumerate() {
        let key = (tree.node(curr).rank.as_str(), curr);
        let mut l = lo;
        let mut r = hi;
        while l < r {
            let mid = l + (r - l) / 2;
            let row = rows[phys(mid)];
            let c = child_at_depth(tree, row, lvl);
            if (tree.node(c).rank.as_str(), c) < key {
                l = mid + 1;
            } else {
                r = mid;
            }
        }
        let pos = l;
        if lvl < last {
            if pos >= hi || rows[phys(pos)].id != curr {
                return None;
            }
            let mut el = pos + 1;
            let mut er = hi;
            while el < er {
                let mid = el + (er - el) / 2;
                if child_at_depth(tree, rows[phys(mid)], lvl) == curr {
                    el = mid + 1;
                } else {
                    er = mid;
                }
            }
            lo = pos + 1;
            hi = el;
        } else {
            return Some(pos);
        }
    }
    None
}

pub(crate) fn build_row_index_map(rows: &[Row]) -> NodeIdMap<usize> {
    let mut map = NodeIdMap::with_capacity_and_hasher(rows.len(), Default::default());
    for (ix, r) in rows.iter().enumerate() {
        map.insert(r.id, ix);
    }
    map
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn collect_filtered_subtree(
    tree: &Tree,
    root_id: NodeId,
    root_depth: u16,
    query: &Query,
    hide_completed: bool,
    search_expanded: &std::collections::HashSet<NodeId>,
    parent_expanded: bool,
    now: i64,
    sticky: &NodeIdSet,
    scratch: &mut SearchScratch,
) -> Vec<Row> {
    let hide = hide_completed && !query.wants_completed();
    let mut out = Vec::new();
    let root_node = tree.node(root_id);
    let root_content = tree.content(root_id);
    let root_sticky = sticky.contains(&root_id);
    if hide && root_content.completed && !root_sticky {
        return out;
    }
    let root_vis = !hide || !root_content.completed;
    let root_match = root_vis && query.matches_with(root_content, now, scratch);
    let root_via_exp = root_vis && parent_expanded;
    let root_role = if root_match {
        SearchRole::Match
    } else if root_via_exp {
        SearchRole::ExpandedDescendant
    } else if root_sticky {
        SearchRole::None
    } else {
        SearchRole::Ancestor
    };
    let mut path = vec![Row { id: root_id, depth: root_depth, role: root_role }];
    let mut exp_chain = vec![search_expanded.contains(&root_id) || search_expanded.contains(&tree.source(root_id))];
    let mut emitted = 0usize;
    if root_match || root_via_exp || root_sticky {
        out.push(path[0]);
        emitted = 1;
    }
    if root_node.mirror != ROOT || !tree.has_children(root_id) {
        return out;
    }
    let mut cursor = OutlineCursor::below(root_id);
    while let Some((desc_id, rel_d)) = cursor.next(tree) {
        let d_node = tree.node(desc_id);
        let d_content = tree.content(desc_id);
        let d_sticky = sticky.contains(&desc_id);
        if hide && d_content.completed && !d_sticky {
            cursor.skip_children();
            continue;
        }
        if d_node.mirror != ROOT {
            cursor.skip_children();
        }
        path.truncate(rel_d + 1);
        exp_chain.truncate(rel_d + 1);
        emitted = emitted.min(rel_d + 1);
        let p_exp = *exp_chain.last().unwrap_or(&false);
        let d_vis = !hide || !d_content.completed;
        let d_match = d_vis && query.matches_with(d_content, now, scratch);
        let d_via_exp = d_vis && p_exp;
        let row_depth = (root_depth as usize + 1 + rel_d).min(u16::MAX as usize) as u16;
        path.push(Row { id: desc_id, depth: row_depth, role: SearchRole::Ancestor });
        exp_chain.push(search_expanded.contains(&desc_id) || search_expanded.contains(&tree.source(desc_id)));
        if d_match || (d_via_exp && emitted == rel_d + 1) || d_sticky {
            path.last_mut().unwrap().role = if d_match {
                SearchRole::Match
            } else if d_via_exp {
                SearchRole::ExpandedDescendant
            } else {
                SearchRole::None
            };
            out.extend_from_slice(&path[emitted..]);
            emitted = path.len();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use flowie_core::{flatten_mapped, ViewOptions};

    fn make_virtual_id(n: u128) -> NodeId {
        NodeId((n + 1) | (8u128 << 76))
    }

    #[test]
    fn find_live_row_in_search_guards_folded_deleted_and_virtual() {
        let mut tree = Tree::new();
        let parent = tree.create_at(ROOT, 0, "parent");
        let folded_child = tree.create_at(parent, 0, "folded");
        tree.set_collapsed(parent, true);
        let mut visible = Vec::new();
        for i in 0..200 {
            visible.push(tree.create_at(ROOT, i + 1, &format!("item {i}")));
        }
        let deleted = tree.create_at(ROOT, 201, "gone");
        tree.remove(deleted);

        let (rows, _) = flatten_mapped(&tree, ROOT, &ViewOptions::default());
        assert_eq!(find_live_row_in_search(&rows, &tree, ROOT, parent), Some(0));
        assert_eq!(find_live_row_in_search(&rows, &tree, ROOT, visible[150]), Some(151));
        assert_eq!(find_live_row_in_search(&rows, &tree, ROOT, folded_child), None);
        assert_eq!(find_live_row_in_search(&rows, &tree, ROOT, deleted), None);
        assert_eq!(find_live_row_in_search(&rows, &tree, ROOT, ROOT), None);
        assert_eq!(find_live_row_in_search(&rows, &tree, ROOT, make_virtual_id(1)), None);
        assert_eq!(find_live_row_in_search(&rows, &tree, make_virtual_id(1), parent), None);
    }
}
