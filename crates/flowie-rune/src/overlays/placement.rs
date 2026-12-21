//! A row can be a mirror (or one of a mirror's virtual children). Moving acts
//! on that row, while creating another mirror always refers to its source.
use flowie_core::{NodeId, ROOT};
use rune::Tx;

use super::{Panel, State, actions::Action};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Placement {
    row: NodeId,
    source: NodeId,
    mirror: bool,
}

impl Placement {
    pub(super) fn from_row(s: &State, action: Action) -> Option<Self> {
        let Some(Panel::Row(id)) = &s.overlay.panel else { return None };
        let mirror = match action {
            Action::MoveTo => false,
            Action::MirrorTo => true,
            _ => return None,
        };
        let row = id.parse().ok()?;
        let tree = &s.doc.ws.tree;
        if s.blocked || s.trash || row == ROOT || !tree.contains(row) {
            return None;
        }
        let source = tree.source(row);
        (source != ROOT && tree.contains(source)).then_some(Self { row, source, mirror })
    }

    pub(super) fn action(self) -> Action {
        if self.mirror { Action::MirrorTo } else { Action::MoveTo }
    }

    pub(super) fn row(self) -> String {
        self.row.to_string()
    }

    pub(super) fn excluded(self) -> [String; 1] {
        [self.source.to_string()]
    }

    pub(super) fn allows(self, s: &State, parent: Option<NodeId>) -> bool {
        let tree = &s.doc.ws.tree;
        if s.blocked || s.trash || !tree.contains(self.row) || tree.source(self.row) != self.source {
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
        if !tree.can_move_to(self.source, dst) {
            return false;
        }
        if self.mirror {
            return true;
        }
        let row = tree.resolve(self.row);
        // Moving appends to the destination. Suppress an already-last child.
        (row == self.source || tree.can_move_to(row, dst)) && tree.children(dst).last() != Some(&row)
    }

    pub(super) fn commit(self, s: &mut State, parent: Option<NodeId>, tx: &mut Tx) {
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
        let id = self.row();
        let parent = parent.map(|id| id.to_string());
        let name = match &parent {
            Some(id) => s.doc.bullet(id).map(|b| b.text).unwrap_or_default(),
            None => s.tr("Home", "首页").to_owned(),
        };
        let result = if self.mirror {
            let mut result = s.doc.mirror_to(&[id], parent.as_deref());
            // The new mirror can be on a different page. Keep a live editing
            // selection in the original document when the picker closes.
            if s.field_key.is_some()
                && let Ok(outcome) = &mut result
            {
                outcome.focus = None;
            }
            result
        } else {
            s.doc.move_to(&id, parent.as_deref())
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
