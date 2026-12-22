//! Keep inline delimiters paired while editing raw UTF-8 text. At a visual
//! boundary the document engine still decides where the new bullet belongs.
use std::ops::Range;

use flowie_core::{BlockKind, Tree};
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
