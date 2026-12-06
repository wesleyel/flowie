//! Lazy incremental index of `#tag`s, `@mention`s, and normalized plain-text page labels.
//!
//! Built on first completion query rather than on workspace load, and updated in O(1) per
//! edited record via [`Tree::recent_records_since`]. Folding (`set_collapsed`) leaves
//! [`Tree::structure_rev`] and [`Tree::content_rev`] untouched, so fold operations never
//! invalidate or touch this index.

use std::collections::HashMap;
use std::sync::Arc;

use flowie_core::search::{fold_into, TextMatcher};
use flowie_core::{markup, Node, NodeId, NodeIdMap, NodeIdSet, Tree, ROOT};

#[derive(Debug)]
struct NodeFindEntry {
    tokens: Box<[(Arc<str>, u32)]>,
    label: Option<Arc<str>>,
}

/// Incremental reverse index over reachable bullets for `#tag`, `@mention`, and `[[` completion.
#[derive(Debug, Default)]
pub struct FindIndex {
    initialized: bool,
    tree_id: u64,
    structure_rev: u64,
    content_rev: u64,
    per_node: NodeIdMap<NodeFindEntry>,
    tags: HashMap<Arc<str>, usize>,
    mentions: HashMap<Arc<str>, usize>,
    labels: HashMap<Arc<str>, usize>,
    scratch: String,
    rebuilds: u64,
    incremental_syncs: u64,
}

#[inline]
fn intern_inc(map: &mut HashMap<Arc<str>, usize>, raw: &str, delta: usize) -> Arc<str> {
    if let Some((existing, count)) = map.get_key_value(raw) {
        let arc = Arc::clone(existing);
        let new_count = *count + delta;
        *map.get_mut(raw).unwrap() = new_count;
        arc
    } else {
        let arc: Arc<str> = Arc::from(raw);
        map.insert(Arc::clone(&arc), delta);
        arc
    }
}

#[inline]
fn dec_count(map: &mut HashMap<Arc<str>, usize>, key: &str, delta: usize) {
    if let Some(count) = map.get_mut(key) {
        if *count <= delta {
            map.remove(key);
        } else {
            *count -= delta;
        }
    }
}

impl FindIndex {
    pub fn new() -> Self {
        Self::default()
    }

    /// Synchronize the index with `tree`, replaying only changed records when possible.
    pub fn sync(&mut self, tree: &Tree) {
        if self.initialized && self.tree_id == tree.instance_id() {
            if self.content_rev == tree.content_rev() && self.structure_rev == tree.structure_rev() {
                return;
            }
            if let Some(mut ids) = tree.recent_records_since(self.content_rev) {
                match ids.len() {
                    0 => {}
                    1 => {
                        if let Some(id) = ids.next() {
                            self.sync_node(tree, id);
                            self.incremental_syncs += 1;
                        }
                    }
                    n => {
                        let mut seen = NodeIdSet::with_capacity_and_hasher(n, Default::default());
                        for id in ids {
                            if seen.insert(id) {
                                self.sync_node(tree, id);
                                self.incremental_syncs += 1;
                            }
                        }
                    }
                }
                self.structure_rev = tree.structure_rev();
                self.content_rev = tree.content_rev();
                return;
            }
        }
        self.rebuild(tree);
    }

    fn rebuild(&mut self, tree: &Tree) {
        self.per_node.clear();
        self.tags.clear();
        self.mentions.clear();
        self.labels.clear();
        let cap = tree.len();
        if self.per_node.capacity() < cap {
            self.per_node.reserve(cap - self.per_node.capacity());
        }
        for node in tree.nodes() {
            if let Some(entry) = self.insert_node_entry(node) {
                self.per_node.insert(node.id, entry);
            }
        }
        self.initialized = true;
        self.tree_id = tree.instance_id();
        self.structure_rev = tree.structure_rev();
        self.content_rev = tree.content_rev();
        self.rebuilds += 1;
    }

    fn sync_node(&mut self, tree: &Tree, id: NodeId) {
        if id == ROOT {
            return;
        }
        if let Some(old) = self.per_node.remove(&id) {
            self.remove_node_entry(&old);
        }
        if let Some(node) = tree.get(id) {
            if let Some(entry) = self.insert_node_entry(node) {
                self.per_node.insert(id, entry);
            }
        }
    }

    fn remove_node_entry(&mut self, entry: &NodeFindEntry) {
        for (tok, count) in entry.tokens.iter() {
            let map = if tok.starts_with('@') { &mut self.mentions } else { &mut self.tags };
            dec_count(map, tok, *count as usize);
        }
        if let Some(label) = &entry.label {
            dec_count(&mut self.labels, label, 1);
        }
    }

    fn insert_node_entry(&mut self, node: &Node) -> Option<NodeFindEntry> {
        let mut local_tokens: Vec<(Arc<str>, u32)> = Vec::new();
        let bytes = node.text.as_bytes();
        if bytes.contains(&b'#') || bytes.contains(&b'@') {
            for run in markup::parse(&node.text) {
                let is_mention = match run.kind {
                    markup::Kind::Tag => false,
                    markup::Kind::Mention => true,
                    _ => continue,
                };
                let raw = &node.text[run.range];
                if let Some((_, count)) = local_tokens.iter_mut().find(|(t, _)| t.as_ref() == raw) {
                    *count += 1;
                    let map = if is_mention { &mut self.mentions } else { &mut self.tags };
                    *map.get_mut(raw).unwrap() += 1;
                } else {
                    let map = if is_mention { &mut self.mentions } else { &mut self.tags };
                    let arc = intern_inc(map, raw, 1);
                    local_tokens.push((arc, 1));
                }
            }
        }

        let label = if node.mirror == ROOT && !node.text.is_empty() {
            let plain = markup::plain_text_cow(&node.text);
            let trimmed = plain.trim();
            if trimmed.is_empty() {
                None
            } else if trimmed.is_ascii() && !trimmed.bytes().any(|b| b.is_ascii_uppercase()) {
                Some(intern_inc(&mut self.labels, trimmed, 1))
            } else {
                fold_into(trimmed, &mut self.scratch);
                Some(intern_inc(&mut self.labels, &self.scratch, 1))
            }
        } else {
            None
        };

        if local_tokens.is_empty() && label.is_none() {
            None
        } else {
            Some(NodeFindEntry { tokens: local_tokens.into_boxed_slice(), label })
        }
    }

    /// Complete `#tag` or `@mention` tokens starting with `query` (case-insensitive),
    /// ordered by frequency descending then token ascending, excluding exact-length matches.
    pub fn complete_tags(&mut self, tree: &Tree, sigil: char, query: &str, limit: usize) -> Vec<(String, usize)> {
        if limit == 0 || (sigil != '#' && sigil != '@') {
            return Vec::new();
        }
        self.sync(tree);
        let map = if sigil == '@' { &self.mentions } else { &self.tags };
        if map.is_empty() {
            return Vec::new();
        }
        let matcher = TextMatcher::new(query);
        let sigil_len = sigil.len_utf8();
        let min_len = matcher.as_str().len() + sigil_len;
        let mut hits: Vec<(&str, usize)> = map
            .iter()
            .filter_map(|(tag, &count)| {
                (count > 0 && tag.len() > min_len && matcher.starts_with_in(&tag[sigil_len..], &mut self.scratch, &mut false))
                    .then_some((tag.as_ref(), count))
            })
            .collect();
        hits.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        hits.truncate(limit);
        hits.into_iter().map(|(tag, count)| (tag.to_string(), count)).collect()
    }

    /// Whether any reachable non-mirror bullet's plain-text label equals `query.trim()`
    /// (case-insensitive).
    pub fn has_page_label(&mut self, tree: &Tree, query: &str) -> bool {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return false;
        }
        self.sync(tree);
        if trimmed.is_ascii() && !trimmed.bytes().any(|b| b.is_ascii_uppercase()) {
            return self.labels.contains_key(trimmed);
        }
        fold_into(trimmed, &mut self.scratch);
        self.labels.contains_key(self.scratch.as_str())
    }
}

#[cfg(test)]
mod tests {
    use crate::Workspace;
    use flowie_core::{Tree, ROOT};

    #[test]
    fn incremental_index_updates_in_o1_on_edits_and_ignores_folds() {
        let mut tree = Tree::new();
        let a = tree.create_at(ROOT, 0, "Read **Rust** book #reading #rust @alice");
        let b = tree.create_at(ROOT, 1, "Write code #rust #rust @bob");
        let c = tree.create_at(b, 0, "Subtask #reading");
        let _mirror = tree.create_mirror(a, ROOT, 2).unwrap();
        let mut ws = Workspace::new(tree);

        let stats = |ws: &Workspace| {
            let idx = ws.find_index.lock().unwrap();
            (idx.rebuilds, idx.incremental_syncs)
        };

        // Lazy before first query.
        assert_eq!(stats(&ws), (0, 0));

        // Initial build indexes tags, mentions, and plain-text page labels.
        assert_eq!(ws.complete_tags('#', "", 8), [("#rust".into(), 3), ("#reading".into(), 2)]);
        assert_eq!(ws.complete_tags('#', "ru", 8), [("#rust".into(), 3)]);
        assert!(ws.complete_tags('#', "rust", 8).is_empty(), "exact-length tag is excluded");
        assert_eq!(ws.complete_tags('@', "", 8), [("@alice".into(), 1), ("@bob".into(), 1)]);
        assert!(ws.has_page_label("  read rust book #reading #rust @alice "));
        assert!(!ws.has_page_label("nonexistent"));
        assert_eq!(stats(&ws), (1, 0));

        // Collapse / expand must not trigger any rebuild or incremental sync.
        ws.tree.set_collapsed(b, true);
        ws.tree.expand_to_level(ROOT, 1);
        assert_eq!(ws.complete_tags('#', "", 8).len(), 2);
        assert_eq!(stats(&ws), (1, 0));

        // Single-node typing updates in O(1) without rebuilding.
        ws.tree.set_text(a, "**ÉTÉ** #urgent @charlie");
        assert!(ws.has_page_label("été #urgent @charlie"));
        assert!(!ws.has_page_label("read rust book #reading #rust @alice"));
        assert_eq!(ws.complete_tags('#', "", 8), [("#rust".into(), 2), ("#reading".into(), 1), ("#urgent".into(), 1)]);
        assert_eq!(ws.complete_tags('@', "", 8), [("@bob".into(), 1), ("@charlie".into(), 1)]);
        assert_eq!(stats(&ws), (1, 1));

        // Creating a bullet with markup label updates incrementally too.
        let d = ws.tree.create_at(ROOT, 3, "  **Été**  ");
        assert!(ws.has_page_label("été"));
        assert_eq!(stats(&ws), (1, 2));
        ws.tree.remove(d);
        assert!(!ws.has_page_label("été"));
        assert_eq!(stats(&ws), (1, 3));

        // Trashing `b` removes both `b` and its child `c` incrementally; untrashing restores them.
        ws.tree.trash(b);
        assert_eq!(ws.complete_tags('#', "", 8), [("#urgent".into(), 1)]);
        assert_eq!(ws.complete_tags('@', "", 8), [("@charlie".into(), 1)]);
        assert_eq!(stats(&ws).0, 1);

        ws.tree.untrash(b);
        assert_eq!(ws.complete_tags('#', "", 8), [("#rust".into(), 2), ("#reading".into(), 1), ("#urgent".into(), 1)]);

        // Replacing `ws.tree` with a new Tree instance invalidates via `instance_id`.
        let mut fresh = Tree::new();
        fresh.create_at(ROOT, 0, "Fresh Page #fresh");
        ws.tree = fresh;
        assert!(ws.has_page_label("fresh page #fresh"));
        assert!(!ws.has_page_label("été"));
        assert_eq!(ws.complete_tags('#', "", 8), [("#fresh".into(), 1)]);
        let _ = c;
    }
}
