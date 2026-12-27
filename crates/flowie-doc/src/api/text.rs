//! A bullet's text outside the desktop's editor: its markup runs, to show it formatted, and the
//! format commands, both in UTF-16 offsets.

use flowie_core::{markup, NodeId};
use flowie_editor::rich_edit;

use super::{FormattedText, InlineTrigger, InlineTriggerKind, MarkupRun, RunKind, TextFormat};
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
    let text = edit.apply(text);
    let start = utf16::to_utf16(&text, edit.sel.start) as u32;
    let end = utf16::to_utf16(&text, edit.sel.end) as u32;
    FormattedText { text, start, end }
}

/// Replace `start..end` (UTF-16) of `text` with `new` while its markers are hidden, as the desktop
/// does: a marker goes only with what it formats, and formatting cut in half is closed. The range
/// returned is where `new` is. `code`: a code block, whose text is as stored.
pub fn replace_text(text: &str, start: u32, end: u32, new: &str, code: bool) -> FormattedText {
    let (a, b) = (utf16::from_utf16(text, start as usize), utf16::from_utf16(text, end as usize));
    let edit = rich_edit::apply_rich_edit(text, a.min(b)..a.max(b), new, code);
    let start = utf16::to_utf16(&edit.text, edit.inserted_range.start) as u32;
    let end = utf16::to_utf16(&edit.text, edit.inserted_range.end) as u32;
    FormattedText { text: edit.text, start, end }
}

/// What copying `start..end` (UTF-16) of `text` gives while its markers are hidden: that text with
/// its formatting whole.
pub fn copy_text(text: &str, start: u32, end: u32, code: bool) -> String {
    let (a, b) = (utf16::from_utf16(text, start as usize), utf16::from_utf16(text, end as usize));
    rich_edit::copy_rich_range(text, a.min(b)..a.max(b), code)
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
    let token_start = before.char_indices().rev().find(|&(_, ch)| ch.is_whitespace()).map_or(0, |(i, ch)| i + ch.len_utf8());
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
