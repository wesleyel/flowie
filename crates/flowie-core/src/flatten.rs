//! Turns the tree into the flat list of rows the UI shows.

use std::collections::HashMap;

use crate::search::{OutlineCursor, Query, SearchScratch};
use crate::tree::{now_millis, virtual_id, NodeId, NodeIdSet, Tree, ROOT};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    /// Row identity: the node id, or a virtual id for rows inside a mirror.
    pub id: NodeId,
    /// 0 = direct child of the zoom root.
    pub depth: u16,
}

#[derive(Debug, Clone, Default)]
pub struct ViewOptions {
    pub hide_completed: bool,
    pub query: Option<Query>,
}

/// Visible rows under `root`. Collapsed nodes hide their children. With a
/// query, only matches and their ancestors show (collapse is ignored so
/// matches deep inside collapsed nodes are found).
pub fn flatten(tree: &Tree, root: NodeId, opts: &ViewOptions) -> Vec<Row> {
    flatten_mapped(tree, root, opts).0
}

/// Like `flatten`, also returning (virtual row id, real node) pairs for rows
/// shown inside mirrors; register them with `Tree::add_virtuals`.
pub fn flatten_mapped(tree: &Tree, root: NodeId, opts: &ViewOptions) -> (Vec<Row>, Vec<(NodeId, NodeId)>) {
    let mut rows = Vec::new();
    let mut map = Vec::new();
    match &opts.query {
        Some(q) if !q.is_empty() => {
            let mut scan = FilterRows::new(tree, root, q.clone(), opts.hide_completed);
            scan.advance(tree, usize::MAX);
            return scan.finish();
        }
        _ => {
            walk(tree, root, opts.hide_completed, &mut rows, &mut map);
        }
    }
    (rows, map)
}

enum WalkFrame {
    Visit { key: NodeId, real: NodeId, depth: u16, virt: bool },
    PopMirror,
}

fn walk(tree: &Tree, parent: NodeId, hide_completed: bool, rows: &mut Vec<Row>, map: &mut Vec<(NodeId, NodeId)>) {
    let top_virtual = parent.is_virtual() || tree.node(parent).mirror != ROOT;
    let parent_src = tree.source(parent);
    let kids = tree.children(parent_src);
    if kids.is_empty() {
        return;
    }
    if parent == ROOT && kids.iter().any(|&c| !tree.node_real(c).collapsed && tree.has_children_unchecked(c)) {
        rows.reserve(tree.len());
    } else {
        rows.reserve(kids.len());
    }
    let mut mirror_path: Vec<NodeId> = Vec::new();
    let mut stack: Vec<WalkFrame> = Vec::with_capacity(kids.len() + 32);
    for &c in kids.iter().rev() {
        let key = if top_virtual { virtual_id(parent, c) } else { c };
        stack.push(WalkFrame::Visit { key, real: c, depth: 0, virt: top_virtual });
    }
    while let Some(frame) = stack.pop() {
        let WalkFrame::Visit { key, real, depth: d, virt } = frame else {
            mirror_path.pop();
            continue;
        };
        let node = tree.node_real(real);
        let (src, is_mirror, completed) = if node.mirror != ROOT {
            match tree.get(node.mirror) {
                Some(src_node) => (node.mirror, true, src_node.completed),
                None => (real, false, node.completed),
            }
        } else {
            (real, false, node.completed)
        };
        if hide_completed && completed {
            continue;
        }
        rows.push(Row { id: key, depth: d });
        if key != real {
            map.push((key, real));
        }
        if node.collapsed {
            continue;
        }
        // A mirror whose source is already being expanded above would loop.
        if is_mirror && (mirror_path.contains(&src) || d > 60) {
            continue;
        }
        let child_list = tree.children_unchecked(src);
        if child_list.is_empty() {
            continue;
        }
        if is_mirror {
            mirror_path.push(src);
            stack.push(WalkFrame::PopMirror);
        }
        let child_virtual = virt || is_mirror;
        let next_d = d + 1;
        for &c in child_list.iter().rev() {
            let ckey = if child_virtual { virtual_id(key, c) } else { c };
            stack.push(WalkFrame::Visit { key: ckey, real: c, depth: next_d, virt: child_virtual });
        }
    }
}

/// A search view in outline order. Each match flushes only the part of its branch that
/// hasn't already been emitted. Thus even a broad query visits each node and emits each row
/// once, without building a set of IDs or re-walking the outline to recover their order.
pub struct FilterRows {
    cursor: OutlineCursor,
    virtual_root: Option<NodeId>,
    query: Query,
    hide_completed: bool,
    now: i64,
    scratch: SearchScratch,
    path: Vec<(Row, NodeId)>,
    emitted: usize,
    rows: Vec<Row>,
    virtuals: Vec<(NodeId, NodeId)>,
}

impl FilterRows {
    pub fn new(tree: &Tree, root: NodeId, query: Query, hide_completed: bool) -> Self {
        Self {
            cursor: OutlineCursor::below(tree.source(root)),
            virtual_root: (root.is_virtual() || tree.node(root).mirror != ROOT).then_some(root),
            query,
            hide_completed,
            now: now_millis(),
            scratch: SearchScratch::default(),
            path: Vec::new(),
            emitted: 0,
            rows: Vec::new(),
            virtuals: Vec::new(),
        }
    }

    /// Process up to `budget` nodes. Returns true when complete. Between calls the caller
    /// must invalidate the scan if the tree changes.
    pub fn advance(&mut self, tree: &Tree, budget: usize) -> bool {
        for _ in 0..budget {
            let Some((id, depth)) = self.cursor.next(tree) else { return true };
            let node = tree.node(id);
            // Search ignores collapse. Mirror contents appear at their source.
            if node.mirror != ROOT {
                self.cursor.skip_children();
            }
            self.path.truncate(depth);
            self.emitted = self.emitted.min(depth);
            let key = self.virtual_root.map_or(id, |root| virtual_id(self.path.last().map_or(root, |(r, _)| r.id), id));
            self.path.push((Row { id: key, depth: depth.min(u16::MAX as usize) as u16 }, id));
            if (!self.hide_completed || !node.completed) && self.query.matches_with(node, self.now, &mut self.scratch) {
                for &(row, real) in &self.path[self.emitted..] {
                    self.rows.push(row);
                    if row.id != real {
                        self.virtuals.push((row.id, real));
                    }
                }
                self.emitted = self.path.len();
            }
        }
        false
    }

    pub fn finish(self) -> (Vec<Row>, Vec<(NodeId, NodeId)>) {
        (self.rows, self.virtuals)
    }
}

/// A row in the displayed list: present rows plus rows animating out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayRow {
    pub row: Row,
    pub leaving: bool,
}

/// Merge the new rows with rows that disappeared since `old`, keeping each
/// leaving row right after the row that preceded it before, so it can
/// shrink in place instead of vanishing.
pub fn merge_leaving(old: &[Row], new: &[Row]) -> Vec<DisplayRow> {
    let new_ids: NodeIdSet = new.iter().map(|r| r.id).collect();
    // anchor (an id present in `new`, or None for the top) -> leaving rows after it
    let mut after: HashMap<Option<NodeId>, Vec<Row>> = HashMap::new();
    let mut anchor = None;
    for r in old {
        if new_ids.contains(&r.id) {
            anchor = Some(r.id);
        } else {
            after.entry(anchor).or_default().push(*r);
        }
    }
    let mut out = Vec::with_capacity(new.len() + after.values().map(Vec::len).sum::<usize>());
    if let Some(top) = after.remove(&None) {
        out.extend(top.into_iter().map(|row| DisplayRow { row, leaving: true }));
    }
    for r in new {
        out.push(DisplayRow { row: *r, leaving: false });
        if let Some(gone) = after.remove(&Some(r.id)) {
            out.extend(gone.into_iter().map(|row| DisplayRow { row, leaving: true }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_batches_keep_only_matched_branches_in_order() {
        let mut tree = Tree::new();
        let parent = tree.create_at(ROOT, 0, "folder");
        tree.set_collapsed(parent, true);
        tree.set_completed(parent, true);
        let a = tree.create_at(parent, 0, "hit a");
        tree.create_at(parent, 1, "other");
        let branch = tree.create_at(parent, 2, "another folder");
        let b = tree.create_at(branch, 0, "hit b");
        let c = tree.create_at(ROOT, 1, "hit c");
        let hidden = tree.create_at(ROOT, 2, "hit done");
        tree.set_completed(hidden, true);
        let mirror = tree.create_mirror(parent, ROOT, 3).unwrap();
        let query = Query::parse("hit");
        let mut scan = FilterRows::new(&tree, ROOT, query.clone(), true);
        while !scan.advance(&tree, 1) {}
        let (rows, map) = scan.finish();
        assert!(map.is_empty());
        assert_eq!(rows.iter().map(|r| (r.id, r.depth)).collect::<Vec<_>>(), [(parent, 0), (a, 1), (branch, 1), (b, 2), (c, 0)]);
        let mut scan = FilterRows::new(&tree, mirror, query, true);
        while !scan.advance(&tree, 2) {}
        let (rows, map) = scan.finish();
        tree.add_virtuals(map);
        assert!(rows.iter().all(|r| r.id.is_virtual()));
        assert_eq!(rows.iter().map(|r| (tree.resolve(r.id), r.depth)).collect::<Vec<_>>(), [(a, 0), (branch, 0), (b, 1)]);
    }
}
