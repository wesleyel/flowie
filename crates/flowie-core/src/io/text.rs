//! Indented text and Markdown outline documents.

use super::Item;
use crate::BlockKind;

/// Markdown-compatible indented list: two spaces per level, notes as
/// indented lines without a bullet marker.
pub fn to_markdown(items: &[Item]) -> String {
    let mut out = String::new();
    for item in items {
        write_md(item, 0, &mut out);
    }
    out
}

fn trailing_backslashes(s: &str) -> usize {
    s.bytes().rev().take_while(|&b| b == b'\\').count()
}

fn strip_hard_break(s: &str) -> Option<&str> {
    if let Some(before_spaces) = s.strip_suffix("  ") {
        if trailing_backslashes(before_spaces) % 2 == 1 {
            return Some(before_spaces);
        }
    }
    if trailing_backslashes(s) % 2 == 1 {
        return Some(&s[..s.len() - 1]);
    }
    None
}

fn has_unclosed_display_math(s: &str) -> bool {
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        let c = rest.chars().next().unwrap();
        if c == '\\' {
            if let Some(n) = rest[1..].chars().next() {
                if "$*_`[]#@~\\={".contains(n) {
                    i += 1 + n.len_utf8();
                    continue;
                }
            }
        }
        if let Some(after) = rest.strip_prefix("$$") {
            if let Some(after_empty) = after.strip_prefix("$$") {
                i = s.len() - after_empty.len();
                continue;
            }
            if let Some(end) = after.find("$$") {
                i += 2 + end + 2;
                continue;
            }
            return true;
        }
        if c == '`' {
            if let Some(end) = rest[1..].find('`') {
                if end > 0 {
                    i += 2 + end;
                    continue;
                }
            }
        }
        if c == '$' {
            let after = &rest[1..];
            if !after.starts_with(char::is_whitespace) && !after.starts_with('$') {
                let line_end = after.find('\n').unwrap_or(after.len());
                if let Some(rel_close) = after[..line_end].find('$') {
                    if rel_close > 0 && !after[..rel_close].ends_with(char::is_whitespace) {
                        i += 1 + rel_close + 1;
                        continue;
                    }
                }
            }
        }
        i += c.len_utf8();
    }
    false
}

fn write_md(it: &Item, depth: usize, out: &mut String) {
    let pad = "  ".repeat(depth);
    // A fence holds all the lines of one code node, including an empty final line.
    // A node with notes, children or a completion marker needs the list-item form below.
    if it.kind == BlockKind::Code && it.note.is_empty() && it.children.is_empty() && !it.completed {
        let longest = it.text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
        let fence = "`".repeat((longest + 1).max(3));
        out.push_str(&format!("{pad}{fence}\n"));
        for line in it.text.split('\n') {
            if !line.is_empty() {
                out.push_str(&pad);
                out.push_str(line);
            }
            out.push('\n');
        }
        out.push_str(&format!("{pad}{fence}\n"));
        return;
    }
    out.push_str(&pad);
    if it.kind == BlockKind::Image {
        out.push_str(&format!("- ![{}]({})\n", it.text.replace(['[', ']'], "").replace('\n', " "), image_path(&it.image)));
    } else {
        let math_ranges: Vec<std::ops::Range<usize>> = if it.kind != BlockKind::Code && it.text.contains("$$") {
            crate::markup::parse(&it.text)
                .into_iter()
                .filter_map(|r| matches!(r.kind, crate::markup::Kind::Math { display: true, .. }).then_some(r.range))
                .collect()
        } else {
            Vec::new()
        };
        let lines: Vec<&str> = it.text.split('\n').collect();
        let first = lines[0];
        match it.kind {
            BlockKind::H1 => out.push_str(&format!("- # {first}")),
            BlockKind::H2 => out.push_str(&format!("- ## {first}")),
            BlockKind::H3 => out.push_str(&format!("- ### {first}")),
            BlockKind::Todo => out.push_str(&format!("- [{}] {first}", if it.completed { "x" } else { " " })),
            BlockKind::Quote => out.push_str(&format!("- > {first}")),
            BlockKind::Numbered => out.push_str(&format!("1. {first}")),
            _ if it.completed && !first.is_empty() => out.push_str(&format!("- ~~{first}~~")),
            _ => out.push_str(&format!("- {first}")),
        }
        let mut byte_off = 0usize;
        for i in 0..lines.len() - 1 {
            let nl_pos = byte_off + lines[i].len();
            byte_off = nl_pos + 1;
            let in_math = math_ranges.iter().any(|r| r.start < nl_pos && nl_pos < r.end);
            if it.kind == BlockKind::Quote || in_math {
                out.push('\n');
            } else if trailing_backslashes(lines[i]).is_multiple_of(2) {
                out.push_str("\\\n");
            } else {
                out.push_str("  \n");
            }
            let next = lines[i + 1];
            if it.kind == BlockKind::Quote {
                if next.is_empty() {
                    out.push_str(&format!("{pad}  >"));
                } else {
                    out.push_str(&format!("{pad}  > {next}"));
                }
            } else if in_math && next.is_empty() {
                // Preserve clean blank lines inside `$$...$$` display math.
            } else {
                out.push_str(&pad);
                out.push_str("  ");
                out.push_str(next);
            }
        }
        out.push('\n');
    }
    if !it.note.is_empty() {
        if it.kind == BlockKind::Quote && it.note.starts_with('>') {
            out.push('\n');
        }
        for line in it.note.split('\n') {
            if !line.is_empty() {
                out.push_str(&pad);
                out.push_str("  ");
                out.push_str(line);
            }
            out.push('\n');
        }
    }
    for child in &it.children {
        write_md(child, depth + 1, out);
    }
}

/// Where Markdown export puts an image: `images/<name>` beside the file.
pub fn image_path(name: &str) -> String {
    if crate::images::is_name(name) {
        format!("images/{name}")
    } else {
        name.to_string()
    }
}

/// Plain text: indentation with tabs, no markers.
pub fn to_plain_text(items: &[Item]) -> String {
    fn walk(it: &Item, depth: usize, out: &mut String) {
        // Code is verbatim: markup characters in it are part of the code.
        let text = if it.kind == BlockKind::Code { it.text.clone() } else { crate::markup::plain_text(&it.text) };
        // Each line of a text with line breaks (Shift-Enter) at the item's depth.
        for line in text.split('\n') {
            out.push_str(&"\t".repeat(depth));
            out.push_str(line);
            out.push('\n');
        }
        for k in &it.children {
            walk(k, depth + 1, out);
        }
    }
    let mut out = String::new();
    for it in items {
        walk(it, 0, &mut out);
    }
    out
}

fn strip_marker(s: &str) -> Option<&str> {
    for m in ["- ", "* ", "+ ", "• "] {
        if let Some(rest) = s.strip_prefix(m) {
            return Some(rest);
        }
    }
    if s == "-" || s == "*" {
        return Some("");
    }
    // "1. " / "12) "
    let digits = s.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits < 4 {
        let rest = &s[digits..];
        if let Some(r) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return Some(r);
        }
    }
    None
}

/// A Markdown heading line (`# Title` to `###### Title`, no list marker): its
/// level and title.
fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.chars().take_while(|&c| c == '#').count();
    let title = line[level..].strip_prefix([' ', '\t'])?;
    (1..=6).contains(&level).then_some((level, title.trim()))
}

fn indent_of(line: &str) -> usize {
    let mut indent = 0;
    for c in line.chars() {
        match c {
            ' ' => indent += 1,
            '\t' => indent += 4,
            _ => break,
        }
    }
    indent
}

/// Strip up to `cols` columns of leading indentation (tab = 4 columns),
/// keeping any remaining indentation verbatim.
fn strip_indent(line: &str, cols: usize) -> String {
    let mut col = 0;
    let mut rest = line;
    while col < cols {
        if let Some(r) = rest.strip_prefix(' ') {
            col += 1;
            rest = r;
        } else if let Some(r) = rest.strip_prefix('\t') {
            col += 4;
            rest = r;
            if col > cols {
                let mut out = " ".repeat(col - cols);
                out.push_str(rest);
                return out;
            }
        } else {
            break;
        }
    }
    rest.to_string()
}

/// Opening code fence (at least 3 backticks or tildes). Backtick fences cannot
/// have backticks in their info string (which also keeps inline ```` ```x``` ````
/// from opening a block).
fn opening_fence(trimmed: &str) -> Option<(u8, usize)> {
    let ch = *trimmed.as_bytes().first()?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let len = trimmed.bytes().take_while(|&b| b == ch).count();
    if len < 3 {
        return None;
    }
    if ch == b'`' && trimmed[len..].contains('`') {
        return None;
    }
    Some((ch, len))
}

fn is_closing_fence(trimmed: &str, ch: u8, min_len: usize) -> bool {
    trimmed.len() >= min_len && trimmed.bytes().all(|b| b == ch)
}

enum Entry<'a> {
    Line { indent: usize, text: &'a str, raw: &'a str, blank_before: usize },
    Code { indent: usize, lines: Vec<String> },
}

struct Fence {
    ch: u8,
    len: usize,
    indent: usize,
    lines: Vec<String>,
}

/// Parse indented text or Markdown.
///
/// - Headings (`#` to `######`, without a list marker) open sections: what
///   follows, down to the next heading of the same or a higher level, goes
///   under them. Levels below 3 become H3 rows.
/// - Fenced code blocks (```` ``` ```` or `~~~`) keep each block in one
///   `Code` row with verbatim lines (indentation relative to the fence), without interpreting
///   headings or list markers inside them.
/// - If any line outside a fenced code block has a list marker or heading, a
///   line without a list marker is a continuation of the item above (its note)
///   when it's indented under it or follows it with no blank line in between;
///   otherwise it starts a paragraph row, which the lines right after it join.
/// - Without list markers or headings every non-code line is an item and
///   indentation alone gives the structure.
pub fn parse_text(text: &str) -> Vec<Item> {
    let mut entries: Vec<Entry<'_>> = Vec::new();
    let mut blank = 0usize;
    let mut fence: Option<Fence> = None;
    for raw_line in text.lines() {
        let raw = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let trimmed = raw.trim();
        if let Some(open) = &mut fence {
            if is_closing_fence(trimmed, open.ch, open.len) && indent_of(raw) <= open.indent + 3 {
                let indent = open.indent;
                let lines = std::mem::take(&mut open.lines);
                fence = None;
                entries.push(Entry::Code { indent, lines });
                blank = 1;
            } else {
                open.lines.push(strip_indent(raw, open.indent));
            }
            continue;
        }
        if trimmed.is_empty() {
            blank += 1;
            continue;
        }
        let indent = indent_of(raw);
        if let Some((ch, len)) = opening_fence(trimmed) {
            fence = Some(Fence { ch, len, indent, lines: Vec::new() });
            blank = 0;
            continue;
        }
        entries.push(Entry::Line { indent, text: trimmed, raw, blank_before: std::mem::take(&mut blank) });
    }
    if let Some(open) = fence.filter(|f| !f.lines.is_empty()) {
        entries.push(Entry::Code { indent: open.indent, lines: open.lines });
    }

    let markdown = entries.iter().any(|e| match e {
        Entry::Line { text, .. } => strip_marker(text).is_some() || heading(text).is_some(),
        Entry::Code { .. } => false,
    });
    let min = entries
        .iter()
        .map(|e| match e {
            Entry::Line { indent, .. } | Entry::Code { indent, .. } => *indent,
        })
        .min()
        .unwrap_or(0);

    let has_closing_math_ahead =
        |from_idx: usize| -> bool { entries[from_idx + 1..].iter().any(|e| matches!(e, Entry::Line { text, .. } if text.contains("$$"))) };

    // Items hang from `roots` by paths of child indices. `sections` are the open
    // headings (level, path); `stack` the list items (indent, path) inside the
    // innermost one, whose children new top-level items join.
    let mut roots: Vec<Item> = Vec::new();
    let mut sections: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut stack: Vec<(usize, Vec<usize>)> = Vec::new();
    // The paragraph row the last line went into, which a following line joins.
    let mut paragraph: Option<Vec<usize>> = None;
    let mut text_continues = false;
    let mut in_text_math = false;
    let mut in_note_math = false;

    fn at<'a>(roots: &'a mut [Item], path: &[usize]) -> &'a mut Item {
        let mut cur = &mut roots[path[0]];
        for &i in &path[1..] {
            cur = &mut cur.children[i];
        }
        cur
    }
    fn attach(roots: &mut Vec<Item>, parent: Option<&[usize]>, item: Item) -> Vec<usize> {
        match parent {
            Some(parent_path) => {
                let parent = at(roots, parent_path);
                parent.children.push(item);
                let mut p = parent_path.to_vec();
                p.push(parent.children.len() - 1);
                p
            }
            None => {
                roots.push(item);
                vec![roots.len() - 1]
            }
        }
    }
    let flush_pending_break = |roots: &mut [Item], stack: &[(usize, Vec<usize>)], paragraph: &Option<Vec<usize>>, tc: &mut bool| {
        if *tc {
            if let Some((_, path)) = stack.last() {
                at(roots, path).text.push('\n');
            } else if let Some(path) = paragraph {
                at(roots, path).text.push('\n');
            }
            *tc = false;
        }
    };

    for (idx, entry) in entries.iter().enumerate() {
        match entry {
            Entry::Code { indent, lines } => {
                flush_pending_break(&mut roots, &stack, &paragraph, &mut text_continues);
                in_text_math = false;
                in_note_math = false;
                let indent = *indent - min;
                while stack.last().is_some_and(|(i, _)| *i >= indent) {
                    stack.pop();
                }
                let parent = stack.last().or(sections.last()).map(|(_, p)| p.clone());
                attach(&mut roots, parent.as_deref(), Item { text: lines.clone().join("\n"), kind: BlockKind::Code, ..Default::default() });
                paragraph = None;
            }
            Entry::Line { indent: raw_indent, text: line, raw, blank_before } => {
                let indent = *raw_indent - min;

                if *blank_before > 0 && text_continues && !in_text_math {
                    flush_pending_break(&mut roots, &stack, &paragraph, &mut text_continues);
                }

                // 1. Continuation inside an unclosed `$$...$$` display math block in `item.text`.
                if in_text_math {
                    if let Some((item_indent, path)) = stack.last() {
                        let cont = if indent > *item_indent { strip_indent(raw, min + *item_indent + 2) } else { (*line).to_string() };
                        let (body, hard) = match strip_hard_break(&cont) {
                            Some(stripped) => (stripped, true),
                            None => (cont.as_str(), false),
                        };
                        let item = at(&mut roots, path);
                        for _ in 0..=*blank_before {
                            item.text.push('\n');
                        }
                        if item.kind == BlockKind::Quote {
                            if body == ">" {
                                // empty quote line inside display math
                            } else if let Some(q) = body.strip_prefix("> ") {
                                item.text.push_str(q);
                            } else {
                                item.text.push_str(body);
                            }
                        } else {
                            item.text.push_str(body);
                        }
                        let still_unclosed = has_unclosed_display_math(&item.text);
                        if still_unclosed && hard {
                            // Inside display math `\` at EOL is LaTeX (or literal), restore it!
                            item.text.push_str(&cont[body.len()..]);
                            in_text_math = has_closing_math_ahead(idx);
                            text_continues = false;
                        } else if !still_unclosed {
                            in_text_math = false;
                            text_continues = hard;
                        } else {
                            in_text_math = has_closing_math_ahead(idx);
                        }
                        continue;
                    } else if let Some(path) = paragraph.as_ref() {
                        let cont = strip_indent(raw, min);
                        let item = at(&mut roots, path);
                        for _ in 0..=*blank_before {
                            item.text.push('\n');
                        }
                        item.text.push_str(&cont);
                        in_text_math = has_unclosed_display_math(&item.text) && has_closing_math_ahead(idx);
                        if !in_text_math && *line == "$$" {
                            paragraph = None;
                        }
                        continue;
                    }
                    in_text_math = false;
                }

                // 2. Explicit hard line break continuation (`\` or `\` + `"  "`) of `item.text`.
                if text_continues {
                    if let Some((item_indent, path)) = stack.last() {
                        if indent > *item_indent || (strip_marker(line).is_none() && heading(line).is_none()) {
                            let cont = if indent > *item_indent { strip_indent(raw, min + *item_indent + 2) } else { (*line).to_string() };
                            let (body, next_tc) = match strip_hard_break(&cont) {
                                Some(s) => (s.to_string(), true),
                                None => (cont, false),
                            };
                            let item = at(&mut roots, path);
                            item.text.push('\n');
                            item.text.push_str(&body);
                            text_continues = next_tc;
                            if has_unclosed_display_math(&item.text) && has_closing_math_ahead(idx) {
                                in_text_math = true;
                            }
                            continue;
                        }
                    }
                    flush_pending_break(&mut roots, &stack, &paragraph, &mut text_continues);
                }

                // 3. Multi-line `BlockKind::Quote` continuation (`> ...` or `>`).
                if *blank_before == 0 {
                    if let Some((item_indent, path)) = stack.last() {
                        if indent > *item_indent {
                            let item = at(&mut roots, path);
                            if item.kind == BlockKind::Quote && item.note.is_empty() && (*line == ">" || line.starts_with("> ")) {
                                item.text.push('\n');
                                if let Some(q) = line.strip_prefix("> ") {
                                    item.text.push_str(q);
                                }
                                in_text_math = has_unclosed_display_math(&item.text) && has_closing_math_ahead(idx);
                                continue;
                            }
                        }
                    }
                }

                // 4. Multi-line `$$...$$` display math inside `item.note`.
                if in_note_math {
                    if let Some((item_indent, path)) = stack.last() {
                        if indent > *item_indent || (strip_marker(line).is_none() && heading(line).is_none()) {
                            let cont = if indent > *item_indent { strip_indent(raw, min + *item_indent + 2) } else { (*line).to_string() };
                            let item = at(&mut roots, path);
                            for _ in 0..=*blank_before {
                                item.note.push('\n');
                            }
                            item.note.push_str(&cont);
                            in_note_math = has_unclosed_display_math(&item.note) && has_closing_math_ahead(idx);
                            continue;
                        }
                    }
                    in_note_math = false;
                }

                if strip_marker(line).is_none() {
                    if let Some((level, title)) = heading(line) {
                        while sections.last().is_some_and(|(l, _)| *l >= level) {
                            sections.pop();
                        }
                        let (clean_title, tc) = match strip_hard_break(title) {
                            Some(s) => (s, true),
                            None => (title, false),
                        };
                        let mut item = parse_line(clean_title);
                        item.kind = [BlockKind::H1, BlockKind::H2, BlockKind::H3][level.min(3) - 1];
                        let open_math = has_unclosed_display_math(&item.text) && has_closing_math_ahead(idx);
                        let path = attach(&mut roots, sections.last().map(|(_, p)| p.as_slice()), item);
                        sections.push((level, path));
                        stack.clear();
                        paragraph = None;
                        text_continues = tc && !open_math;
                        in_text_math = open_math;
                        in_note_math = false;
                        continue;
                    }
                }
                let (is_item, content, numbered) = match strip_marker(line) {
                    Some(rest) => (true, rest, line.starts_with(|c: char| c.is_ascii_digit())),
                    None => (!markdown, *line, false),
                };
                if !is_item {
                    if let Some(path) = paragraph.as_ref().filter(|_| *blank_before == 0) {
                        let item = at(&mut roots, path);
                        item.text.push(' ');
                        item.text.push_str(line);
                        in_text_math = has_unclosed_display_math(&item.text) && has_closing_math_ahead(idx);
                        continue;
                    }
                    if let Some((item_indent, path)) = stack.last() {
                        if indent > *item_indent || *blank_before == 0 {
                            let item = at(&mut roots, path);
                            if !item.note.is_empty() {
                                for _ in 0..(*blank_before).max(1) {
                                    item.note.push('\n');
                                }
                            }
                            item.note.push_str(line);
                            in_note_math = has_unclosed_display_math(&item.note) && has_closing_math_ahead(idx);
                            continue;
                        }
                    }
                    // A paragraph row of its own, ending any open list.
                    let mut item = parse_line(content);
                    if item.kind == BlockKind::Bullet {
                        item.kind = BlockKind::Paragraph;
                    }
                    let open_math = has_unclosed_display_math(&item.text) && has_closing_math_ahead(idx);
                    stack.clear();
                    paragraph = Some(attach(&mut roots, sections.last().map(|(_, p)| p.as_slice()), item));
                    in_text_math = open_math;
                    in_note_math = false;
                    continue;
                }
                let raw_trimmed_start = raw.trim_start();
                let raw_after_marker = strip_marker(raw_trimmed_start).unwrap_or(raw_trimmed_start);
                let (clean_content, tc) = match strip_hard_break(raw_after_marker) {
                    Some(s) => (s, true),
                    None => (content, false),
                };
                let mut item = parse_line(clean_content);
                if numbered && item.kind == BlockKind::Bullet {
                    item.kind = BlockKind::Numbered;
                }
                if item.kind == BlockKind::Image {
                    text_continues = false;
                    in_text_math = false;
                } else if has_unclosed_display_math(raw_after_marker) && has_closing_math_ahead(idx) {
                    // Preserve literal trailing `\` on line 0 when line 0 opened an unclosed `$$...`!
                    item = parse_line(content);
                    if numbered && item.kind == BlockKind::Bullet {
                        item.kind = BlockKind::Numbered;
                    }
                    text_continues = false;
                    in_text_math = true;
                } else {
                    text_continues = tc;
                    in_text_math = false;
                }
                in_note_math = false;
                while stack.last().is_some_and(|(i, _)| *i >= indent) {
                    stack.pop();
                }
                let parent = stack.last().or(sections.last()).map(|(_, p)| p.clone());
                let path = attach(&mut roots, parent.as_deref(), item);
                stack.push((indent, path.clone()));
                if !markdown && in_text_math {
                    // Plain non-markdown standalone `$$\n...\n$$` also stays in this single node!
                }
                paragraph = None;
            }
        }
    }
    flush_pending_break(&mut roots, &stack, &paragraph, &mut text_continues);
    roots
}

fn parse_line(s: &str) -> Item {
    let mut it = Item::default();
    // `![caption](path)` alone on the line: an image (the app reads the file).
    if let Some(rest) = s.strip_prefix("![") {
        if let Some((caption, after)) = rest.split_once("](") {
            if let Some(path) = after.strip_suffix(')').filter(|p| !p.is_empty() && !p.contains(char::is_whitespace)) {
                it.kind = BlockKind::Image;
                it.text = caption.to_string();
                it.image = path.to_string();
                return it;
            }
        }
    }
    let mut s = s;
    // Flowie has three heading levels: deeper ones become H3.
    if s == ">" {
        it.kind = BlockKind::Quote;
        return it;
    }
    for (prefix, kind) in [
        ("###### ", BlockKind::H3),
        ("##### ", BlockKind::H3),
        ("#### ", BlockKind::H3),
        ("### ", BlockKind::H3),
        ("## ", BlockKind::H2),
        ("# ", BlockKind::H1),
        ("> ", BlockKind::Quote),
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            it.kind = kind;
            s = rest;
            break;
        }
    }
    if let Some(rest) = s.strip_prefix("[ ] ") {
        it.kind = BlockKind::Todo;
        s = rest;
    } else if let Some(rest) = s.strip_prefix("[x] ").or_else(|| s.strip_prefix("[X] ")) {
        it.kind = BlockKind::Todo;
        it.completed = true;
        s = rest;
    }
    if s.len() > 4 && s.starts_with("~~") && s.ends_with("~~") && !s[2..s.len() - 2].contains("~~") {
        it.completed = true;
        s = &s[2..s.len() - 2];
    }
    it.text = s.to_string();
    it
}
