//! Keep the original UTF-16 replacement range until the source is chosen.
//! Cancelling the picker leaves both the slash text and the caret untouched.
use std::sync::Arc;

use chrono::Datelike;
use flowie_core::{NodeId, ROOT};
use flowie_doc::utf16::to_utf16;

use super::{Action, Panel, State, Tx, actions::row_target};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Insertion {
    tree: u64,
    at: NodeId,
    source: NodeId,
    parent: NodeId,
    text: Arc<str>,
    range: (u32, u32),
    pub(super) action: Action,
}

impl Insertion {
    pub(super) fn available(s: &State, action: Action) -> bool {
        let Some(id) = row_target(s) else { return false };
        if s.blocked || s.trash || s.math.is_some() || s.field_key.as_ref().and_then(|k| s.fields.get(k)).is_some_and(|f| f.is_composing())
        {
            return false;
        }
        if action == Action::InsertTemplate {
            if s.note_mode && s.editing.as_deref() == Some(id) || s.row_by_id.get(id).is_some_and(|&i| s.rows[i].kind == "image") {
                return false;
            }
            return s.doc.ws.pref("templates").is_some_and(|v| !v.is_empty());
        }
        action == Action::InsertMirror
    }

    pub(super) fn from_row(s: &State, action: Action) -> Option<Self> {
        if !Self::available(s, action) {
            return None;
        }
        let id = row_target(s)?;
        let at = id.parse().ok()?;
        let tree = &s.doc.ws.tree;
        let source = tree.source(at);
        let text = &tree.get(source)?.text;
        let range = if !s.note_mode
            && let Some(f) = s.current_focus().filter(|f| f.id == id)
        {
            // The mirror is a sibling. Never delete a selection in the body
            // when inserting it from the menu.
            (if action == Action::InsertMirror { f.end } else { f.start }, f.end)
        } else {
            let end = to_utf16(text, text.len()) as u32;
            (end, end)
        };
        Some(Self { tree: tree.instance_id(), at, source, parent: tree.parent(at), text: Arc::from(text.as_str()), range, action })
    }

    pub(super) fn can_mirror(&self, s: &State, id: NodeId) -> bool {
        let tree = &s.doc.ws.tree;
        id != ROOT && id != self.source && tree.source(id) == id && tree.can_move_to(id, self.parent)
    }

    fn valid(&self, s: &State, id: NodeId) -> bool {
        let tree = &s.doc.ws.tree;
        !s.blocked
            && !s.trash
            && tree.instance_id() == self.tree
            && tree.contains(self.at)
            && tree.source(self.at) == self.source
            && tree.parent(self.at) == self.parent
            && tree.get(self.source).is_some_and(|node| node.text.as_str() == self.text.as_ref())
            && s.row_by_id.contains_key(&self.at.to_string())
            && match self.action {
                Action::InsertMirror => self.can_mirror(s, id),
                Action::InsertTemplate => s.doc.is_template(&id.to_string()),
                _ => false,
            }
    }

    pub(super) fn commit(&self, s: &mut State, id: NodeId, tx: &mut Tx) {
        if s.overlay.insertion() != Some(self) || s.overlay.query.is_composing() {
            return;
        }
        s.close_panel(tx);
        self.apply(s, id, tx)
    }

    fn apply(&self, s: &mut State, id: NodeId, tx: &mut Tx) {
        let at = self.at.to_string();
        if !self.valid(s, id) {
            s.hint(s.tr("This item has changed. Choose again.", "条目已更改，请重新选择。"));
            return;
        }
        // A context menu may have been opened on another row, including a
        // virtual child. Focus that occurrence before projecting the result.
        s.activate(&at, false);
        if !self.valid(s, id) {
            s.hint(s.tr("This item has changed. Choose again.", "条目已更改，请重新选择。"));
            return;
        }
        let (lo, hi) = self.range;
        let source = id.to_string();
        let out = if self.action == Action::InsertMirror {
            s.doc.insert_mirror(&at, lo, hi, &source)
        } else {
            let weekday = s.prefs.zh.then(|| {
                ["星期一", "星期二", "星期三", "星期四", "星期五", "星期六", "星期日"]
                    [chrono::Local::now().weekday().num_days_from_monday() as usize]
            });
            s.doc.insert_template(&at, lo, hi, &source, s.root.as_deref(), weekday)
        };
        if !s.filter.is_empty()
            && let Ok(result) = &out
            && let Some(node) = result.focus.as_ref().and_then(|f| f.id.parse().ok())
        {
            let parent = s.doc.ws.tree.parent(node);
            if parent != ROOT && Some(parent) != s.root.as_deref().and_then(|r| r.parse().ok()) {
                Arc::make_mut(&mut s.search_expanded).insert(parent);
            }
        }
        s.finish_edit(out, tx);
    }
}

impl State {
    pub(crate) fn insert_from_slash(&mut self, range: (u32, u32), template: Option<NodeId>, tx: &mut Tx) {
        let action = if template.is_some() { Action::InsertTemplate } else { Action::InsertMirror };
        let Some(mut op) = Insertion::from_row(self, action) else { return };
        op.range = range;
        if let Some(id) = template {
            op.apply(self, id, tx);
        } else {
            self.open(Panel::Insert(op), tx);
        }
    }
}
