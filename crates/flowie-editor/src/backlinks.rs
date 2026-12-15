//! Backlink grouping and the link-centered snippets shown for references.

use std::collections::hash_map::Entry;
use std::ops::Range;

use flowie_core::{markup, NodeId, NodeIdMap, Tree};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BacklinkGroup {
    pub parent: NodeId,
    pub items: Vec<NodeId>,
}

/// Group `ids` by `tree.parent(id)` while preserving first-seen outline order.
pub fn group_by_parent(tree: &Tree, ids: &[NodeId]) -> Vec<BacklinkGroup> {
    // A short footer or a handful of parents needs no index. Pay for one only
    // when both the distinct prefix and the remaining workload are substantial.
    const WIDE: usize = 64;
    let mut groups: Vec<BacklinkGroup> = Vec::new();
    let mut rest = ids.iter();
    while let Some(&id) = rest.next() {
        let parent = tree.parent(id);
        if let Some(group) = groups.iter_mut().find(|g| g.parent == parent) {
            group.items.push(id);
        } else {
            groups.push(BacklinkGroup { parent, items: vec![id] });
            if groups.len() == WIDE && rest.len() >= WIDE {
                break;
            }
        }
    }
    if rest.as_slice().is_empty() {
        return groups;
    }
    // The map points into the output; its iteration order never affects either level.
    let mut slots: NodeIdMap<usize> = groups.iter().enumerate().map(|(i, g)| (g.parent, i)).collect();
    for &id in rest {
        let parent = tree.parent(id);
        match slots.entry(parent) {
            Entry::Occupied(slot) => groups[*slot.get()].items.push(id),
            Entry::Vacant(slot) => {
                slot.insert(groups.len());
                groups.push(BacklinkGroup { parent, items: vec![id] });
            }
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
    if max_chars == 0 || plain.len() <= max_chars {
        return Snippet { text: plain, highlight: span };
    }

    // The parser gives byte edges. Keep the old floor midpoint in Unicode scalars
    // without indexing the entire text, even for a match near its end.
    let focus = span.clone().unwrap_or(0..0);
    let label = &plain[focus.clone()];
    let n = label.chars().count();
    let (slice_start, slice_end) = if n > max_chars {
        // Skip scalars in bulk; the remaining slice gives each UTF-8 byte boundary.
        let mut chars = label.chars();
        let skip = n / 2 - max_chars / 2;
        if skip > 0 {
            chars.nth(skip - 1).expect("window starts inside label");
        }
        let start = focus.end - chars.as_str().len();
        chars.nth(max_chars - 1).expect("window fits inside label");
        (start, focus.end - chars.as_str().len())
    } else {
        // Keep the full label. Fill to its left, then right; borrow any remaining
        // space back on the left. Visit at most max_chars scalars including the label.
        let mut before = plain[..focus.start].chars();
        let mut after = plain[focus.end..].chars();
        let left = before.by_ref().rev().take(max_chars / 2 - n / 2).count();
        let mut remaining = max_chars - n - left;
        while remaining > 0 && after.next().is_some() {
            remaining -= 1;
        }
        while remaining > 0 && before.next_back().is_some() {
            remaining -= 1;
        }
        (before.as_str().len(), plain.len() - after.as_str().len())
    };
    if slice_start == 0 && slice_end == plain.len() {
        return Snippet { text: plain, highlight: span };
    }
    let mut text = String::with_capacity(slice_end - slice_start + 6);
    let prefix_len = if slice_start > 0 {
        text.push('…');
        '…'.len_utf8()
    } else {
        0
    };
    text.push_str(&plain[slice_start..slice_end]);
    if slice_end < plain.len() {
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

    // Original linear scan, used as an order and membership oracle across the index threshold.
    fn linear_groups(tree: &Tree, ids: &[NodeId]) -> Vec<BacklinkGroup> {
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

    #[test]
    fn group_by_parent_preserves_revisited_parents_mirrors_and_duplicate_ids() {
        let mut tree = Tree::new();
        let source = tree.create_at(ROOT, 0, "Source");
        let parents: Vec<_> = (1..=96).map(|i| tree.create_at(ROOT, i, "Folder")).collect();
        let mut ids = vec![source];
        for round in 0..3 {
            for &parent in &parents {
                ids.push(tree.create_at(parent, round, "Link"));
            }
        }
        let mirror = tree.create_mirror(source, parents[0], 3).unwrap();
        ids.extend([mirror, source, ids[129], ids[32], ids[129]]);
        let check = |tree: &Tree| {
            for n in [0, 1, 50, 63, 64, 127, 128, 129, ids.len()] {
                assert_eq!(group_by_parent(tree, &ids[..n]), linear_groups(tree, &ids[..n]), "prefix {n}");
            }
        };
        check(&tree);
        assert!(tree.move_to(ids[260], parents[1], 0));
        check(&tree);
    }

    #[test]
    fn group_by_parent_matches_linear_on_clustered_rows() {
        for (parents, rows) in [(12, 10), (64, 4), (128, 2)] {
            let mut tree = Tree::new();
            let mut ids = Vec::new();
            for i in 0..parents {
                let parent = tree.create_at(ROOT, i, "Folder");
                for j in 0..rows {
                    ids.push(tree.create_at(parent, j, "Link"));
                }
            }
            assert_eq!(group_by_parent(&tree, &ids), linear_groups(&tree, &ids), "{parents} x {rows}");
        }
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

    // Preserve the old indexed algorithm as a byte-for-byte compatibility oracle.
    fn indexed_window(plain: String, span: Option<Range<usize>>, max_chars: usize) -> Snippet {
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

    #[test]
    fn snippet_windows_match_indexed_unicode_oracle() {
        // The unit is a Unicode scalar, not a UTF-8 byte or grapheme cluster. Include empty,
        // oversize, boundary-touching and partially clipped highlights at every valid byte edge.
        for plain in ["", "a", "abcdef", "中文🙂日é", "A👩‍💻e\u{301}Ｂ…文\n🧪", "ﺍبλ🇨🇳\r\nñ終"] {
            let edges: Vec<usize> = plain.char_indices().map(|(i, _)| i).chain([plain.len()]).collect();
            for limit in (0..=edges.len() + 1).chain([usize::MAX]) {
                let compare = |span: Option<Range<usize>>| {
                    let want = indexed_window(plain.into(), span.clone(), limit);
                    let got = window_snippet(plain.into(), span.clone(), limit);
                    assert_eq!(got, want, "plain={plain:?}, span={span:?}, limit={limit}");
                };
                compare(None);
                for (i, &start) in edges.iter().enumerate() {
                    for &end in &edges[i..] {
                        compare(Some(start..end));
                    }
                }
            }
        }
    }

    #[test]
    fn snippet_windows_match_indexed_body_note_and_long_label_oracle() {
        let id = NodeId(42);
        let pad = "复习🙂e\u{301} ".repeat(64);
        let text = format!("{pad}\r\n[第一处](flowie:{id}) 第二行\n[重复](flowie:{id}){pad}");
        let note = format!("[{}](flowie:{id})\r{pad}", "中🧪".repeat(128));
        let tail = format!("{pad}[末尾🎵](flowie:{id})");
        for (body, note, selected) in [
            (text.as_str(), note.as_str(), text.as_str()),
            ("未命中的正文", note.as_str(), note.as_str()),
            ("", tail.as_str(), tail.as_str()),
        ] {
            let (plain, span) = plain_with_target_span(selected, Some(id));
            assert!(span.is_some() && !plain.contains(['\n', '\r']));
            for limit in [0, 1, 2, 3, 4, 5, 8, 179, 180, 181, 255, 256, 257, 4096] {
                let want = indexed_window(plain.clone(), span.clone(), limit);
                assert_eq!(extract_snippet(body, note, Some(id), limit), want, "limit={limit}");
            }
        }
    }

    #[test]
    fn snippet_windows_match_indexed_large_edges() {
        let large = "中a🙂e".repeat(16_384);
        let last = large.len();
        for span in [None, Some(0..3), Some(0..last), Some(last - 1..last), Some(last..last)] {
            for limit in [0, 1, 180, 65_536] {
                let want = indexed_window(large.clone(), span.clone(), limit);
                assert_eq!(window_snippet(large.clone(), span.clone(), limit), want);
            }
        }
    }
}
