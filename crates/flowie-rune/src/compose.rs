//! Recognize structural input before the field's ordinary text write. One
//! transaction owns the conversion, its caret and any newly inserted children.
use std::cell::Cell;

use flowie_core::{BlockKind, Caret, NodeId, ROOT, Tree, io::Item};
use rune::{InputCause, Tx};

use crate::State;

pub(crate) mod markdown;

impl State {
    pub(crate) fn seal_input(&mut self) {
        self.pending_rename = None;
        self.doc.ws.history.seal();
    }

    /// The next key may erase or replace the selection. Preserve the text that
    /// was just selected without splitting ordinary caret advances or preedit.
    pub(crate) fn selection_changed(&mut self, tx: &mut Tx) {
        self.remember_input_caret();
        if let Some(edit) = self.field_key.as_ref().and_then(|key| self.fields.get(key))
            && edit.anchor != edit.focus
            && !edit.is_composing()
        {
            self.seal_input();
        } else {
            self.follow_caret(tx);
        }
    }

    pub(crate) fn input_changed(&mut self, id: &str, note: bool, tx: &mut Tx) {
        if crate::formula::dollar(self, id, note, tx) {
            return;
        }
        if self.compose_input(id, note, tx) {
            return;
        }
        self.balance_input(id, note, tx.input_cause());
        // Use the event origin, not the byte count. A single Chinese IME commit
        // can insert an entire sentence and still belongs to continuous typing.
        if matches!(tx.input_cause(), Some(InputCause::Paste | InputCause::Cut | InputCause::Drop | InputCause::Replace)) {
            self.isolated_field_change(id, note);
        } else {
            self.field_changed(id, note);
        }
        self.follow_caret(tx);
    }

    /// Paste and inline formatting must merge with neither adjacent typing run.
    pub(crate) fn isolated_field_change(&mut self, id: &str, note: bool) {
        self.seal_input();
        self.field_changed(id, note);
        self.seal_input();
    }

    /// Called from the body's on_input_change. A false result means the normal
    /// text path should handle the edit, including any inline markup.
    pub(crate) fn compose_input(&mut self, id: &str, note: bool, tx: &mut Tx) -> bool {
        if note
            || self.note_mode
            || self.blocked
            || self.trash
            || self.overlay.visible()
            || self.root.as_deref() == Some(id)
            || self.editing.as_deref() != Some(id)
        {
            return false;
        }
        let Some(edit) = self.field_key.as_ref().and_then(|key| self.fields.get(key)) else { return false };
        if edit.is_composing() || edit.has_extra_carets() || edit.anchor != edit.focus || edit.focus != edit.text.len() {
            return false;
        }
        let Some(previous) = self.raw(id, false) else { return false };
        let Some(input) = markdown::recognize(previous, &edit.text) else { return false };
        let Ok(row) = id.parse::<NodeId>() else { return false };
        let Some(node) = self.doc.ws.tree.get(row) else { return false };
        // Keep mirrors, their virtual descendants, headings, code and captions
        // literal. A concurrent refresh must not turn another edit into a paste.
        if row == ROOT
            || node.id != row
            || node.mirror != ROOT
            || node.completed
            || node.text != previous
            || !matches!(node.kind, BlockKind::Bullet | BlockKind::Paragraph)
        {
            return false;
        }
        let hide = self.doc.hide_completed();
        let before = Caret::text(row, previous.len());
        let after = Cell::new(None);
        let applied = self.doc.ws.try_transaction(
            Some(before),
            |_| after.get(),
            |ws| {
                after.set(insert(&mut ws.tree, row, &input, hide)?);
                Ok::<_, ()>(())
            },
        );
        if applied.is_err() {
            // try_transaction has restored the tree. Leave the user's buffer
            // untouched so the normal field handler can still accept the text.
            return false;
        }
        let target = after.get().map(|caret| caret.node.to_string());
        self.settle();
        self.refresh_for_edit(true, target.as_deref());
        self.persist();
        if let Some(id) = target {
            self.focus(&id, false, None, tx);
        } else {
            tx.blur();
        }
        true
    }
}

/// Reuse the first row's identity, preserving its note, bookmarks, references
/// and existing children. Only the additional roots become new siblings.
fn insert(tree: &mut Tree, row: NodeId, input: &[Item], hide: bool) -> Result<Option<Caret>, ()> {
    let (first, rest) = input.split_first().ok_or(())?;
    let parent = tree.parent(row);
    let index = tree.index_in_parent(row);
    if tree.children(parent).get(index) != Some(&row) {
        return Err(());
    }
    tree.set_text(row, &first.text);
    tree.set_kind(row, first.kind);
    tree.set_completed(row, first.completed);
    if !first.children.is_empty() {
        if tree.insert_items(row, 0, &first.children).len() != first.children.len() {
            return Err(());
        }
        tree.set_collapsed(row, false);
    }
    if !rest.is_empty() && tree.insert_items(parent, index + 1, rest).len() != rest.len() {
        return Err(());
    }

    // Follow the last visible pasted branch to its end, never an old sibling
    // or a pre-existing child of the first row. Caret offsets here are bytes.
    let mut items = input;
    let mut siblings = tree.children(parent).get(index..).ok_or(())?;
    let mut last = None;
    while let Some(i) = items.iter().rposition(|item| !hide || !item.completed) {
        let id = *siblings.get(i).ok_or(())?;
        last = Some(Caret::text(id, tree.node(id).text.len()));
        items = &items[i].children;
        siblings = tree.children(id);
    }
    Ok(last)
}

#[cfg(test)]
mod tests;
