//! Import and export: indented text / Markdown and OPML (including
//! Workflowy's OPML exports), backed by [`outlinemd`]. Everything goes through
//! [`Item`], a detached subtree with optional Flowie OPML identity.

use std::collections::{HashMap, HashSet};

use outlinemd::OpmlNamespace;

use crate::markup::{plain_text_cow, rewrite_links, LinkEdit};
use crate::tree::{BlockKind, Node, NodeId, NodeSync, Tree, ROOT};

pub use outlinemd::{image_path, is_fenced_display_math_block, Document, Mode, Tags};

pub type Item = outlinemd::Item<NodeId>;

const OPML_NAMESPACE: &str = "https://github.com/wesleyel/flowie/ns/opml/1";

fn parse_flowie_node_id(value: &str) -> Option<NodeId> {
    value.parse::<NodeId>().ok().filter(|id| *id != ROOT && !id.is_virtual())
}

const FLOWIE_OPML_NS: OpmlNamespace<'static, NodeId> =
    OpmlNamespace { prefix: "flowie", uri: OPML_NAMESPACE, legacy_kind_attr: Some("_flowieKind"), parse_id: parse_flowie_node_id };

pub fn parse_text(text: &str) -> Vec<Item> {
    outlinemd::parse_text(text)
}

pub fn to_markdown(items: &[Item]) -> String {
    outlinemd::to_markdown(items)
}

pub fn to_plain_text(items: &[Item]) -> String {
    outlinemd::to_plain_text_with(items, plain_text_cow)
}

pub fn to_opml(title: &str, items: &[Item]) -> String {
    outlinemd::to_opml_with_namespace(title, items, Some(&FLOWIE_OPML_NS))
}

pub fn parse_opml(xml: &str) -> Vec<Item> {
    outlinemd::parse_opml_with_namespace(xml, Some(&FLOWIE_OPML_NS))
}

impl Tree {
    /// Detached copies of `ids` and their subtrees. Mirrors are resolved to
    /// their source's content.
    pub fn to_items(&self, ids: &[NodeId]) -> Vec<Item> {
        self.to_items_where(ids, &|_| true)
    }

    /// Like [`Tree::to_items`], but a descendant is copied only when `keep`
    /// accepts it (with a search filter on: only the rows the filter shows).
    pub fn to_items_where(&self, ids: &[NodeId], keep: &dyn Fn(NodeId) -> bool) -> Vec<Item> {
        ids.iter().filter(|id| self.contains(**id)).map(|&id| self.item(id, keep, 0)).collect()
    }

    fn item(&self, id: NodeId, keep: &dyn Fn(NodeId) -> bool, guard: usize) -> Item {
        let n = self.node(id);
        let src = self.source(id);
        let s = self.node(src);
        let children = if guard > 200 {
            Vec::new()
        } else {
            self.children(src).iter().filter(|&&c| keep(c)).map(|&c| self.item(c, keep, guard + 1)).collect()
        };
        Item {
            text: s.text.clone(),
            note: s.note.clone(),
            completed: s.completed,
            kind: s.kind,
            collapsed: n.collapsed,
            children,
            image: s.image.clone(),
            ..Default::default()
        }
    }

    pub fn to_opml_items(&self, ids: &[NodeId]) -> Vec<Item> {
        fn build(tree: &Tree, id: NodeId) -> Item {
            let node = tree.node(id);
            let shown = tree.content(id);
            Item {
                id: Some(node.id),
                mirror_of: (node.mirror != ROOT).then_some(node.mirror),
                text: shown.text.clone(),
                note: shown.note.clone(),
                completed: shown.completed,
                kind: shown.kind,
                collapsed: node.collapsed,
                children: tree.children(id).iter().map(|&child| build(tree, child)).collect(),
                image: String::new(),
                tags: Default::default(),
            }
        }
        let selected: HashSet<_> = ids.iter().map(|&id| self.resolve(id)).collect();
        let mut emitted = HashSet::new();
        ids.iter()
            .map(|&id| self.resolve(id))
            .filter(|&id| {
                id != ROOT && self.contains(id) && emitted.insert(id) && !self.ancestors(id).iter().any(|parent| selected.contains(parent))
            })
            .map(|id| build(self, id))
            .collect()
    }

    /// Insert items at `index` under `parent`; returns the new top-level ids.
    pub fn insert_items(&mut self, parent: NodeId, index: usize, items: &[Item]) -> Vec<NodeId> {
        let mut roots = Vec::with_capacity(items.len());
        let parent = self.source(parent);
        // (parent in the tree, rank, item), parents before children.
        let mut stack: Vec<_> =
            items.iter().zip(self.ranks_at(parent, index, items.len())).rev().map(|(item, rank)| (parent, rank, item)).collect();
        let mut total = 0usize;
        let mut has_any_id = false;
        let mut has_any_mirror = false;
        let mut seen_ids = HashSet::new();
        let mut ambiguous = HashSet::new();
        let mut pending: Vec<_> = items.iter().collect();
        while let Some(item) = pending.pop() {
            total += 1;
            if item.mirror_of.is_some() {
                has_any_mirror = true;
            }
            if let Some(id) = item.id.filter(|id| *id != ROOT && !id.is_virtual()) {
                has_any_id = true;
                if !seen_ids.insert(id) {
                    ambiguous.insert(id);
                }
            }
            pending.extend(&item.children);
        }
        let need_post_pass = has_any_id || has_any_mirror;
        let mut imported = if need_post_pass { Vec::with_capacity(total) } else { Vec::new() };
        let mut mapped = HashMap::new();
        self.insert_batch(total, |batch| {
            let now = batch.now();
            while let Some((under, rank, item)) = stack.pop() {
                let original = item.id.filter(|id| *id != ROOT && !id.is_virtual() && !ambiguous.contains(id));
                let id = original.filter(|id| !batch.contains(*id)).unwrap_or_else(|| batch.alloc_id());
                if let Some(original) = original {
                    mapped.insert(original, id);
                }
                let node = Node {
                    id,
                    parent: under,
                    rank,
                    text: item.text.clone(),
                    note: item.note.clone(),
                    completed: item.completed,
                    collapsed: item.collapsed && (!item.children.is_empty() || item.mirror_of.is_some()),
                    created: now,
                    modified: now,
                    kind: item.kind,
                    mirror: ROOT,
                    image: if item.kind == BlockKind::Image { item.image.clone() } else { String::new() },
                    star: String::new(),
                    deleted_at: None,
                    sync: NodeSync { moved_from: under, ..NodeSync::default() },
                };
                batch.put(node);
                if under == parent {
                    roots.push(id);
                }
                if need_post_pass {
                    imported.push((id, item.mirror_of));
                }
                // `id` is new, so its children are the only ones.
                if !item.children.is_empty() {
                    stack.extend(
                        item.children
                            .iter()
                            .zip(crate::rank::n_between(None, None, item.children.len()))
                            .rev()
                            .map(|(child, rank)| (id, rank, child)),
                    );
                }
            }
        });
        if !need_post_pass {
            return roots;
        }
        let mirrors: HashSet<_> = imported.iter().filter(|(_, source)| source.is_some()).map(|(id, _)| *id).collect();
        let remap = |target: NodeId| mapped.get(&target).copied().unwrap_or(target);
        for (id, mirror_of) in imported {
            let source = mirror_of.filter(|source| !ambiguous.contains(source)).map(remap).filter(|&source| {
                source != ROOT
                    && source != id
                    && !source.is_virtual()
                    && !mirrors.contains(&source)
                    && self.contains(source)
                    && self.node(source).mirror == ROOT
                    && !self.has_children(id)
                    && !self.is_ancestor(source, id)
            });
            if source.is_none() && mapped.is_empty() && ambiguous.is_empty() {
                continue;
            }
            if source.is_none() {
                let cur = self.node(id);
                let has_link = (cur.kind != BlockKind::Code && cur.text.contains("flowie:")) || cur.note.contains("flowie:");
                if !has_link {
                    continue;
                }
            }
            let mut node = self.node(id).clone();
            if let Some(source) = source {
                node.mirror = source;
                node.text.clear();
                node.note.clear();
                node.image.clear();
                node.kind = self.node(source).kind;
            } else {
                let relink = |text: &str| {
                    rewrite_links(text, |url| {
                        let Some(target) = url.strip_prefix("flowie:").and_then(|value| value.parse().ok()) else { return LinkEdit::Keep };
                        if ambiguous.contains(&target) {
                            return LinkEdit::Unlink;
                        }
                        match mapped.get(&target) {
                            Some(&new) if target != new => LinkEdit::Url(format!("flowie:{new}")),
                            _ => LinkEdit::Keep,
                        }
                    })
                };
                if node.kind != BlockKind::Code {
                    node.text = relink(&node.text);
                }
                node.note = relink(&node.note);
            }
            self.put(node);
        }
        roots
    }
}

/// Guess the format from the content.
pub fn parse_any(content: &str) -> Vec<Item> {
    let head = content.trim_start();
    if head.starts_with("<?xml") || head.starts_with("<opml") {
        parse_opml(content)
    } else {
        parse_text(content)
    }
}

/// Guess the format and the Outline MD mode of the content.
pub fn parse_document(content: &str) -> outlinemd::Document<NodeId> {
    let head = content.trim_start();
    if head.starts_with("<?xml") || head.starts_with("<opml") {
        outlinemd::Document { mode: outlinemd::Mode::Insert, items: parse_opml(content) }
    } else {
        outlinemd::parse_document(content)
    }
}

/// What [`Tree::insert_outline`] produced.
#[derive(Default)]
pub struct OutlineInsert {
    /// New bullets at the document's own `parent`, in document order.
    pub roots: Vec<NodeId>,
    /// New bullets created under `at:` / `after:` anchors, in document order.
    pub anchored: Vec<NodeId>,
    /// `id:` labels declared in the document, mapped to the bullets they created.
    pub labels: Vec<(String, NodeId)>,
    /// How many bullets the document asked for (anchors excluded).
    pub applied: usize,
}

/// Resolve a tag reference: a label defined earlier in the same document, else the resolver.
fn ref_or_label(
    reference: &str,
    labels: &[(String, NodeId)],
    resolve: &mut dyn FnMut(&str) -> Result<NodeId, String>,
) -> Result<NodeId, String> {
    match labels.iter().rev().find(|(label, _)| label == reference) {
        Some((_, id)) => Ok(*id),
        None => resolve(reference),
    }
}

fn preorder(item: &Item) -> Vec<&Item> {
    let mut out = vec![item];
    for child in &item.children {
        out.extend(preorder(child));
    }
    out
}

impl Tree {
    /// Insert an Outline MD tree, honouring `at:` / `after:` / `parent:` anchors, `id:` labels,
    /// `mirror:` and `star` tags.
    ///
    /// `resolve` turns a tag reference (short id, label, or default like `home`) into a node.
    /// Anchors only place their children; an anchor line carrying text is rejected.
    pub fn insert_outline(
        &mut self,
        parent: NodeId,
        index: usize,
        items: &[Item],
        resolve: &mut dyn FnMut(&str) -> Result<NodeId, String>,
    ) -> Result<OutlineInsert, String> {
        let mut out = OutlineInsert::default();
        // Mirrors are applied after the whole document lands, so one may point at a label that
        // only appears later (or deeper) in the same document.
        let mut mirrors: Vec<(NodeId, String)> = Vec::new();
        let mut cursor = (self.source(parent), index);
        for item in items {
            let anchored = item.tags.at.is_some() || item.tags.after.is_some() || item.tags.parent.is_some();
            if anchored {
                if !item.text.trim().is_empty() {
                    return Err(format!(
                        "an `at:`/`after:`/`parent:` line only places its children; it can't carry text ({:?})",
                        item.text
                    ));
                }
                let (p, i) = self.anchor_place(&item.tags, &out.labels, resolve)?;
                let sub = self.insert_outline(p, i, &item.children, resolve)?;
                out.applied += sub.applied;
                out.anchored.extend(sub.roots.iter().copied());
                out.anchored.extend(sub.anchored.iter().copied());
                out.labels.extend(sub.labels);
                cursor = (p, i + sub.roots.len());
                continue;
            }
            if item.tags.mirror.is_some() && !item.children.is_empty() {
                return Err("a mirror can't carry children; its source's children are shown".into());
            }
            let item = item.clone();
            let (p, i) = cursor;
            let ids = self.insert_items(p, i, std::slice::from_ref(&item));
            out.roots.extend(ids.iter().copied());
            out.applied += 1;
            for (node, it) in std::iter::once(ids[0]).chain(self.descendants(ids[0])).zip(preorder(&item)) {
                if let Some(label) = &it.tags.label {
                    out.labels.push((label.clone(), node));
                }
                if it.tags.star {
                    self.star_at(node, usize::MAX);
                }
                if let Some(reference) = &it.tags.mirror {
                    mirrors.push((node, reference.clone()));
                }
            }
            cursor = (p, i + ids.len());
        }
        for (node, reference) in mirrors {
            let source = self.source(ref_or_label(&reference, &out.labels, resolve)?);
            if source == ROOT || !self.set_mirror(node, source) {
                return Err(format!("can't mirror {reference}: it is Home, inside this bullet, or this bullet has children"));
            }
        }
        Ok(out)
    }

    /// Where an anchor line puts its children.
    fn anchor_place(
        &mut self,
        tags: &outlinemd::Tags,
        labels: &[(String, NodeId)],
        resolve: &mut dyn FnMut(&str) -> Result<NodeId, String>,
    ) -> Result<(NodeId, usize), String> {
        if let Some(after) = &tags.after {
            let at = ref_or_label(after, labels, resolve)?;
            if at == ROOT {
                return Err("can't place bullets after Home; use `at:` instead".into());
            }
            return Ok((self.parent(at), self.index_in_parent(at) + 1));
        }
        let anchor = match (&tags.at, &tags.parent) {
            (Some(at), _) => ref_or_label(at, labels, resolve)?,
            (None, Some(parent)) => ref_or_label(parent, labels, resolve)?,
            (None, None) => return Err("missing `at:`, `after:` or `parent:`".into()),
        };
        let anchor = self.source(anchor);
        let len = self.children(anchor).len();
        Ok((anchor, tags.index.map_or(len, |i| i.min(len))))
    }

    /// Apply an Outline MD patch list: each top-level item names its target with `at:` and changes
    /// only the fields it sets. Returns one human-readable line per applied edit.
    pub fn apply_edits(
        &mut self,
        items: &[Item],
        resolve: &mut dyn FnMut(&str) -> Result<NodeId, String>,
    ) -> Result<Vec<(NodeId, String)>, String> {
        let mut done: Vec<(NodeId, String)> = Vec::new();
        for item in items {
            // `at:` names the target; `id:` does too, so `read` with `format: "outline"` can be
            // fed straight back (in patch mode a label has no meaning of its own).
            let Some(reference) = item.tags.at.as_ref().or(item.tags.label.as_ref()) else {
                return Err("every patch bullet needs an `at:` target".into());
            };
            let target = resolve(reference)?;
            if target == ROOT {
                return Err("Home can't be edited".into());
            }
            if !self.contains(target) {
                return Err(format!("no bullet with id {reference}"));
            }
            if item.tags.delete {
                self.delete(target);
                done.push((target, format!("deleted {reference}")));
                continue;
            }
            let src = self.source(target);
            let mut changes: Vec<&str> = Vec::new();
            if !item.text.is_empty() {
                self.set_text_syncing_labels(src, &item.text);
                changes.push("text");
            }
            if !item.note.is_empty() {
                self.set_note(src, &item.note);
                changes.push("note");
            }
            if let Some(kind) = item.tags.kind {
                self.set_kind(target, kind);
                changes.push("kind");
            }
            if item.kind == BlockKind::Image && !item.image.is_empty() && self.node(src).image != item.image {
                let mut node = self.node(src).clone();
                node.kind = BlockKind::Image;
                node.image = item.image.clone();
                self.put(node);
                changes.push("image");
            }
            if item.tags.done || item.tags.open {
                self.set_completed(src, item.tags.done);
                changes.push(if item.tags.done { "done" } else { "open" });
            }
            if let Some(collapsed) = item.tags.collapsed {
                self.set_collapsed(target, collapsed);
                changes.push(if collapsed { "collapsed" } else { "expanded" });
            }
            if item.tags.star {
                self.star_at(target, usize::MAX);
                changes.push("star");
            }
            if item.tags.unstar {
                self.unstar(target);
                changes.push("unstar");
            }
            if let Some(reference) = &item.tags.mirror {
                let source = self.source(resolve(reference)?);
                if !self.set_mirror(target, source) {
                    return Err(format!("can't mirror {reference}: it is Home, inside this bullet, or this bullet has children"));
                }
                changes.push("mirror");
            }
            if item.tags.unmirror {
                if !self.clear_mirror(target) {
                    return Err(format!("{reference} is not a mirror"));
                }
                changes.push("unmirror");
            }
            if item.tags.after.is_some() || item.tags.parent.is_some() || item.tags.index.is_some() {
                let (parent, index) = self.move_place(&item.tags, resolve)?;
                if !self.move_to(target, parent, index) {
                    return Err(format!("can't move {reference} there"));
                }
                changes.push("moved");
            }
            if !item.children.is_empty() {
                self.apply_field_edits(target, src, &item.children)?;
                changes.push("field edit");
            }
            if changes.is_empty() {
                return Err(format!("nothing to change for {reference}; name a field or a flag"));
            }
            done.push((target, format!("{reference}: {}", changes.join(", "))));
        }
        Ok(done)
    }

    /// Where a patch bullet with `after:` / `parent:` / `index:` moves its target.
    fn move_place(
        &mut self,
        tags: &outlinemd::Tags,
        resolve: &mut dyn FnMut(&str) -> Result<NodeId, String>,
    ) -> Result<(NodeId, usize), String> {
        if let Some(after) = &tags.after {
            let at = resolve(after)?;
            if at == ROOT {
                return Err("can't move bullets after Home".into());
            }
            return Ok((self.parent(at), self.index_in_parent(at) + 1));
        }
        let parent = match &tags.parent {
            Some(parent) => self.source(resolve(parent)?),
            None => return Err("moving needs `parent:` or `after:`".into()),
        };
        let len = self.children(parent).len();
        Ok((parent, tags.index.map_or(len, |i| i.min(len))))
    }

    /// Replace `src`'s text, keeping default link labels on backlinkers in sync.
    fn set_text_syncing_labels(&mut self, src: NodeId, text: &str) {
        let (old_stem, old_full) = crate::markup::default_link_labels_for_text(&self.node(src).text);
        self.set_text(src, text);
        let (new_stem, new_full) = crate::markup::default_link_labels_for_text(text);
        self.sync_default_link_labels(src, &old_stem, &old_full, &new_stem, &new_full);
    }

    /// Apply `find:` / `replace:` / `all` / `field:` child bullets to `src`.
    fn apply_field_edits(&mut self, target: NodeId, src: NodeId, fields: &[Item]) -> Result<(), String> {
        let (mut find, mut replace, mut all, mut field) = (None, None, false, "text".to_string());
        for child in fields {
            let text = child.text.trim();
            if text == "all" {
                all = true;
                continue;
            }
            let Some((key, value)) = text.split_once(':') else {
                return Err(format!("patch field bullets read `key: value`; found {text:?}"));
            };
            match key.trim() {
                "find" => find = Some(value.trim_start().to_string()),
                "replace" => replace = Some(value.trim_start().to_string()),
                "all" => all = true,
                "field" => field = value.trim().to_string(),
                other => return Err(format!("unknown patch field {other:?}; use find, replace, all or field")),
            }
        }
        let (Some(find), Some(replace)) = (find, replace) else {
            return Err("`find:` and `replace:` go together".into());
        };
        let current = match field.as_str() {
            "text" => self.node(src).text.clone(),
            "note" => self.node(src).note.clone(),
            other => return Err(format!("`field:` must be `text` or `note`, not {other:?}")),
        };
        let hits = current.matches(&find).count();
        if hits == 0 {
            return Err(format!("`find: {find}` matched nothing in this bullet"));
        }
        if hits > 1 && !all {
            return Err(format!("`find: {find}` matched {hits} places; pass `all` or a longer find"));
        }
        let next = if all { current.replace(&find, &replace) } else { current.replacen(&find, &replace, 1) };
        match field.as_str() {
            "note" => self.set_note(src, &next),
            _ => self.set_text_syncing_labels(src, &next),
        }
        let _ = target;
        Ok(())
    }
}

#[cfg(test)]
mod outline_md_tests {
    use super::*;

    /// Friendly refs for tests: `a`/`b` are existing bullets, anything else must parse as an id.
    fn resolver<'a>(pairs: &'a [(String, NodeId)]) -> impl FnMut(&str) -> Result<NodeId, String> + 'a {
        move |reference: &str| {
            if let Some((_, id)) = pairs.iter().find(|(name, _)| name == reference) {
                return Ok(*id);
            }
            reference.parse::<NodeId>().map_err(|_| format!("no bullet with id {reference}"))
        }
    }

    fn two_bullets() -> (Tree, NodeId, NodeId) {
        let mut tree = Tree::new();
        let a = tree.create_at(ROOT, 0, "A");
        let b = tree.create_at(ROOT, 1, "B");
        (tree, a, b)
    }

    #[test]
    fn insert_outline_takes_mirror_targets_from_opml_items_too() {
        let (mut tree, a, _) = two_bullets();
        let pairs = vec![("a".to_string(), a)];
        let mut resolve = resolver(&pairs);
        let items = vec![Item { mirror_of: Some(a), tags: Default::default(), ..Item::default() }];
        let out = tree.insert_outline(ROOT, 0, &items, &mut resolve).unwrap();
        assert_eq!(tree.node(out.roots[0]).mirror, a, "one document path handles OPML mirrors as well");
    }

    #[test]
    fn insert_outline_places_children_under_an_anchor_and_after_a_sibling() {
        let (mut tree, a, b) = two_bullets();
        let pairs = vec![("a".to_string(), a), ("b".to_string(), b)];
        let mut resolve = resolver(&pairs);
        let md = "- [at:a]\n  - 子 1\n  - 子 2\n- [after:b]\n  - 末尾\n";
        let items: Vec<Item> = parse_text(md);
        let out = tree.insert_outline(ROOT, 0, &items, &mut resolve).unwrap();
        assert_eq!(out.applied, 3);
        let kids: Vec<String> = tree.children(a).iter().map(|&id| tree.node(id).text.clone()).collect();
        assert_eq!(kids, vec!["子 1", "子 2"]);
        let top: Vec<String> = tree.children(ROOT).iter().map(|&id| tree.node(id).text.clone()).collect();
        assert_eq!(top, vec!["A", "B", "末尾"]);
        assert!(out.roots.is_empty(), "both top-level lines are anchors, so nothing lands at Home");
        assert_eq!(out.anchored.len(), 3, "子 1, 子 2 and 末尾");
    }

    #[test]
    fn insert_outline_rejects_an_anchor_line_carrying_text() {
        let (mut tree, a, _) = two_bullets();
        let pairs = vec![("a".to_string(), a)];
        let mut resolve = resolver(&pairs);
        let items: Vec<Item> = parse_text("- [at:a] 不该有的正文\n  - 子\n");
        assert!(tree.insert_outline(ROOT, 0, &items, &mut resolve).is_err());
    }

    #[test]
    fn insert_outline_builds_mirrors_and_stars_and_labels() {
        let (mut tree, a, _) = two_bullets();
        let pairs = vec![("a".to_string(), a)];
        let mut resolve = resolver(&pairs);
        let items: Vec<Item> = parse_text("- 镜像某条  [mirror:a, star, id:m1]\n- 普通  [id:p1, collapsed]\n  - 子\n");
        let out = tree.insert_outline(ROOT, 0, &items, &mut resolve).unwrap();
        let mirror = out.labels.iter().find(|(l, _)| l == "m1").unwrap().1;
        assert_eq!(tree.node(mirror).mirror, a);
        assert!(tree.is_starred(mirror));
        let plain = out.labels.iter().find(|(l, _)| l == "p1").unwrap().1;
        assert!(tree.node(plain).collapsed);
        assert!(!tree.is_starred(plain));
    }

    #[test]
    fn apply_edits_changes_only_named_fields() {
        let (mut tree, a, b) = two_bullets();
        tree.set_note(a, "旧备注");
        let pairs = vec![("a".to_string(), a), ("b".to_string(), b)];
        let mut resolve = resolver(&pairs);
        let items: Vec<Item> = parse_text("- [at:a, star] 新正文\n- [at:b, collapsed, done]\n");
        let done = tree.apply_edits(&items, &mut resolve).unwrap();
        assert_eq!(done.len(), 2);
        assert_eq!(tree.node(a).text, "新正文");
        assert_eq!(tree.node(a).note, "旧备注", "an unnamed field must not change");
        assert!(tree.is_starred(a));
        assert!(tree.node(b).collapsed && tree.node(b).completed);
    }

    #[test]
    fn apply_edits_supports_find_replace_delete_move_and_unmirror() {
        let (mut tree, a, b) = two_bullets();
        let c = tree.create_at(ROOT, 2, "C");
        tree.set_text(a, "连续函数连续可导");
        let pairs = vec![("a".to_string(), a), ("b".to_string(), b), ("c".to_string(), c)];
        let mut resolve = resolver(&pairs);
        let patch = "- [at:a]\n  - find: 函数\n  - replace: **函数**\n";
        tree.apply_edits(&parse_text(patch), &mut resolve).unwrap();
        assert_eq!(tree.node(a).text, "连续**函数**连续可导");

        let ambiguous = "- [at:a]\n  - find: 连续\n  - replace: x\n";
        assert!(tree.apply_edits(&parse_text(ambiguous), &mut resolve).is_err());
        let all = "- [at:a]\n  - find: 连续\n  - replace: 光滑\n  - all\n";
        tree.apply_edits(&parse_text(all), &mut resolve).unwrap();
        assert_eq!(tree.node(a).text, "光滑**函数**光滑可导");

        let move_it = "- [at:a, after:b]\n";
        tree.apply_edits(&parse_text(move_it), &mut resolve).unwrap();
        let top: Vec<NodeId> = tree.children(ROOT).to_vec();
        assert_eq!(top, vec![b, a, c]);

        tree.apply_edits(&parse_text("- [at:c, delete]\n"), &mut resolve).unwrap();
        assert!(!tree.contains(c));

        let mirror_it = "- [at:a, mirror:b]\n";
        tree.apply_edits(&parse_text(mirror_it), &mut resolve).unwrap();
        assert_eq!(tree.node(a).mirror, b);
        tree.apply_edits(&parse_text("- [at:a, unmirror]\n"), &mut resolve).unwrap();
        assert_eq!(tree.node(a).mirror, ROOT);
    }

    #[test]
    fn apply_edits_rejects_lines_without_a_target_or_changes() {
        let (mut tree, a, _) = two_bullets();
        let pairs = vec![("a".to_string(), a)];
        let mut resolve = resolver(&pairs);
        assert!(tree.apply_edits(&parse_text("- 没有目标\n"), &mut resolve).is_err());
        assert!(tree.apply_edits(&parse_text("- [at:a]\n"), &mut resolve).is_err());

        // An image bullet swaps in a stored image, so batches can attach pictures.
        let image_item: Vec<Item> = parse_text("- 说明  [id:a, image:abc.png]\n");
        assert_eq!(image_item[0].kind, BlockKind::Image);
        tree.apply_edits(&image_item, &mut resolve).unwrap();
        assert_eq!(tree.node(a).kind, BlockKind::Image);
        assert_eq!(tree.node(a).image, "abc.png");

        // `read --format outline` output can be patched as is: `id:` doubles as the target.
        let items: Vec<Item> = parse_text("- 改后  [id:a, star]\n");
        tree.apply_edits(&items, &mut resolve).unwrap();
        assert_eq!(tree.node(a).text, "改后");
        assert!(tree.is_starred(a));
    }
}
