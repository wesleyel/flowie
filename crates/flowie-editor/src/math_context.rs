//! Classify unfinished formulas consistently for multiline edits and the format bar.

use flowie_core::markup::{Kind, Markup, SpanKind};

/// Closed formulas have already been classified by the markup parser. For an
/// unmatched dollar, keep ordinary prices as prose without mistaking "$2^n"
/// or "$2 + x" for an amount.
fn starts_unclosed_formula(after: &str) -> bool {
    // A lone opener at the end still accepts a formula pasted immediately after it.
    let Some(first) = after.chars().next() else { return true };
    if !first.is_ascii_digit() {
        return !first.is_whitespace() && first != '$';
    }
    let suffix = after.trim_start_matches(|ch: char| ch.is_ascii_digit() || matches!(ch, ',' | '.'));
    let operand = suffix.trim_start_matches(|ch: char| ch.is_whitespace() && !matches!(ch, '\r' | '\n')).chars().next();
    operand.is_some_and(|ch| "+-*/^_=<>\\({".contains(ch)) || suffix.starts_with(|ch: char| ch.is_ascii_alphabetic())
}

/// Closed math is handled by each caller: typing targets the source, whereas
/// the format bar also excludes selections that include the delimiters.
pub(super) fn inside_unclosed_math(raw: &str, start: usize, parsed: &Markup) -> bool {
    let mut open_display = false;
    let mut open_inline = false;
    // Opaque spans do not nest. Each starts on a run boundary, but an escape
    // ends one glyph into the next text run. Keep its literal glyph out of the scan.
    let mut opaque = parsed.spans.iter().filter(|sp| sp.kind != SpanKind::Style).peekable();
    let mut skip_to = 0;
    for run in &parsed.runs {
        let mut i = run.range.start.max(skip_to);
        if i >= start {
            break;
        }
        if i >= run.range.end {
            continue;
        }
        if let Some(span) = opaque.next_if(|sp| sp.range.start == i) {
            skip_to = span.range.end;
            if span.kind != SpanKind::Escape {
                open_inline = false;
            }
            continue;
        }
        // Bare URLs are Link runs without a corresponding Markdown span.
        if matches!(run.kind, Kind::Link { .. }) {
            open_inline = false;
            continue;
        }
        while i < start && i < run.range.end {
            // Look ahead beyond the caret, including the first selected character.
            if raw[i..run.range.end].starts_with("$$") {
                open_display = !open_display;
                open_inline = false;
                i += 2;
                continue;
            }
            let c = raw[i..].chars().next().unwrap();
            if !open_display {
                match c {
                    '`' => return false,
                    '$' => open_inline = !open_inline && starts_unclosed_formula(&raw[i + 1..]),
                    '\n' => open_inline = false,
                    _ => {}
                }
            }
            i += c.len_utf8();
        }
    }
    open_display || open_inline
}

/// The next (or previous) place Tab leaves the caret in a LaTeX source: inside an opening `{`,
/// or past a closing bracket. Escaped braces are plain characters.
pub fn bracket_stop(source: &str, caret: usize, back: bool) -> usize {
    let bytes = source.as_bytes();
    let mut stops = vec![0];
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'{' => stops.push(i + 1),
            // `}{` is one stop: inside the second group.
            b'}' | b']' | b')' if bytes.get(i + 1) != Some(&b'{') => stops.push(i + 1),
            _ => {}
        }
        i += 1;
    }
    stops.push(source.len());
    if back {
        stops.into_iter().rev().find(|&at| at < caret).unwrap_or(0)
    } else {
        stops.into_iter().find(|&at| at > caret).unwrap_or(source.len())
    }
}

#[cfg(test)]
mod tests {
    use super::bracket_stop;
    use crate::{clipboard::inside_math_span, selection_format::inspect_selection_formats};

    #[test]
    fn tab_walks_the_brackets_of_a_formula() {
        let src = "\\frac{a}{b}+x_{i}";
        let walk = |back: bool| {
            let mut at = if back { src.len() } else { 0 };
            let mut seen = Vec::new();
            for _ in 0..5 {
                at = bracket_stop(src, at, back);
                seen.push(at);
            }
            seen
        };
        assert_eq!(walk(false), [6, 9, 11, 15, 17]);
        assert_eq!(walk(true), [15, 11, 9, 6, 0]);
        assert_eq!(bracket_stop("\\{中\\}", 0, false), 7);
    }

    #[test]
    fn edit_and_selection_agree_on_prose_and_formula_sources() {
        for (raw, needle, math) in [
            ("只要$1,234.50元即可", "1,234.50", false),
            ("$5 and $6", "and", false),
            ("$5 and $6", "6", false),
            ("$12\n+ 4", "12", false),
            ("价格$12元，计算$2^n$后继续", "2^n", true),
            ("价格$12元，计算$2^n$后继续", "继续", false),
            (r"\$x 与 \$y", "y", false),
            (r"\\$x", "x", true),
            ("`$x` 结束", "结束", false),
            ("$x\n继续", "继续", false),
            ("$x [Docs](https://host) now", "Docs", false),
            ("$x `code` now", "code", false),
            ("https://host/$path $2x", "2x", true),
            ("[Doc](https://host/$path) https://host/$$ more", "more", false),
            ("$2 + x", "2", true),
            ("$2^n", "n", true),
            (r"$2\pi", "pi", true),
            ("$2$", "2", true),
            ("$$12\n中文", "中文", true),
            ("$$12\n中文$$", "中文", true),
        ] {
            let start = raw.find(needle).unwrap();
            let range = start..start + needle.len();
            assert_eq!(inside_math_span(raw, &(start..start), false), math, "caret: {raw}");
            assert_eq!(inside_math_span(raw, &range, false), math, "replacement: {raw}");
            assert_eq!(inspect_selection_formats(raw, range.clone()).is_none(), math, "toolbar: {raw}");
            assert!(!inside_math_span(raw, &range, true), "code block: {raw}");
        }
    }

    #[test]
    fn empty_formula_slots_still_accept_multiline_paste_but_whole_capsules_replace_as_prose() {
        for (raw, caret) in [("$", 1), ("$$", 1), ("$$$$", 2), ("$$x$$", 2), ("$x$", 2)] {
            assert!(inside_math_span(raw, &(caret..caret), false), "{raw}");
        }
        for raw in ["$x$", "$$x\ny$$"] {
            assert!(!inside_math_span(raw, &(0..raw.len()), false), "{raw}");
            assert!(inspect_selection_formats(raw, 0..raw.len()).is_none(), "{raw}");
            assert!(!inside_math_span(raw, &(raw.len()..raw.len()), false), "{raw}");
        }
    }
}
