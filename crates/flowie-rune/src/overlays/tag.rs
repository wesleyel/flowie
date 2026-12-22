//! A tag edit renames one hierarchy in the whole document. Keep the draft
//! separate from the original text input until the user accepts a valid name.
use flowie_core::{BlockKind, Caret, NodeId, markup};
use flowie_editor::{
    Target,
    capsule::{CapsuleField, CapsuleKind, CapsuleSpan, CapsuleWrite, capsule_at_raw},
};
use rune::{PointerPress, TextEdit, Tx};

use super::{Panel, State};
use crate::edit::field;

#[cfg(test)]
mod tests;
mod view;
pub(super) use view::view;

const INPUT: &str = "tag-name";

#[derive(Clone, Copy)]
enum Issue {
    Invalid,
    Stale,
    Unsaved,
}

pub(super) struct Draft {
    document: u64,
    source: NodeId,
    cap: CapsuleSpan,
    original: String,
    usage: (usize, usize),
    anchor: Option<[f32; 4]>,
    read_only: bool,
    issue: Option<Issue>,
}

impl Draft {
    fn note(&self) -> bool {
        matches!(self.cap.target, Target::Note(_))
    }

    fn dirty(&self, edit: &TextEdit) -> bool {
        !self.read_only && (edit.is_composing() || edit.text != self.cap.plain_text())
    }

    // Check both the exact occurrence and its source. The same visible bytes
    // may now belong to a different row after a sync or a mirror retarget.
    fn current(&self, s: &State) -> bool {
        let tree = &s.doc.ws.tree;
        let node = self.cap.target.node();
        if self.document != tree.instance_id() || !tree.contains(node) || tree.source(node) != self.source {
            return false;
        }
        let Some(source) = tree.get(self.source) else { return false };
        let id = node.to_string();
        let note = self.note();
        let raw = if note { &source.note } else { &source.text };
        !s.blocked
            && !s.trash
            && (note || source.kind != BlockKind::Code)
            && *raw == self.original
            && s.raw(&id, note) == Some(self.original.as_str())
            && (self.read_only
                || !s.reading_mode
                    && s.editing.as_ref() == Some(&id)
                    && s.note_mode == note
                    && s.fields.get(&field(&id, note)).is_some_and(|e| !e.is_composing() && e.text == self.original))
    }
}

/// A pointer hit is inside the glyph. At a caret an immediately preceding
/// tag is also eligible. A range must select exactly the authored tag.
pub(crate) fn open(s: &mut State, id: &str, note: bool, hit: Option<(usize, PointerPress)>, tx: &mut Tx) -> bool {
    if s.trash || s.drawer || s.overlay.visible() || !s.navigation_ready() || s.fields.values().any(TextEdit::has_extra_carets) {
        return false;
    }
    let Some(raw) = s.raw(id, note).filter(|raw| raw.contains('#')) else { return false };
    let Ok(node) = id.parse::<NodeId>() else { return false };
    let tree = &s.doc.ws.tree;
    if !tree.contains(node) || !note && tree.kind(node) == BlockKind::Code {
        return false;
    }
    let source = tree.source(node);
    let content = tree.node(source);
    let current = if note { content.note.as_str() } else { content.text.as_str() };
    if raw != current {
        return false;
    }
    let target = if note { Target::Note(node) } else { Target::Text(node) };
    let at = |i| capsule_at_raw(raw, target, i, false, false);
    let key = field(id, note);
    let (cap, anchor) = if let Some((i, point)) = hit {
        (at(i), Some([point.x, point.y - 8., 1., 16.]))
    } else {
        let Some(edit) = s.fields.get(&key) else { return false };
        let (start, end) = edit.range();
        let cap = if start == end {
            at(start).or_else(|| start.checked_sub(1).and_then(at))
        } else {
            at(start).filter(|cap| cap.raw_range == (start..end))
        };
        (cap, tx.input_caret(&key))
    };
    let Some(cap) = cap.filter(|cap| matches!(cap.kind, CapsuleKind::Tag(_))) else { return false };
    let draft = Draft {
        document: tree.instance_id(),
        source,
        usage: tree.tag_usage(cap.plain_text()),
        cap,
        original: raw.to_owned(),
        anchor,
        read_only: s.reading_mode,
        issue: None,
    };
    s.pressed_markup = None;
    if !draft.read_only {
        s.seal_input();
        s.activate(id, note);
        let Some(edit) = s.fields.get_mut(&key) else { return false };
        edit.set_selection(draft.cap.raw_range.start, draft.cap.raw_range.end);
        s.remember_input_caret();
    }
    s.open(Panel::Tag, tx);
    if !draft.read_only {
        s.overlay.search_for(draft.cap.plain_text());
        tx.focus(INPUT, false);
    }
    s.overlay.tag = Some(Box::new(draft));
    true
}

pub(crate) fn can_close(s: &mut State) -> bool {
    if let Some(d) = &mut s.overlay.tag
        && d.dirty(&s.overlay.query)
    {
        d.issue.get_or_insert(Issue::Unsaved);
        return false;
    }
    true
}

fn changed(s: &mut State, tx: &mut Tx) {
    if let Some(d) = &mut s.overlay.tag {
        d.issue = None;
    }
    protect(s, tx);
}

fn protect(s: &mut State, tx: &mut Tx) {
    if let Some(d) = &s.overlay.tag {
        tx.set_confirm_leave(d.dirty(&s.overlay.query));
    }
}

fn dismiss(s: &mut State, tx: &mut Tx) {
    let Some(d) = s.overlay.tag.as_ref() else { return };
    if s.overlay.query.is_composing() {
        tx.focus(INPUT, false);
        return;
    }
    if !d.read_only && d.current(s) {
        let key = field(&d.cap.target.node().to_string(), d.note());
        if let Some(edit) = s.fields.get_mut(&key) {
            edit.set_caret(d.cap.raw_range.end);
            s.remember_input_caret();
        }
    }
    tx.set_confirm_leave(false);
    s.close_panel(tx);
}

fn reject(s: &mut State, issue: Issue, tx: &mut Tx) {
    if let Some(d) = &mut s.overlay.tag {
        d.issue = Some(issue);
        tx.focus(INPUT, false);
    }
}

fn accept(s: &mut State, find: bool, tx: &mut Tx) {
    let Some(d) = s.overlay.tag.as_ref() else { return };
    if s.overlay.query.is_composing() {
        tx.focus(INPUT, false);
        return;
    }
    if !d.current(s) {
        if d.dirty(&s.overlay.query) {
            reject(s, Issue::Stale, tx);
        } else {
            dismiss(s, tx);
        }
        return;
    }
    if !d.dirty(&s.overlay.query) {
        let query = find.then(|| d.cap.plain_text().to_owned());
        dismiss(s, tx);
        if let Some(query) = query {
            s.apply_filter(query, tx);
        }
        return;
    }
    let input = [(CapsuleField::Tag, s.overlay.query.text.clone())];
    let Ok(CapsuleWrite::RenameTag { old, new }) = d.cap.kind.apply(&input, None) else {
        return reject(s, Issue::Invalid, tx);
    };
    if old == new {
        dismiss(s, tx);
    } else {
        let range = &d.cap.raw_range;
        let before = Caret { node: d.cap.target.node(), offset: range.end, in_note: d.note() };
        // Earlier occurrences may be child tags or differ in case and byte
        // length. Account for each actual replaced prefix on this line.
        let start = markup::tag_hierarchy_prefix_ranges(&d.original, &old)
            .into_iter()
            .take_while(|r| r.end <= range.start)
            .fold(range.start, |offset, r| offset - r.len() + new.len());
        let after = Caret { offset: start + new.len(), ..before };
        s.seal_input();
        let count = s.doc.ws.tree.rename_tag(&old, &new).len();
        if count == 0 {
            return reject(s, Issue::Stale, tx);
        }
        s.doc.ws.commit_with_imports(Some(before), Some(after), None);
        tx.set_confirm_leave(false);
        s.overlay.close();
        s.finish_caret(Some(after), tx);
        let notice = if s.prefs.zh {
            format!("已在 {count} 个条目中重命名标签")
        } else if count == 1 {
            "Renamed the tag in 1 item".to_owned()
        } else {
            format!("Renamed the tag in {count} items")
        };
        s.undo_notice(notice);
    }
    if find {
        s.apply_filter(new, tx);
    }
}

fn copy(s: &mut State, tx: &mut Tx) {
    let Some(d) = s.overlay.tag.as_ref() else { return };
    if s.overlay.query.is_composing() {
        return;
    }
    tx.copy(d.cap.plain_text().to_owned());
    if !d.dirty(&s.overlay.query) {
        dismiss(s, tx);
    }
}
