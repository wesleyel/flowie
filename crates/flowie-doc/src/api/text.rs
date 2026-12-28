//! A bullet's text outside the desktop's editor: its markup runs, to show it formatted, and the
//! format commands, both in UTF-16 offsets.

use std::ops::Range;

use flowie_core::{markup, NodeId, ROOT};
use flowie_editor::capsule::{self, CapsuleAction, CapsuleField, CapsuleKind, CapsuleWrite};
use flowie_editor::math_context::{math_key, MathKey};
use flowie_editor::{rich_edit, Target};

use super::{
    EditedFormula, EditedMarkup, FormattedText, FormulaKey, InlineItem, InlineItemKind, InlineTrigger, InlineTriggerKind, MarkupRun,
    RunKind, TextFormat, TextSpan,
};
use crate::utf16;

/// The markup runs of a bullet's text, for showing it formatted; the markers are among them, for
/// the front end to hide.
pub fn markup(text: &str) -> Vec<MarkupRun> {
    utf16::markup_runs(text)
        .map(|(range, run)| {
            let kind = match run.kind {
                markup::Kind::Text => RunKind::Text,
                markup::Kind::Marker => RunKind::Marker,
                markup::Kind::Code => RunKind::Code,
                markup::Kind::Math { display, .. } => RunKind::Math { display },
                markup::Kind::Link { url } => {
                    let bullet = url.strip_prefix("flowie:").and_then(|id| id.parse::<NodeId>().ok()).map(|id| id.to_string());
                    RunKind::Link { url, bullet }
                }
                markup::Kind::Tag => RunKind::Tag,
                markup::Kind::Mention => RunKind::Mention,
                markup::Kind::Date => RunKind::Date,
            };
            MarkupRun {
                start: range.start as u32,
                end: range.end as u32,
                kind,
                bold: run.bold,
                italic: run.italic,
                strike: run.strike,
                highlight: run.highlight,
                color: run.color,
            }
        })
        .collect()
}

fn span(text: &str, range: Range<usize>) -> TextSpan {
    TextSpan { start: utf16::to_utf16(text, range.start) as u32, end: utf16::to_utf16(text, range.end) as u32 }
}

fn formatted(text: String, sel: Range<usize>) -> FormattedText {
    let TextSpan { start, end } = span(&text, sel);
    FormattedText { text, start, end }
}

fn caret_range(text: &str, caret: Option<u32>) -> Option<Range<usize>> {
    caret.map(|at| utf16::from_utf16(text, at as usize)).map(|at| at..at)
}

/// The markup of the row being edited: what touches `caret` (UTF-16) shows its syntax, the rest
/// hides it, as on the desktop (`markup::Span::is_revealed_by`).
pub fn edited_markup(text: &str, caret: Option<u32>) -> EditedMarkup {
    let at = caret_range(text, caret);
    let parsed = markup::parse_markup(text);
    let (mut hidden, mut shown, mut formulas) = (Vec::new(), Vec::new(), Vec::new());
    for sp in &parsed.spans {
        let is_open = at.as_ref().is_some_and(|at| sp.is_revealed_by(at));
        if let markup::SpanKind::Math { source, display } = &sp.kind {
            if !text[source.clone()].trim().is_empty() {
                formulas.push(EditedFormula {
                    span: span(text, sp.range.clone()),
                    source: span(text, source.clone()),
                    display: *display,
                    is_open,
                });
            }
        }
        let markers = sp.markers().map(|m| span(text, m));
        match (&sp.kind, is_open) {
            (_, true) => shown.extend(markers),
            // Its result stands for all of it.
            (markup::SpanKind::Math { .. }, false) => {}
            (_, false) => hidden.extend(markers),
        }
    }
    hidden.sort_unstable_by_key(|s| s.start);
    shown.sort_unstable_by_key(|s| s.start);
    formulas.sort_unstable_by_key(|f| f.span.start);
    EditedMarkup { runs: self::markup(text), hidden, shown, formulas }
}

/// What `key` does with `start..end` (UTF-16) selected in a formula; `None` when it is an ordinary
/// key there. `one_line`: the text is a title.
pub fn formula_key(text: &str, start: u32, end: u32, key: FormulaKey, one_line: bool) -> Option<FormattedText> {
    let sel = utf16::from_utf16(text, start as usize)..utf16::from_utf16(text, end.max(start) as usize);
    let key = match key {
        FormulaKey::Enter => MathKey::Enter { one_line },
        FormulaKey::Tab => MathKey::Tab { back: false },
        FormulaKey::BackTab => MathKey::Tab { back: true },
        FormulaKey::Dollar => MathKey::Dollar,
    };
    let edit = math_key(text, &sel, key)?;
    let next = [&text[..edit.range.start], edit.insert, &text[edit.range.end..]].concat();
    Some(formatted(next, edit.caret..edit.caret))
}

fn capsule_at(text: &str, at: u32) -> Option<capsule::CapsuleSpan> {
    capsule::capsule_at_raw(text, Target::Text(ROOT), utf16::from_utf16(text, at as usize), false, false)
}

/// The link, tag, mention or date at `at` (UTF-16; the character after it).
pub fn inline_item_at(text: &str, at: u32) -> Option<InlineItem> {
    let found = capsule_at(text, at)?;
    let kind = match found.kind {
        CapsuleKind::ExternalLink { url, bare, .. } => InlineItemKind::WebLink { brief: capsule::short_url(&url).to_string(), url, bare },
        CapsuleKind::InternalLink { target, .. } => InlineItemKind::BulletLink { bullet: target.to_string() },
        CapsuleKind::Tag(tag) => InlineItemKind::Tag { tag },
        CapsuleKind::Mention(tag) => InlineItemKind::Mention { tag },
        CapsuleKind::Date(day) => InlineItemKind::Date { day },
        _ => return None,
    };
    Some(InlineItem { span: span(text, found.raw_range), kind })
}

/// Give the web link at `at` (UTF-16) another address. `None` when `address` can't be one. The
/// range returned is the caret after the link.
pub fn set_link_address(text: &str, at: u32, address: &str) -> Option<FormattedText> {
    let found = capsule_at(text, at)?;
    match found.kind.apply(CapsuleField::Url, address, None).ok()? {
        CapsuleWrite::Replace(link) => Some(replaced(text, found.raw_range, &link)),
        CapsuleWrite::Rename { .. } => None,
    }
}

/// Keep only the words of the link at `at` (UTF-16).
pub fn remove_link(text: &str, at: u32) -> Option<FormattedText> {
    let found = capsule_at(text, at)?;
    let words = found.kind.action_replacement(CapsuleAction::Unlink)?;
    Some(replaced(text, found.raw_range, &words))
}

/// Send the link at `at` (UTF-16) to `page`, whose title is `title`; `old_title` names the bullet
/// it goes to now. Words of its own stay.
pub(super) fn retarget_link(
    text: &str,
    at: u32,
    page: NodeId,
    title: &str,
    old_title: impl Fn(NodeId) -> Option<String>,
) -> Option<FormattedText> {
    let found = capsule_at(text, at)?;
    let CapsuleKind::InternalLink { target, .. } = &found.kind else { return None };
    let link = found.kind.retarget(page, title, old_title(*target).as_deref())?;
    Some(replaced(text, found.raw_range, &link))
}

/// `tag` with the name `entered` in its place, `#` or `@` kept; `None` when it can't be a name.
pub fn renamed_tag(tag: &str, entered: &str) -> Option<String> {
    let (kind, field) = match tag.starts_with('@') {
        true => (CapsuleKind::Mention(tag.into()), CapsuleField::Mention),
        false => (CapsuleKind::Tag(tag.into()), CapsuleField::Tag),
    };
    match kind.apply(field, entered, None).ok()? {
        CapsuleWrite::Rename { new, .. } => Some(new),
        CapsuleWrite::Replace(_) => None,
    }
}

fn replaced(text: &str, range: Range<usize>, new: &str) -> FormattedText {
    let end = range.start + new.len();
    formatted([&text[..range.start], new, &text[range.end..]].concat(), end..end)
}

/// Format the selection `start..end` (UTF-16) of `text` as the desktop does
/// (`rich_edit::rich_toggle_wrap`, `rich_edit::rich_insert_link`): wrapped in the markup and still selected, or
/// unwrapped when it already is; at a caret, the pair with the caret between. Link makes the
/// selection (or `link`) a link's label and selects its address.
pub fn toggle_format(text: &str, start: u32, end: u32, format: TextFormat) -> FormattedText {
    let (a, b) = (utf16::from_utf16(text, start as usize), utf16::from_utf16(text, end as usize));
    let sel = a.min(b)..a.max(b);
    let edit = match format {
        TextFormat::Bold => rich_edit::rich_toggle_wrap(text, sel, "**", "**"),
        TextFormat::Italic => rich_edit::rich_toggle_wrap(text, sel, "*", "*"),
        TextFormat::Strikethrough => rich_edit::rich_toggle_wrap(text, sel, "~~", "~~"),
        TextFormat::Code => rich_edit::rich_toggle_wrap(text, sel, "`", "`"),
        TextFormat::Highlight => rich_edit::rich_toggle_wrap(text, sel, "==", "=="),
        TextFormat::Math => markup::toggle_wrap(text, sel, "$", "$"),
        TextFormat::DisplayMath => markup::toggle_wrap(text, sel, "$$", "$$"),
        TextFormat::Link => rich_edit::rich_insert_link(text, sel),
    };
    formatted(edit.apply(text), edit.sel)
}

/// Replace `start..end` (UTF-16) of `text` with `new` as the desktop does: a hidden marker goes
/// only with what it formats, formatting cut in half is closed, and syntax shown because it
/// touches `caret` (`edited_markup`) changes character by character. The range returned is where
/// `new` is. `code`: a code block, whose text is as stored.
pub fn replace_text(text: &str, start: u32, end: u32, new: &str, code: bool, caret: Option<u32>) -> FormattedText {
    let (a, b) = (utf16::from_utf16(text, start as usize), utf16::from_utf16(text, end as usize));
    let edit = rich_edit::apply_revealed_edit(text, a.min(b)..a.max(b), new, code, caret_range(text, caret).as_ref());
    formatted(edit.text, edit.inserted_range)
}

/// What copying `start..end` (UTF-16) of `text` gives: that text with its formatting whole, or
/// part of a formula's source where it shows (`caret`, as for `replace_text`).
pub fn copy_text(text: &str, start: u32, end: u32, code: bool, caret: Option<u32>) -> String {
    let (a, b) = (utf16::from_utf16(text, start as usize), utf16::from_utf16(text, end as usize));
    rich_edit::copy_revealed_range(text, a.min(b)..a.max(b), code, caret_range(text, caret).as_ref())
}

/// Set or clear (`None`) the text color of `start..end` (UTF-16; a caret recolors the whole
/// bullet's text and keeps the caret mapped across the rewritten `{color}…{/}` markers).
pub fn recolor_text(text: &str, start: u32, end: u32, color: Option<u8>) -> FormattedText {
    let color = color.filter(|&c| (c as usize) < markup::COLORS.len());
    let (a, b) = (utf16::from_utf16(text, start as usize), utf16::from_utf16(text, end as usize));
    let sel = a.min(b)..a.max(b);
    let range = if sel.is_empty() { 0..text.len() } else { rich_edit::normalize_color_range(text, sel.clone()) };
    let colors = markup::colors_in(text, range.clone());
    if colors.is_empty() {
        if sel.is_empty() {
            let stripped = markup::recolor(text, 0..text.len(), None).text;
            if stripped.is_empty() {
                return match color {
                    Some(c) => {
                        let open = format!("{{{}}}", markup::COLORS[c as usize]);
                        let pos = open.encode_utf16().count() as u32;
                        FormattedText { text: format!("{open}{{/}}"), start: pos, end: pos }
                    }
                    None => FormattedText { text: String::new(), start: 0, end: 0 },
                };
            }
        }
        let s = utf16::to_utf16(text, sel.start) as u32;
        let e = utf16::to_utf16(text, sel.end) as u32;
        return FormattedText { text: text.to_string(), start: s, end: e };
    }
    let r = markup::recolor(text, range, color);
    let (start, end) = if sel.is_empty() {
        let c = utf16::to_utf16(&r.text, r.map(sel.start)) as u32;
        (c, c)
    } else {
        (utf16::to_utf16(&r.text, r.range.start) as u32, utf16::to_utf16(&r.text, r.range.end) as u32)
    };
    FormattedText { text: r.text, start, end }
}

/// The active color (`0..7`) when every non-marker character in UTF-16 `start..end` (or at the
/// caret when `start == end`) shares a single color `Some(c)`; `None` otherwise.
pub fn active_text_color(text: &str, start: u32, end: u32) -> Option<u8> {
    let (a, b) = (utf16::from_utf16(text, start as usize), utf16::from_utf16(text, end as usize));
    let sel = a.min(b)..a.max(b);
    if !sel.is_empty() {
        let cs = markup::colors_in(text, sel);
        let first = (*cs.first()?)?;
        return cs.iter().all(|&c| c == Some(first)).then_some(first);
    }
    let pos = sel.start;
    let parsed = markup::parse_markup(text);
    for span in &parsed.spans {
        if let Some(close) = &span.close {
            if text[span.open.clone()].starts_with('{') && span.open.end <= pos && pos <= close.start {
                let name = &text[span.open.start + 1..span.open.end - 1];
                return markup::COLORS.iter().position(|&c| c == name).map(|i| i as u8);
            }
        }
    }
    let cs = markup::colors_in(text, 0..text.len());
    let first = (*cs.first()?)?;
    cs.iter().all(|&c| c == Some(first)).then_some(first)
}

/// Detect an inline completion trigger (`[[`, `【【`, `[【`, `【[`, `/`, `、`, `#`, `@`) immediately
/// before `caret_utf16` in `text`, returning UTF-16 `start..end` (including up to two immediately
/// adjacent closing brackets after the caret for link triggers) and its `query`.
pub fn detect_inline_trigger(text: &str, caret_utf16: u32) -> Option<InlineTrigger> {
    let caret = utf16::from_utf16(text, caret_utf16 as usize);
    if caret == 0 {
        return None;
    }
    let end = utf16::to_utf16(text, caret) as u32;
    let before = &text[..caret];
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let line = &before[line_start..];
    if let Some((rel, trig_len, query_len)) = markup::rfind_link_trigger(line) {
        let open = line_start + rel;
        let q_start = open + trig_len;
        let query = &before[q_start..q_start + query_len];
        let close_bytes = markup::link_trigger_close_bytes(&text[caret..]);
        return Some(InlineTrigger {
            kind: InlineTriggerKind::Link,
            start: utf16::to_utf16(text, open) as u32,
            end: utf16::to_utf16(text, caret + close_bytes) as u32,
            query: query.to_string(),
        });
    }
    let word_start = before.char_indices().rev().find(|&(_, ch)| ch.is_whitespace()).map_or(0, |(i, ch)| i + ch.len_utf8());
    // A tag can also start inside the word: after Chinese punctuation or an opening bracket.
    let token_start = before[word_start..]
        .rmatch_indices(['#', '@'])
        .map(|(i, _)| word_start + i)
        .find(|&i| markup::can_start_tag(before[..i].chars().next_back()))
        .unwrap_or(word_start);
    let token = &before[token_start..];
    let trigger = token.chars().next()?;
    let kind = match trigger {
        '/' | '、' => InlineTriggerKind::Slash,
        '#' => InlineTriggerKind::Tag,
        '@' => InlineTriggerKind::Mention,
        _ => return None,
    };
    if matches!(kind, InlineTriggerKind::Tag | InlineTriggerKind::Mention) {
        let inside_link_url = markup::parse_markup(text).spans.iter().any(|sp| {
            matches!(sp.kind, markup::SpanKind::Link { .. })
                && sp.close.as_ref().is_some_and(|c| c.start <= token_start && token_start < c.end)
        });
        if inside_link_url {
            return None;
        }
    }
    Some(InlineTrigger { kind, start: utf16::to_utf16(text, token_start) as u32, end, query: token[trigger.len_utf8()..].to_string() })
}
