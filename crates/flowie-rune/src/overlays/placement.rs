//! A row can be a mirror (or one of a mirror's virtual children). Moving acts
//! on that row, while creating another mirror always refers to its source.
use flowie_core::{NodeId, ROOT};
use rune::Tx;
use std::{collections::HashSet, sync::Arc};

use super::{
    State,
    actions::{Action, row_target, row_targets},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Origin {
    row: NodeId,
    source: NodeId,
    parent: NodeId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Placement {
    tree: u64,
    // Every result shares the same snapshot. A later selection or sync must
    // not silently redirect a batch of moves to another set of rows.
    origins: Arc<[Origin]>,
    mirror: bool,
}

impl Placement {
    pub(super) fn from_row(s: &State, action: Action) -> Option<Self> {
        let mirror = match action {
            Action::MoveTo => false,
            Action::MirrorTo => true,
            _ => return None,
        };
        let tree = &s.doc.ws.tree;
        if s.blocked || s.trash {
            return None;
        }
        let roots = if let Some(targets) = row_targets(s) {
            targets.roots.clone()
        } else if s.selected.is_empty() {
            vec![row_target(s)?.to_owned()]
        } else {
            let ids: Vec<_> = s.rows.iter().filter(|r| s.selected.contains(&r.id)).map(|r| r.id.clone()).collect();
            s.doc.block_roots(&ids, s.root.as_deref()).ok()?
        };
        let mut seen = HashSet::new();
        let mut origins = Vec::new();
        for id in roots {
            let row = id.parse().ok()?;
            let source = tree.source(row);
            if source == ROOT || !tree.contains(row) || !tree.contains(source) {
                return None;
            }
            if seen.insert(if mirror { source } else { tree.resolve(row) }) {
                origins.push(Origin { row, source, parent: tree.parent(row) });
            }
        }
        (!origins.is_empty()).then(|| Self { tree: tree.instance_id(), origins: origins.into(), mirror })
    }

    pub(super) fn action(&self) -> Action {
        if self.mirror { Action::MirrorTo } else { Action::MoveTo }
    }

    pub(super) fn row(&self) -> String {
        self.origins[0].row.to_string()
    }

    pub(super) fn count(&self) -> usize {
        self.origins.len()
    }

    pub(super) fn excluded(&self) -> Vec<String> {
        self.origins.iter().map(|o| o.source.to_string()).collect()
    }

    pub(super) fn allows(&self, s: &State, parent: Option<NodeId>) -> bool {
        let tree = &s.doc.ws.tree;
        if s.blocked || s.trash || tree.instance_id() != self.tree {
            return false;
        }
        // A mirror is not a separate destination. Never let a stale result
        // silently redirect an operation to a different page or to Home.
        let dst = match parent {
            None => ROOT,
            Some(id) if id != ROOT && tree.contains(id) && tree.source(id) == id => id,
            _ => return false,
        };
        // quick_find excludes physical descendants. The tree additionally
        // detects indirect cycles through mirrors of other pages.
        for &Origin { row, source, parent } in self.origins.iter() {
            if !tree.contains(row) || tree.source(row) != source || tree.parent(row) != parent || !tree.can_move_to(source, dst) {
                return false;
            }
            if !self.mirror && tree.resolve(row) != source && !tree.can_move_to(row, dst) {
                return false;
            }
        }
        let children = tree.children(dst);
        self.mirror
            || children.len() < self.count()
            || !children[children.len() - self.count()..].iter().copied().eq(self.origins.iter().map(|o| tree.resolve(o.row)))
    }

    pub(super) fn commit(&self, s: &mut State, parent: Option<NodeId>, tx: &mut Tx) {
        if s.overlay.placement() != Some(self) || s.overlay.query.is_composing() {
            return;
        }
        s.close_panel(tx);
        // Results are cached as the pointer or selection moves. Sync may have
        // deleted or reparented either page since the last keystroke.
        if !self.allows(s, parent) {
            s.hint(s.tr("This destination is no longer available", "目标页面已不可用"));
            return;
        }
        let ids: Vec<_> = self.origins.iter().map(|o| o.row.to_string()).collect();
        let parent = parent.map(|id| id.to_string());
        let name = match &parent {
            Some(id) => s.doc.bullet(id).map(|b| b.text).unwrap_or_default(),
            None => s.tr("Home", "首页").to_owned(),
        };
        let result = if self.mirror {
            let mut result = s.doc.mirror_to(&ids, parent.as_deref());
            // The new mirror can be on a different page. Keep a live editing
            // selection in the original document when the picker closes.
            if s.field_key.is_some()
                && let Ok(outcome) = &mut result
            {
                outcome.focus = None;
            }
            result
        } else if ids.len() == 1 {
            s.doc.move_to(&ids[0], parent.as_deref())
        } else {
            s.doc.move_many_to(&ids, parent.as_deref())
        };
        let changed = result.as_ref().is_ok_and(|outcome| !outcome.is_empty());
        s.finish_edit(result, tx);
        if changed {
            let what = if self.mirror { s.tr("Mirrored to", "已镜像到") } else { s.tr("Moved to", "已移动到") };
            let title = super::palette::line(&name, s.tr("Untitled", "未命名"));
            s.undo_notice(format!("{what} {title}"));
        }
    }
}
