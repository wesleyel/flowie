//! Folding operates on authored UTF-8 offsets throughout. The view passes the
//! same ranges to Rune as the keyboard uses before Rune applies its overrides.
use std::ops::Range;

use flowie_core::markup::{self, Span, SpanKind};
use flowie_editor::rich_edit::is_folded_rich_span;
use rune::TextEdit;

#[derive(Default)]
pub(crate) struct Folds {
    pub hidden: Vec<Range<usize>>,
    // Internal links act as a single label until an explicit alias edit.
    pub aliases: Vec<(Range<usize>, Range<usize>)>,
}

impl Folds {
    pub fn from_spans(spans: &[Span], selection: Option<(usize, usize)>) -> Self {
        let mut folds = Self::default();
        for span in spans.iter().filter(|span| is_folded_rich_span(span)) {
            if let Some(sel) = selection
                && let SpanKind::Link { label, internal } = &span.kind
            {
                // Insert Link and F2 select the URL in the actual editor.
                // Keep only this link's syntax visible until the caret exits.
                if in_url(span, sel) {
                    continue;
                }
                if *internal && !inside(label, sel) {
                    folds.aliases.push((span.range.clone(), label.clone()));
                    continue;
                }
            }
            folds.hidden.extend(span.markers());
        }
        // The parser emits spans by closing delimiter, including nested styles.
        folds.hidden.sort_unstable_by_key(|r| r.start);
        folds
    }

    pub fn at(raw: &str, caret: usize) -> Self {
        if !raw.bytes().any(|b| matches!(b, b'\\' | b'`' | b'[' | b'*' | b'_' | b'~' | b'=' | b'{')) {
            return Self::default();
        }
        Self::from_spans(&markup::parse_markup(raw).spans, Some((caret, caret)))
    }

    pub fn skip(&self, mut at: usize, right: bool) -> usize {
        if right {
            let first = self.hidden.partition_point(|r| r.end <= at);
            for r in &self.hidden[first..] {
                if at < r.start {
                    break;
                }
                at = r.end;
            }
        } else {
            let last = self.hidden.partition_point(|r| r.start < at);
            for r in self.hidden[..last].iter().rev() {
                if r.end < at {
                    break;
                }
                at = r.start;
            }
        }
        at
    }
}

fn inside(range: &Range<usize>, (a, b): (usize, usize)) -> bool {
    range.start <= a && b <= range.end
}

fn in_url(span: &Span, (a, b): (usize, usize)) -> bool {
    span.close.as_ref().is_some_and(|r| r.start < a && b < r.end)
}

pub(crate) fn link_source(edit: &TextEdit) -> bool {
    let raw = &edit.text;
    if !raw.contains("](") {
        return false;
    }
    let selection = edit.range();
    markup::parse_markup(raw).spans.iter().any(
        |span| matches!(&span.kind, SpanKind::Link { label, internal } if in_url(span, selection) || *internal && inside(label, selection)),
    )
}

pub(crate) struct LinkEdit {
    pub select: Range<usize>,
    pub end: usize,
}

/// A glyph hit is strictly inside the link. F2 also accepts the edge reached
/// when stepping over an atomic link, preferring a link starting at the caret.
pub(crate) fn link_edit(raw: &str, (a, b): (usize, usize), glyph: bool) -> Option<LinkEdit> {
    if !raw.contains("](") {
        return None;
    }
    let mut edge = None;
    for span in markup::parse_markup(raw).spans {
        let SpanKind::Link { label, internal } = &span.kind else { continue };
        if a < span.range.start || b > span.range.end {
            continue;
        }
        let select = if *internal || in_url(&span, (a, b)) {
            label.clone()
        } else {
            // The parser includes "](" and ")" in the closing marker.
            label.end + 2..span.range.end - 1
        };
        let entry = LinkEdit { select, end: span.range.end };
        if a < span.range.end {
            return Some(entry);
        }
        if !glyph {
            edge = Some(entry);
        }
    }
    edge
}
