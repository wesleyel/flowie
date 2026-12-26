//! Turns the tree into the flat list of rows the UI shows.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::search::{Query, SearchScratch};
use crate::tree::{now_millis, virtual_id, NodeId, NodeIdSet, Tree, ROOT};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchRole {
    #[default]
    None,
    Match,
    Ancestor,
    ExpandedDescendant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    /// Row identity: the node id, or a virtual id for rows inside a mirror.
    pub id: NodeId,
    /// 0 = direct child of the zoom root.
    pub depth: u16,
    /// Role of this row in a filtered search view (`SearchRole::None` outside search).
    pub role: SearchRole,
}

#[derive(Debug, Clone, Default)]
pub struct ViewOptions {
    pub hide_completed: bool,
    pub query: Option<Query>,
    /// Nodes whose children are temporarily expanded inline during search.
    pub search_expanded: Arc<HashSet<NodeId>>,
    /// A row currently being edited so it (and its ancestors) never vanish mid-typing during search.
    pub keep_visible: Option<NodeId>,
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
    if let Some(q) = opts.query.as_ref().filter(|q| !q.is_empty()) {
        let mut scan =
            FilterRows::new(tree, root, q.clone(), opts.hide_completed).with_expansion(opts.search_expanded.clone(), opts.keep_visible);
        scan.advance(tree, usize::MAX);
        return scan.finish();
    }
    flatten_outline(tree, root, opts.hide_completed, None)
}

enum WalkFrame {
    Visit { key: NodeId, real: NodeId, depth: u16, virt: bool },
    PopMirror,
}

/// Project an unfiltered outline. A temporary fold override applies only to this walk:
/// `Some(true)` shows direct children, `Some(false)` follows every branch, and `None` uses saved folds.
pub fn flatten_outline(tree: &Tree, parent: NodeId, hide_completed: bool, collapsed: Option<bool>) -> (Vec<Row>, Vec<(NodeId, NodeId)>) {
    let mut rows = Vec::new();
    let mut map = Vec::new();
    let top_virtual = parent.is_virtual() || tree.node(parent).mirror != ROOT;
    let parent_src = tree.source(parent);
    let kids = tree.children(parent_src);
    if kids.is_empty() {
        return (rows, map);
    }
    if collapsed == Some(true) {
        rows.reserve(kids.len());
    } else if parent == ROOT && kids.iter().any(|&c| !tree.node_real(c).collapsed && tree.has_children_unchecked(c)) {
        rows.reserve(tree.len());
    } else if kids.len() >= 1024 {
        let step = (kids.len() / 64).max(1);
        let expanded_sample =
            kids.iter().step_by(step).take(64).filter(|&&c| !tree.node_real(c).collapsed && tree.has_children_unchecked(c)).count();
        if expanded_sample >= 16 {
            rows.reserve(tree.len());
        } else if expanded_sample > 0 {
            rows.reserve(kids.len().saturating_mul(4).min(tree.len()));
        } else {
            rows.reserve(kids.len());
        }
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
        rows.push(Row { id: key, depth: d, role: SearchRole::None });
        if key != real {
            map.push((key, real));
        }
        if collapsed.unwrap_or(node.collapsed) || d == u16::MAX {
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
    (rows, map)
}

struct PathFrame {
    row: Row,
    real: NodeId,
    /// Whether this node is in `search_expanded`.
    expanded: bool,
    /// Eligible to be shown as `ExpandedDescendant` if its parent is emitted.
    via_expand: bool,
    /// Completed subtrees of earlier children reached via `expanded` before this frame was emitted.
    pending: Vec<(Row, NodeId)>,
}

/// A search view in outline order. Each match flushes only the part of its branch that
/// hasn't already been emitted. Thus even a broad query visits each node and emits each row
/// once, without building a set of IDs or re-walking the outline to recover their order.
pub struct FilterRows {
    /// Saved DFS stack of `(parent_id, next_child_idx)` across `advance()` batches.
    cursor_stack: Vec<(NodeId, usize)>,
    virtual_root: Option<NodeId>,
    query: Query,
    hide_completed: bool,
    search_expanded: Arc<HashSet<NodeId>>,
    keep_visible: Option<NodeId>,
    sticky: Arc<HashSet<NodeId>>,
    now: i64,
    scratch: SearchScratch,
    path: Vec<PathFrame>,
    /// Lightweight `Copy` ancestor stack used when no expansion / keep_visible / sticky / virtual root is active.
    fast_path: Vec<Row>,
    emitted: usize,
    rows: Vec<Row>,
    virtuals: Vec<(NodeId, NodeId)>,
}

impl FilterRows {
    pub fn new(tree: &Tree, root: NodeId, query: Query, hide_completed: bool) -> Self {
        let root_src = tree.source(root);
        let cursor_stack = if root_src == ROOT || tree.contains(root_src) { vec![(root_src, 0)] } else { Vec::new() };
        Self {
            cursor_stack,
            virtual_root: (root.is_virtual() || tree.node(root).mirror != ROOT).then_some(root),
            query,
            hide_completed,
            search_expanded: Arc::default(),
            keep_visible: None,
            sticky: Arc::default(),
            now: now_millis(),
            scratch: SearchScratch::default(),
            path: Vec::with_capacity(16),
            fast_path: Vec::with_capacity(16),
            emitted: 0,
            rows: Vec::with_capacity(tree.len().min(256)),
            virtuals: Vec::new(),
        }
    }

    pub fn with_expansion(mut self, search_expanded: Arc<HashSet<NodeId>>, keep_visible: Option<NodeId>) -> Self {
        self.search_expanded = search_expanded;
        self.keep_visible = keep_visible;
        self
    }

    pub fn with_sticky(mut self, sticky: Arc<HashSet<NodeId>>) -> Self {
        self.sticky = sticky;
        self
    }

    fn emit_row(&mut self, row: Row, real: NodeId) {
        self.rows.push(row);
        if row.id != real {
            self.virtuals.push((row.id, real));
        }
    }

    fn pop_to(&mut self, depth: usize) {
        while self.path.len() > depth {
            let idx = self.path.len() - 1;
            let frame = self.path.pop().unwrap();
            if idx >= self.emitted && frame.via_expand {
                if let Some(parent) = self.path.last_mut() {
                    let mut row = frame.row;
                    row.role = SearchRole::ExpandedDescendant;
                    parent.pending.push((row, frame.real));
                    parent.pending.extend(frame.pending);
                }
            }
        }
        self.emitted = self.emitted.min(depth);
    }

    fn flush_path(&mut self, leaf_role: SearchRole) {
        let len = self.path.len();
        for idx in self.emitted..len {
            let role = if idx + 1 == len { leaf_role } else { SearchRole::Ancestor };
            let mut row = self.path[idx].row;
            row.role = role;
            let real = self.path[idx].real;
            self.emit_row(row, real);
            if idx + 1 < len && !self.path[idx].pending.is_empty() {
                let pending = std::mem::take(&mut self.path[idx].pending);
                for (prow, preal) in pending {
                    self.emit_row(prow, preal);
                }
            }
        }
        self.emitted = len;
    }

    /// Process up to `budget` nodes. Returns true when complete. Between calls the caller
    /// must invalidate the scan if the tree changes.
    pub fn advance(&mut self, tree: &Tree, budget: usize) -> bool {
        if self.cursor_stack.is_empty() {
            return true;
        }
        let hide = self.hide_completed && !self.query.wants_completed();
        let mut local: Vec<(NodeId, &[NodeId], usize)> =
            self.cursor_stack.iter().map(|&(parent, next)| (parent, tree.children_unchecked(parent), next)).collect();

        if self.virtual_root.is_none() && self.search_expanded.is_empty() && self.keep_visible.is_none() && self.sticky.is_empty() {
            for _ in 0..budget {
                let (id, depth) = loop {
                    let Some(&mut (_, kids, ref mut next)) = local.last_mut() else {
                        self.cursor_stack.clear();
                        self.fast_path.clear();
                        self.emitted = 0;
                        return true;
                    };
                    if *next < kids.len() {
                        let id = kids[*next];
                        *next += 1;
                        break (id, local.len() - 1);
                    }
                    local.pop();
                };
                let node = tree.node_real(id);
                let is_mirror = node.mirror != ROOT;
                let content = if is_mirror { tree.content(id) } else { node };
                if hide && content.completed {
                    continue;
                }
                self.fast_path.truncate(depth);
                self.emitted = self.emitted.min(depth);
                self.fast_path.push(Row { id, depth: depth.min(u16::MAX as usize) as u16, role: SearchRole::Ancestor });
                if self.query.matches_with(node, self.now, &mut self.scratch) {
                    self.fast_path[depth].role = SearchRole::Match;
                    self.rows.extend_from_slice(&self.fast_path[self.emitted..]);
                    self.emitted = self.fast_path.len();
                }
                if !is_mirror {
                    let child_kids = tree.children_unchecked(id);
                    if !child_kids.is_empty() {
                        local.push((id, child_kids, 0));
                    }
                }
            }
            self.cursor_stack.clear();
            self.cursor_stack.extend(local.iter().map(|&(p, _, next)| (p, next)));
            return false;
        }

        for _ in 0..budget {
            let (id, depth) = loop {
                let Some(&mut (_, kids, ref mut next)) = local.last_mut() else {
                    self.cursor_stack.clear();
                    self.pop_to(0);
                    return true;
                };
                if *next < kids.len() {
                    let id = kids[*next];
                    *next += 1;
                    break (id, local.len() - 1);
                }
                local.pop();
            };
            let node = tree.node_real(id);
            let is_mirror = node.mirror != ROOT;
            // Search ignores collapse. Mirror contents appear at their source.
            let content = if is_mirror { tree.content(id) } else { node };
            self.pop_to(depth);
            let key = self.virtual_root.map_or(id, |root| virtual_id(self.path.last().map_or(root, |f| f.row.id), id));
            let is_kept = self.keep_visible.is_some_and(|kv| kv == key || kv == id)
                || (!self.sticky.is_empty() && (self.sticky.contains(&key) || self.sticky.contains(&id)));
            if hide && content.completed && !is_kept {
                continue;
            }
            let visible_by_completed = !hide || !content.completed;
            let parent_expanded = self.path.last().is_some_and(|f| f.expanded);
            let via_expand = parent_expanded && visible_by_completed;
            let is_expanded = !self.search_expanded.is_empty()
                && (self.search_expanded.contains(&key)
                    || self.search_expanded.contains(&id)
                    || (content.id != id && self.search_expanded.contains(&content.id)));

            let is_match = visible_by_completed && self.query.matches_with(node, self.now, &mut self.scratch);

            self.path.push(PathFrame {
                row: Row { id: key, depth: depth.min(u16::MAX as usize) as u16, role: SearchRole::Ancestor },
                real: id,
                expanded: is_expanded,
                via_expand,
                pending: Vec::new(),
            });

            if is_match {
                self.flush_path(SearchRole::Match);
            } else if via_expand && self.emitted == depth {
                // Immediate parent is already emitted and expanded: emit this child inline.
                self.flush_path(SearchRole::ExpandedDescendant);
            } else if is_kept {
                let role = if via_expand { SearchRole::ExpandedDescendant } else { SearchRole::None };
                self.flush_path(role);
            }

            if !is_mirror {
                let child_kids = tree.children_unchecked(id);
                if !child_kids.is_empty() {
                    local.push((id, child_kids, 0));
                }
            }
        }
        self.cursor_stack.clear();
        self.cursor_stack.extend(local.iter().map(|&(p, _, next)| (p, next)));
        false
    }

    pub fn finish(self) -> (Vec<Row>, Vec<(NodeId, NodeId)>) {
        (self.rows, self.virtuals)
    }
}

/// Resumable refinement of a completed search in outline order. The caller must
/// verify that the new query refines the old one and that search expansion and
/// sticky overrides are absent.
pub struct RefineRows {
    /// None if a different-sized source was supplied between slices.
    source_len: Option<usize>,
    next: usize,
    delta: Query,
    now: i64,
    keep_visible: Option<NodeId>,
    scratch: SearchScratch,
    path: Vec<Row>,
    emitted: usize,
    out: Vec<Row>,
}

impl RefineRows {
    pub fn new(query: &Query, prev_query: &Query, keep_visible: Option<NodeId>, row_count: usize) -> Self {
        Self {
            source_len: Some(row_count),
            next: 0,
            delta: query.delta_against(prev_query),
            now: now_millis(),
            keep_visible,
            scratch: SearchScratch::default(),
            path: Vec::with_capacity(16),
            emitted: 0,
            out: Vec::with_capacity(row_count.min(256)),
        }
    }

    /// Process up to `budget` rows. True means stop and call `finish`. The
    /// caller must check the tree and row generations before every slice:
    /// a length check alone cannot detect a same-size source replacement.
    pub fn advance(&mut self, tree: &Tree, prev_rows: &[Row], budget: usize) -> bool {
        if self.source_len != Some(prev_rows.len()) {
            self.source_len = None;
            return true;
        }
        let end = self.next.saturating_add(budget).min(prev_rows.len());
        for &r in &prev_rows[self.next..end] {
            let d = r.depth as usize;
            self.path.truncate(d);
            self.emitted = self.emitted.min(d);
            self.path.push(Row { id: r.id, depth: r.depth, role: SearchRole::Ancestor });
            let role = if r.role == SearchRole::Match && self.delta.matches_with(tree.node(r.id), self.now, &mut self.scratch) {
                SearchRole::Match
            } else if matches!(r.role, SearchRole::Match | SearchRole::None)
                && self.keep_visible.is_some_and(|kv| kv == r.id || kv == tree.resolve(r.id))
            {
                SearchRole::None
            } else {
                continue;
            };
            self.path[d].role = role;
            self.out.extend_from_slice(&self.path[self.emitted..]);
            self.emitted = self.path.len();
        }
        self.next = end;
        self.next == prev_rows.len()
    }

    /// Never publish partial results or a scan invalidated by a length change.
    pub fn finish(self) -> Option<Vec<Row>> {
        (self.source_len == Some(self.next)).then_some(self.out)
    }
}

/// Refine a completed search result slice `prev_rows` for a monotonically stricter `query`
/// (caller must verify `query.is_refinement_of(prev_query, hide_completed)`, no inline
/// expansions/sticky overrides, and `keep_visible.is_none() || keep_visible == prev_keep_visible`).
pub fn refine_filtered_rows(tree: &Tree, prev_rows: &[Row], query: &Query, prev_query: &Query, keep_visible: Option<NodeId>) -> Vec<Row> {
    let mut scan = RefineRows::new(query, prev_query, keep_visible, prev_rows.len());
    scan.advance(tree, prev_rows, usize::MAX);
    scan.finish().expect("one pass over an unchanged slice")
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
        assert_eq!(rows.iter().map(|r| (r.id, r.depth)).collect::<Vec<_>>(), [(c, 0)]);

        // With `hide_completed = false`, the completed parent branch and `hidden` are included.
        let mut scan = FilterRows::new(&tree, ROOT, query.clone(), false);
        while !scan.advance(&tree, 1) {}
        let (rows, map) = scan.finish();
        assert!(map.is_empty());
        assert_eq!(
            rows.iter().map(|r| (r.id, r.depth)).collect::<Vec<_>>(),
            [(parent, 0), (a, 1), (branch, 1), (b, 2), (c, 0), (hidden, 0)]
        );

        // Zoomed inside `mirror` (whose source is `parent`), uncompleted children still show.
        let mut scan = FilterRows::new(&tree, mirror, query, true);
        while !scan.advance(&tree, 2) {}
        let (rows, map) = scan.finish();
        tree.add_virtuals(map);
        assert!(rows.iter().all(|r| r.id.is_virtual()));
        assert_eq!(rows.iter().map(|r| (tree.resolve(r.id), r.depth)).collect::<Vec<_>>(), [(a, 0), (branch, 0), (b, 1)]);
        assert_eq!(rows.iter().map(|r| r.role).collect::<Vec<_>>(), [SearchRole::Match, SearchRole::Ancestor, SearchRole::Match]);
    }

    #[test]
    fn search_prunes_completed_parent_subtrees_consistently_with_normal_view() {
        let mut tree = Tree::new();
        let done_parent = tree.create_at(ROOT, 0, "done folder");
        tree.set_completed(done_parent, true);
        let child_hit = tree.create_at(done_parent, 0, "needle inside done");
        let _grand_hit = tree.create_at(child_hit, 0, "needle deeper");

        let open_parent = tree.create_at(ROOT, 1, "open folder");
        tree.set_collapsed(open_parent, true);
        let open_hit = tree.create_at(open_parent, 0, "needle inside open");

        // Completed parent subtree is pruned even if `search_expanded` mentions it.
        let opts = ViewOptions {
            hide_completed: true,
            query: Some(Query::parse("needle")),
            search_expanded: Arc::new([done_parent].into_iter().collect()),
            keep_visible: None,
        };
        let rows = flatten(&tree, ROOT, &opts);
        assert_eq!(
            rows.iter().map(|r| (r.id, r.depth, r.role)).collect::<Vec<_>>(),
            vec![(open_parent, 0, SearchRole::Ancestor), (open_hit, 1, SearchRole::Match)]
        );

        // A completed row explicitly held via `keep_visible` stays visible while editing.
        let kept_opts = ViewOptions { keep_visible: Some(done_parent), ..opts };
        let kept_rows = flatten(&tree, ROOT, &kept_opts);
        assert_eq!(kept_rows[0], Row { id: done_parent, depth: 0, role: SearchRole::None });
    }

    #[test]
    fn search_explicit_completed_queries_override_hide_completed() {
        let mut tree = Tree::new();
        let done_parent = tree.create_at(ROOT, 0, "archived");
        tree.set_completed(done_parent, true);
        let done_child = tree.create_at(done_parent, 0, "hit nested done");
        tree.set_completed(done_child, true);
        let open_child = tree.create_at(done_parent, 1, "hit nested open");
        let done_leaf = tree.create_at(ROOT, 1, "hit standalone done");
        tree.set_completed(done_leaf, true);
        let _open_leaf = tree.create_at(ROOT, 2, "hit standalone open");

        for raw in ["is:done", "is:completed", "-is:open"] {
            let opts = ViewOptions { hide_completed: true, query: Some(Query::parse(raw)), ..Default::default() };
            let rows = flatten(&tree, ROOT, &opts);
            assert_eq!(
                rows.iter().map(|r| (r.id, r.depth, r.role)).collect::<Vec<_>>(),
                vec![(done_parent, 0, SearchRole::Match), (done_child, 1, SearchRole::Match), (done_leaf, 0, SearchRole::Match),],
                "query {raw:?} should override hide_completed"
            );
        }

        let combined = ViewOptions { hide_completed: true, query: Some(Query::parse("hit is:done")), ..Default::default() };
        let rows = flatten(&tree, ROOT, &combined);
        assert_eq!(
            rows.iter().map(|r| (r.id, r.depth, r.role)).collect::<Vec<_>>(),
            vec![(done_parent, 0, SearchRole::Ancestor), (done_child, 1, SearchRole::Match), (done_leaf, 0, SearchRole::Match),]
        );
        let _ = open_child;
    }

    #[test]
    fn search_expansion_emits_children_nested_ancestors_and_respects_completed() {
        let mut tree = Tree::new();
        // Ancestor with siblings before and after a matching child
        let anc = tree.create_at(ROOT, 0, "project");
        let sib_before = tree.create_at(anc, 0, "before");
        let hit = tree.create_at(anc, 1, "target item");
        let child_plain = tree.create_at(hit, 0, "sub note");
        let grand_plain = tree.create_at(child_plain, 0, "deep note");
        let child_hit = tree.create_at(hit, 1, "target sub");
        let child_done = tree.create_at(hit, 2, "done sub");
        tree.set_completed(child_done, true);
        let sib_after = tree.create_at(anc, 2, "after");

        // Unrelated branch whose id happens to be in search_expanded must NOT leak
        let unrelated = tree.create_at(ROOT, 1, "other");
        let _unrelated_child = tree.create_at(unrelated, 0, "secret");

        let query = Query::parse("target");
        let expanded: Arc<HashSet<NodeId>> = Arc::new([anc, hit, child_plain, unrelated].into_iter().collect());
        let opts = ViewOptions { hide_completed: true, query: Some(query.clone()), search_expanded: expanded.clone(), keep_visible: None };
        let rows = flatten(&tree, ROOT, &opts);

        let expected = vec![
            (anc, 0, SearchRole::Ancestor),
            (sib_before, 1, SearchRole::ExpandedDescendant),
            (hit, 1, SearchRole::Match),
            (child_plain, 2, SearchRole::ExpandedDescendant),
            (grand_plain, 3, SearchRole::ExpandedDescendant),
            (child_hit, 2, SearchRole::Match),
            (sib_after, 1, SearchRole::ExpandedDescendant),
        ];
        assert_eq!(rows.iter().map(|r| (r.id, r.depth, r.role)).collect::<Vec<_>>(), expected);

        // Step-by-step batched scan yields the exact same output.
        let mut scan = FilterRows::new(&tree, ROOT, query, true).with_expansion(expanded, None);
        while !scan.advance(&tree, 1) {}
        let (batched, _) = scan.finish();
        assert_eq!(batched, rows);
    }

    #[test]
    fn search_keep_visible_preserves_edited_row_and_ancestors() {
        let mut tree = Tree::new();
        let parent = tree.create_at(ROOT, 0, "folder");
        let edited = tree.create_at(parent, 0, "no longer matching");
        let _other = tree.create_at(parent, 1, "unrelated");
        let match_row = tree.create_at(ROOT, 1, "needle");

        let opts = ViewOptions {
            hide_completed: false,
            query: Some(Query::parse("needle")),
            search_expanded: Arc::default(),
            keep_visible: Some(edited),
        };
        let rows = flatten(&tree, ROOT, &opts);
        assert_eq!(
            rows.iter().map(|r| (r.id, r.depth, r.role)).collect::<Vec<_>>(),
            vec![(parent, 0, SearchRole::Ancestor), (edited, 1, SearchRole::None), (match_row, 0, SearchRole::Match),]
        );
    }

    #[test]
    fn refinement_resumes_across_ancestor_and_mirror_boundaries() {
        let mut tree = Tree::new();
        let book = tree.create_at(ROOT, 0, "book");
        let mirror = tree.create_mirror(book, ROOT, 1).unwrap();
        let chapter = tree.create_at(book, 0, "chapter");
        for i in 0..510 {
            tree.create_at(chapter, i, if i % 20 == 0 { "计划 附记" } else { "计划" });
        }
        // The next ancestor is the last row of the first 512-row batch.
        let section = tree.create_at(chapter, 510, "section");
        let hit = tree.create_at(section, 0, "计划 附记");
        let edited = tree.create_at(section, 1, "计划 草稿");
        let hidden = tree.create_at(section, 2, "计划 附记");
        tree.set_completed(hidden, true);
        tree.set_collapsed(section, true);
        let prev = Query::parse("计划");
        let next = Query::parse("计划 附记");
        for zoom in [book, mirror] {
            let opts = ViewOptions { hide_completed: true, query: Some(prev.clone()), keep_visible: Some(edited), ..Default::default() };
            let (rows, virtuals) = flatten_mapped(&tree, zoom, &opts);
            tree.add_virtuals(virtuals);
            assert_eq!(tree.resolve(rows[511].id), section);
            assert_eq!(tree.resolve(rows[512].id), hit);
            let full = flatten(&tree, zoom, &ViewOptions { query: Some(next.clone()), ..opts });
            assert_eq!(full.last().unwrap().role, SearchRole::None);
            for budget in [1, 2, 512, usize::MAX] {
                let mut scan = RefineRows::new(&next, &prev, Some(edited), rows.len());
                assert!(!scan.advance(&tree, &rows, 0));
                for batch in 1..=rows.len().div_ceil(budget) {
                    assert_eq!(scan.advance(&tree, &rows, budget), batch == rows.len().div_ceil(budget));
                }
                assert_eq!(scan.finish().unwrap(), full, "zoom={zoom:?}, budget={budget}");
            }
            let mut partial = RefineRows::new(&next, &prev, None, rows.len());
            assert!(!partial.advance(&tree, &rows, 512));
            assert!(partial.finish().is_none());
            let mut stale = RefineRows::new(&next, &prev, None, rows.len());
            assert!(!stale.advance(&tree, &rows, 512));
            assert!(stale.advance(&tree, &rows[..511], usize::MAX));
            assert!(stale.finish().is_none());
        }
    }

    #[test]
    fn refine_filtered_rows_matches_full_scan_for_monotonic_chains() {
        let mut tree = Tree::new();
        let p1 = tree.create_at(ROOT, 0, "chapter one");
        let a = tree.create_at(p1, 0, "whale ocean");
        let _b = tree.create_at(p1, 1, "whale bridge");
        let p2 = tree.create_at(ROOT, 1, "chapter two");
        tree.set_collapsed(p2, true);
        let c = tree.create_at(p2, 0, "windy outline");
        let done = tree.create_at(p2, 1, "whale ocean done");
        tree.set_completed(done, true);

        let chain = ["w", "wh", "whale", "whale ocean"];
        for keep_visible in [None, Some(c)] {
            let mut prev_q = Query::parse(chain[0]);
            let mut prev_rows = flatten(
                &tree,
                ROOT,
                &ViewOptions { hide_completed: true, query: Some(prev_q.clone()), keep_visible, ..Default::default() },
            );
            for &raw in &chain[1..] {
                let next_q = Query::parse(raw);
                assert!(next_q.is_refinement_of(&prev_q, true));
                let refined = refine_filtered_rows(&tree, &prev_rows, &next_q, &prev_q, keep_visible);
                let full = flatten(
                    &tree,
                    ROOT,
                    &ViewOptions { hide_completed: true, query: Some(next_q.clone()), keep_visible, ..Default::default() },
                );
                assert_eq!(refined, full, "mismatch refining {:?} -> {raw:?} (keep_visible={keep_visible:?})", prev_q.raw());
                prev_q = next_q;
                prev_rows = refined;
            }
            if keep_visible.is_none() {
                assert_eq!(
                    prev_rows,
                    vec![Row { id: p1, depth: 0, role: SearchRole::Ancestor }, Row { id: a, depth: 1, role: SearchRole::Match }]
                );
            }
        }
    }
}
