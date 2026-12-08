//! Inline completions (`#tag`, `@mention`, `[[` links), subtree templates, and mirrors.

use flowie_core::template::{self, TemplateVars};
use flowie_core::{markup, BlockKind, Caret, NodeId, ROOT};

use super::{normalize_newlines, parse, rows, EditOutcome, Error, LinkCompletion, Outline, TagCompletion, TemplateView};
use crate::{find, utf16};

impl Outline {
    /// Complete `#tag` or `@mention` tokens starting with `query` (case-insensitive), ordered by
    /// frequency descending then token ascending, up to `limit`.
    pub fn complete_tags(&self, sigil: &str, query: &str, limit: u32) -> Vec<TagCompletion> {
        let mut chars = sigil.chars();
        let Some(ch) = chars.next().filter(|_| chars.next().is_none()) else {
            return Vec::new();
        };
        self.ws
            .complete_tags(ch, query, limit as usize)
            .into_iter()
            .map(|(tag, count)| TagCompletion { tag, count: count as u32 })
            .collect()
    }

    /// Complete `[[` bullet links matching `query`, excluding `exclude_id` (the bullet being
    /// edited), up to `limit`, and report whether a new page can be created for `query`.
    pub fn complete_links(&self, query: &str, exclude_id: Option<&str>, limit: u32) -> LinkCompletion {
        let exclude = exclude_id.and_then(|id| id.parse::<NodeId>().ok()).map(|id| self.ws.tree.resolve(id));
        let tree = &self.ws.tree;
        let bullets = find::quick_find(tree, query, (limit as usize).saturating_add(1), &[])
            .into_iter()
            .filter(|&id| Some(id) != exclude)
            .take(limit as usize)
            .map(|id| rows::bullet_view(tree, id))
            .collect();
        let name = query.trim();
        let can_create = !name.is_empty() && !self.ws.has_page_label(name);
        LinkCompletion { bullets, can_create }
    }

    /// Create a new page `title` at the end of Home and replace UTF-16 `replace_start..replace_end`
    /// in `id` with `[label](flowie:page_id)` as a single undo step, placing `focus` right after
    /// the inserted link.
    pub fn create_page_and_link(&mut self, id: &str, replace_start: u32, replace_end: u32, title: &str) -> Result<EditOutcome, Error> {
        let id = self.existing(id)?;
        let clean_title = normalize_newlines(title.trim()).into_owned();
        if clean_title.is_empty() {
            return Err(Error::Storage { message: "page title cannot be empty".into() });
        }
        Ok(self.tracked(false, |ws| {
            let src = ws.tree.source(id);
            let old = ws.tree.node(src).text.clone();
            let (a, b) = (utf16::from_utf16(&old, replace_start as usize), utf16::from_utf16(&old, replace_end as usize));
            let (lo, hi) = (a.min(b), a.max(b));
            let before = Some(Caret::text(id, hi));

            let n = ws.tree.children(ROOT).len();
            let page_id = ws.tree.create_at(ROOT, n, &clean_title);
            let plain = markup::plain_text(&ws.tree.node(page_id).text);
            let raw_label = if plain.trim().is_empty() { clean_title.as_str() } else { plain.as_str() };
            let label = markup::default_link_label(raw_label);
            let label = if label.is_empty() { clean_title.replace(['[', ']'], "") } else { label };
            let link = format!("[{label}](flowie:{page_id})");

            let next_text = format!("{}{link}{}", &old[..lo], &old[hi..]);
            ws.tree.set_text(src, &next_text);
            let after = Some(Caret::text(id, lo + link.len()));
            ws.commit_with_imports(before, after, None);
            after
        }))
    }

    pub(super) fn template_entries(&self) -> Vec<template::TemplateEntry> {
        template::parse_templates(self.ws.pref("templates").unwrap_or_default())
    }

    pub(super) fn active_template_ids(&self) -> Vec<NodeId> {
        self.template_entries().into_iter().map(|e| e.id).filter(|&id| id != ROOT && self.ws.tree.contains(id)).collect()
    }

    /// Active template bullets with their custom display names and `/` trigger abbreviations, in
    /// the order saved in the synced `"templates"` preference.
    pub fn templates(&self) -> Vec<TemplateView> {
        let tree = &self.ws.tree;
        self.template_entries()
            .into_iter()
            .filter(|e| e.id != ROOT && tree.contains(e.id))
            .map(|e| TemplateView { bullet: rows::bullet_view(tree, e.id), name: e.name, abbr: e.abbr })
            .collect()
    }

    /// Whether `id` (or its mirror source) is saved as a template.
    pub fn is_template(&self, id: &str) -> bool {
        let Ok(node) = parse(id) else { return false };
        let src = self.ws.tree.source(node);
        src != ROOT && self.ws.tree.contains(src) && self.template_entries().iter().any(|e| e.id == src)
    }

    /// Mark or unmark `id` (its mirror source) as a template in the synced `"templates"`
    /// preference. Not an undo step, matching the desktop.
    pub fn set_template(&mut self, id: &str, enabled: bool) -> Result<(), Error> {
        let node = self.existing(id)?;
        let src = self.ws.tree.source(node);
        if src == ROOT || !self.ws.tree.contains(src) {
            return Err(Error::NoSuchBullet { id: id.to_string() });
        }
        let mut entries = self.template_entries();
        let changed = if enabled {
            if !entries.iter().any(|e| e.id == src) {
                entries.push(template::TemplateEntry::new(src));
                true
            } else {
                false
            }
        } else if let Some(pos) = entries.iter().position(|e| e.id == src) {
            entries.remove(pos);
            true
        } else {
            false
        };
        if changed {
            let value = template::format_templates(&entries);
            self.ws.set_pref("templates", &value);
        }
        Ok(())
    }

    /// Strip UTF-16 `replace_start..replace_end` on `id` and insert a snapshot of `template_id`
    /// (with local date/time variables expanded) as one undo step.
    pub fn insert_template(
        &mut self,
        id: &str,
        replace_start: u32,
        replace_end: u32,
        template_id: &str,
        root: Option<&str>,
        weekday: Option<&str>,
    ) -> Result<EditOutcome, Error> {
        let target = self.existing(id)?;
        let tpl = self.existing(template_id)?;
        let tpl_src = self.ws.tree.source(tpl);
        if tpl_src == ROOT || !self.ws.tree.contains(tpl_src) {
            return Err(Error::NoSuchBullet { id: template_id.to_string() });
        }
        let zoom = self.page_root(root)?;
        let vars = TemplateVars::local_now(weekday.filter(|w| !w.trim().is_empty()).map(String::from));
        Ok(self.tracked(false, |ws| {
            let mark = ws.tree.journal_mark();
            let src = ws.tree.source(target);
            let old = ws.tree.node(src).text.clone();
            let (a, b) = (utf16::from_utf16(&old, replace_start as usize), utf16::from_utf16(&old, replace_end as usize));
            let (lo, hi) = (a.min(b), a.max(b));
            let before = Some(Caret::text(target, hi));
            if lo < hi {
                let stripped = format!("{}{}", &old[..lo], &old[hi..]);
                ws.tree.set_text(src, &stripped);
            }
            let after = template::insert_template(&mut ws.tree, tpl_src, target, lo, zoom, &vars).or(Some(Caret::text(target, lo)));
            if ws.tree.journal_mark() != mark {
                ws.commit_with_imports(before, after, None);
            }
            after
        }))
    }

    /// Create mirrors of each valid bullet in `ids` at the end of `parent` (`ROOT` when `None`),
    /// unfolding `parent`, as one undo step.
    pub fn mirror_to(&mut self, ids: &[String], parent: Option<&str>) -> Result<EditOutcome, Error> {
        let parent = parent.map(|p| self.existing(p)).transpose()?.unwrap_or(ROOT);
        Ok(self.tracked(false, |ws| {
            let target = ws.tree.source(parent);
            let mut idx = ws.tree.children(target).len();
            let mut last = None;
            for raw in ids {
                let Ok(id) = parse(raw) else { continue };
                let src = ws.tree.source(id);
                if src != ROOT && ws.tree.contains(src) {
                    if let Some(m) = ws.tree.create_mirror(src, target, idx) {
                        idx += 1;
                        last = Some(m);
                    }
                }
            }
            if last.is_some() {
                ws.tree.set_collapsed(parent, false);
                let after = last.map(|node| Caret::text(node, ws.tree.node(ws.tree.source(node)).text.len()));
                ws.commit_with_imports(None, after, None);
                after
            } else {
                None
            }
        }))
    }

    /// Strip UTF-16 `replace_start..replace_end` on `at_id` (e.g. `/mirror`) and insert a mirror
    /// of `source_id`: replacing `at_id` in place if it is now an empty plain bullet, or right
    /// after `at_id` otherwise. Commits as one undo step with `focus` on the new mirror.
    pub fn insert_mirror(&mut self, at_id: &str, replace_start: u32, replace_end: u32, source_id: &str) -> Result<EditOutcome, Error> {
        let at_node = self.existing(at_id)?;
        let src_node = self.existing(source_id)?;
        let src = self.ws.tree.source(src_node);
        if src == ROOT || !self.ws.tree.contains(src) {
            return Err(Error::NoSuchBullet { id: source_id.to_string() });
        }
        Ok(self.tracked(false, |ws| {
            let mark = ws.tree.journal_mark();
            let at_real = ws.tree.resolve(at_node);
            let at_src = ws.tree.source(at_node);
            let old = ws.tree.node(at_src).text.clone();
            let (a, b) = (utf16::from_utf16(&old, replace_start as usize), utf16::from_utf16(&old, replace_end as usize));
            let (lo, hi) = (a.min(b), a.max(b));
            let before = Some(Caret::text(at_node, hi));
            if lo < hi {
                let stripped = format!("{}{}", &old[..lo], &old[hi..]);
                ws.tree.set_text(at_src, &stripped);
            }

            let n = ws.tree.node(at_real);
            let replace_empty = at_real != src
                && n.mirror == ROOT
                && n.kind == BlockKind::Bullet
                && n.text.is_empty()
                && n.note.is_empty()
                && n.image.is_empty()
                && !ws.tree.has_children(at_real);

            let parent = ws.tree.parent(at_real);
            let index = ws.tree.index_in_parent(at_real) + 1;
            let Some(mirror) = ws.tree.create_mirror(src, parent, index) else {
                ws.tree.rollback_to(mark);
                return None;
            };
            if replace_empty {
                ws.tree.delete(at_real);
            }
            let after = Some(Caret::text(mirror, ws.tree.node(src).text.len()));
            ws.commit_with_imports(before, after, None);
            after
        }))
    }
}
