//! Backlink grouping and the link-centered snippets shown for references.

use std::ops::Range;

use flowie_core::{markup, NodeId, Tree};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BacklinkGroup {
    pub parent: NodeId,
    pub items: Vec<NodeId>,
}

/// Group `ids` by `tree.parent(id)` while preserving first-seen outline order.
pub fn group_by_parent(tree: &Tree, ids: &[NodeId]) -> Vec<BacklinkGroup> {
    let mut groups: Vec<BacklinkGroup> = Vec::new();
    for &id in ids {
        let parent = tree.parent(id);
        if let Some(group) = groups.iter_mut().find(|g| g.parent == parent) {
            group.items.push(id);
        } else {
            groups.push(BacklinkGroup { parent, items: vec![id] });
        }
    }
    groups
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    pub text: String,
    /// Byte range inside `text` of the highlighted target link label, if found.
    pub highlight: Option<Range<usize>>,
}

fn push_collapsed_newlines(out: &mut String, s: &str) {
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push(' ');
        } else if c == '\n' {
            out.push(' ');
        } else {
            out.push(c);
        }
    }
}

/// Flatten `raw` to plain single-line text (collapsing newlines to spaces) and locate
/// the first `[label](flowie:<target>)` span, if `target` is `Some`.
fn plain_with_target_span(raw: &str, target: Option<NodeId>) -> (String, Option<Range<usize>>) {
    let mut out = String::with_capacity(raw.len());
    let mut found: Option<Range<usize>> = None;
    for run in markup::parse(raw) {
        if run.kind == markup::Kind::Marker {
            continue;
        }
        let start = out.len();
        push_collapsed_newlines(&mut out, &raw[run.range]);
        let end = out.len();
        if found.is_none() {
            if let (Some(want), markup::Kind::Link { url }) = (target, &run.kind) {
                if url.strip_prefix("flowie:").and_then(|s| s.parse::<NodeId>().ok()) == Some(want) {
                    found = Some(start..end);
                }
            }
        }
    }
    (out, found)
}

/// Slice a single-line window of up to `max_chars` characters centered around `span`
/// (or from the start when `span` is `None`), adding `"…"` at truncated edges and
/// remapping `span` into the returned string.
fn window_snippet(plain: String, span: Option<Range<usize>>, max_chars: usize) -> Snippet {
    let chars: Vec<(usize, char)> = plain.char_indices().collect();
    let total = chars.len();
    if total <= max_chars || max_chars == 0 {
        return Snippet { text: plain, highlight: span };
    }

    let (win_start, win_end) = match &span {
        Some(r) => {
            let h_start = chars.partition_point(|&(b, _)| b < r.start);
            let h_end = chars.partition_point(|&(b, _)| b < r.end);
            let center = (h_start + h_end) / 2;
            let half = max_chars / 2;
            let mut start = center.saturating_sub(half);
            let mut end = (start + max_chars).min(total);
            if end - start < max_chars {
                start = end.saturating_sub(max_chars);
            }
            // If the full link label fits inside the window, never chop off its start/end.
            if h_end.saturating_sub(h_start) <= max_chars {
                if h_start < start {
                    start = h_start;
                    end = (start + max_chars).min(total);
                } else if h_end > end {
                    end = h_end;
                    start = end.saturating_sub(max_chars);
                }
            }
            (start, end)
        }
        None => (0, max_chars.min(total)),
    };

    let slice_start = chars[win_start].0;
    let slice_end = if win_end < total { chars[win_end].0 } else { plain.len() };
    let mut text = String::with_capacity(slice_end - slice_start + 6);
    let prefix_len = if win_start > 0 {
        text.push('…');
        '…'.len_utf8()
    } else {
        0
    };
    text.push_str(&plain[slice_start..slice_end]);
    if win_end < total {
        text.push('…');
    }
    let highlight = span.and_then(|r| {
        let s = r.start.max(slice_start);
        let e = r.end.min(slice_end);
        (s < e).then(|| (prefix_len + (s - slice_start))..(prefix_len + (e - slice_start)))
    });
    Snippet { text, highlight }
}

pub fn backlink_source_raw<'a>(raw_text: &'a str, raw_note: &'a str, target: Option<NodeId>) -> &'a str {
    let raw_links_to = |raw: &str, want: NodeId| {
        markup::parse(raw).into_iter().any(|run| match run.kind {
            markup::Kind::Link { url } => url.strip_prefix("flowie:").and_then(|s| s.parse::<NodeId>().ok()) == Some(want),
            _ => false,
        })
    };
    if let Some(want) = target {
        if !raw_links_to(raw_text, want) && !raw_note.is_empty() && raw_links_to(raw_note, want) {
            return raw_note;
        }
    }
    raw_text
}

/// Extract a centered snippet for a backlink item.
/// Notes are hidden by default and only used if `raw_text` does not contain the link
/// to `target` (i.e. when the backlink came solely from `node.note`).
pub fn extract_snippet(raw_text: &str, raw_note: &str, target: Option<NodeId>, max_chars: usize) -> Snippet {
    let (plain_text, span_text) = plain_with_target_span(raw_text, target);
    let (plain, span) = if target.is_some() && span_text.is_none() && !raw_note.is_empty() {
        let (plain_note, span_note) = plain_with_target_span(raw_note, target);
        if span_note.is_some() {
            (plain_note, span_note)
        } else {
            (plain_text, span_text)
        }
    } else {
        (plain_text, span_text)
    };
    window_snippet(plain, span, max_chars)
}

#[cfg(test)]
mod tests {
    use flowie_core::{NodeId, Tree, ROOT};

    use super::*;

    #[test]
    fn group_by_parent_preserves_first_seen_order() {
        let mut tree = Tree::new();
        let top = tree.create_at(ROOT, 0, "top");
        let p1 = tree.create_at(ROOT, 1, "p1");
        let a1 = tree.create_at(p1, 0, "a1");
        let a2 = tree.create_at(p1, 1, "a2");
        let p2 = tree.create_at(ROOT, 2, "p2");
        let b1 = tree.create_at(p2, 0, "b1");

        let groups = group_by_parent(&tree, &[a1, b1, top, a2]);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0], BacklinkGroup { parent: p1, items: vec![a1, a2] });
        assert_eq!(groups[1], BacklinkGroup { parent: p2, items: vec![b1] });
        assert_eq!(groups[2], BacklinkGroup { parent: ROOT, items: vec![top] });
    }

    #[test]
    fn extract_snippet_hides_notes_unless_link_only_in_note() {
        let target = NodeId(42);
        let text_with_link = format!("See [Target Page](flowie:{target}) here");
        let s = extract_snippet(&text_with_link, "Hidden note body", Some(target), 90);
        assert_eq!(s.text, "See Target Page here");
        let r = s.highlight.expect("target span highlighted");
        assert_eq!(&s.text[r], "Target Page");

        let note_with_link = format!("Mentioned inside note: [Target Page](flowie:{target}) ok");
        let s2 = extract_snippet("Bullet title without link", &note_with_link, Some(target), 90);
        assert_eq!(s2.text, "Mentioned inside note: Target Page ok");
        let r2 = s2.highlight.expect("note fallback span highlighted");
        assert_eq!(&s2.text[r2], "Target Page");
    }

    #[test]
    fn extract_snippet_centers_around_link_and_collapses_newlines_with_unicode() {
        let target = NodeId(99);
        let prefix = "前置说明文字内容非常长需要被截断".repeat(4);
        let suffix = "后续补充说明也很长需要截断处理".repeat(4);
        let raw = format!("{prefix}\n第二行 [核心节点](flowie:{target})\r\n{suffix}");
        let s = extract_snippet(&raw, "", Some(target), 30);
        assert!(!s.text.contains('\n') && !s.text.contains('\r'));
        assert!(s.text.starts_with('…'));
        assert!(s.text.ends_with('…'));
        let r = s.highlight.expect("link span preserved in sliced snippet");
        assert_eq!(&s.text[r], "核心节点");
    }
}
