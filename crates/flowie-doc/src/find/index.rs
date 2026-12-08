//! Lazy incremental index of `#tag`s, `@mention`s, and normalized plain-text page labels.
//!
//! Built on first completion query rather than on workspace load, and updated in O(1) per
//! edited record via [`Tree::recent_records_since`]. Folding (`set_collapsed`) leaves
//! [`Tree::structure_rev`] and [`Tree::content_rev`] untouched, so fold operations never
//! invalidate or touch this index.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use flowie_core::search::{contains_any_byte2, fold_into, is_caseless_char, TextMatcher};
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
        if contains_any_byte2(bytes, b'#', b'@') {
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

/// Minimum reachable node count before [`QuickFind`] builds and caches a flat sorted corpus.
pub(super) const FLAT_CORPUS_THRESHOLD: usize = 2048;

const MAX_OVERLAY_IDS: usize = 64;
const MAX_CACHED_CORPORA: usize = 2;
const LABEL_EMPTY: u32 = u32::MAX;

/// Compact 32-byte search entry for one reachable non-mirror, non-empty bullet.
#[derive(Clone, Copy)]
pub(super) struct QuickEntry {
    pub(super) base_score: i32,
    pub(super) prefix: [u8; 4],
    text_start: u32,
    pub(super) text_len: u32,
    pub(super) id: NodeId,
}

impl QuickEntry {
    #[inline]
    pub(super) fn text<'a>(&self, arena: &'a str) -> &'a str {
        let start = self.text_start as usize;
        &arena[start..start + self.text_len as usize]
    }
}

#[inline]
fn make_prefix(bytes: &[u8]) -> [u8; 4] {
    let mut p = [0u8; 4];
    let k = bytes.len().min(4);
    p[..k].copy_from_slice(&bytes[..k]);
    p
}

#[inline]
pub(super) fn compute_base_score(node: &Node, depth: i64) -> i64 {
    let mut score = node.text.len() as i64 + depth * 8 - (node.modified / 3_600_000) % 1000;
    if !node.star.is_empty() {
        score -= 1_000_000;
    }
    score
}

#[inline]
fn fnv1a_finish(mut h: u64) -> u64 {
    h ^= h >> 30;
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^= h >> 31;
    h
}

#[inline]
fn hash_folded_bytes(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    fnv1a_finish(h)
}

#[inline]
fn hash_plain_label(text: &str, scratch: &mut String) -> Option<u64> {
    let plain = markup::plain_text_cow(text);
    let trimmed = plain.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.is_ascii() {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in trimmed.as_bytes() {
            h ^= b.to_ascii_lowercase() as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        return Some(fnv1a_finish(h));
    }
    if trimmed.chars().all(|c| c.is_ascii() || is_caseless_char(c)) {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in trimmed.as_bytes() {
            let lb = if b.is_ascii_uppercase() { b + 32 } else { b };
            h ^= lb as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        return Some(fnv1a_finish(h));
    }
    fold_into(trimmed, scratch);
    Some(hash_folded_bytes(scratch.as_bytes()))
}

struct LabelTable {
    slots: Box<[(u32, u32)]>,
    mask: usize,
}

impl LabelTable {
    fn build(entries: &[QuickEntry], text_arena: &str) -> Self {
        let cap = entries.len().saturating_mul(2).max(16).next_power_of_two();
        let mask = cap - 1;
        let mut slots = vec![(0u32, LABEL_EMPTY); cap].into_boxed_slice();
        let mut scratch = String::new();
        for (idx, e) in entries.iter().enumerate() {
            let Some(h) = hash_plain_label(e.text(text_arena), &mut scratch) else {
                continue;
            };
            let tag = (h >> 32) as u32;
            let mut slot = (h as usize) & mask;
            while slots[slot].1 != LABEL_EMPTY {
                slot = (slot + 1) & mask;
            }
            slots[slot] = (tag, idx as u32);
        }
        Self { slots, mask }
    }
}

pub(super) struct BaseQuickCorpus {
    tree_id: u64,
    structure_rev: u64,
    pub(super) entries: Vec<QuickEntry>,
    pub(super) text_arena: String,
    label_table: OnceLock<LabelTable>,
}

/// Cached flat sorted corpus for [`QuickFind`], with a tiny delta overlay for O(1) content edits.
#[derive(Clone)]
pub(super) struct QuickCorpus {
    pub(super) base: Arc<BaseQuickCorpus>,
    content_rev: u64,
    pub(super) overridden_ids: NodeIdSet,
    pub(super) overlay_entries: Vec<QuickEntry>,
    pub(super) overlay_arena: String,
}

impl QuickCorpus {
    pub(super) fn build(tree: &Tree) -> Option<Self> {
        let mut entries = Vec::with_capacity(tree.len());
        let mut text_arena = String::with_capacity(tree.len().saturating_mul(64));
        let mut stack: Vec<(&[NodeId], usize)> = Vec::with_capacity(64);
        stack.push((tree.children(ROOT), 0));
        while let Some((kids, idx)) = stack.last_mut() {
            if *idx >= kids.len() {
                stack.pop();
                continue;
            }
            let id = kids[*idx];
            *idx += 1;
            let depth = (stack.len() - 1) as i64;
            let n = tree.node(id);
            if n.mirror == ROOT && !n.text.is_empty() {
                let start = text_arena.len();
                let len = n.text.len();
                if start.checked_add(len).is_none_or(|end| end > u32::MAX as usize) {
                    return None;
                }
                let Ok(base_score) = i32::try_from(compute_base_score(n, depth)) else {
                    return None;
                };
                text_arena.push_str(&n.text);
                entries.push(QuickEntry {
                    base_score,
                    prefix: make_prefix(n.text.as_bytes()),
                    text_start: start as u32,
                    text_len: len as u32,
                    id,
                });
            }
            let child_kids = tree.children(id);
            if !child_kids.is_empty() {
                stack.push((child_kids, 0));
            }
        }
        if entries.len() >= LABEL_EMPTY as usize {
            return None;
        }
        entries.sort_unstable_by_key(|e| (e.base_score, e.id));
        let base = Arc::new(BaseQuickCorpus {
            tree_id: tree.instance_id(),
            structure_rev: tree.structure_rev(),
            entries,
            text_arena,
            label_table: OnceLock::new(),
        });
        Some(Self {
            base,
            content_rev: tree.content_rev(),
            overridden_ids: NodeIdSet::default(),
            overlay_entries: Vec::new(),
            overlay_arena: String::new(),
        })
    }

    fn apply_patch(&mut self, tree: &Tree, changed_ids: &[NodeId]) -> Option<bool> {
        let mut seen = NodeIdSet::with_capacity_and_hasher(changed_ids.len(), Default::default());
        for &id in changed_ids {
            if id == ROOT || !seen.insert(id) {
                continue;
            }
            self.overridden_ids.insert(id);
            if self.overridden_ids.len() > MAX_OVERLAY_IDS {
                return Some(false);
            }
            if let Some(pos) = self.overlay_entries.iter().position(|e| e.id == id) {
                self.overlay_entries.swap_remove(pos);
            }
            if let Some(n) = tree.get(id) {
                if n.mirror == ROOT && !n.text.is_empty() {
                    let depth = node_depth(tree, id) as i64;
                    let Ok(base_score) = i32::try_from(compute_base_score(n, depth)) else {
                        return None;
                    };
                    if self.overlay_arena.len() > 256 * 1024 {
                        self.compact_overlay_arena();
                    }
                    let start = self.overlay_arena.len();
                    let len = n.text.len();
                    if start.checked_add(len).is_none_or(|end| end > u32::MAX as usize) {
                        return None;
                    }
                    self.overlay_arena.push_str(&n.text);
                    self.overlay_entries.push(QuickEntry {
                        base_score,
                        prefix: make_prefix(n.text.as_bytes()),
                        text_start: start as u32,
                        text_len: len as u32,
                        id,
                    });
                }
            }
        }
        self.content_rev = tree.content_rev();
        Some(true)
    }

    fn compact_overlay_arena(&mut self) {
        let mut fresh = String::with_capacity(self.overlay_entries.iter().map(|e| e.text_len as usize).sum());
        for e in &mut self.overlay_entries {
            let start = fresh.len() as u32;
            fresh.push_str(e.text(&self.overlay_arena));
            e.text_start = start;
        }
        self.overlay_arena = fresh;
    }

    /// O(1) exact plain-text label check across all reachable non-mirror bullets.
    pub(super) fn has_plain_label(&self, exact: &TextMatcher, scratch: &mut String) -> bool {
        for e in &self.overlay_entries {
            if exact.matches_plain_label(e.text(&self.overlay_arena), scratch) {
                return true;
            }
        }
        let table = self.base.label_table.get_or_init(|| LabelTable::build(&self.base.entries, &self.base.text_arena));
        let h = hash_folded_bytes(exact.as_str().as_bytes());
        let tag = (h >> 32) as u32;
        let mut slot = (h as usize) & table.mask;
        let has_overridden = !self.overridden_ids.is_empty();
        loop {
            let (slot_tag, idx) = table.slots[slot];
            if idx == LABEL_EMPTY {
                return false;
            }
            if slot_tag == tag {
                let e = &self.base.entries[idx as usize];
                if (!has_overridden || !self.overridden_ids.contains(&e.id))
                    && exact.matches_plain_label(e.text(&self.base.text_arena), scratch)
                {
                    return true;
                }
            }
            slot = (slot + 1) & table.mask;
        }
    }
}

#[inline]
fn node_depth(tree: &Tree, mut id: NodeId) -> usize {
    let mut depth = 0;
    loop {
        let p = tree.parent(id);
        if p == ROOT {
            return depth;
        }
        depth += 1;
        id = p;
    }
}

static QUICK_CORPUS_CACHE: Mutex<Vec<Arc<QuickCorpus>>> = Mutex::new(Vec::new());

/// Fetch, incrementally patch, or build the cached flat corpus for `tree`.
pub(super) fn get_quick_corpus(tree: &Tree) -> Option<Arc<QuickCorpus>> {
    let tree_id = tree.instance_id();
    let structure_rev = tree.structure_rev();
    let content_rev = tree.content_rev();

    let patch_base: Option<(QuickCorpus, Vec<NodeId>)> = {
        let mut cache = QUICK_CORPUS_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = cache.iter().position(|c| c.base.tree_id == tree_id) {
            if cache[pos].base.structure_rev == structure_rev {
                if cache[pos].content_rev == content_rev {
                    let hit = cache.remove(pos);
                    cache.push(Arc::clone(&hit));
                    return Some(hit);
                }
                if let Some(changed) = tree.recent_records_since(cache[pos].content_rev) {
                    let ids: Vec<NodeId> = changed.collect();
                    Some(((*cache[pos]).clone(), ids))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    };

    if let Some((mut patched, ids)) = patch_base {
        if patched.apply_patch(tree, &ids)? {
            let arc = Arc::new(patched);
            store_quick_corpus(Arc::clone(&arc));
            return Some(arc);
        }
    }

    let built = Arc::new(QuickCorpus::build(tree)?);
    store_quick_corpus(Arc::clone(&built));
    Some(built)
}

fn store_quick_corpus(corpus: Arc<QuickCorpus>) {
    let mut cache = QUICK_CORPUS_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let tree_id = corpus.base.tree_id;
    if let Some(pos) = cache.iter().position(|c| c.base.tree_id == tree_id) {
        if cache[pos].base.structure_rev == corpus.base.structure_rev && cache[pos].content_rev >= corpus.content_rev {
            return;
        }
        cache.remove(pos);
    }
    if cache.len() >= MAX_CACHED_CORPORA {
        cache.remove(0);
    }
    cache.push(corpus);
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
