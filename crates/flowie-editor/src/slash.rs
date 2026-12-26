//! Rules for the inline slash menu: where it opens, how long its trigger is, how entries rank.

use std::collections::HashSet;

use flowie_core::markup;

use crate::state::InlineKind;

const SLASH_TRIGGERS: [char; 2] = ['/', '、'];

pub fn slash_trigger(text: &str, caret: usize) -> Option<(char, usize)> {
    let before = text.get(..caret)?;
    let c = before.chars().next_back().filter(|c| SLASH_TRIGGERS.contains(c))?;
    let start = caret - c.len_utf8();
    (start == 0 || before[..start].ends_with(char::is_whitespace)).then_some((c, start))
}

pub fn trigger_len(kind: InlineKind) -> usize {
    match kind {
        InlineKind::Slash(c) | InlineKind::Tag(c) => c.len_utf8(),
        InlineKind::Link => 2,
    }
}

pub fn slash_match_rank(label_lower: &str, id: &str, aliases: &str, q: &str) -> Option<u8> {
    if label_lower == q || (!id.is_empty() && id == q) {
        Some(0)
    } else if label_lower.starts_with(q) || (!id.is_empty() && id.starts_with(q)) {
        Some(1)
    } else if label_lower.contains(q) || (!id.is_empty() && id.contains(q)) {
        Some(2)
    } else if aliases.contains(q) {
        Some(3)
    } else {
        None
    }
}

/// Pure presentation model for one row in `#tag` / `@mention` inline completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagCompletionRow {
    /// Full tag written into the bullet on confirmation (e.g. `"#父/子"`).
    pub tag: String,
    /// Muted parent path shown before `leaf` (e.g. `"#父/"`), empty for top-level tags.
    pub prefix: String,
    /// Highlighted leaf segment (e.g. `"子"`, or `"#父"` for top-level tags).
    pub leaf: String,
    /// Visual nesting depth relative to visible ancestors in the list (`0..=4`).
    pub indent: u8,
    /// Aggregated usage count.
    pub count: usize,
}

/// Project ordered `(tag, count)` completion hits into hierarchical rows for UI display.
///
/// Indentation counts only ancestors that are also present in `hits` (capped at 4), so
/// filtered views (such as `#work/` or a leaf-segment search) start flush-left while still
/// showing the muted parent path prefix.
pub fn format_tag_completions(sigil: char, hits: &[(String, usize)]) -> Vec<TagCompletionRow> {
    if sigil != '#' {
        return hits
            .iter()
            .map(|(tag, count)| TagCompletionRow { tag: tag.clone(), prefix: String::new(), leaf: tag.clone(), indent: 0, count: *count })
            .collect();
    }
    let present: HashSet<&str> = hits.iter().map(|(t, _)| t.as_str()).collect();
    hits.iter()
        .map(|(tag, count)| {
            let (prefix, leaf) = markup::tag_split_hierarchy(tag);
            let visible_ancestors = markup::tag_ancestors(tag).into_iter().filter(|a| present.contains(a)).count();
            TagCompletionRow {
                tag: tag.clone(),
                prefix: prefix.to_string(),
                leaf: leaf.to_string(),
                indent: visible_ancestors.min(4) as u8,
                count: *count,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slash_and_ideographic_comma_open_the_menu_at_a_word_start() {
        assert_eq!(slash_trigger("/", 1), Some(('/', 0)));
        assert_eq!(slash_trigger("、", 3), Some(('、', 0)));
        assert_eq!(slash_trigger("买 、", 7), Some(('、', 4)));
        assert_eq!(slash_trigger("苹果、", 9), None);
        assert_eq!(slash_trigger("a/", 2), None);
        assert_eq!(slash_trigger("x", 1), None);
    }

    #[test]
    fn format_tag_completions_shows_hierarchy_indent_and_muted_prefix_incl_cjk() {
        let tree_hits = vec![("#父".into(), 3), ("#父/子".into(), 2), ("#父/子/孙".into(), 1), ("#独立".into(), 1)];
        let rows = format_tag_completions('#', &tree_hits);
        assert_eq!(
            rows,
            vec![
                TagCompletionRow { tag: "#父".into(), prefix: "".into(), leaf: "#父".into(), indent: 0, count: 3 },
                TagCompletionRow { tag: "#父/子".into(), prefix: "#父/".into(), leaf: "子".into(), indent: 1, count: 2 },
                TagCompletionRow { tag: "#父/子/孙".into(), prefix: "#父/子/".into(), leaf: "孙".into(), indent: 2, count: 1 },
                TagCompletionRow { tag: "#独立".into(), prefix: "".into(), leaf: "#独立".into(), indent: 0, count: 1 },
            ]
        );

        // Filtered view without root ancestor starts flush-left while keeping prefix context.
        let filtered = vec![("#父/子".into(), 2), ("#父/子/孙".into(), 1)];
        let rows = format_tag_completions('#', &filtered);
        assert_eq!(rows[0].indent, 0);
        assert_eq!(rows[0].prefix, "#父/");
        assert_eq!(rows[0].leaf, "子");
        assert_eq!(rows[1].indent, 1);
        assert_eq!(rows[1].prefix, "#父/子/");
        assert_eq!(rows[1].leaf, "孙");

        // Mentions stay flat.
        let mentions = format_tag_completions('@', &[("@team/alice".into(), 2)]);
        assert_eq!(mentions[0].indent, 0);
        assert_eq!(mentions[0].prefix, "");
        assert_eq!(mentions[0].leaf, "@team/alice");
    }
}
