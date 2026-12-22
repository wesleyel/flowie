//! Word stops are computed on visible text but the splice and both history
//! carets use the original UTF-8 offsets. Rune owns ordinary text editing.
use super::{BlockKind, Key, KeyEvent, NodeId, Range, SpanKind, State, Tx, apply_rich_edit, grapheme, markup};
use flowie_editor::rich_edit::is_folded_rich_span;
use rune::{KeyPlatform, Mods};

fn word_key(e: &KeyEvent, tx: &Tx) -> bool {
    if !matches!(e.key, Key::Backspace | Key::Delete) {
        return false;
    }
    let state = tx.key_modifier_state();
    if state.alt_graph() || state.hyper() || state.xkb_meta() {
        return false;
    }
    if tx.key_platform() == KeyPlatform::Mac {
        e.mods == Mods::ALT
    } else {
        // Physical Ctrl also sets the portable command bit on Windows/Linux.
        e.mods.ctrl && !e.mods.alt && !e.mods.shift && !e.mods.logo
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    // At the start of a style, Backspace keeps the opening marker. Delete
    // keeps the closing marker at the other edge. Nesting can preserve several.
    Keep,
    Hidden,
    Atom,
}

fn word_range(raw: &str, caret: usize, right: bool) -> Option<Range<usize>> {
    // Rune already handles standalone formula pills as indivisible words.
    // Only build this map if there can also be concealed delimiters.
    if !raw.bytes().any(|b| matches!(b, b'\\' | b'`' | b'[' | b'*' | b'_' | b'~' | b'=' | b'{')) {
        return None;
    }
    let mut parts = Vec::new();
    for span in markup::parse_markup(raw).spans {
        let inside = span.range.start < caret && caret < span.range.end;
        match &span.kind {
            // F2 and Insert Link expose the alias or URL for literal editing.
            SpanKind::Link { label, internal } if inside => {
                if *internal || caret > label.end {
                    return None;
                }
            }
            SpanKind::Link { .. } if !span.is_empty() => {
                parts.push((span.range, Part::Atom));
                continue;
            }
            SpanKind::Math { source, .. } if !inside && !raw[source.clone()].trim().is_empty() => {
                parts.push((span.range, Part::Atom));
                continue;
            }
            _ => {}
        }
        if !is_folded_rich_span(&span) {
            continue;
        }
        parts.push((span.open, if !right && span.close.is_some() { Part::Keep } else { Part::Hidden }));
        if let Some(close) = span.close {
            parts.push((close, if right { Part::Keep } else { Part::Hidden }));
        }
    }
    if parts.is_empty() {
        return None;
    }
    // Spans arrive in closing order. Delimiters and link/math atoms do not
    // overlap, so a search can skip a whole marker without scanning its URL.
    parts.sort_unstable_by_key(|(r, _)| r.start);
    let mut from = caret;
    let mut at = caret;
    let mut word = false;
    loop {
        let part = if right {
            parts.get(parts.partition_point(|(r, _)| r.end <= at)).filter(|(r, _)| r.start <= at)
        } else {
            parts[..parts.partition_point(|(r, _)| r.start < at)].last().filter(|(r, _)| at <= r.end)
        };
        if let Some((range, kind)) = part {
            if word {
                break;
            }
            let next = if right { range.end } else { range.start };
            if from == at && *kind == Part::Keep {
                from = next;
            }
            at = next;
            if *kind == Part::Atom {
                break;
            }
            continue;
        }
        let Some(range) = grapheme(raw, at, right) else { break };
        let alphanumeric = raw[range.clone()].chars().any(char::is_alphanumeric);
        if word && !alphanumeric {
            break;
        }
        word = alphanumeric;
        at = if right { range.end } else { range.start };
    }
    Some(at.min(from)..at.max(from))
}

impl State {
    pub(super) fn delete_folded_word(&mut self, key: &str, id: &str, note: bool, e: &KeyEvent, tx: &mut Tx) -> Option<bool> {
        if !word_key(e, tx) {
            return None;
        }
        if self.blocked || self.trash || self.field_key.as_deref() != Some(key) {
            return Some(true);
        }
        let node = id.parse::<NodeId>().ok()?;
        let tree = &self.doc.ws.tree;
        if !tree.contains(node) {
            return Some(true);
        }
        if !note && tree.kind(node) == BlockKind::Code {
            return None;
        }
        let edit = self.fields.get_mut(key)?;
        if edit.anchor != edit.focus || edit.has_extra_carets() || edit.is_composing() {
            return None;
        }
        let caret = edit.focus;
        let range = word_range(&edit.text, caret, e.key == Key::Delete)?;
        if range.is_empty() {
            return Some(true);
        }
        if range.start == caret || range.end == caret {
            // Rune deletes a selected range for both physical keys and AppKit
            // selectors. Its normal input callback will rebalance the splice.
            edit.set_selection(range.start, range.end);
            return Some(false);
        }
        // A kept delimiter lies between the deleted word and the real caret.
        // Preserve the untouched tail (or prefix) across marker rebalancing,
        // including when an unrelated, emptied wrapper also disappears.
        let source = tree.content(node);
        let expected = if note { source.note.as_str() } else { source.text.as_str() };
        if edit.text != expected {
            return Some(true);
        }
        let backward = range.end < caret;
        let updated = apply_rich_edit(&edit.text, range, "", false);
        let pos = if backward { updated.text.len().saturating_sub(edit.text.len() - caret) } else { caret };
        let pos = updated.text.floor_char_boundary(pos.min(updated.text.len()));
        edit.replace_text_recorded(updated.text);
        edit.set_caret(pos);
        self.field_changed(id, note);
        self.follow_caret(tx);
        Some(true)
    }
}
