//! Keep inline delimiters paired while editing raw UTF-8 text. At a visual
//! boundary the document engine still decides where the new bullet belongs.
use std::ops::Range;

use flowie_core::{
    BlockKind, Tree,
    markup::{self, SpanKind},
};
use flowie_doc::keys::{self, ParagraphEnter};
use flowie_editor::rich_edit::{RichSplit, apply_rich_edit, prepare_rich_split, rich_insert_link, rich_toggle_wrap};
use rune::{InputCause, Key, KeyEvent};
use unicode_segmentation::UnicodeSegmentation;

use super::{Caret, NodeId, ROOT, State, TextFormat, Tx};
use crate::markup::Folds;

#[cfg(test)]
mod tests;
mod word;

pub(super) fn enter(tree: &mut Tree, id: NodeId, selection: Range<usize>, root: NodeId, mode: ParagraphEnter) -> Caret {
    let row = tree.node(id);
    if row.mirror != ROOT || row.kind == BlockKind::Code || row.text.is_empty() {
        return keys::enter_with(tree, id, selection, root, mode);
    }
    let raw = &row.text;
    let split = if row.kind == BlockKind::Paragraph && mode == ParagraphEnter::Newline {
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

fn grapheme(raw: &str, at: usize, right: bool) -> Option<Range<usize>> {
    if right {
        raw[at..].graphemes(true).next().map(|g| at..at + g.len())
    } else {
        raw[..at].graphemes(true).next_back().map(|g| at - g.len()..at)
    }
}

impl State {
    /// F2 and explicit pointer edits share the same authored range. A fresh
    /// pointer press can arrive before Rune binds the target field.
    pub(crate) fn edit_link(&mut self, id: &str, note: bool, glyph: Option<usize>, tx: &mut Tx) -> bool {
        if self.blocked
            || self.trash
            || self.overlay.visible()
            || self.math.is_some()
            || self.fields.values().any(|edit| edit.is_composing() || edit.has_extra_carets())
            || !note && self.row_by_id.get(id).is_some_and(|&i| self.rows[i].kind == "code")
        {
            return false;
        }
        let field = super::field(id, note);
        let edit = self.fields.get(&field);
        let Some(raw) = edit.map(|e| e.text.as_str()).or_else(|| self.raw(id, note)) else { return false };
        let selection = match (glyph, edit) {
            (Some(at), _) => (at, at),
            (None, Some(e)) => e.range(),
            _ => return false,
        };
        let Some(link) = crate::markup::link_edit(raw, selection, glyph.is_some()) else { return false };
        let columns = (super::to_utf16(raw, link.select.start) as u32, super::to_utf16(raw, link.select.end) as u32);
        self.pressed_markup = None;
        self.focus(id, note, Some(columns), tx);
        self.selection_changed(tx);
        true
    }

    /// Rune installs the view's concealment on the edit lens *after* the
    /// input key handler. Select the visible grapheme for Rune to delete,
    /// leaving change notifications, native history and the IME path intact.
    pub(super) fn folded_key(&mut self, key: &str, id: &str, note: bool, e: &KeyEvent, tx: &mut Tx) -> Option<bool> {
        if !e.mods.is_empty() {
            return self.delete_folded_word(key, id, note, e, tx);
        }
        if !matches!(e.key, Key::Backspace | Key::Delete | Key::Left | Key::Right | Key::Enter | Key::Escape)
            || !note && self.row_by_id.get(id).is_some_and(|&i| self.rows[i].kind == "code")
        {
            return None;
        }
        let edit = self.fields.get_mut(key)?;
        if edit.has_extra_carets() || edit.is_composing() {
            return None;
        }
        if matches!(e.key, Key::Enter | Key::Escape) {
            if crate::markup::link_source(edit)
                && let Some(link) = crate::markup::link_edit(&edit.text, edit.range(), false)
            {
                edit.set_caret(link.end);
                self.selection_changed(tx);
                return Some(true);
            }
            return None;
        }
        if edit.anchor != edit.focus {
            return None;
        }
        let right = matches!(e.key, Key::Delete | Key::Right);
        let folds = Folds::at(&edit.text, edit.focus);
        let at = folds.skip(edit.focus, right);
        if at == if right { edit.text.len() } else { 0 } {
            if at != edit.focus {
                // Allow the normal join or adjacent-row action at a visual edge.
                edit.set_caret(at);
            }
            return None;
        }
        if !matches!(e.key, Key::Backspace | Key::Delete) {
            return None;
        }
        if let Some((link, _)) = folds.aliases.iter().find(|(r, _)| if right { r.start == at } else { r.end == at }) {
            let other = if right { link.end } else { link.start };
            edit.set_selection(at, other);
            self.selection_changed(tx);
            return Some(true);
        }
        if at != edit.focus {
            let r = grapheme(&edit.text, at, right)?;
            edit.set_selection(r.start, r.end);
            return Some(false);
        }
        None
    }

    /// Amend a native deletion or replacement before a document commit.
    /// Formatting commands already produce balanced text and
    /// deliberately bypass the native input callback.
    pub(crate) fn balance_input(&mut self, id: &str, note: bool, cause: Option<InputCause>) {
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
        // Platform delete commands can bypass the keyboard hook. Rune treats
        // a whole concealed range as a deletable unit. Only redirect an exact
        // hidden-only splice from the previous focus, never a cut or preedit.
        let mut range = start..end;
        if cause == Some(InputCause::Delete)
            && insert.is_empty()
            && let Some(caret) = self.input_caret.filter(|c| c.node == node && c.in_note == note)
            && (caret.offset == start || caret.offset == end)
        {
            let right = caret.offset == start;
            let at = Folds::at(old, caret.offset).skip(caret.offset, right);
            if at == if right { end } else { start } {
                let Some(visible) = grapheme(old, at, right) else {
                    let original = old.to_owned();
                    if let Some(edit) = self.fields.get_mut(key) {
                        edit.amend_text(original);
                        edit.set_caret(caret.offset);
                    }
                    return;
                };
                range = visible;
            }
        }
        let updated = apply_rich_edit(old, range.clone(), insert, false);
        if updated.text == edit.text && updated.inserted_range.end == edit.focus {
            return;
        }
        // The active Rune editor exposes syntax, including the URL selected
        // by Insert Link. A deliberate edit inside a marker or an internal
        // link alias must not expand to deleting the entire link.
        for span in markup::parse_markup(old).spans {
            if span.markers().any(|m| m.start <= range.start && range.end <= m.end) {
                return;
            }
            if let SpanKind::Link { internal: true, label } = &span.kind
                && label.start <= range.start
                && range.end <= label.end
            {
                return;
            }
        }
        if let Some(edit) = self.fields.get_mut(key) {
            if edit.text != updated.text {
                edit.amend_text(updated.text);
            }
            edit.set_caret(updated.inserted_range.end);
        }
    }

    pub(crate) fn format(&mut self, what: TextFormat, tx: &mut Tx) {
        let Some(id) = self.editing.clone() else { return };
        if !self.note_mode && id.parse().is_ok_and(|n| self.doc.ws.tree.contains(n) && self.doc.ws.tree.kind(n) == BlockKind::Code) {
            return;
        }
        let Some(edit) = self.field_key.as_ref().and_then(|key| self.fields.get_mut(key)) else { return };
        if edit.is_composing() || edit.has_extra_carets() || crate::markup::link_source(edit) {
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
