//! Journaled outline editing operations.

use super::{BlockKind, Change, Edit, Node, NodeId, NodeIdSet, Tree, ROOT};

impl Tree {
    /// Create an empty node at `index` among `parent`'s children.
    pub fn create_at(&mut self, parent: NodeId, index: usize, text: &str) -> NodeId {
        // New children of a mirror go into its source.
        let parent = self.source(parent);
        let rank = self.rank_at(parent, index);
        let id = self.alloc_id();
        let mut node = Node::new(id, parent, rank);
        node.text = text.to_string();
        self.put(node);
        id
    }

    pub fn create_after(&mut self, sibling: NodeId, text: &str) -> NodeId {
        let parent = self.parent(sibling);
        let index = self.index_in_parent(sibling) + 1;
        self.create_at(parent, index, text)
    }

    pub fn create_before(&mut self, sibling: NodeId, text: &str) -> NodeId {
        let parent = self.parent(sibling);
        let index = self.index_in_parent(sibling);
        self.create_at(parent, index, text)
    }

    pub fn set_text(&mut self, id: NodeId, text: &str) {
        if self.node(id).text != text {
            let mut node = self.node(id).clone();
            node.text = text.to_string();
            self.put(node);
        }
    }

    pub fn set_note(&mut self, id: NodeId, note: &str) {
        if self.node(id).note != note {
            let mut node = self.node(id).clone();
            node.note = note.to_string();
            self.put(node);
        }
    }

    pub fn set_completed(&mut self, id: NodeId, completed: bool) {
        if self.node(id).completed != completed {
            let mut node = self.node(id).clone();
            node.completed = completed;
            self.put(node);
        }
    }

    pub fn set_collapsed(&mut self, id: NodeId, collapsed: bool) {
        let id = self.resolve(id);
        self.set_collapsed_real(id, collapsed, false);
    }

    #[inline]
    fn set_collapsed_real(&mut self, id: NodeId, collapsed: bool, unique_batch: bool) {
        if id == ROOT {
            return;
        }
        let Some(node) = self.nodes.get_mut(&id) else { return };
        if node.collapsed == collapsed {
            return;
        }
        // Collapse is device-local and touches no derived index. Journal just the flag so
        // a bulk fold does not clone the contents of every branch or update sync clocks.
        let before = std::mem::replace(&mut node.collapsed, collapsed);
        if !unique_batch && !self.journal.is_empty() {
            self.journal_needs_compact = true;
        }
        self.journal.push(Change { id, edit: Edit::Fold { before, after: collapsed } });
        if !self.dirty.contains(&id) {
            self.dirty_collapsed.insert(id, collapsed);
        }
        self.revision += 1;
    }

    /// Star `id` at position `index` of the starred list (counted without it;
    /// past the end appends). Only `id` changes: its new key falls between its
    /// neighbours' keys.
    pub fn star_at(&mut self, id: NodeId, index: usize) {
        let id = self.resolve(id);
        if id == ROOT || !self.contains(id) {
            return;
        }
        let keys: Vec<&str> =
            self.index.stars.iter().filter(|(_, s)| *s != id && !self.index.hidden.contains(s)).map(|(k, _)| k.as_str()).collect();
        let index = index.min(keys.len());
        let valid = |k: &&str| crate::rank::is_valid(k);
        let before = keys[..index].iter().rev().copied().find(valid);
        let after = keys[index..].iter().copied().filter(valid).find(|k| before.is_none_or(|b| b < *k));
        let star = crate::rank::between(before, after);
        self.set_star(id, star);
    }

    pub fn unstar(&mut self, id: NodeId) {
        self.set_star(id, String::new());
    }

    /// Set `id`'s star key as is (empty = not starred).
    pub fn set_star(&mut self, id: NodeId, star: String) {
        let id = self.resolve(id);
        if id != ROOT && self.get(id).is_some_and(|n| n.star != star) {
            let mut node = self.node(id).clone();
            node.star = star;
            self.put(node);
        }
    }

    /// Enter key. Splits `id` at byte offset `at`; returns the node the caret
    /// should move to and the caret offset inside it.
    ///
    /// - caret at start of non-empty text → empty sibling above, caret stays.
    /// - expanded node with children, caret at end → new first child.
    /// - otherwise → the text after the caret moves to a new sibling below.
    /// - empty to-do, numbered item or paragraph → it turns back into a plain bullet.
    ///
    /// A new row takes the list kind (to-do, numbered, paragraph) of the row it sits
    /// next to: the split row for a sibling, the old first child for a child.
    pub fn split(&mut self, id: NodeId, at: usize) -> (NodeId, usize) {
        let text = self.node(id).text.clone();
        let kind = self.kind(id);
        let at = at.min(text.len());
        if text.is_empty() && kind.is_list() {
            self.set_kind(id, BlockKind::Bullet);
            return (id, 0);
        }
        if at == 0 && !text.is_empty() {
            let new = self.create_before(id, "");
            self.set_kind(new, kind.list_kind());
            return (id, 0);
        }
        if at == text.len() && self.has_children(id) && !self.node(id).collapsed {
            let first = self.kind(self.children(id)[0]);
            let child = self.create_at(id, 0, "");
            self.set_kind(child, first.list_kind());
            return (child, 0);
        }
        let (head, tail) = text.split_at(at);
        let tail = tail.to_string();
        self.set_text(id, head);
        let new = self.create_after(id, &tail);
        self.set_kind(new, kind.list_kind());
        (new, 0)
    }

    /// Backspace at the start of `id`: merge its text into `into` (usually the
    /// row above). Its note goes after `into`'s note, and its children move to
    /// the end of `into`'s children. An image or mirror row is not merged (its
    /// image or mirror link would be lost). Returns the caret offset inside `into`.
    pub fn merge_into(&mut self, id: NodeId, into: NodeId) -> Option<usize> {
        let (id, into) = (self.resolve(id), self.resolve(into));
        let into_src = self.source(into);
        if id == into
            || id == into_src
            || into == ROOT
            || self.is_ancestor(id, into)
            || self.is_ancestor(id, into_src)
            || self.node(id).mirror != ROOT
            || !self.node(id).image.is_empty()
        {
            return None;
        }
        let caret = self.node(into_src).text.len();
        let text = format!("{}{}", self.node(into_src).text, self.node(id).text);
        self.set_text(into_src, &text);
        let note = self.node(id).note.clone();
        if !note.is_empty() {
            let into_note = &self.node(into_src).note;
            let merged = if into_note.is_empty() { note } else { format!("{into_note}\n{note}") };
            self.set_note(into_src, &merged);
        }
        let kids = self.children(id).to_vec();
        for kid in kids {
            let index = self.children(into_src).len();
            self.move_to(kid, into_src, index);
        }
        if self.node(into).collapsed && self.has_children(into_src) {
            self.set_collapsed(into, false);
        }
        if into_src != into && self.node(into_src).collapsed && self.has_children(into_src) {
            self.set_collapsed(into_src, false);
        }
        self.delete(id);
        Some(caret)
    }

    fn can_move_record(&self, id: NodeId, dst: NodeId) -> bool {
        if id == ROOT || !self.has_record(id) || (dst != ROOT && !self.has_record(dst)) {
            return false;
        }
        if id == dst || self.is_ancestor(id, dst) {
            return false;
        }
        if self.index.mirrors.is_empty() || dst == ROOT {
            return true;
        }
        // Walk backwards in the expansion graph from `dst` (parents and live mirror pointers).
        let mut visited = NodeIdSet::default();
        let mut stack = vec![dst];
        while let Some(u) = stack.pop() {
            if u == ROOT || !visited.insert(u) {
                continue;
            }
            if u == id {
                return false;
            }
            let p = self.parent(u);
            if p != ROOT {
                stack.push(p);
            }
            if let Some(mirrors) = self.index.mirrors.get(&u) {
                for &m in mirrors {
                    if self.contains(m) {
                        stack.push(m);
                    }
                }
            }
        }
        true
    }

    /// Whether live bullet `id` can move under `new_parent` (resolving mirrors to their source)
    /// without targeting missing/trashed nodes or closing a direct or transitive mirror cycle.
    pub fn can_move_to(&self, id: NodeId, new_parent: NodeId) -> bool {
        let id = self.resolve(id);
        let dst = self.source(new_parent);
        self.contains(id) && (dst == ROOT || self.contains(dst)) && self.can_move_record(id, dst)
    }

    /// Move `id` (with its subtree) to `index` among `new_parent`'s children (into its source
    /// when `new_parent` is a mirror). Returns false if the move is impossible.
    pub fn move_to(&mut self, id: NodeId, new_parent: NodeId, index: usize) -> bool {
        let (id, new_parent) = (self.resolve(id), self.source(new_parent));
        if !self.can_move_record(id, new_parent) {
            return false;
        }
        // Compute the rank without `id` among the target siblings.
        let mut index = index;
        if self.parent(id) == new_parent {
            let cur = self.index_in_parent(id);
            if cur < index {
                index -= 1;
            }
            if cur == index {
                return true;
            }
        }
        let rank = self.rank_at_excluding(new_parent, index, Some(id));
        let mut node = self.node(id).clone();
        node.parent = new_parent;
        node.rank = rank;
        self.put(node);
        true
    }

    /// Tab: become the last child of the previous sibling (or its source if it is a mirror).
    pub fn indent(&mut self, id: NodeId) -> bool {
        let Some(prev) = self.prev_sibling(id) else { return false };
        let prev_src = self.source(prev);
        if !self.can_move_to(id, prev_src) {
            return false;
        }
        let index = self.children(prev_src).len();
        self.set_collapsed(prev, false);
        if prev_src != prev {
            self.set_collapsed(prev_src, false);
        }
        self.move_to(id, prev_src, index)
    }

    /// Shift-Tab: become the sibling right after the parent. `floor` is the
    /// zoom root; nodes directly under it cannot be outdented.
    pub fn outdent(&mut self, id: NodeId, floor: NodeId) -> bool {
        let parent = self.parent(id);
        if parent == ROOT || parent == floor {
            return false;
        }
        let grand = self.parent(parent);
        let index = self.index_in_parent(parent) + 1;
        self.move_to(id, grand, index)
    }

    /// Cmd-Shift-Up: swap with the previous sibling; at the top, become the
    /// last child of the parent's previous sibling.
    pub fn move_up(&mut self, id: NodeId, floor: NodeId) -> bool {
        let parent = self.parent(id);
        let index = self.index_in_parent(id);
        if index > 0 {
            return self.move_to(id, parent, index - 1);
        }
        if parent == floor || parent == ROOT {
            return false;
        }
        match self.prev_sibling(parent) {
            Some(uncle) => {
                self.set_collapsed(uncle, false);
                let n = self.children(uncle).len();
                self.move_to(id, uncle, n)
            }
            None => false,
        }
    }

    /// Cmd-Shift-Down: swap with the next sibling; at the bottom, become the
    /// first child of the parent's next sibling.
    pub fn move_down(&mut self, id: NodeId, floor: NodeId) -> bool {
        let parent = self.parent(id);
        let index = self.index_in_parent(id);
        if index + 1 < self.children(parent).len() {
            return self.move_to(id, parent, index + 2);
        }
        if parent == floor || parent == ROOT {
            return false;
        }
        match self.next_sibling(parent) {
            Some(uncle) => {
                self.set_collapsed(uncle, false);
                self.move_to(id, uncle, 0)
            }
            None => false,
        }
    }

    /// Delete a node and its whole subtree right away, not to the Trash (for rows that
    /// merge or get replaced; what the user deletes goes through `trash`).
    pub fn delete(&mut self, id: NodeId) {
        let id = self.resolve(id);
        if id == ROOT || !self.contains(id) {
            return;
        }
        let mut all = self.descendants(id);
        all.reverse();
        for n in all {
            self.remove(n);
        }
        self.remove(id);
    }

    /// Markdown-style indented text of nodes and their subtrees.
    pub fn to_indented_text(&self, ids: &[NodeId]) -> String {
        crate::io::to_markdown(&self.to_items(ids))
    }

    /// Insert indented text / Markdown / OPML as new nodes at `index` under
    /// `parent`. Returns the top-level new ids.
    pub fn insert_indented_text(&mut self, parent: NodeId, index: usize, text: &str) -> Vec<NodeId> {
        let items = crate::io::parse_any(text);
        self.insert_items(parent, index, &items)
    }

    /// The node whose content `id` shows: itself, or the source of a mirror.
    #[inline]
    pub fn source(&self, id: NodeId) -> NodeId {
        let id = self.resolve(id);
        match self.get(id) {
            Some(n) if n.mirror != ROOT && self.contains(n.mirror) => n.mirror,
            _ => id,
        }
    }

    /// The content record `id` displays (`self.node(self.source(id))`).
    #[inline]
    pub fn content(&self, id: NodeId) -> &Node {
        self.node(self.source(id))
    }

    /// The block kind `id` displays (always owned by `self.source(id)`).
    #[inline]
    pub fn kind(&self, id: NodeId) -> BlockKind {
        self.content(id).kind
    }

    pub fn set_kind(&mut self, id: NodeId, kind: BlockKind) {
        let src = self.source(id);
        if src == ROOT || !self.contains(src) {
            return;
        }
        if self.node(src).kind != kind {
            let mut node = self.node(src).clone();
            node.kind = kind;
            self.put(node);
        }
    }

    /// Create a mirror of `source` at `index` under `parent`.
    pub fn create_mirror(&mut self, source: NodeId, parent: NodeId, index: usize) -> Option<NodeId> {
        let source = self.source(source);
        if source == ROOT || parent == source || self.is_ancestor(source, parent) {
            return None;
        }
        let id = self.create_at(parent, index, "");
        let mut node = self.node(id).clone();
        node.mirror = source;
        node.kind = self.node(source).kind;
        self.put(node);
        Some(id)
    }

    /// Turn the existing bullet `id` into a live mirror of `source`.
    ///
    /// Fails when `source` is Home, when `id` is Home or missing, when `id` already sits inside
    /// `source`, or when `id` has children of its own (a mirror shows its source's children).
    pub fn set_mirror(&mut self, id: NodeId, source: NodeId) -> bool {
        let id = self.resolve(id);
        let source = self.source(source);
        if id == ROOT
            || source == ROOT
            || !self.contains(id)
            || !self.contains(source)
            || id == source
            || !self.children(id).is_empty()
            || self.is_ancestor(source, id)
        {
            return false;
        }
        let mut node = self.node(id).clone();
        node.mirror = source;
        node.text.clear();
        node.note.clear();
        node.image.clear();
        node.kind = self.node(source).kind;
        self.put(node);
        true
    }

    /// Turn `id` (a mirror) back into an ordinary bullet keeping the content it showed.
    pub fn clear_mirror(&mut self, id: NodeId) -> bool {
        let id = self.resolve(id);
        let Some(node) = self.get(id) else { return false };
        if node.mirror == ROOT {
            return false;
        }
        let shown = self.node(node.mirror).clone();
        let mut node = node.clone();
        node.mirror = ROOT;
        node.text = shown.text;
        node.note = shown.note;
        node.image = shown.image;
        node.kind = shown.kind;
        self.put(node);
        true
    }

    /// Show `levels` levels below `root`: deeper nodes with children are
    /// collapsed, shallower ones expanded. `usize::MAX` expands everything.
    pub fn expand_to_level(&mut self, root: NodeId, levels: usize) -> bool {
        let stack = self.children(self.source(root)).iter().map(|&c| (c, 1)).collect();
        let unique = self.journal.is_empty() && self.index.mirrors.is_empty();
        self.set_branch_levels(stack, levels, unique)
    }

    /// Like changing levels on a page whose top-level rows are `roots`. Only the selected
    /// branches change. Mirrors have their own fold flag but share their source's children.
    pub fn expand_subtrees_to_level(&mut self, roots: &[NodeId], levels: usize) -> bool {
        let unique = self.journal.is_empty()
            && self.index.mirrors.is_empty()
            && (roots.len() <= 1 || {
                let mut seen = NodeIdSet::with_capacity_and_hasher(roots.len(), Default::default());
                let first_parent = self.parent(roots[0]);
                roots.iter().all(|&id| {
                    let real = self.resolve(id);
                    seen.insert(real) && self.parent(real) == first_parent
                })
            });
        self.set_branch_levels(roots.iter().map(|&id| (id, 1)).collect(), levels, unique)
    }

    fn set_branch_levels(&mut self, mut stack: Vec<(NodeId, usize)>, levels: usize, unique_batch: bool) -> bool {
        let revision = self.revision();
        if self.index.mirrors.is_empty() {
            while let Some((id, depth)) = stack.pop() {
                let real = self.resolve(id);
                if self.is_hidden(real) {
                    continue;
                }
                let kids = self.index.live_children(real);
                if kids.is_empty() {
                    continue;
                }
                stack.extend(kids.iter().map(|&c| (c, depth + 1)));
                self.set_collapsed_real(real, depth >= levels, unique_batch);
            }
            return self.revision() != revision;
        }
        while let Some((id, depth)) = stack.pop() {
            let Some(node) = self.get(id) else { continue };
            let real = node.id;
            let source = if node.mirror != ROOT { self.source(real) } else { real };
            if !self.has_children(source) {
                continue;
            }
            self.set_collapsed_real(real, depth >= levels, false);
            // Descendants inside mirrors use the source records' fold flags. Visiting a
            // mirror target recursively could escape this subtree or follow a mirror cycle.
            if real == source {
                stack.extend(self.children(real).iter().map(|&c| (c, depth + 1)));
            }
        }
        self.revision() != revision
    }

    /// Insert a copy of each reachable node in `ids` (with its subtree) right after itself.
    /// Returns the copies' roots, in the order of `ids`.
    pub fn duplicate(&mut self, ids: &[NodeId]) -> Vec<NodeId> {
        let mut copies = Vec::with_capacity(ids.len());
        for &id in ids {
            let real = self.resolve(id);
            if real == ROOT || !self.contains(real) {
                continue;
            }
            let parent = self.parent(real);
            let index = self.index_in_parent(real) + 1;
            let items = self.to_items(&[real]);
            copies.extend(self.insert_items(parent, index, &items).first().copied());
        }
        copies
    }

    /// Nodes whose text links to `id` (`[label](flowie:ID)`).
    pub fn backlinks(&self, id: NodeId) -> Vec<NodeId> {
        self.links_to(id).collect()
    }

    /// How many times `tag` (`#tag` or `@mention`, see [`crate::markup::tag_ranges`]) appears
    /// across the outline's text and notes, and in how many bullets.
    pub fn tag_usage(&self, tag: &str) -> (usize, usize) {
        let (mut uses, mut bullets) = (0, 0);
        for n in self.nodes().filter(|n| n.mirror == ROOT) {
            let found = crate::markup::tag_hierarchy_prefix_ranges(&n.text, tag).len()
                + crate::markup::tag_hierarchy_prefix_ranges(&n.note, tag).len();
            if found > 0 {
                uses += found;
                bullets += 1;
            }
        }
        (uses, bullets)
    }

    /// Rename `tag` to `new` everywhere in the outline's text and notes; returns the bullets
    /// that changed. The caller commits them as one undo step.
    pub fn rename_tag(&mut self, tag: &str, new: &str) -> Vec<NodeId> {
        if tag == new {
            return Vec::new();
        }
        let changes: Vec<(NodeId, Option<String>, Option<String>)> = self
            .nodes()
            .filter(|n| n.mirror == ROOT)
            .filter_map(|n| {
                let text = crate::markup::rewrite_tags(&n.text, tag, new);
                let note = crate::markup::rewrite_tags(&n.note, tag, new);
                (text.is_some() || note.is_some()).then_some((n.id, text, note))
            })
            .collect();
        let mut updated = Vec::with_capacity(changes.len());
        for (id, text, note) in changes {
            if let Some(t) = text {
                self.set_text(id, &t);
            }
            if let Some(n) = note {
                self.set_note(id, &n);
            }
            updated.push(id);
        }
        updated
    }

    /// Update unaliased `[label](flowie:target)` links across all backlinkers of `target`
    /// (`text` and `note`) whose current `label` matches `old_stem` (or `old_full` when distinct),
    /// leaving custom aliases untouched. Skips `target` itself so active typing offsets stay valid.
    pub fn sync_default_link_labels(
        &mut self,
        target: NodeId,
        old_stem: &str,
        old_full: &str,
        new_stem: &str,
        new_full: &str,
    ) -> Vec<NodeId> {
        let target = self.source(target);
        if target == ROOT
            || !self.contains(target)
            || new_stem.is_empty()
            || (old_stem.is_empty() && old_full.is_empty())
            || (old_stem == new_stem && old_full == new_full)
        {
            return Vec::new();
        }
        let referrers = self.backlinks(target);
        if referrers.is_empty() {
            return Vec::new();
        }
        let url = format!("flowie:{target}");
        let match_full = !old_full.is_empty() && old_full != old_stem && !new_full.is_empty();
        let map_label = |label: &str| -> Option<String> {
            if !old_stem.is_empty() && label == old_stem {
                Some(new_stem.to_string())
            } else if match_full && label == old_full {
                Some(new_full.to_string())
            } else {
                None
            }
        };
        let mut updated = Vec::new();
        for linker in referrers {
            if linker == target || !self.contains(linker) {
                continue;
            }
            let (next_text, next_note) = {
                let n = self.node(linker);
                (
                    crate::markup::rewrite_link_labels(&n.text, &url, &map_label),
                    (!n.note.is_empty()).then(|| crate::markup::rewrite_link_labels(&n.note, &url, &map_label)).flatten(),
                )
            };
            if next_text.is_some() || next_note.is_some() {
                if let Some(t) = next_text {
                    self.set_text(linker, &t);
                }
                if let Some(note) = next_note {
                    self.set_note(linker, &note);
                }
                updated.push(linker);
            }
        }
        updated
    }
}
