//! Single-pass inline formatting state inspection for a non-empty text selection.
//!
//! Computes active and enabled states for the floating selection formatting bar
//! (`bold`, `italic`, `strikethrough`, `highlight`, `code`, `link`) from one
//! [`flowie_core::markup::parse_markup`] pass without simulating edits.

use std::ops::Range;

use flowie_core::markup::{self, Kind, Markup, Span, SpanKind};

use crate::rich_edit::is_folded_rich_span;

/// Active and enabled state of a single inline formatting action over the current selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FormatSlotState {
    pub active: bool,
    pub enabled: bool,
}

impl FormatSlotState {
    pub const fn new(active: bool, enabled: bool) -> Self {
        Self { active, enabled }
    }
}

/// Complete inline formatting state for a non-empty editor selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectionFormatState {
    pub bold: FormatSlotState,
    pub italic: FormatSlotState,
    pub strikethrough: FormatSlotState,
    pub highlight: FormatSlotState,
    pub code: FormatSlotState,
    pub link: FormatSlotState,
}

fn inner_range(span: &Span) -> Range<usize> {
    let close_start = span.close.as_ref().map_or(span.range.end, |c| c.start);
    span.open.end..close_start.max(span.open.end)
}

fn is_atomic_non_nesting_span(span: &Span) -> bool {
    matches!(span.kind, SpanKind::Code | SpanKind::Math { .. } | SpanKind::Link { .. })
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

/// Closed formulas have already been classified by the markup parser. For an
/// unmatched dollar, keep ordinary prices as prose without mistaking "$2^n"
/// or "$2 + x" for an amount.
fn starts_unclosed_formula(after: &str) -> bool {
    let Some(first) = after.chars().next() else { return false };
    if !first.is_ascii_digit() {
        return !first.is_whitespace() && first != '$';
    }
    let suffix = after.trim_start_matches(|ch: char| ch.is_ascii_digit() || matches!(ch, ',' | '.'));
    let operand = suffix.trim_start().chars().next();
    operand.is_some_and(|ch| "+-*/^_=<>\\({".contains(ch)) || suffix.starts_with(|ch: char| ch.is_ascii_alphabetic())
}

fn inside_math_with_parsed(raw: &str, sel: &Range<usize>, parsed: &Markup) -> bool {
    if !raw.contains('$') {
        return false;
    }
    for span in &parsed.spans {
        if matches!(span.kind, SpanKind::Math { .. }) && span.range.start <= sel.start && sel.end <= span.range.end {
            return true;
        }
    }
    let limit = raw.floor_char_boundary(sel.start.min(raw.len()));
    let mut i = 0;
    let mut open_display = false;
    let mut open_inline = false;
    // Non-overlapping opaque tokens are emitted in source order. Skip escaped
    // dollars, links and code in one pass instead of rescanning spans per glyph.
    let mut opaque = parsed
        .spans
        .iter()
        .filter(|sp| matches!(sp.kind, SpanKind::Math { .. } | SpanKind::Code | SpanKind::Escape | SpanKind::Link { .. }))
        .peekable();
    while i < limit {
        if let Some(sp) = opaque.next_if(|sp| sp.range.start == i) {
            if !matches!(sp.kind, SpanKind::Escape) {
                open_inline = false;
            }
            i = sp.range.end;
            continue;
        }
        // The first selected character can be the one immediately after '$'.
        // Only the scan stops at the selection; lookahead must see the full text.
        let rest = &raw[i..];
        if rest.starts_with("$$") {
            open_display = !open_display;
            open_inline = false;
            i += 2;
            continue;
        }
        let c = rest.chars().next().unwrap();
        if !open_display {
            if c == '`' {
                return false;
            }
            if c == '$' {
                open_inline = !open_inline && starts_unclosed_formula(&rest[1..]);
            } else if c == '\n' {
                open_inline = false;
            }
        }
        i += c.len_utf8();
    }
    open_display || open_inline
}

fn normalize_bounds_for_wrap(raw: &str, folded_spans: &[&Span], mut s: usize, mut e: usize, open: &str, close: &str) -> (usize, usize) {
    loop {
        let prev = (s, e);
        for sp in folded_spans {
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
    (s, e)
}

fn style_enabled(raw: &str, parsed: &Markup, folded_spans: &[&Span], s: usize, e: usize, open: &str, close: &str) -> bool {
    let (ns, ne) = normalize_bounds_for_wrap(raw, folded_spans, s, e, open, close);
    if ns >= ne {
        return false;
    }
    parsed
        .spans
        .iter()
        .filter(|sp| ns < sp.range.end && sp.range.start < ne && is_atomic_non_nesting_span(sp))
        .all(|sp| ns <= sp.range.start && sp.range.end <= ne)
}

fn code_enabled(raw: &str, parsed: &Markup, folded_spans: &[&Span], s: usize, e: usize) -> bool {
    let (ns, ne) = normalize_bounds_for_wrap(raw, folded_spans, s, e, "`", "`");
    if ns >= ne {
        return false;
    }
    if parsed.spans.iter().any(|sp| sp.kind == SpanKind::Code && span_matches_delims(raw, sp, "`", "`") && inner_range(sp) == (ns..ne)) {
        return true;
    }
    if parsed.spans.iter().any(|sp| ns < sp.range.end && sp.range.start < ne && is_atomic_non_nesting_span(sp)) {
        return false;
    }
    let mut has_plain = false;
    for run in &parsed.runs {
        if run.kind == Kind::Marker || run.range.end <= ns || ne <= run.range.start {
            continue;
        }
        let slice = &raw[run.range.start.max(ns)..run.range.end.min(ne)];
        if !slice.is_empty() {
            has_plain = true;
            if slice.contains('`') {
                return false;
            }
        }
    }
    has_plain
}

/// Inspect active and enabled inline formatting states for `sel` in `raw`.
///
/// Returns `None` when `sel` is empty, lies inside a LaTeX math formula (`$...$` / `$$...$$`
/// or an unclosed `$` delimiter), or covers zero visible non-marker characters.
pub fn inspect_selection_formats(raw: &str, sel: Range<usize>) -> Option<SelectionFormatState> {
    let (a, b) = if sel.start <= sel.end { (sel.start, sel.end) } else { (sel.end, sel.start) };
    let s = raw.floor_char_boundary(a.min(raw.len()));
    let e = raw.floor_char_boundary(b.min(raw.len())).max(s);
    if s >= e {
        return None;
    }

    let parsed = markup::parse_markup(raw);
    if inside_math_with_parsed(raw, &(s..e), &parsed) {
        return None;
    }

    let mut has_visible = false;
    let mut all_bold = true;
    let mut all_italic = true;
    let mut all_strike = true;
    let mut all_highlight = true;
    let mut all_code = true;
    let mut all_markdown_link = true;
    let mut label_contains_brackets = false;

    for run in &parsed.runs {
        if run.kind == Kind::Marker || run.range.end <= s || e <= run.range.start {
            continue;
        }
        has_visible = true;
        label_contains_brackets |= raw[run.range.start.max(s)..run.range.end.min(e)].contains(['[', ']']);
        all_bold &= run.bold;
        all_italic &= run.italic;
        all_strike &= run.strike;
        all_highlight &= run.highlight;
        all_code &= run.kind == Kind::Code;
        let in_link_span = matches!(run.kind, Kind::Link { .. })
            && parsed
                .spans
                .iter()
                .any(|sp| matches!(sp.kind, SpanKind::Link { .. }) && sp.range.start <= run.range.start && run.range.end <= sp.range.end);
        all_markdown_link &= in_link_span;
    }

    if !has_visible {
        return None;
    }

    let folded_spans: Vec<&Span> = parsed.spans.iter().filter(|sp| is_folded_rich_span(sp)).collect();

    let bold_ok = style_enabled(raw, &parsed, &folded_spans, s, e, "**", "**");
    let italic_ok = style_enabled(raw, &parsed, &folded_spans, s, e, "*", "*");
    let strike_ok = style_enabled(raw, &parsed, &folded_spans, s, e, "~~", "~~");
    let highlight_ok = style_enabled(raw, &parsed, &folded_spans, s, e, "==", "==");
    let code_ok = code_enabled(raw, &parsed, &folded_spans, s, e);
    let link_ok =
        !label_contains_brackets && !parsed.spans.iter().any(|sp| s < sp.range.end && sp.range.start < e && is_atomic_non_nesting_span(sp));

    Some(SelectionFormatState {
        bold: FormatSlotState::new(all_bold, bold_ok),
        italic: FormatSlotState::new(all_italic, italic_ok),
        strikethrough: FormatSlotState::new(all_strike, strike_ok),
        highlight: FormatSlotState::new(all_highlight, highlight_ok),
        code: FormatSlotState::new(all_code, code_ok),
        link: FormatSlotState::new(all_markdown_link, link_ok),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suppresses_empty_math_and_marker_only_selections() {
        assert_eq!(inspect_selection_formats("hello", 2..2), None);
        assert_eq!(inspect_selection_formats("calc $x^2 + 1$ done", 6..13), None);
        assert_eq!(inspect_selection_formats("calc $x^2 + 1$ done", 5..14), None);
        assert_eq!(inspect_selection_formats("calc $$x^2 + 1$$ done", 7..14), None);
        assert_eq!(inspect_selection_formats("calc $x^2 + 1", 6..9), None);
        assert_eq!(inspect_selection_formats("see **bold** end", 4..6), None);
    }

    #[test]
    fn distinguishes_unclosed_math_from_prices_and_escaped_dollars() {
        for (raw, needle) in [("calc $x^2 + 1", "x^2"), ("calc $2 + x", "2"), ("calc $$中文", "中文"), ("$2^x", "x")] {
            let start = raw.find(needle).unwrap();
            assert_eq!(inspect_selection_formats(raw, start..start + needle.len()), None, "{raw}");
        }
        for (raw, needle) in [
            ("$5 and $6", "and"),
            ("$5 and $6", "6"),
            ("只要$1,234.50元即可", "即可"),
            (r"literal \$x", "x"),
            ("calc $x\nplain", "plain"),
            ("[Docs](https://host/$path) now", "now"),
        ] {
            let start = raw.find(needle).unwrap();
            assert!(inspect_selection_formats(raw, start..start + needle.len()).is_some(), "{raw}");
        }
    }

    #[test]
    fn inspects_active_styles_across_folded_boundaries_and_reversed_ranges() {
        let raw = "see **bold** end";
        for sel in [6..10, 4..12, 4..10, 6..12, Range { start: 10, end: 6 }] {
            let st = inspect_selection_formats(raw, sel.clone()).expect("bold state");
            assert_eq!(st.bold, FormatSlotState::new(true, true), "sel {sel:?}");
            assert_eq!(st.italic, FormatSlotState::new(false, true), "sel {sel:?}");
            assert_eq!(st.link, FormatSlotState::new(false, true), "sel {sel:?}");
        }

        let mixed = inspect_selection_formats("see **bold** and *italic*", 0..25).expect("mixed");
        assert_eq!(mixed.bold, FormatSlotState::new(false, true));
        assert_eq!(mixed.italic, FormatSlotState::new(false, true));

        let nested = inspect_selection_formats("{red}**_~~==all==~~_**{/}", 12..15).expect("nested");
        assert_eq!(nested.bold, FormatSlotState::new(true, true));
        assert_eq!(nested.italic, FormatSlotState::new(true, true));
        assert_eq!(nested.strikethrough, FormatSlotState::new(true, true));
        assert_eq!(nested.highlight, FormatSlotState::new(true, true));
        assert_eq!(nested.code, FormatSlotState::new(false, true));
        assert_eq!(nested.link, FormatSlotState::new(false, true));
    }

    #[test]
    fn link_slot_matches_the_editors_literal_bracket_guard() {
        for raw in ["见 [示例] 文", "见 **[示例]** 文", r"见 \[示例\] 文", "见 示例] 文"] {
            let formats = inspect_selection_formats(raw, 0..raw.len()).expect("visible label");
            assert!(!formats.link.enabled, "{raw}");
            assert!(formats.bold.enabled);
        }
    }

    #[test]
    fn disables_partial_link_and_code_slices_while_allowing_whole_link_styles() {
        let link_raw = "see [Docs](https://a.com) end";
        // Partial link slice (`"oc"` 6..8 or `"see [Do"` 0..7): all actions disabled, no link nesting.
        for sel in [6..8, 0..7, Range { start: 7, end: 0 }] {
            let st = inspect_selection_formats(link_raw, sel.clone()).expect("partial link");
            assert!(!st.bold.enabled && !st.italic.enabled && !st.strikethrough.enabled && !st.highlight.enabled, "sel {sel:?}");
            assert!(!st.code.enabled && !st.link.enabled, "sel {sel:?}");
        }
        assert!(inspect_selection_formats(link_raw, 6..8).unwrap().link.active);
        assert!(!inspect_selection_formats(link_raw, 0..7).unwrap().link.active);

        // Complete link (`5..9` or `4..25`): style toggles enabled, code and nested link disabled.
        for sel in [5..9, 4..25] {
            let st = inspect_selection_formats(link_raw, sel.clone()).expect("full link");
            assert_eq!(st.bold, FormatSlotState::new(false, true), "sel {sel:?}");
            assert_eq!(st.italic, FormatSlotState::new(false, true), "sel {sel:?}");
            assert_eq!(st.strikethrough, FormatSlotState::new(false, true), "sel {sel:?}");
            assert_eq!(st.highlight, FormatSlotState::new(false, true), "sel {sel:?}");
            assert_eq!(st.code, FormatSlotState::new(false, false), "sel {sel:?}");
            assert_eq!(st.link, FormatSlotState::new(true, false), "sel {sel:?}");
        }

        // Already-bolded complete link (`"see **[Docs](https://a.com)** end"`): bold active & enabled, link active & disabled.
        let bold_link = "see **[Docs](https://a.com)** end";
        for sel in [7..11, 6..27] {
            let st = inspect_selection_formats(bold_link, sel).expect("bold link");
            assert_eq!(st.bold, FormatSlotState::new(true, true));
            assert_eq!(st.link, FormatSlotState::new(true, false));
        }

        // Partial inline code (`"od"` 6..8 or `"see `co"` 0..7): all actions disabled.
        let code_raw = "see `code` end";
        for sel in [6..8, 0..7] {
            let st = inspect_selection_formats(code_raw, sel.clone()).expect("partial code");
            assert!(!st.bold.enabled && !st.italic.enabled && !st.strikethrough.enabled && !st.highlight.enabled, "sel {sel:?}");
            assert!(!st.code.enabled && !st.link.enabled, "sel {sel:?}");
        }
        // Complete inline code (`5..9` or `4..10`): code active & unwrap-enabled; outer styles enabled; link disabled.
        for sel in [5..9, 4..10] {
            let st = inspect_selection_formats(code_raw, sel).expect("full code");
            assert_eq!(st.code, FormatSlotState::new(true, true));
            assert_eq!(st.bold, FormatSlotState::new(false, true));
            assert_eq!(st.link, FormatSlotState::new(false, false));
        }

        // Escaped literal backtick cannot be wrapped in single-backtick inline code.
        let escaped_bt = r"has \` tick";
        let st = inspect_selection_formats(escaped_bt, 0..escaped_bt.len()).expect("escaped backtick");
        assert!(!st.code.enabled);
        assert!(st.bold.enabled);
    }
}
