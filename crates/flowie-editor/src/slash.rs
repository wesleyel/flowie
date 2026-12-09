//! Rules for the inline slash menu: where it opens, how long its trigger is, how entries rank.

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
}
