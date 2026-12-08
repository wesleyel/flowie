//! Import and export: indented text / Markdown and OPML (including
//! Workflowy's OPML exports), backed by [`outlinemd`]. Everything goes through
//! [`Item`], a detached subtree with optional Flowie OPML identity.

use std::collections::{HashMap, HashSet};

use outlinemd::OpmlNamespace;

use crate::markup::{plain_text_cow, rewrite_links, LinkEdit};
use crate::tree::{BlockKind, Node, NodeId, NodeSync, Tree, ROOT};

pub use outlinemd::{image_path, is_fenced_display_math_block};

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
