//! Multi-row selection root resolution and single-undo batch editing operations.

use std::collections::{HashMap, HashSet};

use flowie_core::{flatten_mapped, markup, BlockKind, Caret, NodeId, ROOT};

use super::{edit_outcome, parse, BatchEditOutcome, EditOutcome, Error, Outline};
use crate::Outcome;

impl Outline {
    pub(super) fn block_roots_nodes(&self, ids: &[String], root: Option<&str>) -> Result<Vec<NodeId>, Error> {
        let root = self.page_root(root)?;
        let tree = &self.ws.tree;
        let root_real = tree.resolve(root);
        let mut seen = HashSet::new();
        let mut valid = Vec::new();
        for raw in ids {
            let Ok(id) = parse(raw) else { continue };
            let real = tree.resolve(id);
            if real == ROOT || id == root || real == root_real || !tree.contains(id) {
                continue;
            }
            if seen.insert(id) {
                valid.push(id);
            }
        }
        if valid.is_empty() {
            return Ok(Vec::new());
        }

        let (page_rows, _) = flatten_mapped(tree, root, &self.view(None));
        let pos_map: HashMap<NodeId, usize> = page_rows.iter().enumerate().map(|(i, r)| (r.id, i)).collect();
        let mut ordered: Vec<(usize, usize, NodeId)> =
            valid.into_iter().enumerate().map(|(idx, id)| (pos_map.get(&id).copied().unwrap_or(usize::MAX), idx, id)).collect();
        ordered.sort_by_key(|&(page_pos, idx, _)| (page_pos, idx));

        let valid_set: HashSet<NodeId> = ordered.iter().map(|&(_, _, id)| id).collect();
        let real_non_virtual_set: HashSet<NodeId> =
            ordered.iter().filter(|&&(_, _, id)| !id.is_virtual()).map(|&(_, _, id)| tree.resolve(id)).collect();
        let virtual_ancestors: HashSet<NodeId> = ordered
            .iter()
            .flat_map(|&(_, _, id)| {
                let real = tree.resolve(id);
                let src = tree.source(id);
                [real, src]
            })
            .collect();

        let mut page_nested = HashSet::new();
        let mut active_depth: Option<u16> = None;
        for row in &page_rows {
            if let Some(d) = active_depth {
                if row.depth > d {
                    if valid_set.contains(&row.id) {
                        page_nested.insert(row.id);
                    }
                    continue;
                }
                active_depth = None;
            }
            if valid_set.contains(&row.id) {
                active_depth = Some(row.depth);
            }
        }

        let under_tree_ancestor = |id: NodeId| {
            let mut cur = tree.parent(id);
            while cur != ROOT && tree.contains(cur) {
                let hit = if id.is_virtual() { virtual_ancestors.contains(&cur) } else { real_non_virtual_set.contains(&cur) };
                if hit {
                    return true;
                }
                cur = tree.parent(cur);
            }
            false
        };

        Ok(ordered.into_iter().map(|(_, _, id)| id).filter(|&id| !page_nested.contains(&id) && !under_tree_ancestor(id)).collect())
    }

    /// Deduplicate and filter `ids` to top-level selected subtree roots (excluding `root` and any
    /// bullet whose ancestor is also in `ids`), ordered as they appear on `root` (or input order
    /// for off-page bullets).
    pub fn block_roots(&self, ids: &[String], root: Option<&str>) -> Result<Vec<String>, Error> {
        Ok(self.block_roots_nodes(ids, root)?.into_iter().map(|id| id.to_string()).collect())
    }

    /// Duplicate a bullet (with its children) right below itself, as one undo step.
    pub fn duplicate(&mut self, id: &str) -> Result<EditOutcome, Error> {
        let _ = self.existing(id)?;
        Ok(self.duplicate_many(&[id.to_string()])?.outcome)
    }

    /// Duplicate multiple bullets (with their children) right below themselves in one undo step,
    /// returning both the `EditOutcome` and the newly created root bullet ids.
    pub fn duplicate_many(&mut self, ids: &[String]) -> Result<BatchEditOutcome, Error> {
        let roots = self.block_roots_nodes(ids, None)?;
        if roots.is_empty() {
            return Ok(BatchEditOutcome::default());
        }
        let hiding = self.hide_completed;
        let ((copies, focus), outcome) = self.ws.tracked(|ws| {
            let copies = ws.tree.duplicate(&roots);
            let focus = copies.last().map(|&last| Caret { node: last, offset: ws.tree.node(ws.tree.source(last)).text.len() });
            if !copies.is_empty() {
                ws.commit_with_imports(None, focus, None);
            }
            (copies, focus)
        });
        Ok(BatchEditOutcome {
            outcome: edit_outcome(&self.ws.tree, Outcome { focus, ..outcome }, hiding),
            ids: copies.into_iter().map(|id| id.to_string()).collect(),
        })
    }

    /// Indent multiple bullets in top-down order as one undo step.
    pub fn indent_many(&mut self, ids: &[String], root: Option<&str>) -> Result<EditOutcome, Error> {
        let roots = self.block_roots_nodes(ids, root)?;
        if roots.is_empty() {
            return Ok(EditOutcome::default());
        }
        Ok(self.tracked(false, |ws| {
            let mut unmoved = HashSet::new();
            let mut changed = false;
            for id in roots {
                let real = ws.tree.resolve(id);
                if ws.tree.prev_sibling(real).is_some_and(|prev| unmoved.contains(&prev)) {
                    unmoved.insert(real);
                    continue;
                }
                if ws.tree.indent(id) {
                    changed = true;
                } else {
                    unmoved.insert(real);
                }
            }
            if changed {
                ws.commit_with_imports(None, None, None);
            }
            None
        }))
    }

    /// Outdent multiple bullets in reverse bottom-up order (preserving sibling order), not out of
    /// `root`, as one undo step.
    pub fn outdent_many(&mut self, ids: &[String], root: Option<&str>) -> Result<EditOutcome, Error> {
        let floor = self.page_root(root)?;
        let roots = self.block_roots_nodes(ids, root)?;
        if roots.is_empty() {
            return Ok(EditOutcome::default());
        }
        Ok(self.tracked(false, |ws| {
            let mut changed = false;
            for id in roots.into_iter().rev() {
                changed |= ws.tree.outdent(id, floor);
            }
            if changed {
                ws.commit_with_imports(None, None, None);
            }
            None
        }))
    }

    /// Move multiple bullets up in top-down order, not out of `root`, as one undo step.
    pub fn move_up_many(&mut self, ids: &[String], root: Option<&str>) -> Result<EditOutcome, Error> {
        let floor = self.page_root(root)?;
        let roots = self.block_roots_nodes(ids, root)?;
        if roots.is_empty() {
            return Ok(EditOutcome::default());
        }
        Ok(self.tracked(false, |ws| {
            let mut unmoved = HashSet::new();
            let mut changed = false;
            for id in roots {
                let real = ws.tree.resolve(id);
                if ws.tree.prev_sibling(real).is_some_and(|prev| unmoved.contains(&prev)) {
                    unmoved.insert(real);
                    continue;
                }
                if ws.tree.move_up(id, floor) {
                    changed = true;
                } else {
                    unmoved.insert(real);
                }
            }
            if changed {
                ws.commit_with_imports(None, None, None);
            }
            None
        }))
    }

    /// Move multiple bullets down in reverse bottom-up order, not out of `root`, as one undo step.
    pub fn move_down_many(&mut self, ids: &[String], root: Option<&str>) -> Result<EditOutcome, Error> {
        let floor = self.page_root(root)?;
        let roots = self.block_roots_nodes(ids, root)?;
        if roots.is_empty() {
            return Ok(EditOutcome::default());
        }
        Ok(self.tracked(false, |ws| {
            let mut unmoved = HashSet::new();
            let mut changed = false;
            for id in roots.into_iter().rev() {
                let real = ws.tree.resolve(id);
                if ws.tree.next_sibling(real).is_some_and(|next| unmoved.contains(&next)) {
                    unmoved.insert(real);
                    continue;
                }
                if ws.tree.move_down(id, floor) {
                    changed = true;
                } else {
                    unmoved.insert(real);
                }
            }
            if changed {
                ws.commit_with_imports(None, None, None);
            }
            None
        }))
    }

    /// Move multiple bullets to the end of `parent` (`ROOT` when `None`), unfolding `parent`, as
    /// one undo step.
    pub fn move_many_to(&mut self, ids: &[String], parent: Option<&str>) -> Result<EditOutcome, Error> {
        let parent = parent.map(|p| self.existing(p)).transpose()?.unwrap_or(ROOT);
        let roots = self.block_roots_nodes(ids, None)?;
        if roots.is_empty() {
            return Ok(EditOutcome::default());
        }
        Ok(self.tracked(false, |ws| {
            let target = ws.tree.source(parent);
            let mut moved = false;
            for id in roots {
                let n = ws.tree.children(target).len();
                moved |= ws.tree.move_to(id, target, n);
            }
            if moved {
                ws.tree.set_collapsed(parent, false);
                ws.commit_with_imports(None, None, None);
            }
            None
        }))
    }

    /// Complete or reopen multiple bullets (`None` toggles: completes all unless every target is
    /// already completed) as one undo step.
    pub fn set_completed_many(&mut self, ids: &[String], completed: Option<bool>) -> Result<EditOutcome, Error> {
        let roots = self.block_roots_nodes(ids, None)?;
        let mut seen = HashSet::new();
        let targets: Vec<NodeId> =
            roots.into_iter().map(|id| self.ws.tree.source(id)).filter(|&src| src != ROOT && seen.insert(src)).collect();
        if targets.is_empty() {
            return Ok(EditOutcome::default());
        }
        Ok(self.tracked(false, |ws| {
            let next = completed.unwrap_or_else(|| !targets.iter().all(|&id| ws.tree.node(id).completed));
            let mut changed = false;
            for id in targets {
                if ws.tree.node(id).completed != next {
                    ws.tree.set_completed(id, next);
                    changed = true;
                }
            }
            if changed {
                ws.commit_with_imports(None, None, None);
            }
            None
        }))
    }

    /// Set the block kind (`bullet`, `paragraph`, `h1`..`h3`, `todo`, `numbered`, `quote`, `code`)
    /// of multiple bullets as one undo step.
    pub fn set_kind_many(&mut self, ids: &[String], kind: &str) -> Result<EditOutcome, Error> {
        let Some(kind) = BlockKind::from_name(kind).filter(|&k| k != BlockKind::Image) else {
            return Err(Error::Storage { message: format!("unknown block kind {kind:?}") });
        };
        let roots = self.block_roots_nodes(ids, None)?;
        let mut seen = HashSet::new();
        let targets: Vec<NodeId> =
            roots.into_iter().map(|id| self.ws.tree.resolve(id)).filter(|&real| real != ROOT && seen.insert(real)).collect();
        if targets.is_empty() {
            return Ok(EditOutcome::default());
        }
        Ok(self.tracked(false, |ws| {
            let mut changed = false;
            for id in targets {
                if ws.tree.node(id).kind != kind {
                    ws.tree.set_kind(id, kind);
                    changed = true;
                }
            }
            if changed {
                ws.commit_with_imports(None, None, None);
            }
            None
        }))
    }

    /// Set or toggle off the full-text color of multiple bullets as one undo step (`Some(c)`
    /// toggles off when every non-empty target's full text already has color `Some(c)`).
    pub fn set_color_many(&mut self, ids: &[String], color: Option<u8>) -> Result<EditOutcome, Error> {
        if let Some(c) = color {
            if (c as usize) >= markup::COLORS.len() {
                return Err(Error::Storage { message: format!("unknown color index {c}") });
            }
        }
        let roots = self.block_roots_nodes(ids, None)?;
        let mut seen = HashSet::new();
        let targets: Vec<NodeId> =
            roots.into_iter().map(|id| self.ws.tree.source(id)).filter(|&src| src != ROOT && seen.insert(src)).collect();
        if targets.is_empty() {
            return Ok(EditOutcome::default());
        }
        Ok(self.tracked(true, |ws| {
            let colors: Vec<Option<u8>> = targets
                .iter()
                .flat_map(|&id| {
                    let t = &ws.tree.node(id).text;
                    markup::colors_in(t, 0..t.len())
                })
                .collect();
            if colors.is_empty() {
                return None;
            }
            let effective = match color {
                Some(c) if colors.iter().all(|&v| v == Some(c)) => None,
                other => other,
            };
            let mut changed = false;
            for id in targets {
                let old = ws.tree.node(id).text.clone();
                let r = markup::recolor(&old, 0..old.len(), effective);
                if r.text != old {
                    ws.tree.set_text(id, &r.text);
                    changed = true;
                }
            }
            if changed {
                ws.commit_with_imports(None, None, None);
            }
            None
        }))
    }

    /// Move multiple bullets (and their subtrees) to the Trash as one undo step.
    pub fn delete_many(&mut self, ids: &[String]) -> Result<EditOutcome, Error> {
        let roots = self.block_roots_nodes(ids, None)?;
        if roots.is_empty() {
            return Ok(EditOutcome::default());
        }
        Ok(self.tracked(false, |ws| {
            for id in roots {
                ws.tree.trash(id);
            }
            ws.commit_with_imports(None, None, None);
            None
        }))
    }
}
