//! Finding bullets: the palette's quick find (go to, move to, link to), search with the filter
//! syntax (`flowie_core::search`), incremental completion indices (`FindIndex`), and the Markdown
//! link to a bullet. The desktop and the native apps (flowie-ffi) both call these.

mod index;

use std::collections::BinaryHeap;

use flowie_core::search::{OutlineCursor, Query, SearchScratch, TextMatcher};
use flowie_core::{markup, NodeId, NodeIdSet, Tree, ROOT};

pub use index::FindIndex;

/// Bullets whose text has every word of `query` (any case), best first: starred ones, then
/// ones starting with the first word, then short, shallow and recently changed ones. Mirrors,
/// empty bullets, and `exclude` with everything under them are left out. An empty query
/// matches every bullet with text. At most `limit`.
pub fn quick_find(tree: &Tree, query: &str, limit: usize, exclude: &[NodeId]) -> Vec<NodeId> {
    let mut scan = QuickFind::new(tree, query, limit, exclude, false);
    scan.advance(tree, usize::MAX);
    scan.finish().0
}

/// A resumable palette query. The heap retains only the requested number of results. The
/// optional exact label check shares the traversal but includes excluded destinations, since
/// an existing page anywhere in the outline suppresses “New Page”.
pub struct QuickFind {
    cursor: OutlineCursor,
    words: Vec<TextMatcher>,
    limit: usize,
    best: BinaryHeap<(i64, NodeId)>,
    exclude: NodeIdSet,
    has_exclude: bool,
    exclude_root: bool,
    excluded_depth: Option<usize>,
    exact: Option<TextMatcher>,
    label_exists: bool,
    scratch: String,
}

impl QuickFind {
    pub fn new(tree: &Tree, query: &str, limit: usize, exclude: &[NodeId], check_label: bool) -> Self {
        let exclude_set: NodeIdSet = exclude.iter().map(|id| tree.resolve(*id)).collect();
        let has_exclude = !exclude_set.is_empty();
        let exclude_root = has_exclude && exclude_set.contains(&ROOT);
        let exact = (check_label && !query.trim().is_empty()).then(|| TextMatcher::new(query.trim()));
        Self {
            cursor: OutlineCursor::below(ROOT),
            words: query.split_whitespace().map(TextMatcher::new).collect(),
            limit,
            best: BinaryHeap::with_capacity(limit.min(64)),
            exclude: exclude_set,
            has_exclude,
            exclude_root,
            excluded_depth: None,
            exact,
            label_exists: false,
            scratch: String::new(),
        }
    }

    /// Process at most `budget` nodes. Restart if the tree changes between batches.
    pub fn advance(&mut self, tree: &Tree, budget: usize) -> bool {
        if (self.exclude_root || self.limit == 0) && (self.exact.is_none() || self.label_exists) {
            return true;
        }
        for _ in 0..budget {
            let Some((id, depth)) = self.cursor.next(tree) else { return true };
            if self.has_exclude {
                if self.excluded_depth.is_some_and(|d| depth <= d) {
                    self.excluded_depth = None;
                }
                if self.excluded_depth.is_none() && (self.exclude_root || self.exclude.contains(&id)) {
                    self.excluded_depth = Some(depth);
                }
                if self.excluded_depth.is_some() && (self.exact.is_none() || self.label_exists) {
                    self.cursor.skip_children();
                    continue;
                }
            }
            let n = tree.node(id);
            if n.mirror != ROOT || n.text.is_empty() {
                continue;
            }
            if !self.label_exists {
                if let Some(exact) = &self.exact {
                    if exact.matches_plain_label(&n.text, &mut self.scratch) {
                        self.label_exists = true;
                        if self.exclude_root || self.limit == 0 {
                            return true;
                        }
                    }
                }
            }
            if self.excluded_depth.is_some() || self.limit == 0 {
                continue;
            }
            let mut folded = false;
            if !self.words.iter().all(|w| w.contains_in(&n.text, &mut self.scratch, &mut folded)) {
                continue;
            }
            let mut score = n.text.len() as i64 + depth as i64 * 8 - (n.modified / 3_600_000) % 1000;
            if !n.star.is_empty() {
                score -= 1_000_000;
            }
            if self.words.first().is_some_and(|w| w.starts_with_in(&n.text, &mut self.scratch, &mut folded)) {
                score -= 10_000;
            }
            let candidate = (score, id);
            if self.best.len() < self.limit {
                self.best.push(candidate);
            } else if let Some(mut worst) = self.best.peek_mut() {
                if candidate < *worst {
                    *worst = candidate;
                }
            }
        }
        false
    }

    pub fn finish(self) -> (Vec<NodeId>, bool) {
        (self.best.into_sorted_vec().into_iter().map(|(_, id)| id).collect(), self.label_exists)
    }
}

/// Every bullet `query` matches (mirrors left out), the most recently changed first.
pub fn search(tree: &Tree, query: &Query) -> Vec<NodeId> {
    let now = flowie_core::tree::now_millis();
    let mut scratch = SearchScratch::default();
    let mut hits: Vec<NodeId> =
        tree.nodes().filter(|n| n.mirror == ROOT && query.matches_with(n, now, &mut scratch)).map(|n| n.id).collect();
    hits.sort_by_key(|id| std::cmp::Reverse(tree.node(*id).modified));
    hits
}

/// A Markdown link to bullet `id` (a mirror's source): `[its text](flowie:ID)`, using a
/// concise plain concept label derived by `markup::default_link_label`; `untitled` when it has none.
pub fn link(tree: &Tree, id: NodeId, untitled: &str) -> String {
    let src = tree.source(id);
    let text = markup::plain_text(&tree.node(src).text);
    let label = if text.trim().is_empty() { untitled.to_string() } else { markup::default_link_label(&text) };
    let label = if label.is_empty() { untitled.to_string() } else { label };
    format!("[{label}](flowie:{src})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_find_ranks_and_leaves_out() {
        let mut t = Tree::new();
        let a = t.create_at(ROOT, 0, "Groceries list");
        let b = t.create_at(a, 0, "groceries for the party");
        let c = t.create_at(ROOT, 1, "Party");
        t.create_at(ROOT, 2, "");
        t.star_at(c, 0);
        assert_eq!(quick_find(&t, "groceries", 10, &[]), [a, b], "starts with the word, then shallower");
        assert_eq!(quick_find(&t, "party", 10, &[]), [c, b], "starred first");
        assert_eq!(quick_find(&t, "groceries", 10, &[a]), Vec::<NodeId>::new(), "not into itself or under it");
        assert_eq!(quick_find(&t, "", 10, &[]).len(), 3, "an empty query: every bullet with text");
        assert_eq!(quick_find(&t, "", 1, &[]), [c]);
    }

    #[test]
    fn quick_find_batches_preserve_score_ties_and_check_excluded_plain_labels() {
        let mut t = Tree::new();
        let excluded = t.create_at(ROOT, 0, "skip");
        let nested = t.create_at(excluded, 0, "also skip");
        t.create_at(nested, 0, "**Été**");
        t.create_at(excluded, 1, "Été outside nested exclusion");
        let mut ranked = Vec::new();
        for i in 0..60 {
            let id = t.create_at(ROOT, i + 1, "Été en ville");
            ranked.push(((t.node(id).modified / 3_600_000 % 1000).wrapping_neg(), id));
        }
        ranked.sort_unstable();
        let expected: Vec<_> = ranked.iter().take(40).map(|&(_, id)| id).collect();
        for budget in [1, 7, 200] {
            let mut scan = QuickFind::new(&t, "  ÉTÉ  ", 40, &[excluded, nested], true);
            while !scan.advance(&t, budget) {}
            assert_eq!(scan.finish(), (expected.clone(), true));
        }
        let mut root_excluded = QuickFind::new(&t, "  ÉTÉ  ", 40, &[ROOT], true);
        while !root_excluded.advance(&t, 5) {}
        assert_eq!(root_excluded.finish(), (Vec::new(), true), "excluding ROOT still checks plain labels");
        assert!(quick_find(&t, "", 40, &[ROOT]).is_empty());
        assert!(quick_find(&t, "", 0, &[]).is_empty());
    }

    #[test]
    fn search_uses_the_filter_syntax() {
        let mut t = Tree::new();
        let a = t.create_at(ROOT, 0, "buy milk #errand");
        let b = t.create_at(ROOT, 1, "call mum #errand");
        t.create_at(ROOT, 2, "milk is in #fridge");
        t.set_completed(b, true);
        assert_eq!(search(&t, &Query::parse("#errand is:open")), [a]);
        let mut both = search(&t, &Query::parse("#errand"));
        both.sort();
        let mut want = vec![a, b];
        want.sort();
        assert_eq!(both, want);
        assert!(search(&t, &Query::parse("-milk -mum")).is_empty());
    }

    #[test]
    fn links_name_the_source() {
        let mut t = Tree::new();
        let a = t.create_at(ROOT, 0, "**Plan** [draft]");
        let empty = t.create_at(ROOT, 1, "");
        assert_eq!(link(&t, a, "Untitled"), format!("[Plan draft](flowie:{a})"));
        assert_eq!(link(&t, empty, "Untitled"), format!("[Untitled](flowie:{empty})"));
        let m = t.create_mirror(a, ROOT, 2).unwrap();
        assert_eq!(link(&t, m, "Untitled"), format!("[Plan draft](flowie:{a})"));
    }
}
