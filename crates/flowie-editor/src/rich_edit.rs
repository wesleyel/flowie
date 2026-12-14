//! Rich-text edit, copy, formatting, and split mapping over hidden inline markup.
//!
//! When inline syntax markers (`**`, `*`, `_`, `~~`, `==`, `{color}…{/}`, `` ` ``,
//! `[…](url)`, `\`) stay hidden during editing, raw byte selections and deletions
//! can straddle one side of a paired span or empty a span's visible content.
//! These GPUI-free helpers preserve underlying Markdown data and keep paired
//! markers balanced across edits, clipboard copy, format toggling, and line splits.

use std::ops::Range;

use flowie_core::markup::{self, Span, SpanKind, TextEdit};

/// Result of applying a text edit over hidden rich-text markup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RichTextEdit {
    /// Updated raw Markdown text with paired markers balanced and emptied spans cleaned up.
    pub text: String,
    /// Byte range inside `text` occupied by the newly inserted text (`end` is the new caret).
    pub inserted_range: Range<usize>,
}

/// How Return splits a rich-text bullet after removing any selected range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RichSplit {
    /// Split at the visual start of the bullet (insert an empty bullet before it, keeping text intact).
    AtStart { text: String },
    /// Split at the visual end of the bullet (insert an empty bullet after/under it, keeping text intact).
    AtEnd { text: String },
    /// Split inside the bullet into balanced `head` and `tail` strings, placing the caret at
    /// `tail_caret` on the new bullet.
    Middle { head: String, tail: String, tail_caret: usize },
}

fn has_potential_markup(s: &str) -> bool {
    s.bytes().any(|b| matches!(b, b'\\' | b'`' | b'[' | b'*' | b'_' | b'~' | b'=' | b'{'))
}

/// Whether `span`'s syntax markers are hidden in always-rich editing mode.
/// Empty spans (`****`, `{red}{/}`) stay visible, and math spans keep their dedicated formula editor.
pub fn is_folded_rich_span(span: &Span) -> bool {
    !span.is_empty() && !matches!(span.kind, SpanKind::Math { .. })
}

fn inner_range(span: &Span) -> Range<usize> {
    let close_start = span.close.as_ref().map_or(span.range.end, |c| c.start);
    span.open.end..close_start
}

fn snap_point_out_of_hidden(pos: usize, spans: &[&Span]) -> usize {
    for sp in spans {
        if matches!(sp.kind, SpanKind::Link { internal: true, .. }) && sp.range.start < pos && pos < sp.range.end {
            return if pos - sp.range.start <= sp.range.end - pos { sp.range.start } else { sp.range.end };
        }
        for m in sp.markers() {
            if m.start < pos && pos < m.end {
                return if pos - m.start <= m.end - pos { m.start } else { m.end };
            }
        }
    }
    pos
}

/// Replace `range` in `old` with `new`, keeping hidden inline markup balanced and removing
/// wrapper markers whose entire visible content was deleted.
pub fn apply_rich_edit(old: &str, range: Range<usize>, new: &str, code: bool) -> RichTextEdit {
    let mut s = old.floor_char_boundary(range.start.min(old.len()));
    let mut e = old.floor_char_boundary(range.end.min(old.len())).max(s);

    if code || !has_potential_markup(old) {
        let mut text = String::with_capacity(old.len() - (e - s) + new.len());
        text.push_str(&old[..s]);
        let ins_start = text.len();
        text.push_str(new);
        let ins_end = text.len();
        text.push_str(&old[e..]);
        return RichTextEdit { text, inserted_range: ins_start..ins_end };
    }

    let parsed = markup::parse_markup(old);
    let spans: Vec<&Span> = parsed.spans.iter().filter(|sp| is_folded_rich_span(sp)).collect();

    if s == e {
        let pos = snap_point_out_of_hidden(s, &spans);
        let mut text = String::with_capacity(old.len() + new.len());
        text.push_str(&old[..pos]);
        let ins_start = text.len();
        text.push_str(new);
        let ins_end = text.len();
        text.push_str(&old[pos..]);
        return RichTextEdit { text, inserted_range: ins_start..ins_end };
    }

    // Expand `s..e` to avoid slicing mid-marker or mid-internal-link, and clean up emptied spans.
    loop {
        let prev = (s, e);
        for sp in &spans {
            if matches!(sp.kind, SpanKind::Link { internal: true, .. }) {
                if sp.range.start < s && s < sp.range.end {
                    s = sp.range.start;
                }
                if sp.range.start < e && e < sp.range.end {
                    e = sp.range.end;
                }
            }
            for m in sp.markers() {
                if m.start < s && s < m.end {
                    s = m.start;
                }
                if m.start < e && e < m.end {
                    e = m.end;
                }
            }
        }
        for sp in &spans {
            if !(s < sp.range.end && sp.range.start < e) {
                continue;
            }
            if sp.kind == SpanKind::Escape {
                let esc_char = sp.open.end..sp.range.end;
                if s < esc_char.end && esc_char.start < e {
                    s = s.min(sp.range.start);
                    e = e.max(sp.range.end);
                } else {
                    s = s.min(sp.range.start);
                }
                continue;
            }
            let inner = inner_range(sp);
            let left_survives = inner.start < s && s < sp.range.end;
            let right_survives = e < inner.end && sp.range.start < e;
            match (left_survives, right_survives) {
                (false, false) => {
                    if new.is_empty() || s < inner.start || e > inner.end {
                        s = s.min(sp.range.start);
                        e = e.max(sp.range.end);
                    }
                }
                (true, false) => {
                    e = e.max(sp.range.end);
                }
                (false, true) => {
                    s = s.min(sp.range.start);
                }
                (true, true) => {}
            }
        }
        if (s, e) == prev {
            break;
        }
    }

    let mut closes: Vec<Range<usize>> = Vec::new();
    let mut opens: Vec<Range<usize>> = Vec::new();
    for sp in &spans {
        if !(s < sp.range.end && sp.range.start < e) {
            continue;
        }
        let inner = inner_range(sp);
        let left_survives = inner.start < s && s < sp.range.end;
        let right_survives = e < inner.end && sp.range.start < e;
        if sp.kind != SpanKind::Escape && left_survives && !right_survives {
            if let Some(close) = &sp.close {
                closes.push(close.clone());
            }
        }
        if !left_survives && right_survives {
            opens.push(sp.open.clone());
        }
    }
    closes.sort_unstable_by_key(|r| r.start);
    closes.dedup();
    opens.sort_unstable_by_key(|r| r.start);
    opens.dedup();

    let extra: usize = closes.iter().chain(&opens).map(Range::len).sum();
    let mut text = String::with_capacity(old.len() - (e - s) + new.len() + extra);
    text.push_str(&old[..s]);
    for c in closes {
        text.push_str(&old[c]);
    }
    let ins_start = text.len();
    text.push_str(new);
    let ins_end = text.len();
    for o in opens {
        text.push_str(&old[o]);
    }
    text.push_str(&old[e..]);
    RichTextEdit { text, inserted_range: ins_start..ins_end }
}

/// Extract a self-contained, balanced Markdown substring for `range` in `raw` (for Copy / Kill).
pub fn copy_rich_range(raw: &str, range: Range<usize>, code: bool) -> String {
    let s = raw.floor_char_boundary(range.start.min(raw.len()));
    let e = raw.floor_char_boundary(range.end.min(raw.len())).max(s);
    if s >= e {
        return String::new();
    }
    if code || (s == 0 && e == raw.len()) || !has_potential_markup(raw) {
        return raw[s..e].to_string();
    }
    let head_trimmed = if e < raw.len() { apply_rich_edit(raw, e..raw.len(), "", false).text } else { raw.to_string() };
    if s == 0 {
        return head_trimmed;
    }
    let s_clamped = head_trimmed.floor_char_boundary(s.min(head_trimmed.len()));
    if s_clamped == 0 {
        return head_trimmed;
    }
    apply_rich_edit(&head_trimmed, 0..s_clamped, "", false).text
}

/// Normalize a selection before applying `recolor` so half-selected style delimiters do not
/// interleave with `{color}…{/}` markers.
pub fn normalize_color_range(raw: &str, sel: Range<usize>) -> Range<usize> {
    let mut s = raw.floor_char_boundary(sel.start.min(raw.len()));
    let mut e = raw.floor_char_boundary(sel.end.min(raw.len())).max(s);
    if s >= e || !has_potential_markup(raw) {
        return s..e;
    }
    let parsed = markup::parse_markup(raw);
    for sp in parsed.spans.iter().filter(|sp| is_folded_rich_span(sp) && sp.kind != SpanKind::Escape) {
        let inner = inner_range(sp);
        if s <= inner.start && inner.end <= e {
            s = s.min(sp.range.start);
            e = e.max(sp.range.end);
        } else {
            if sp.open.start <= s && s < sp.open.end && e <= inner.end {
                s = sp.open.end;
            }
            if let Some(close) = &sp.close {
                if inner.start <= s && close.start < e && e <= close.end {
                    e = close.start;
                }
            }
        }
    }
    s..e.max(s)
}

fn span_matches_delims(raw: &str, sp: &Span, open: &str, close: &str) -> bool {
    let open_matches = if open == "*" && close == "*" { matches!(&raw[sp.open.clone()], "*" | "_") } else { &raw[sp.open.clone()] == open };
    let close_matches = match &sp.close {
        Some(c) if open == "*" && close == "*" => matches!(&raw[c.clone()], "*" | "_"),
        Some(c) => &raw[c.clone()] == close,
        None => false,
    };
    open_matches && close_matches
}

/// Toggle `open`/`close` inline formatting over `sel` when markers are hidden:
/// - Shrinks `sel` inwards past outer hidden markers matching `(open, close)` and expands across
///   fully covered inner spans so drag-selections (`**bold`, `**bold**`, `bold**`) unwrap cleanly.
/// - With an empty selection right against an active `open`/`close` marker boundary, steps the
///   caret across that hidden delimiter (or removes an empty `open+close` pair) so the user can
///   exit inline formatting from the keyboard.
pub fn rich_toggle_wrap(raw: &str, sel: Range<usize>, open: &str, close: &str) -> TextEdit {
    let mut s = raw.floor_char_boundary(sel.start.min(raw.len()));
    let mut e = raw.floor_char_boundary(sel.end.min(raw.len())).max(s);
    let is_math = matches!((open, close), ("$", "$") | ("$$", "$$"));
    if is_math || !has_potential_markup(raw) {
        return markup::toggle_wrap(raw, s..e, open, close);
    }

    let parsed = markup::parse_markup(raw);
    if s == e {
        // Cancel an empty `****` / `====` pair when toggled again from inside its midpoint.
        if !open.is_empty() && s >= open.len() && raw[..s].ends_with(open) && raw[s..].starts_with(close) {
            for sp in &parsed.spans {
                if sp.is_empty() && sp.open == (s - open.len()..s) && sp.close.as_ref() == Some(&(s..s + close.len())) {
                    let start = sp.range.start;
                    return TextEdit { range: sp.range.clone(), insert: String::new(), sel: start..start };
                }
            }
        }
        // Step out of an active folded span matching `(open, close)` when at its inner boundary,
        // or step back into an adjacent matching span when at its outer boundary (instead of
        // inserting a redundant empty `****` right beside `**bold**`).
        for sp in parsed.spans.iter().filter(|sp| is_folded_rich_span(sp)) {
            if !span_matches_delims(raw, sp, open, close) {
                continue;
            }
            if let Some(c) = &sp.close {
                if s == c.start {
                    return TextEdit { range: c.end..c.end, insert: String::new(), sel: c.end..c.end };
                }
            }
            if s == sp.open.end {
                return TextEdit { range: sp.open.start..sp.open.start, insert: String::new(), sel: sp.open.start..sp.open.start };
            }
        }
        for sp in parsed.spans.iter().filter(|sp| is_folded_rich_span(sp)) {
            if !span_matches_delims(raw, sp, open, close) {
                continue;
            }
            if let Some(c) = &sp.close {
                if s == c.end {
                    return TextEdit { range: c.start..c.start, insert: String::new(), sel: c.start..c.start };
                }
            }
            if s == sp.open.start {
                return TextEdit { range: sp.open.end..sp.open.end, insert: String::new(), sel: sp.open.end..sp.open.end };
            }
        }
        return markup::toggle_wrap(raw, s..e, open, close);
    }

    // Non-empty selection: normalize boundary markers so drag selections unwrap/wrap cleanly.
    loop {
        let prev = (s, e);
        for sp in parsed.spans.iter().filter(|sp| is_folded_rich_span(sp)) {
            if sp.kind == SpanKind::Escape {
                let esc = sp.open.end..sp.range.end;
                if s <= esc.start && esc.end <= e {
                    s = s.min(sp.range.start);
                }
                continue;
            }
            let inner = inner_range(sp);
            let same_delim = span_matches_delims(raw, sp, open, close);
            if same_delim {
                if sp.open.start <= s && s < sp.open.end && sp.open.end < e {
                    s = sp.open.end;
                }
                if let Some(c) = &sp.close {
                    if s < c.start && c.start < e && e <= c.end {
                        e = c.start;
                    }
                }
            } else if s <= inner.start && inner.end <= e {
                s = s.min(sp.range.start);
                e = e.max(sp.range.end);
            } else {
                // Half-selected non-matching marker with zero content on the outside: trim inwards.
                if sp.open.start <= s && s < sp.open.end && e <= inner.end && sp.open.end < e {
                    s = sp.open.end;
                }
                if let Some(c) = &sp.close {
                    if inner.start <= s && c.start < e && e <= c.end && s < c.start {
                        e = c.start;
                    }
                }
            }
        }
        if (s, e) == prev {
            break;
        }
    }

    // If `s..e` now exactly matches the inner range of a `(open, close)` span (including `_…_` for `*`),
    // unwrap that span directly.
    for sp in parsed.spans.iter().filter(|sp| is_folded_rich_span(sp)) {
        if span_matches_delims(raw, sp, open, close) && inner_range(sp) == (s..e) {
            let inner = &raw[s..e];
            let start = sp.range.start;
            return TextEdit { range: sp.range.clone(), insert: inner.to_string(), sel: start..start + inner.len() };
        }
    }

    // If `s..e` crosses one side of an unrelated span, produce balanced markup via `copy_rich_range`.
    let balanced_label = copy_rich_range(raw, s..e, false);
    if balanced_label != raw[s..e] {
        let wrapped = format!("{open}{balanced_label}{close}");
        let edited = apply_rich_edit(raw, s..e, &wrapped, false);
        let sel_start = edited.inserted_range.start + open.len();
        let sel_end = sel_start + balanced_label.len();
        return TextEdit { range: 0..raw.len(), insert: edited.text, sel: sel_start..sel_end };
    }

    markup::toggle_wrap(raw, s..e, open, close)
}

/// Insert a `[label](https://)` Markdown link around `sel`, balancing any hidden style markers
/// inside `sel` so `[**bold**](https://)` never leaves orphaned asterisks outside the link.
pub fn rich_insert_link(raw: &str, sel: Range<usize>) -> TextEdit {
    let s = raw.floor_char_boundary(sel.start.min(raw.len()));
    let e = raw.floor_char_boundary(sel.end.min(raw.len())).max(s);
    if s == e || !has_potential_markup(raw) {
        return markup::insert_link(raw, s..e);
    }
    let raw_label = copy_rich_range(raw, s..e, false);
    let clean_label = raw_label.replace(['[', ']'], "");
    let label = if clean_label.is_empty() { "link" } else { clean_label.as_str() };
    let link = format!("[{label}](https://)");
    let edited = apply_rich_edit(raw, s..e, &link, false);
    let url_start = edited.inserted_range.start + 1 + label.len() + 2;
    TextEdit { range: 0..raw.len(), insert: edited.text, sel: url_start..url_start + "https://".len() }
}

/// Prepare a Return split on a rich-text row: deletes any non-empty `sel` cleanly, recognizes
/// visual start/end boundaries when surrounded only by hidden markers, and closes/reopens
/// active `SpanKind::Style` spans when splitting mid-span.
pub fn prepare_rich_split(raw: &str, sel: Range<usize>) -> RichSplit {
    let s = raw.floor_char_boundary(sel.start.min(raw.len()));
    let e = raw.floor_char_boundary(sel.end.min(raw.len())).max(s);
    let (clean, at) = if s < e {
        let edited = apply_rich_edit(raw, s..e, "", false);
        (edited.text, edited.inserted_range.start)
    } else {
        (raw.to_string(), s)
    };
    if clean.is_empty() {
        return RichSplit::AtStart { text: clean };
    }
    if !has_potential_markup(&clean) {
        if at == 0 {
            return RichSplit::AtStart { text: clean };
        }
        if at >= clean.len() {
            return RichSplit::AtEnd { text: clean };
        }
        return RichSplit::Middle { head: clean[..at].to_string(), tail: clean[at..].to_string(), tail_caret: 0 };
    }

    let parsed = markup::parse_markup(&clean);
    let folded_spans: Vec<&Span> = parsed.spans.iter().filter(|sp| is_folded_rich_span(sp)).collect();
    let at = snap_point_out_of_hidden(at, &folded_spans);

    // Collect all hidden syntax marker byte ranges to test whether any visible bytes exist before/after `at`.
    let mut hidden: Vec<Range<usize>> = folded_spans.iter().flat_map(|sp| sp.markers()).collect();
    hidden.sort_unstable_by_key(|r| r.start);
    let all_hidden_in = |mut from: usize, to: usize| -> bool {
        for m in &hidden {
            if m.end <= from {
                continue;
            }
            if m.start > from {
                return false;
            }
            from = from.max(m.end);
            if from >= to {
                return true;
            }
        }
        from >= to
    };

    if all_hidden_in(0, at) {
        return RichSplit::AtStart { text: clean };
    }
    if all_hidden_in(at, clean.len()) {
        return RichSplit::AtEnd { text: clean };
    }

    let head = copy_rich_range(&clean, 0..at, false);
    let tail = copy_rich_range(&clean, at..clean.len(), false);
    RichSplit::Middle { head, tail, tail_caret: 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_inside_and_across_hidden_spans_keeps_markup_balanced_and_cleans_empties() {
        // Deleting the last char of a formatted span drops its empty wrapper markers.
        for (raw, del) in [
            ("see **a** end", 6..7),
            ("see *a* end", 5..6),
            ("see _a_ end", 5..6),
            ("see ~~a~~ end", 6..7),
            ("see ==a== end", 6..7),
            ("see {red}a{/} end", 9..10),
            ("see `a` end", 5..6),
            ("see [a](https://example.com) end", 5..6),
            ("see ***a*** end", 7..8),
        ] {
            let out = apply_rich_edit(raw, del, "", false);
            assert_eq!(out.text, "see  end", "failed for {raw:?}");
            assert_eq!(out.inserted_range, 4..4, "caret for {raw:?}");
        }

        // Replacing (non-empty `new`) the inner content of a double-clicked word preserves its formatting.
        let replaced = apply_rich_edit("see **bold** end", 6..10, "new", false);
        assert_eq!(replaced.text, "see **new** end");
        assert_eq!(replaced.inserted_range, 6..9);

        // Partial cross-span deletion preserves closing markers on the left and opening markers on the right.
        let cross = apply_rich_edit("see **bold** and *italic* end", 8..20, "", false);
        assert_eq!(cross.text, "see **bo***alic* end");
        assert_eq!(markup::plain_text(&cross.text), "see boalic end");

        // Typing/IME replacement over a cross-span selection places `inserted_range` strictly around `new`.
        let cross_ins = apply_rich_edit("see **bold** and *italic* end", 8..20, "zhong", false);
        assert_eq!(cross_ins.text, "see **bo**zhong*alic* end");
        assert_eq!(&cross_ins.text[cross_ins.inserted_range.clone()], "zhong");

        // Nested color + bold partial deletions preserve inner-to-outer closing / outer-to-inner opening order.
        let nested = "a **{red}hello{/} world** b";
        let cut_right = apply_rich_edit(nested, 12..27, "", false);
        assert_eq!(cut_right.text, "a **{red}hel{/}**");
        let cut_left = apply_rich_edit(nested, 0..12, "", false);
        assert_eq!(cut_left.text, "**{red}lo{/} world** b");
        let cut_all_red = apply_rich_edit(nested, 0..14, "", false);
        assert_eq!(cut_all_red.text, "** world** b");

        // Escaped literal deletion removes the hidden backslash together with the escaped character.
        let esc = apply_rich_edit("price \\$5 ok", 7..8, "", false);
        assert_eq!(esc.text, "price 5 ok");
        assert_eq!(esc.inserted_range, 6..6);
    }

    #[test]
    fn copy_rich_range_preserves_formatting_without_leaking_unmatched_markers() {
        let raw = "see **bold** and *italic* [Docs](https://example.com) \\$5 end";
        // Copying inside or across hidden markers produces valid balanced Markdown.
        assert_eq!(copy_rich_range(raw, 6..10, false), "**bold**");
        assert_eq!(copy_rich_range(raw, 4..10, false), "**bold**");
        assert_eq!(copy_rich_range(raw, 6..12, false), "**bold**");
        assert_eq!(copy_rich_range(raw, 6..8, false), "**bo**");
        assert_eq!(copy_rich_range(raw, 8..20, false), "**ld** and *it*");

        // External link label selection keeps the URL; selecting trailing plain text after `Docs` strips the URL.
        let docs_label = raw.find("Docs").unwrap();
        assert_eq!(copy_rich_range(raw, docs_label..docs_label + 4, false), "[Docs](https://example.com)");
        assert_eq!(copy_rich_range(raw, docs_label..docs_label + 2, false), "[Do](https://example.com)");
        let after_docs_label = docs_label + 4;
        assert_eq!(copy_rich_range(raw, after_docs_label..raw.len(), false), " \\$5 end");

        // Escaped character preserves its backslash even when selection started after `\`.
        let dollar = raw.find("$5").unwrap();
        assert_eq!(copy_rich_range(raw, dollar..dollar + 2, false), "\\$5");
    }

    #[test]
    fn rich_toggle_wrap_and_split_handle_hidden_marker_edges_and_nested_styles() {
        let raw = "see **bold** end";
        for sel in [6..10, 4..10, 6..12, 4..12] {
            let edit = rich_toggle_wrap(raw, sel, "**", "**");
            assert_eq!(edit.apply(raw), "see bold end");
            assert_eq!(edit.sel, 4..8);
        }

        // Exiting bold at the inner closing edge moves caret outside `**` without inserting `****`,
        // and toggling again at the outer edge re-enters the span cleanly.
        let exit = rich_toggle_wrap(raw, 10..10, "**", "**");
        assert_eq!(exit.apply(raw), raw);
        assert_eq!(exit.sel, 12..12);
        let reenter = rich_toggle_wrap(raw, 12..12, "**", "**");
        assert_eq!(reenter.apply(raw), raw);
        assert_eq!(reenter.sel, 10..10);
        let enter_start = rich_toggle_wrap("**bold**", 0..0, "**", "**");
        assert_eq!(enter_start.apply("**bold**"), "**bold**");
        assert_eq!(enter_start.sel, 2..2);

        // Cancelling empty `****` from its midpoint removes `****`.
        let cancel = rich_toggle_wrap("see **** end", 6..6, "**", "**");
        assert_eq!(cancel.apply("see **** end"), "see  end");
        assert_eq!(cancel.sel, 4..4);

        // Splitting at visual edges vs mid-style keeps both resulting bullets valid Markdown.
        assert_eq!(prepare_rich_split("**bold**", 2..2), RichSplit::AtStart { text: "**bold**".into() });
        assert_eq!(prepare_rich_split("**bold**", 6..6), RichSplit::AtEnd { text: "**bold**".into() });
        assert_eq!(
            prepare_rich_split("see **{red}bold world{/}** end", 15..15),
            RichSplit::Middle { head: "see **{red}bold{/}**".into(), tail: "**{red} world{/}** end".into(), tail_caret: 0 }
        );
    }
}
