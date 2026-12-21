//! A conservative gate in front of Flowie's own Markdown parser. In particular
//! a wrapped paragraph, a newline inserted by Shift+Enter, or one list-like
//! fragment in prose must stay in the text field.
use flowie_core::{
    BlockKind,
    io::{self, Item},
};

pub(super) fn recognize(before: &str, after: &str) -> Option<Vec<Item>> {
    // Match the whole line when the final space arrives. Do not consume a
    // leading "- " because it may be the beginning of "- [ ] ".
    if after.len() <= 6
        && let Some(prefix) = after.strip_suffix(' ')
        && (before.is_empty() || before == prefix)
    {
        let (kind, completed) = match prefix {
            "#" => (BlockKind::H1, false),
            "##" => (BlockKind::H2, false),
            "###" => (BlockKind::H3, false),
            "1." | "1)" => (BlockKind::Numbered, false),
            ">" => (BlockKind::Quote, false),
            "[]" | "[ ]" | "- []" | "- [ ]" | "* [ ]" | "+ [ ]" => (BlockKind::Todo, false),
            "[x]" | "[X]" | "- [x]" | "- [X]" => (BlockKind::Todo, true),
            _ => return None,
        };
        return Some(vec![Item { kind, completed, ..Item::default() }]);
    }
    if !before.bytes().all(|c| matches!(c, b' ' | b'\t')) || !after.contains(['\n', '\r']) {
        return None;
    }
    if after.contains('\r') { outline(&after.replace("\r\n", "\n").replace('\r', "\n")) } else { outline(after) }
}

fn list_marker(text: &str) -> bool {
    if ["- ", "* ", "+ ", "• "].iter().any(|m| text.starts_with(m)) {
        return true;
    }
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    (1..=3).contains(&digits) && (text[digits..].starts_with(". ") || text[digits..].starts_with(") "))
}

fn outline(text: &str) -> Option<Vec<Item>> {
    let mut levels = Vec::new();
    let mut lines = 0;
    let mut has_list = false;
    for line in text.lines() {
        let body = line.trim();
        if body.is_empty() {
            continue;
        }
        if list_marker(body) {
            has_list = true;
        } else {
            // A standalone heading may group a list. Headings alone are prose.
            let hashes = body.bytes().take_while(|&b| b == b'#').count();
            if !(1..=6).contains(&hashes) || !body[hashes..].starts_with(' ') {
                return None;
            }
        }
        lines += 1;
        // Bound the nesting of the temporary recursive Item tree before
        // parsing an untrusted clipboard. Deeper lists are pasted literally.
        let indent: usize = line.bytes().take_while(|&c| matches!(c, b' ' | b'\t')).map(|c| if c == b'\t' { 4 } else { 1 }).sum();
        while levels.last().is_some_and(|&level| level >= indent) {
            levels.pop();
        }
        levels.push(indent);
        if levels.len() > 128 {
            return None;
        }
    }
    if lines < 2 || !has_list {
        return None;
    }

    let items = io::parse_text(text);
    let mut stack: Vec<_> = items.iter().collect();
    let mut count = 0;
    while let Some(item) = stack.pop() {
        // Automatic paste only inserts text. A file reference, Outline MD
        // directive or continuation line must not disappear or be executed.
        if !item.tags.is_empty()
            || !item.image.is_empty()
            || item.kind == BlockKind::Image
            || !item.note.is_empty()
            || item.text.is_empty()
            || item.text.contains('\n')
        {
            return None;
        }
        count += 1;
        stack.extend(&item.children);
    }
    (count == lines).then_some(items)
}
