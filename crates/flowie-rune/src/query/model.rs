//! Query results are references to live nodes in outline order. A collapsed
//! branch can contain a match. The search itself, its subtree and mirrors
//! must not turn into duplicate or recursive results.
use flowie_core::{
    NodeId, NodeIdSet, ROOT, Tree,
    search::{OutlineCursor, Query, SearchScratch},
};
use flowie_doc::api::Outline;
use std::{cell::OnceCell, collections::HashMap, rc::Rc};

pub(super) const PAGE_SIZE: usize = 20;
const MAX_CACHED: usize = 64;
pub(super) const TIME_BUCKET: i64 = 15_000;

#[derive(Default)]
pub(super) struct Cache(HashMap<NodeId, Matches>);

struct Matches {
    tree: u64,
    structure: u64,
    content: u64,
    hidden: bool,
    query: Query,
    bucket: i64,
    ids: Rc<[NodeId]>,
    membership: OnceCell<NodeIdSet>,
}

impl Matches {
    fn contains(&self, id: NodeId) -> bool {
        if self.ids.len() <= 64 {
            return self.ids.contains(&id);
        }
        self.membership.get_or_init(|| self.ids.iter().copied().collect()).contains(&id)
    }

    fn current(&mut self, doc: &Outline, source: NodeId, expr: &str, now: i64) -> bool {
        let tree = &doc.ws.tree;
        if self.tree != tree.instance_id()
            || self.structure != tree.structure_rev()
            || self.query.raw() != expr
            || self.hidden != (doc.hide_completed() && !self.query.wants_completed())
        {
            return false;
        }
        // Parsing resolves relative dates and document-local predicates.
        // Ordinary queries can reuse a result across every hover and repaint.
        let bucket = now.div_euclid(TIME_BUCKET);
        if self.bucket != bucket && self.query.has_changed_filter() {
            return false;
        }
        if (self.bucket != bucket || self.query.needs_templates() || self.query.needs_new()) && doc.parse_query(expr) != self.query {
            return false;
        }
        self.bucket = bucket;
        if self.content == tree.content_rev() {
            return true;
        }
        // A keystroke elsewhere usually changes neither membership nor order.
        // Never carry the result across an incomplete change log.
        let Some(changes) = tree.recent_records_since(self.content) else { return false };
        let mut scratch = SearchScratch::default();
        for id in changes {
            if self.hidden && tree.contains(id) && tree.has_children(id) {
                return false;
            }
            let matches = eligible(tree, source, id, self.hidden) && self.query.matches_with(tree.node(id), now, &mut scratch);
            if matches != self.contains(id) {
                return false;
            }
        }
        self.content = tree.content_rev();
        true
    }
}

fn eligible(tree: &Tree, source: NodeId, mut id: NodeId, hidden: bool) -> bool {
    if id == ROOT || !tree.contains(id) || tree.is_inline_query(id) {
        return false;
    }
    while id != ROOT {
        let node = tree.node(id);
        if id == source || node.mirror != ROOT || (hidden && node.completed) {
            return false;
        }
        id = node.parent;
    }
    true
}

impl Cache {
    pub(super) fn resolve(&mut self, doc: &Outline, row: NodeId, expr: &str, now: i64) -> Rc<[NodeId]> {
        let tree = &doc.ws.tree;
        let source = tree.source(row);
        if let Some(entry) = self.0.get_mut(&source)
            && entry.current(doc, source, expr, now)
        {
            return Rc::clone(&entry.ids);
        }
        let query = doc.parse_query(expr);
        if query.is_empty() {
            return Rc::default();
        }
        let hidden = doc.hide_completed() && !query.wants_completed();
        let mut ids = Vec::new();
        let mut cursor = OutlineCursor::below(ROOT);
        let mut scratch = SearchScratch::default();
        while let Some((id, _)) = cursor.next(tree) {
            let node = tree.node(id);
            if id == source || node.mirror != ROOT || (hidden && node.completed) {
                cursor.skip_children();
            } else if !tree.is_inline_query(id) && query.matches_with(node, now, &mut scratch) {
                ids.push(id);
            }
        }
        if self.0.len() >= MAX_CACHED && !self.0.contains_key(&source) {
            self.0.clear();
        }
        let ids: Rc<[NodeId]> = ids.into();
        self.0.insert(
            source,
            Matches {
                tree: tree.instance_id(),
                structure: tree.structure_rev(),
                content: tree.content_rev(),
                hidden,
                query,
                bucket: now.div_euclid(TIME_BUCKET),
                ids: Rc::clone(&ids),
                membership: OnceCell::new(),
            },
        );
        ids
    }
}
