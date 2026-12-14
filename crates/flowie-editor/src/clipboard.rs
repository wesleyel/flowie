//! Plain-text rules for what the clipboard carries and what pasted text means.

use flowie_core::{io, BlockKind, Item};

pub fn items_to_plain_text(items: &[Item]) -> String {
    fn strip_item(it: &Item) -> Item {
        let mut text = if it.kind == BlockKind::Code { it.text.clone() } else { flowie_core::markup::plain_text(&it.text) };
        if !it.note.is_empty() {
            text.push('\n');
            text.push_str(&flowie_core::markup::plain_text(&it.note));
        }
        Item { text, kind: BlockKind::Code, children: it.children.iter().map(strip_item).collect(), ..Default::default() }
    }
    fn has_notes(items: &[Item]) -> bool {
        items.iter().any(|it| !it.note.is_empty() || has_notes(&it.children))
    }
    let mut out = if has_notes(items) {
        let stripped: Vec<Item> = items.iter().map(strip_item).collect();
        io::to_plain_text(&stripped)
    } else {
        io::to_plain_text(items)
    };
    if items.len() == 1 && items[0].note.is_empty() && items[0].children.is_empty() && !items[0].text.contains('\n') && out.ends_with('\n')
    {
        out.pop();
    }
    out
}

pub fn inside_math_span(raw: &str, sel: &std::ops::Range<usize>, is_code: bool) -> bool {
    if is_code || !raw.contains('$') {
        return false;
    }
    let parsed = flowie_core::markup::parse_markup(raw);
    for span in &parsed.spans {
        if let flowie_core::markup::SpanKind::Math { .. } = span.kind {
            if let Some(close) = &span.close {
                if span.open.end <= sel.start && sel.end <= close.start {
                    return true;
                }
            }
        }
    }
    crate::math_context::inside_unclosed_math(raw, sel.start, &parsed)
}

pub fn is_structured_outline_text(text: &str) -> bool {
    let head = text.trim_start();
    if head.starts_with("<?xml") || head.starts_with("<opml") {
        return true;
    }
    for raw in text.lines() {
        let t = raw.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            return true;
        }
        for m in ["- ", "* ", "+ ", "• "] {
            if t.starts_with(m) {
                return true;
            }
        }
        let hashes = t.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&hashes) && t[hashes..].starts_with([' ', '\t']) {
            return true;
        }
        let digits = t.bytes().take_while(|b| b.is_ascii_digit()).count();
        if (1..4).contains(&digits) && (t[digits..].starts_with(". ") || t[digits..].starts_with(") ")) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use flowie_core::BlockKind;

    use super::*;

    #[test]
    fn literal_dollar_in_a_price_does_not_capture_enter_or_paste() {
        let raw = "只要$1,234.50元即可";
        assert!(!inside_math_span(raw, &(raw.len()..raw.len()), false));
    }

    #[test]
    fn literal_dollar_in_a_markdown_target_does_not_capture_enter_or_paste() {
        let raw = "[Docs](https://host/$path) now";
        assert!(!inside_math_span(raw, &(raw.len()..raw.len()), false));
    }

    #[test]
    fn literal_dollar_in_a_bare_url_does_not_capture_enter_or_paste() {
        let raw = "https://host/$path now";
        assert!(!inside_math_span(raw, &(raw.len()..raw.len()), false));
    }

    #[test]
    fn items_to_plain_text_strips_prefixes_and_markup_and_includes_notes() {
        use flowie_core::Item;

        // Single leaf line with no note or children trims trailing newline.
        let single = Item { text: "**Buy** [milk](https://x.y)".into(), kind: BlockKind::Todo, ..Default::default() };
        assert_eq!(items_to_plain_text(&[single]), "Buy milk");

        // Multi-line leaf or note/children keeps indentation and newlines.
        let tree = Item {
            text: "**Heading**".into(),
            note: "Note with {red}color{/}".into(),
            kind: BlockKind::H1,
            children: vec![
                Item { text: "child `one`".into(), kind: BlockKind::Numbered, ..Default::default() },
                Item { text: "let x = *y*;".into(), note: "**why**".into(), kind: BlockKind::Code, ..Default::default() },
            ],
            ..Default::default()
        };
        assert_eq!(items_to_plain_text(&[tree]), "Heading\nNote with color\n\tchild one\n\tlet x = *y*;\n\twhy\n");
    }
}
