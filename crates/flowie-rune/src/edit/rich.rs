//! Keep inline delimiters paired while editing raw UTF-8 text. At a visual
//! boundary the document engine still decides where the new bullet belongs.
use std::ops::Range;

use flowie_core::{
    BlockKind, Tree,
    markup::{self, SpanKind},
};
use flowie_doc::keys::{self, ParagraphEnter};
use flowie_editor::rich_edit::{RichSplit, apply_rich_edit, prepare_rich_split, rich_insert_link, rich_toggle_wrap};

use super::{Caret, NodeId, ROOT, State, TextFormat, Tx};

#[cfg(test)]
mod tests;

pub(super) fn enter(tree: &mut Tree, id: NodeId, selection: Range<usize>, root: NodeId) -> Caret {
    let row = tree.node(id);
    if row.mirror != ROOT || row.kind == BlockKind::Code {
        return keys::enter(tree, id, selection, root);
    }
    let raw = &row.text;
    let split = if row.kind == BlockKind::Paragraph && !raw.is_empty() {
        let at = raw.floor_char_boundary(selection.start.min(raw.len()));
        if selection.is_empty()
            && let Some(left) = raw[..at].strip_suffix('\n')
        {
            // The previous line break and this split form one document step.
            let joined = format!("{left}{}", &raw[at..]);
            prepare_rich_split(&joined, left.len()..left.len())
        } else {
            let updated = apply_rich_edit(raw, selection, "\n", false);
            tree.set_text(id, &updated.text);
            return Caret::text(id, updated.inserted_range.end);
        }
    } else {
        prepare_rich_split(raw, selection)
    };
    match split {
        RichSplit::AtStart { ref text } | RichSplit::AtEnd { ref text } => {
            let at = if matches!(split, RichSplit::AtStart { .. }) { 0 } else { text.len() };
            tree.set_text(id, text);
            keys::enter_with(tree, id, at..at, root, ParagraphEnter::Split)
        }
        RichSplit::Middle { head, tail, tail_caret } => {
            let kind = row.kind.list_kind();
            tree.set_text(id, &head);
            let next = tree.create_after(id, &tail);
            tree.set_kind(next, kind);
            Caret::text(next, tail_caret)
        }
    }
}

impl State {
    /// Amend a native deletion or replacement before a document commit.
    /// Formatting commands already produce balanced text and
    /// deliberately bypass the native input callback.
    pub(crate) fn balance_input(&mut self, id: &str, note: bool) {
        if self.editing.as_deref() != Some(id) || self.note_mode != note {
            return;
        }
        let Some(key) = self.field_key.as_ref() else { return };
        let Some(edit) = self.fields.get(key) else { return };
        let Some(delta) = edit.last_edit() else { return };
        if delta.removed == 0 || edit.is_composing() || edit.has_extra_carets() || edit.focus != edit.anchor {
            return;
        }
        let Ok(node) = id.parse::<NodeId>() else { return };
        let tree = &self.doc.ws.tree;
        if !tree.contains(node) || (!note && tree.kind(node) == BlockKind::Code) {
            return;
        }
        // Only normalize a verified single splice. A delayed IME event or
        // a multi-stage native edit may no longer match the original bytes.
        let Some(old) = self.raw(id, note) else { return };
        let start = delta.at as usize;
        let end = start + delta.removed as usize;
        let Some(insert) = edit.text.get(start..edit.focus) else { return };
        if insert.len() != delta.inserted as usize
            || old.get(..start) != edit.text.get(..start)
            || old.get(end..) != edit.text.get(edit.focus..)
        {
            return;
        }
        let updated = apply_rich_edit(old, start..end, insert, false);
        if updated.text == edit.text {
            return;
        }
        // The active Rune editor exposes syntax, including the URL selected
        // by Insert Link. A deliberate edit inside a marker or an internal
        // link alias must not expand to deleting the entire link.
        for span in markup::parse_markup(old).spans {
            if span.markers().any(|m| m.start <= start && end <= m.end) {
                return;
            }
            if let SpanKind::Link { internal: true, label } = &span.kind
                && label.start <= start
                && end <= label.end
                && (*label != (start..end) || !insert.is_empty())
            {
                return;
            }
        }
        if let Some(edit) = self.fields.get_mut(key) {
            edit.amend_text(updated.text);
            edit.set_caret(updated.inserted_range.end);
        }
    }

    pub(crate) fn format(&mut self, what: TextFormat, tx: &mut Tx) {
        let Some(id) = self.editing.clone() else { return };
        if !self.note_mode && id.parse().is_ok_and(|n| self.doc.ws.tree.contains(n) && self.doc.ws.tree.kind(n) == BlockKind::Code) {
            return;
        }
        let Some(edit) = self.field_key.as_ref().and_then(|key| self.fields.get_mut(key)) else { return };
        if edit.is_composing() || edit.has_extra_carets() {
            return;
        }
        let (a, b) = edit.range();
        let wrap = |marker| rich_toggle_wrap(&edit.text, a..b, marker, marker);
        let change = match what {
            TextFormat::Bold => wrap("**"),
            TextFormat::Italic => wrap("*"),
            TextFormat::Code => wrap("`"),
            TextFormat::Strikethrough => wrap("~~"),
            TextFormat::Highlight => wrap("=="),
            TextFormat::Math => wrap("$"),
            TextFormat::DisplayMath => wrap("$$"),
            TextFormat::Link => rich_insert_link(&edit.text, a..b),
        };
        let changed = !change.range.is_empty() || !change.insert.is_empty();
        let reversed = edit.focus < edit.anchor && what != TextFormat::Link;
        if changed {
            edit.replace_text(change.apply(&edit.text));
        } else if change.sel == (a..b) {
            return;
        }
        let range = change.sel;
        if reversed {
            edit.set_selection(range.end, range.start);
        } else {
            edit.set_selection(range.start, range.end);
        }
        if changed {
            self.isolated_field_change(&id, self.note_mode);
        } else {
            // Exiting an existing style can move only the caret.
            self.slash = None;
            self.remember_input_caret();
        }
        self.restore_focus(tx);
    }
}
