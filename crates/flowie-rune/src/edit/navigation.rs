//! Navigation uses the visible occurrence as its origin. Only a real mirror
//! may redirect focus to a different record. A scroll never moves the caret.
use super::{NodeId, ROOT, State, TextEdit, Tx};

#[cfg(test)]
mod tests;

impl State {
    pub(crate) fn navigation_ready(&self) -> bool {
        if self.blocked
            || self.sync.visible()
            || self.sidebar.calendar.is_some()
            || self.math.is_some()
            || self.find.is_some()
            || self.lifting.is_some()
            || self.guide.is_some()
            || self.slash.is_some()
            || self.fields.values().any(TextEdit::is_composing)
        {
            return false;
        }
        if let Some(id) = self.editing.as_deref()
            && let Some(field) = self.field_key.as_ref().and_then(|key| self.fields.get(key))
        {
            return self.raw(id, self.note_mode) == Some(field.text.as_str());
        }
        true
    }

    pub(crate) fn mirror_source(&self, clicked: Option<&str>) -> Option<NodeId> {
        if self.trash || self.drawer || !self.navigation_ready() {
            return None;
        }
        // The clicked occurrence wins even inside a selected subtree. Without
        // a context menu GPUI follows the moving end of a block selection.
        let id = if let Some(clicked) = clicked {
            clicked
        } else if self.selected.len() == 1 {
            self.selected.iter().next()?.as_str()
        } else if !self.selected.is_empty() {
            self.selection_head.as_deref().filter(|id| self.selected.contains(*id))?
        } else {
            self.editing.as_deref().or(self.reading_match.as_deref()).or(self.root.as_deref())?
        };
        if self.root.as_deref() != Some(id) && !self.row_by_id.contains_key(id) {
            return None;
        }
        // source() also resolves ordinary virtual children and falls back to
        // the mirror itself for a deleted original. Neither is a valid jump.
        let tree = &self.doc.ws.tree;
        let source = tree.get(id.parse().ok()?)?.mirror;
        if source == ROOT || source.is_virtual() {
            return None;
        }
        let original = tree.get(source)?;
        (original.mirror == ROOT && !(original.completed && self.doc.hide_completed())).then_some(source)
    }

    pub(crate) fn locate_mirror_source(&mut self, source: NodeId, tx: &mut Tx) {
        let Some(original) = self.doc.ws.tree.get(source) else { return };
        let parent = (original.parent != ROOT).then(|| original.parent.to_string());
        let id = source.to_string();
        tx.stop_scroll("page-scroll");
        self.follow = Default::default();
        // A visible source on the same parent page keeps the existing filter
        // and scroll anchor. Otherwise go() records a real Back destination.
        let changed_page = self.root != parent || !self.row_by_id.contains_key(&id);
        if changed_page {
            self.go(parent, tx);
        } else {
            self.clear_selection();
        }
        self.focus(&id, false, None, tx);
        if changed_page && self.row_by_id.contains_key(&id) {
            // go() requests the page origin. An explicit keyed destination
            // wins over that offset even for a not-yet-mounted virtual row.
            tx.scroll_key_to(self.row_key(&id), 48.);
        }
    }

    pub(crate) fn scroll_to_edge(&mut self, bottom: bool, tx: &mut Tx) {
        // A pending typewriter measurement would otherwise immediately bring
        // the caret back on screen. Editing again requests a fresh measurement.
        self.follow = Default::default();
        tx.stop_scroll("page-scroll");
        if bottom {
            tx.scroll_to_bottom_instant("page-scroll");
        } else {
            tx.scroll_to_instant("page-scroll", 0., 0.);
        }
    }
}
