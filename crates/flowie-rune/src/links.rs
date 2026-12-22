//! A link requests a view of this notebook. It can never select a file,
//! replace the notebook, or persist a new fold state.
use crate::State;
use flowie_core::{NodeId, ROOT};
use flowie_doc::links::{NodeLink, NodeLinkExpansion};
use rune::Tx;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub(crate) struct Preview {
    tree: u64,
    page: NodeId,
    collapsed: bool,
}

impl State {
    fn can_follow(&mut self) -> bool {
        if self.blocked {
            return false;
        }
        let unfinished = self.fields.values().any(|edit| edit.is_composing())
            || self.find.as_ref().is_some_and(|find| find.input.is_composing())
            || self.editing.as_deref().is_some_and(|id| {
                self.field_key
                    .as_ref()
                    .and_then(|key| self.fields.get(key))
                    .is_some_and(|edit| self.raw(id, self.note_mode) != Some(edit.text.as_str()))
            });
        if unfinished
            || self.math.is_some()
            || self.overlay.visible()
            || self.sync.visible()
            || self.lifting.is_some()
            || self.sidebar.calendar.is_some()
        {
            self.hint(
                self.tr(
                    "Finish the current edit or close the dialog before opening this link.",
                    "请先完成当前编辑或关闭弹窗，再打开链接。",
                ),
            );
            return false;
        }
        true
    }

    /// Historical in-document links can target Home and virtual occurrences.
    /// The external parser accepts only stored IDs.
    pub(crate) fn follow_internal(&mut self, id: NodeId, tx: &mut Tx) {
        if self.can_follow() {
            self.go((id != ROOT).then(|| id.to_string()), tx);
        }
    }

    pub(crate) fn follow_link(&mut self, link: NodeLink, tx: &mut Tx) {
        let id = link.id;
        if !self.can_follow() {
            return;
        }
        if id == ROOT || id.is_virtual() || !self.doc.ws.tree.contains(id) {
            self.hint(self.tr("This item is not in the current notebook.", "当前笔记库中没有这个条目。"));
            return;
        }
        let preview = match link.expand {
            NodeLinkExpansion::Keep => None,
            expand => Some(Preview { tree: self.doc.ws.tree.instance_id(), page: id, collapsed: expand == NodeLinkExpansion::None }),
        };
        self.go_with_preview(Some(id.to_string()), preview, tx);
    }

    pub(crate) fn preview_folds(&self) -> Option<(NodeId, bool)> {
        let view = self.link_preview?;
        (self.filter.is_empty()
            && view.tree == self.doc.ws.tree.instance_id()
            && self.root.as_deref()?.parse::<NodeId>().ok()? == view.page
            && self.doc.ws.tree.contains(view.page))
        .then_some((view.page, view.collapsed))
    }

    /// A manual fold is an edit of the stored outline. Restore it first,
    /// even when the requested state already matches the saved state.
    pub(crate) fn resume_saved_folds(&mut self) {
        if self.link_preview.take().is_some() {
            self.refresh(false);
        }
    }
}

/// Rune delivers OS open events and scheme:// launch arguments here.
pub(crate) fn incoming(s: &mut State, url: &str, tx: &mut Tx) {
    if let Some(link) = NodeLink::parse(url) {
        if let Some(app) = &s.app_handle {
            app.open();
        }
        s.follow_link(link, tx);
    }
}

// The desktop host recognizes only scheme:// arguments. Support the original
// flowie:ID spelling when given as the first positional argument as well.
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub(crate) fn compact_argument(s: &mut State, arg: &std::ffi::OsStr) {
    if let Some(raw) = arg.to_str()
        && !raw.contains("://")
        && let Some(link) = NodeLink::parse(raw)
    {
        s.follow_link(link, &mut Tx::default());
    }
}
