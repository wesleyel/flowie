//! A formula owns its own Rune edit buffer. The outline and its journal never
//! see a half-typed expression, temporary delimiters, or a preview placeholder.
use std::ops::Range;

use flowie_core::{
    BlockKind, NodeId,
    markup::{self, Kind, SpanKind},
};
use flowie_doc::utf16::from_utf16;
use flowie_editor::{capsule::normalize_math_formula, clipboard::inside_math_span};
use rune::{InputCause, Key, KeyEvent, Mods, TextEdit, Tx};

use super::{edit_at, field};
use crate::State;

#[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios", test))]
pub(crate) mod recovery;

pub(super) const INPUT: &str = "math-source";

#[derive(Clone, Copy, PartialEq)]
#[cfg_attr(any(target_arch = "wasm32", target_os = "android", target_os = "ios", test), derive(serde::Serialize, serde::Deserialize))]
pub(super) enum Origin {
    Existing,
    Insert,
    Slash,
    Dollar,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Issue {
    Empty,
    Delimiter,
    Layout,
    Stale,
    Unsaved,
    #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios", test))]
    Interrupted,
}

pub(crate) struct Draft {
    pub(super) id: String,
    pub(super) note: bool,
    instance: u64,
    node: NodeId,
    source: NodeId,
    original: String,
    pub(super) range: Range<usize>,
    pub(super) origin: Origin,
    initial: String,
    initial_display: bool,
    pub(super) display: bool,
    pub(super) edit: TextEdit,
    pub(super) last_valid: Option<String>,
    pub(super) issue: Option<Issue>,
    pub(super) menu: bool,
}

fn source(s: &State, node: NodeId, note: bool) -> Option<(NodeId, &str)> {
    let tree = &s.doc.ws.tree;
    let id = tree.source(node);
    let n = tree.get(id)?;
    if note { Some((id, &n.note)) } else { (n.kind != BlockKind::Code).then_some((id, &n.text)) }
}

impl Draft {
    pub(crate) fn is_composing(&self) -> bool {
        self.edit.is_composing()
    }

    pub(super) fn matches(&self, s: &State) -> bool {
        !s.blocked
            && !s.trash
            && self.instance == s.doc.ws.tree.instance_id()
            && s.raw(&self.id, self.note) == Some(&self.original)
            && source(s, self.node, self.note) == Some((self.source, &self.original))
            && s.fields.get(&field(&self.id, self.note)).is_none_or(|e| e.text == self.original && !e.is_composing())
    }

    fn dirty(&self) -> bool {
        self.edit.is_composing() || self.edit.text != self.initial || (self.display != self.initial_display && !self.edit.text.is_empty())
    }

    pub(super) fn projected(&self) -> &str {
        self.last_valid.as_deref().unwrap_or(if self.display { r"$$\square$$" } else { r"$\square$" })
    }

    pub(super) fn refresh(&mut self) {
        self.menu = false;
        self.issue = None;
        if self.edit.text.trim().is_empty() {
            return;
        }
        let Ok((source, wrapped)) = normalize_math_formula(&self.edit.text, self.display) else {
            self.issue = Some(Issue::Delimiter);
            return;
        };
        // Keep the last complete drawing while a command or a fraction is
        // halfway through. A successful lookup is shared with vector::draw.
        if source.len() > super::vector::MAX_SOURCE || mathglyph::layout(&source, self.display).is_err() {
            self.issue = Some(Issue::Layout);
            return;
        }
        // Keep authored whitespace on display equations until the first
        // change. A click after the formula must still map to the same byte.
        self.last_valid =
            Some(if self.origin == Origin::Existing && !self.dirty() { self.original[self.range.clone()].to_owned() } else { wrapped });
    }

    pub(super) fn toggle(&mut self) {
        self.display = !self.display;
        self.last_valid = None;
        self.refresh();
    }
}

pub(crate) fn previewing(s: &State, id: &str, note: bool) -> bool {
    s.math.as_ref().is_some_and(|d| d.id == id && d.note == note && d.matches(s))
}

pub(crate) fn can_close(s: &mut State) -> bool {
    if let Some(d) = &mut s.math
        && d.dirty()
    {
        d.issue.get_or_insert(Issue::Unsaved);
        return false;
    }
    true
}

// Android's Back and an iOS edge swipe aren't explicit "discard" actions.
// Dismiss just the menu, or a clean editor, and leave changed input in place.
#[cfg(any(target_os = "android", target_os = "ios", test))]
pub(crate) fn back(s: &mut State, tx: &mut Tx) {
    let Some(d) = &mut s.math else { return };
    if d.is_composing() {
        return;
    }
    if d.menu {
        d.menu = false;
    } else if can_close(s) {
        cancel(s, tx);
    } else {
        tx.focus(INPUT, false);
    }
}

pub(super) fn protect(s: &mut State, tx: &mut Tx) {
    tx.set_confirm_leave(s.math.as_ref().is_some_and(Draft::dirty));
    #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios", test))]
    recovery::changed(s);
}

fn initial(raw: &str, range: Range<usize>, origin: Origin, display: bool) -> Option<String> {
    raw.get(range.clone())?;
    match origin {
        Origin::Existing => {
            let run = markup::parse(raw).into_iter().find(|run| run.range == range)?;
            let Kind::Math { source, display: block } = run.kind else { return None };
            (block == display).then(|| raw[source].to_owned())
        }
        Origin::Insert => Some(markup::plain_text_range(raw, range, false)),
        Origin::Dollar => range.is_empty().then(String::new),
        Origin::Slash => (!range.is_empty()).then(String::new),
    }
}

fn start(s: &mut State, id: &str, note: bool, range: Range<usize>, origin: Origin, display: bool, tx: &mut Tx) -> bool {
    if s.blocked || s.reading_mode || s.trash || s.overlay.visible() || s.math.is_some() {
        return false;
    }
    #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios", test))]
    if !recovery::finish(s) {
        return false;
    }
    let Ok(node) = id.parse() else { return false };
    let Some((source, raw)) = source(s, node, note) else { return false };
    if s.raw(id, note) != Some(raw) {
        return false;
    }
    let Some(initial) = initial(raw, range.clone(), origin, display) else { return false };
    let mut edit = TextEdit::new(&initial);
    if origin == Origin::Existing {
        edit.set_selection(0, initial.len());
    } else {
        edit.set_caret(initial.len());
    }
    let mut draft = Draft {
        id: id.to_owned(),
        note,
        instance: s.doc.ws.tree.instance_id(),
        node,
        source,
        original: raw.to_owned(),
        range,
        origin,
        initial,
        initial_display: display,
        display,
        edit,
        last_valid: None,
        issue: None,
        menu: false,
    };
    draft.refresh();
    s.activate(id, note);
    let Some(body) = s.bind_field(id, note) else { return false };
    if body.is_composing() || body.text != draft.original {
        return false;
    }
    body.set_caret(draft.range.end);
    s.math = Some(draft);
    s.slash = None;
    tx.instant();
    tx.scroll_into_view(field(id, note));
    tx.focus(INPUT, false);
    true
}

/// A discarded insertion was visible in the shaped line but never reached
/// the document. Rebase hits after its placeholder back into original bytes.
#[derive(Default)]
pub(super) struct Rebase {
    projected_end: usize,
    committed_end: usize,
}

impl Rebase {
    pub(super) fn byte(&self, projected: usize) -> usize {
        if projected < self.projected_end { projected } else { projected - self.projected_end + self.committed_end }
    }
}

pub(super) fn leave(s: &mut State, id: &str, note: bool, tx: &mut Tx) -> Option<Rebase> {
    let Some(d) = &s.math else { return Some(Rebase::default()) };
    let same = d.id == id && d.note == note;
    if !d.matches(s) || d.edit.is_composing() || d.issue.is_some() || s.overlay.visible() {
        tx.focus(INPUT, false);
        return None;
    }
    if d.edit.text.trim().is_empty() {
        if d.origin == Origin::Existing {
            tx.focus(INPUT, false);
            return None;
        }
        let map = if same {
            Rebase { projected_end: d.range.start + d.projected().len(), committed_end: d.range.end }
        } else {
            Rebase::default()
        };
        cancel(s, tx);
        return s.math.is_none().then_some(map);
    }
    // Successful confirmation makes the projected bytes authoritative.
    // Never guess offsets when another occurrence mirrors the same source.
    let same_source = !same && note == d.note && id.parse().ok().is_some_and(|node| s.doc.ws.tree.source(node) == d.source);
    let map = if same_source {
        Rebase { projected_end: d.range.end, committed_end: d.range.start + d.projected().len() }
    } else {
        Rebase::default()
    };
    commit(s, Write::Formula, tx);
    s.math.is_none().then_some(map)
}

pub(super) fn press(s: &mut State, id: &str, note: bool, span: Range<usize>, display: bool, secondary: bool, tx: &mut Tx) {
    if let Some(d) = &mut s.math
        && d.id == id
        && d.note == note
        && d.range.start == span.start
    {
        d.menu = secondary;
        tx.focus(INPUT, false);
        return;
    }
    let Some(map) = leave(s, id, note, tx) else { return };
    let span = map.byte(span.start)..map.byte(span.end);
    if tx.mods().alt && !secondary {
        if s.raw(id, note).is_some_and(|raw| raw.get(span.clone()).is_some()) {
            edit_at(s, tx, id, note, Some(span.end));
            if let Some(body) = s.bind_field(id, note) {
                body.set_selection(span.start, span.end);
                s.selection_changed(tx);
            }
        }
    } else if start(s, id, note, span, Origin::Existing, display, tx)
        && secondary
        && let Some(d) = &mut s.math
    {
        d.menu = true;
    }
}

/// A slash command occupies a UTF-16 trigger range. Cancellation should
/// restore the command rather than converting it to a formula.
pub(crate) fn slash(s: &mut State, display: bool, from: u32, to: u32, tx: &mut Tx) {
    let Some(id) = s.editing.clone() else { return };
    let Some(raw) = s.raw(&id, false) else { return };
    let range = from_utf16(raw, from as usize)..from_utf16(raw, to as usize);
    start(s, &id, false, range, Origin::Slash, display, tx);
}

fn entry_allowed(raw: &str, pos: usize) -> bool {
    raw.is_char_boundary(pos)
        && raw[..pos].bytes().rev().take_while(|&b| b == b'\\').count().is_multiple_of(2)
        && !inside_math_span(raw, &(pos..pos), false)
        && !markup::parse_markup(raw)
            .spans
            .iter()
            .any(|span| matches!(span.kind, SpanKind::Code | SpanKind::Link { .. }) && span.range.start < pos && pos < span.range.end)
}

/// Rune sends an IME commit through on_input_change as well as key typing.
/// Only an actual one-byte insertion qualifies. Whole pastes, selections,
/// escaped prices, and closing a previously typed opening dollar stay literal.
pub(crate) fn dollar(s: &mut State, id: &str, note: bool, tx: &mut Tx) -> bool {
    if s.math.is_some()
        || s.blocked
        || s.trash
        || s.overlay.visible()
        || s.slash.is_some()
        || !matches!(tx.input_cause(), Some(InputCause::Typed | InputCause::ImeCommit))
    {
        return false;
    }
    let key = field(id, note);
    let Some(edit) = s.fields.get(&key) else { return false };
    let Some(at) = edit.focus.checked_sub(1) else { return false };
    if edit.text.as_bytes().get(at) != Some(&b'$') || edit.anchor != edit.focus || edit.is_composing() || edit.has_extra_carets() {
        return false;
    }
    let Some(raw) = s.raw(id, note) else { return false };
    let Ok(node) = id.parse() else { return false };
    if raw.len() + 1 != edit.text.len()
        || raw.get(..at) != Some(&edit.text[..at])
        || raw[at..] != edit.text[edit.focus..]
        || !entry_allowed(raw, at)
        || source(s, node, note).is_none_or(|(_, text)| text != raw)
    {
        return false;
    }
    let original = TextEdit::new(raw);
    let old = s.fields.insert(key.clone(), original);
    super::mark_field(s, id, note);
    if start(s, id, note, at..at, Origin::Dollar, false, tx) {
        return true;
    }
    if let Some(edit) = old {
        s.fields.insert(key, edit);
    }
    false
}

pub(super) fn cancel(s: &mut State, tx: &mut Tx) {
    #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios", test))]
    if s.math.is_some() && !recovery::discard(s) {
        tx.focus(INPUT, false);
        return;
    }
    let Some(d) = s.math.take() else { return };
    protect(s, tx);
    tx.instant();
    if d.matches(s) {
        let start = if d.origin == Origin::Existing { d.range.end } else { d.range.start };
        edit_at(s, tx, &d.id, d.note, Some(d.range.end));
        if let Some(edit) = s.bind_field(&d.id, d.note) {
            edit.set_selection(start, d.range.end);
        }
    } else if let Some(key) = &s.field_key
        && s.fields.contains_key(key)
    {
        // The original source moved or changed. Keep the new selection.
        tx.focus(key.clone(), false);
    } else {
        tx.blur();
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Write {
    Formula,
    Literal,
    Plain,
}

pub(super) fn commit(s: &mut State, how: Write, tx: &mut Tx) {
    let Some(d) = s.math.as_ref() else { return };
    if d.edit.is_composing() || s.overlay.visible() {
        return;
    }
    if !d.matches(s) {
        tx.focus(INPUT, false);
        return;
    }
    if how == Write::Formula && d.origin != Origin::Existing && d.edit.text.trim().is_empty() {
        cancel(s, tx);
        return;
    }
    let replacement = match how {
        Write::Formula if d.origin == Origin::Existing && !d.dirty() => d.original[d.range.clone()].to_owned(),
        Write::Formula => match normalize_math_formula(&d.edit.text, d.display) {
            Ok((_, wrapped)) => wrapped,
            Err(_) => {
                if let Some(d) = &mut s.math {
                    d.issue = Some(if d.edit.text.trim().is_empty() { Issue::Empty } else { Issue::Delimiter });
                }
                tx.focus(INPUT, false);
                return;
            }
        },
        Write::Literal => format!(r"\${}", d.edit.text),
        Write::Plain => d.edit.text.clone(),
    };
    let Some(d) = s.math.take() else { return };
    let caret = d.range.start + replacement.len();
    s.activate(&d.id, d.note);
    if d.original[d.range.clone()] != replacement {
        if let Some(body) = s.bind_field(&d.id, d.note) {
            body.set_selection(d.range.start, d.range.end);
            body.insert(&replacement);
            s.isolated_field_change(&d.id, d.note);
        }
        if s.raw(&d.id, d.note).is_none_or(|raw| raw.get(d.range.start..caret) != Some(&replacement)) {
            s.math = Some(d);
            tx.focus(INPUT, false);
            return;
        }
    }
    s.slash = None;
    #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios", test))]
    recovery::finish(s);
    protect(s, tx);
    tx.instant();
    edit_at(s, tx, &d.id, d.note, Some(caret));
}

pub(crate) fn shortcut(s: &mut State, insert: bool, tx: &mut Tx) -> bool {
    let Some(id) = s.editing.clone() else { return false };
    let note = s.note_mode;
    let Some(edit) = s.fields.get(&field(&id, note)) else { return false };
    if edit.is_composing() || edit.has_extra_carets() {
        return false;
    }
    let (a, b) = edit.range();
    for run in markup::parse(&edit.text) {
        if let Kind::Math { display, .. } = run.kind
            && run.range.start <= a
            && b <= run.range.end
        {
            return start(s, &id, note, run.range, Origin::Existing, display, tx);
        }
    }
    insert && entry_allowed(&edit.text, a) && start(s, &id, note, a..b, Origin::Insert, false, tx)
}

/// Some(false) delegates to Rune's own text input. In particular, undo and
/// redo in the draft must not reach the outline's history.
pub(crate) fn keys(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> Option<bool> {
    if let Some(d) = &s.math
        && tx.focused() == Some(INPUT)
    {
        if d.edit.is_composing() {
            return Some(false);
        }
        match e.key {
            Key::Escape => cancel(s, tx),
            Key::Backspace if d.origin != Origin::Existing && d.edit.text.is_empty() => cancel(s, tx),
            Key::Enter if e.mods == Mods::SHIFT && d.display => return Some(false),
            Key::Enter => commit(s, Write::Formula, tx),
            Key::Command('s') => {
                commit(s, Write::Formula, tx);
                s.flush();
            }
            _ => return Some(false),
        }
        return Some(true);
    }
    if !tx.text_focused() || s.math.is_some() || s.field_key.as_deref() != tx.focused() {
        return None;
    }
    if e.key == Key::Enter
        && e.mods.is_empty()
        && let Some(edit) = s.field_key.as_ref().and_then(|key| s.fields.get(key))
        && !edit.is_composing()
        && !edit.has_extra_carets()
        && edit.anchor != edit.focus
        && edit.text.contains('$')
    {
        let (a, b) = edit.range();
        if markup::parse(&edit.text).iter().any(|run| run.range == (a..b) && matches!(run.kind, Kind::Math { .. })) {
            return Some(shortcut(s, false, tx));
        }
    }
    // Insert/edit is dispatched through Action::Inline(Math), including
    // user overrides. F2 remains the dedicated edit-existing shortcut.
    if e.key == Key::Function(2) && e.mods.is_empty() {
        return Some(shortcut(s, false, tx));
    }
    None
}
