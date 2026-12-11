//! Markdown and indented plain-text outline parsing and serialization.

use std::borrow::Cow;
use std::ops::Range;

use std::fmt::Display;

use crate::{BlockKind, Document, Item, Mode, Tags};

const COLOR_NAMES: [&str; 7] = ["red", "orange", "yellow", "green", "blue", "purple", "gray"];

/// Serialize `items` as a Markdown-compatible 2-space indented outline list.
///
/// Notes are emitted as indented continuation lines without a list marker; multi-line item bodies
/// use CommonMark hard line breaks (`\` or two trailing spaces), except inside fenced code blocks,
/// multi-line blockquotes, and left-aligned fenced display math (`$$…$$`).
pub fn to_markdown<Id: Display>(items: &[Item<Id>]) -> String {
    let mut out = String::new();
    for item in items {
        write_md(item, 0, &mut out);
    }
    out
}

/// Format a stored image name for Markdown export: content-addressed 64-hex SHA-256 filenames
/// (`<64-hex>.<ext>`) map to `images/<name>`, while external URLs and custom paths stay verbatim.
pub fn image_path(name: &str) -> String {
    if is_stored_image_name(name) {
        format!("images/{name}")
    } else {
        name.to_string()
    }
}

fn is_stored_image_name(name: &str) -> bool {
    let Some((hash, ext)) = name.split_once('.') else { return false };
    hash.len() == 64
        && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && matches!(ext, "png" | "jpg" | "gif" | "webp" | "svg")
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

fn find_unescaped_double_dollar(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'$' && bytes[i + 1] == b'$' {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// True when `s` contains an unclosed `$$` display-math delimiter.
fn has_unclosed_display_math(s: &str) -> bool {
    if !s.contains("$$") {
        return false;
    }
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
            if let Some(end) = find_unescaped_double_dollar(after) {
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
                let line_slice = &after[..line_end];
                let mut rel = 0;
                let mut closed = None;
                while rel < line_slice.len() {
                    let sub = &line_slice[rel..];
                    let ch = sub.chars().next().unwrap();
                    if ch == '\\' {
                        rel += 1 + sub[1..].chars().next().map_or(0, char::len_utf8);
                        continue;
                    }
                    if ch == '$' {
                        if rel > 0 && !line_slice[..rel].ends_with(char::is_whitespace) {
                            closed = Some(rel);
                        }
                        break;
                    }
                    rel += ch.len_utf8();
                }
                if let Some(rel_close) = closed {
                    i += 1 + rel_close + 1;
                    continue;
                }
            }
        }
        i += c.len_utf8();
    }
    false
}

/// Check whether `line` (already stripped to the node content's left boundary) opens a
/// multi-line fenced display-math block (`$$…$$`).
///
/// Returns:
/// - `Some(true)` for a pure opening fence (`$$` with only optional trailing whitespace),
/// - `Some(false)` for a compact left-aligned opener (`$$\begin{aligned}…` that starts with `$$`
///   and remains unclosed at the end of `line`),
/// - `None` if `line` does not start with `$$` or already closes its `$$` on the same line.
fn check_open_display_math(line: &str) -> Option<bool> {
    if !line.starts_with("$$") {
        return None;
    }
    if line.trim_end() == "$$" {
        return Some(true);
    }
    has_unclosed_display_math(line).then_some(false)
}

fn ends_with_unescaped_double_dollar(s: &str) -> bool {
    let Some(before) = s.strip_suffix("$$") else { return false };
    trailing_backslashes(before).is_multiple_of(2)
}

/// Whether a multi-line `text` snippet is a single left-aligned fenced display-math block
/// (`$$…$$`) rather than multiple outline bullets or prose paragraphs.
///
/// Rules (Option 1):
/// 1. The first non-empty line must be left-aligned at the snippet's minimum indentation and start
///    with an unclosed `$$` delimiter.
/// 2. Blank lines or lines beginning with list markers (`- `, `* `, `+ `, `• `, `1. `) / headings
///    are permitted inside the block **only** when both the opening and closing delimiters are
///    standalone `$$` fence lines aligned at the snippet's left margin.
/// 3. Compact multi-line blocks (`$$\begin{aligned}\n…\n\end{aligned}$$`) are recognized when no
///    internal blank lines, headings, or list-marker lines appear and the final line ends with
///    unescaped `$$`.
/// 4. No earlier line may prematurely close the `$$` block before the final non-empty line.
pub fn is_fenced_display_math_block(text: &str) -> bool {
    let trimmed_outer = text.trim_matches(['\r', '\n']);
    if !trimmed_outer.contains(['\r', '\n']) {
        let t = trimmed_outer.trim();
        return t.len() > 4 && t.starts_with("$$") && ends_with_unescaped_double_dollar(t) && !has_unclosed_display_math(t);
    }

    let raw_lines: Vec<&str> = trimmed_outer.lines().map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let Some(min_indent) = raw_lines.iter().filter(|l| !l.trim().is_empty()).map(|l| indent_of(l)).min() else {
        return false;
    };
    let first_raw = raw_lines[0];
    let last_raw = *raw_lines.last().unwrap();
    if indent_of(first_raw) != min_indent {
        return false;
    }
    let first = first_raw.trim();
    let Some(pure_open) = check_open_display_math(first) else {
        return false;
    };

    let mut saw_blank = false;
    let mut saw_marker = false;
    for &mid_raw in &raw_lines[1..raw_lines.len() - 1] {
        let mid = mid_raw.trim();
        if mid.is_empty() {
            if !pure_open {
                return false;
            }
            saw_blank = true;
            continue;
        }
        if opening_fence(mid).is_some() || heading(mid).is_some() {
            return false;
        }
        if strip_marker(mid).is_some() {
            if !pure_open {
                return false;
            }
            saw_marker = true;
        }
        if find_unescaped_double_dollar(mid).is_some() {
            return false;
        }
    }

    let last = last_raw.trim();
    if last.is_empty() || opening_fence(last).is_some() || heading(last).is_some() || strip_marker(last).is_some() {
        return false;
    }
    let valid_close = if saw_blank || saw_marker {
        pure_open && last == "$$" && indent_of(last_raw) == min_indent
    } else {
        (last == "$$" && indent_of(last_raw) == min_indent) || ends_with_unescaped_double_dollar(last)
    };
    if !valid_close {
        return false;
    }
    !has_unclosed_display_math(trimmed_outer)
}

/// Line index ranges `open_line..close_line` in `it.text` that form valid Option 1 fenced
/// display-math blocks and therefore round-trip without trailing `\` hard breaks.
fn fenced_math_line_spans(lines: &[&str]) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    let mut l = 0;
    while l + 1 < lines.len() {
        let open_line = lines[l];
        let Some(pure_open) = check_open_display_math(open_line) else {
            l += 1;
            continue;
        };
        let mut saw_blank = false;
        let mut saw_marker = false;
        let mut matched_end = None;
        for (offset, &cand_raw) in lines[l + 1..].iter().enumerate() {
            let m = l + 1 + offset;
            let cand = cand_raw.trim();
            if cand.is_empty() {
                if !pure_open {
                    break;
                }
                saw_blank = true;
                continue;
            }
            if opening_fence(cand).is_some() || heading(cand).is_some() {
                break;
            }
            if strip_marker(cand).is_some() {
                if !pure_open {
                    break;
                }
                saw_marker = true;
                if find_unescaped_double_dollar(cand).is_some() {
                    break;
                }
                continue;
            }
            if find_unescaped_double_dollar(cand).is_some() {
                let valid_close = if saw_blank || saw_marker {
                    pure_open && cand_raw.trim_end() == "$$"
                } else {
                    cand_raw.trim_end() == "$$" || ends_with_unescaped_double_dollar(cand)
                };
                if valid_close {
                    let joined = lines[l..=m].join("\n");
                    if !has_unclosed_display_math(&joined) {
                        matched_end = Some(m);
                    }
                }
                break;
            }
        }
        if let Some(m) = matched_end {
            spans.push(l..m);
            l = m + 1;
        } else {
            l += 1;
        }
    }
    spans
}

fn write_md<Id: Display>(it: &Item<Id>, depth: usize, out: &mut String) {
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
    // A mirror that arrived through OPML only lives in `mirror_of`; write it as a tag so the
    // Markdown export (and a re-import) keeps it.
    let mirror = it.tags.mirror.clone().or_else(|| it.mirror_of.as_ref().map(|id| id.to_string()));
    let mut suffix = tags_suffix(&it.tags, mirror, it.kind, it.text.is_empty());
    // A body line ending in an odd number of backslashes uses a two-space hard break, which the
    // tag block would swallow; drop the tags rather than corrupt the body.
    if !suffix.is_empty() && it.text.split('\n').next().is_some_and(|first| trailing_backslashes(first) % 2 == 1) {
        suffix.clear();
    }
    if it.kind == BlockKind::Image {
        out.push_str(&format!("- ![{}]({}){suffix}\n", it.text.replace(['[', ']'], "").replace('\n', " "), image_path(&it.image)));
    } else {
        let lines: Vec<&str> = it.text.split('\n').collect();
        let math_line_spans = if it.kind != BlockKind::Code && lines.len() > 1 && it.text.contains("$$") {
            fenced_math_line_spans(&lines)
        } else {
            Vec::new()
        };
        let escaped = escape_text_tags(lines[0]);
        let first = escaped.as_ref();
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
        if first.is_empty() {
            out.pop();
        }
        out.push_str(&suffix);
        for i in 0..lines.len() - 1 {
            let in_math = math_line_spans.iter().any(|r| r.contains(&i));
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
                // Preserve clean blank lines inside fenced `$$...$$` display math.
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

/// Strip inline Markdown syntax markers (`**bold**`, `*italic*`, `_italic_`, `~~strike~~`,
/// `==highlight==`, `` `code` ``, `[label](url)`, `{color}…{/}`, and `\` escapes), leaving plain
/// readable text while preserving math (`$…$`), tags (`#tag`), mentions (`@user`), and bare URLs.
pub fn strip_inline_markup(s: &str) -> Cow<'_, str> {
    if !s.bytes().any(|b| matches!(b, b'\\' | b'`' | b'[' | b'*' | b'_' | b'~' | b'=' | b'{')) {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut bold = false;
    let mut italic = false;
    let mut strike = false;
    let mut highlight = false;
    let mut color_open = false;
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        let c = rest.chars().next().unwrap();
        let prev = s[..i].chars().next_back();
        if c == '\\' {
            if let Some(n) = rest[1..].chars().next() {
                if "$*_`[]#@~\\={".contains(n) {
                    out.push(n);
                    i += 1 + n.len_utf8();
                    continue;
                }
            }
        }
        if let Some(after) = rest.strip_prefix("$$") {
            if let Some(end) = after.find("$$") {
                if end > 0 {
                    let span = 2 + end + 2;
                    out.push_str(&rest[..span]);
                    i += span;
                    continue;
                }
            }
        }
        if c == '$' {
            let after = &rest[1..];
            if !after.starts_with(char::is_whitespace) && !after.starts_with('$') {
                let mut rel = 0;
                let mut closed = None;
                while rel < after.len() {
                    let sub = &after[rel..];
                    let ch = sub.chars().next().unwrap();
                    if ch == '\\' {
                        rel += 1 + sub[1..].chars().next().map_or(0, char::len_utf8);
                        continue;
                    }
                    if ch == '$' {
                        let next = sub[1..].chars().next();
                        if rel > 0 && !after[..rel].ends_with(char::is_whitespace) && next.is_none_or(|n| !n.is_ascii_digit()) {
                            closed = Some(rel);
                        }
                        break;
                    }
                    rel += ch.len_utf8();
                }
                if let Some(end) = closed {
                    let span = 1 + end + 1;
                    out.push_str(&rest[..span]);
                    i += span;
                    continue;
                }
            }
        }
        if c == '`' {
            if let Some(end) = rest[1..].find('`') {
                if end > 0 {
                    out.push_str(&rest[1..1 + end]);
                    i += 2 + end;
                    continue;
                }
            }
        }
        if c == '[' {
            if let Some((label_end, url_end)) = find_markdown_link(rest) {
                out.push_str(&rest[1..label_end]);
                i += url_end + 1;
                continue;
            }
        }
        if (rest.starts_with("http://") || rest.starts_with("https://")) && prev.is_none_or(|ch| !is_word_char(ch)) {
            let mut len = rest.find(|ch: char| ch.is_whitespace() || "<>\"".contains(ch)).unwrap_or(rest.len());
            while len > 0 && ".,;:!?)".contains(rest[..len].chars().next_back().unwrap()) {
                len -= 1;
            }
            out.push_str(&rest[..len]);
            i += len;
            continue;
        }
        if rest.starts_with("==") && (highlight || rest[2..].contains("==")) {
            highlight = !highlight;
            i += 2;
            continue;
        }
        if c == '{' {
            if color_open && rest.starts_with("{/}") {
                color_open = false;
                i += 3;
                continue;
            }
            if !color_open {
                if let Some(close) = rest.find('}') {
                    let name = &rest[1..close];
                    if COLOR_NAMES.contains(&name) && rest[close..].contains("{/}") {
                        color_open = true;
                        i += close + 1;
                        continue;
                    }
                }
            }
        }
        if rest.starts_with("**") && (bold || rest[2..].contains("**")) {
            bold = !bold;
            i += 2;
            continue;
        }
        if rest.starts_with("~~") && (strike || rest[2..].contains("~~")) {
            strike = !strike;
            i += 2;
            continue;
        }
        if c == '*' || c == '_' {
            let next = rest[1..].chars().next();
            let can_open = !italic
                && next.is_some_and(|n| !n.is_whitespace() && n != c)
                && (c == '*' || prev.is_none_or(|ch| !is_word_char(ch)))
                && rest[1..].contains(c);
            let can_close = italic && prev.is_some_and(|ch| !ch.is_whitespace()) && (c == '*' || next.is_none_or(|ch| !is_word_char(ch)));
            if can_open || can_close {
                italic = !italic;
                i += 1;
                continue;
            }
        }
        out.push(c);
        i += c.len_utf8();
    }
    Cow::Owned(out)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn find_markdown_link(s: &str) -> Option<(usize, usize)> {
    let mut depth = 0i32;
    let mut label_end = None;
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        let c = rest.chars().next()?;
        if c == '\\' {
            i += 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
            continue;
        }
        if c == '[' {
            depth += 1;
        } else if c == ']' {
            depth -= 1;
            if depth == 0 {
                label_end = Some(i);
                break;
            }
        }
        i += c.len_utf8();
    }
    let le = label_end?;
    let after = s.get(le + 1..)?;
    if !after.starts_with('(') {
        return None;
    }
    let mut paren = 0i32;
    let mut j = le + 1;
    while j < s.len() {
        let rest = &s[j..];
        let c = rest.chars().next()?;
        if c == '\\' {
            j += 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
            continue;
        }
        if c == '(' {
            paren += 1;
        } else if c == ')' {
            paren -= 1;
            if paren == 0 {
                return Some((le, j));
            }
        } else if c.is_whitespace() {
            return None;
        }
        j += c.len_utf8();
    }
    None
}

/// Export `items` as tab-indented plain text without bullet markers, stripping inline formatting
/// markers on non-code blocks via [`strip_inline_markup`].
pub fn to_plain_text<Id>(items: &[Item<Id>]) -> String {
    to_plain_text_with(items, strip_inline_markup)
}

/// Export `items` as tab-indented plain text using a caller-supplied inline markup stripper for
/// non-[`BlockKind::Code`] items.
pub fn to_plain_text_with<Id, F>(items: &[Item<Id>], mut strip_inline: F) -> String
where
    F: for<'a> FnMut(&'a str) -> Cow<'a, str>,
{
    fn walk<Id, F>(it: &Item<Id>, depth: usize, strip: &mut F, out: &mut String)
    where
        F: for<'a> FnMut(&'a str) -> Cow<'a, str>,
    {
        let text: Cow<'_, str> = if it.kind == BlockKind::Code { Cow::Borrowed(&it.text) } else { strip(&it.text) };
        for line in text.split('\n') {
            out.push_str(&"\t".repeat(depth));
            out.push_str(line);
            out.push('\n');
        }
        for k in &it.children {
            walk(k, depth + 1, strip, out);
        }
    }
    let mut out = String::new();
    for it in items {
        walk(it, 0, &mut strip_inline, &mut out);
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
    let digits = s.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits < 4 {
        let rest = &s[digits..];
        if let Some(r) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return Some(r);
        }
    }
    None
}

/// A Markdown ATX heading line (`# Title` to `###### Title`, without a list marker):
/// `(level, title)`.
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

#[derive(Clone, Copy)]
enum MathScope {
    /// Inside a list item (or `!markdown` indented item) at `item_indent` (`B = item_indent + 2`).
    Item { item_indent: usize, is_quote: bool },
    /// Inside an unindented top-level Markdown paragraph (`B = 0`).
    Paragraph,
}

/// Parse indented plain text or Markdown into a tree of [`Item`]s.
///
/// - **Headings** (`#` to `######`, without a list marker) open sections: subsequent content down
///   to the next heading of the same or a higher level attaches under them. Levels deeper than 3
///   map to [`BlockKind::H3`].
/// - **Fenced code blocks** (```` ``` ```` or `~~~`) keep each block in one [`BlockKind::Code`]
///   item with verbatim lines (indentation relative to the opening fence).
/// - **Left-aligned fenced display math** (`$$…$$`, Option 1): an opening `$$` left-aligned at the
///   item's content column merges lines down to its matching closing `$$` within the same item
///   scope. Internal blank lines or lines starting with `- ` / `* ` / `1. ` are allowed only when
///   both the opening and closing delimiters are standalone `$$` fence lines; mid-line `$$`
///   literals never cross into sibling or child items.
/// - **Markdown lists & notes**: when any line outside a code fence has a list marker or heading,
///   an unbulleted line indented under an item (or immediately following it with no blank line)
///   joins its `note`; otherwise it starts a [`BlockKind::Paragraph`] item.
/// - **Plain indented text**: when no list markers or headings appear anywhere in the document,
///   every non-code line is an item and indentation alone defines the hierarchy.
pub fn parse_text<Id>(text: &str) -> Vec<Item<Id>> {
    parse_document(text).items
}

/// Front matter keys that turn a leading `---` block into Outline MD front matter rather than
/// an ordinary paragraph.
const FRONT_MATTER_KEYS: [&str; 2] = ["outline-md", "mode"];

/// Parse an Outline MD document: optional `---` front matter (`outline-md: 1`, `mode: patch`)
/// followed by items. Without front matter this is an insert document and `parse_text` behaviour.
pub fn parse_document<Id>(text: &str) -> Document<Id> {
    let (mode, body) = split_front_matter(text);
    Document { mode, items: parse_body(body) }
}

/// Split leading `---` front matter, when it declares an Outline MD key.
fn split_front_matter(text: &str) -> (Mode, &str) {
    let rest = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n"));
    let Some(rest) = rest else { return (Mode::Insert, text) };
    let mut offset = 0usize;
    let mut mode = Mode::Insert;
    let mut ours = false;
    for line in rest.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']).trim();
        offset += line.len();
        if trimmed == "---" {
            if !ours {
                return (Mode::Insert, text);
            }
            return (mode, &rest[offset..]);
        }
        let Some((key, value)) = trimmed.split_once(':') else { continue };
        let (key, value) = (key.trim(), value.trim());
        if FRONT_MATTER_KEYS.contains(&key) {
            ours = true;
        }
        if key == "mode" && value.eq_ignore_ascii_case("patch") {
            mode = Mode::Patch;
        }
    }
    (Mode::Insert, text)
}

fn parse_body<Id>(text: &str) -> Vec<Item<Id>> {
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

    // Scoped Option 1 lookahead: finds the exact closing entry index `j > from_idx` within the
    // current item's indentation container. Every unescaped `$$` either closes the block or
    // rejects it, so lookaheads across the entire document are disjoint (`O(N)` worst-case).
    let find_fenced_math_close = |from_idx: usize, scope: MathScope, pure_open: bool| -> Option<usize> {
        let mut saw_blank = false;
        let mut saw_list_marker = false;
        for (offset, entry) in entries[from_idx + 1..].iter().enumerate() {
            let j = from_idx + 1 + offset;
            match entry {
                Entry::Code { .. } => return None,
                Entry::Line { indent: raw_j, text: line_j, blank_before, .. } => {
                    let j_indent = *raw_j - min;
                    if *blank_before > 0 {
                        if !pure_open {
                            return None;
                        }
                        saw_blank = true;
                    }
                    match scope {
                        MathScope::Item { item_indent, is_quote } => {
                            if j_indent < item_indent {
                                return None;
                            }
                            if markdown {
                                if heading(line_j).is_some() {
                                    return None;
                                }
                                if j_indent == item_indent && strip_marker(line_j).is_some() {
                                    return None;
                                }
                            }
                            let eff = if is_quote && j_indent > item_indent {
                                if *line_j == ">" {
                                    ""
                                } else {
                                    line_j.strip_prefix("> ").unwrap_or(line_j)
                                }
                            } else {
                                *line_j
                            };
                            if markdown && j_indent > item_indent && strip_marker(eff).is_some() {
                                if !pure_open {
                                    return None;
                                }
                                saw_list_marker = true;
                                if find_unescaped_double_dollar(eff).is_some() {
                                    return None;
                                }
                                continue;
                            }
                            if find_unescaped_double_dollar(eff).is_some() {
                                let aligned_pure = eff == "$$"
                                    && (j_indent == item_indent + 2 || (j_indent == item_indent && strip_marker(line_j).is_none()));
                                let valid = if saw_blank || saw_list_marker {
                                    pure_open && aligned_pure
                                } else {
                                    aligned_pure || (strip_marker(eff).is_none() && ends_with_unescaped_double_dollar(eff))
                                };
                                return valid.then_some(j);
                            }
                        }
                        MathScope::Paragraph => {
                            if heading(line_j).is_some() {
                                return None;
                            }
                            if markdown && strip_marker(line_j).is_some() {
                                if !pure_open {
                                    return None;
                                }
                                saw_list_marker = true;
                                if find_unescaped_double_dollar(line_j).is_some() {
                                    return None;
                                }
                                continue;
                            }
                            if find_unescaped_double_dollar(line_j).is_some() {
                                let aligned_pure = *line_j == "$$" && j_indent == 0;
                                let valid = if saw_blank || saw_list_marker {
                                    pure_open && aligned_pure
                                } else {
                                    aligned_pure || ends_with_unescaped_double_dollar(line_j)
                                };
                                return valid.then_some(j);
                            }
                        }
                    }
                }
            }
        }
        None
    };

    let mut roots: Vec<Item<Id>> = Vec::new();
    let mut sections: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut stack: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut paragraph: Option<Vec<usize>> = None;
    let mut text_continues = false;
    let mut text_math_until: Option<usize> = None;
    let mut note_math_until: Option<usize> = None;

    fn at<'a, Id>(roots: &'a mut [Item<Id>], path: &[usize]) -> &'a mut Item<Id> {
        let mut cur = &mut roots[path[0]];
        for &i in &path[1..] {
            cur = &mut cur.children[i];
        }
        cur
    }
    fn attach<Id>(roots: &mut Vec<Item<Id>>, parent: Option<&[usize]>, item: Item<Id>) -> Vec<usize> {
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
    let flush_pending_break = |roots: &mut [Item<Id>], stack: &[(usize, Vec<usize>)], paragraph: &Option<Vec<usize>>, tc: &mut bool| {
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
                text_math_until = None;
                note_math_until = None;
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

                if *blank_before > 0 && text_continues && text_math_until.is_none() {
                    flush_pending_break(&mut roots, &stack, &paragraph, &mut text_continues);
                }

                // 1. Continuation inside a verified left-aligned `$$...$$` fenced math block in `item.text`.
                if let Some(close_idx) = text_math_until {
                    if let Some((item_indent, path)) = stack.last().cloned() {
                        let cont = if indent > item_indent { strip_indent(raw, min + item_indent + 2) } else { (*line).to_string() };
                        let (body, hard) = match strip_hard_break(&cont) {
                            Some(stripped) => (stripped, true),
                            None => (cont.as_str(), false),
                        };
                        let item = at(&mut roots, &path);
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
                        if idx < close_idx {
                            if hard {
                                item.text.push_str(&cont[body.len()..]);
                            }
                        } else {
                            text_math_until = None;
                            text_continues = hard;
                        }
                        continue;
                    } else if let Some(path) = paragraph.as_ref() {
                        let cont = strip_indent(raw, min);
                        let item = at(&mut roots, path);
                        for _ in 0..=*blank_before {
                            item.text.push('\n');
                        }
                        item.text.push_str(&cont);
                        if idx >= close_idx {
                            text_math_until = None;
                            if *line == "$$" {
                                paragraph = None;
                            }
                        }
                        continue;
                    }
                    text_math_until = None;
                }

                // 2. Explicit hard line break continuation (`\` or `\` + `"  "`) of `item.text`.
                if text_continues {
                    if let Some((item_indent, path)) = stack.last().cloned() {
                        if indent > item_indent || (strip_marker(line).is_none() && heading(line).is_none()) {
                            let cont = if indent > item_indent { strip_indent(raw, min + item_indent + 2) } else { (*line).to_string() };
                            let (body, next_tc) = match strip_hard_break(&cont) {
                                Some(s) => (s.to_string(), true),
                                None => (cont.clone(), false),
                            };
                            let item = at(&mut roots, &path);
                            let is_quote = item.kind == BlockKind::Quote;
                            if let Some(pure_open) = check_open_display_math(&cont) {
                                if let Some(close_idx) = find_fenced_math_close(idx, MathScope::Item { item_indent, is_quote }, pure_open) {
                                    item.text.push('\n');
                                    item.text.push_str(&cont);
                                    text_continues = false;
                                    text_math_until = Some(close_idx);
                                    continue;
                                }
                            }
                            item.text.push('\n');
                            item.text.push_str(&body);
                            text_continues = next_tc;
                            continue;
                        }
                    }
                    flush_pending_break(&mut roots, &stack, &paragraph, &mut text_continues);
                }

                // 3. Multi-line `BlockKind::Quote` continuation (`> ...` or `>`).
                if *blank_before == 0 {
                    if let Some((item_indent, path)) = stack.last().cloned() {
                        if indent > item_indent {
                            let item = at(&mut roots, &path);
                            if item.kind == BlockKind::Quote && item.note.is_empty() && (*line == ">" || line.starts_with("> ")) {
                                item.text.push('\n');
                                let q_body = line.strip_prefix("> ").unwrap_or("");
                                item.text.push_str(q_body);
                                if indent == item_indent + 2 {
                                    if let Some(pure_open) = check_open_display_math(q_body) {
                                        text_math_until =
                                            find_fenced_math_close(idx, MathScope::Item { item_indent, is_quote: true }, pure_open);
                                    }
                                }
                                continue;
                            }
                        }
                    }
                }

                // 4. Multi-line fenced `$$...$$` display math inside `item.note`.
                if let Some(close_idx) = note_math_until {
                    if let Some((item_indent, path)) = stack.last().cloned() {
                        let cont = if indent > item_indent { strip_indent(raw, min + item_indent + 2) } else { (*line).to_string() };
                        let item = at(&mut roots, &path);
                        for _ in 0..=*blank_before {
                            item.note.push('\n');
                        }
                        item.note.push_str(&cont);
                        if idx >= close_idx {
                            note_math_until = None;
                        }
                        continue;
                    }
                    note_math_until = None;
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
                        let path = attach(&mut roots, sections.last().map(|(_, p)| p.as_slice()), item);
                        sections.push((level, path));
                        stack.clear();
                        paragraph = None;
                        text_continues = tc;
                        text_math_until = None;
                        note_math_until = None;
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
                        if indent == 0 {
                            if let Some(pure_open) = check_open_display_math(line) {
                                if let Some(close_idx) = find_fenced_math_close(idx, MathScope::Paragraph, pure_open) {
                                    item.text.push('\n');
                                    item.text.push_str(line);
                                    text_math_until = Some(close_idx);
                                    continue;
                                }
                            }
                        }
                        item.text.push(' ');
                        item.text.push_str(line);
                        continue;
                    }
                    if let Some((item_indent, path)) = stack.last().cloned() {
                        if indent > item_indent || *blank_before == 0 {
                            let item = at(&mut roots, &path);
                            if !item.note.is_empty() {
                                for _ in 0..(*blank_before).max(1) {
                                    item.note.push('\n');
                                }
                            }
                            // `read` renders notes as `> line`; accept that marker so its output is
                            // valid input. A quote bullet keeps `>` for its own continuation lines.
                            if item.kind != BlockKind::Quote {
                                item.note.push_str(line.strip_prefix("> ").unwrap_or(line));
                                continue;
                            }
                            item.note.push_str(line);
                            if indent == item_indent + 2 || indent == item_indent {
                                if let Some(pure_open) = check_open_display_math(line) {
                                    note_math_until =
                                        find_fenced_math_close(idx, MathScope::Item { item_indent, is_quote: false }, pure_open);
                                }
                            }
                            continue;
                        }
                    }
                    // A paragraph row of its own, ending any open list.
                    let mut item = parse_line(content);
                    if item.kind == BlockKind::Bullet {
                        item.kind = BlockKind::Paragraph;
                    }
                    let math_until = if indent == 0 {
                        check_open_display_math(&item.text)
                            .and_then(|pure_open| find_fenced_math_close(idx, MathScope::Paragraph, pure_open))
                    } else {
                        None
                    };
                    stack.clear();
                    paragraph = Some(attach(&mut roots, sections.last().map(|(_, p)| p.as_slice()), item));
                    text_math_until = math_until;
                    note_math_until = None;
                    continue;
                }
                let raw_trimmed_start = raw.trim_start();
                let raw_after_marker = strip_marker(raw_trimmed_start).unwrap_or(raw_trimmed_start);
                let unstripped_item = parse_line(content);
                if unstripped_item.kind != BlockKind::Image {
                    if let Some(pure_open) = check_open_display_math(&unstripped_item.text) {
                        let is_quote = unstripped_item.kind == BlockKind::Quote;
                        if let Some(close_idx) = find_fenced_math_close(idx, MathScope::Item { item_indent: indent, is_quote }, pure_open) {
                            let mut item = unstripped_item;
                            if numbered && item.kind == BlockKind::Bullet {
                                item.kind = BlockKind::Numbered;
                            }
                            text_continues = false;
                            text_math_until = Some(close_idx);
                            note_math_until = None;
                            while stack.last().is_some_and(|(i, _)| *i >= indent) {
                                stack.pop();
                            }
                            let parent = stack.last().or(sections.last()).map(|(_, p)| p.clone());
                            let path = attach(&mut roots, parent.as_deref(), item);
                            stack.push((indent, path));
                            paragraph = None;
                            continue;
                        }
                    }
                }
                let (clean_content, tc) = match strip_hard_break(raw_after_marker) {
                    Some(s) => (s, true),
                    None => (content, false),
                };
                let mut item = parse_line(clean_content);
                if numbered && item.kind == BlockKind::Bullet {
                    item.kind = BlockKind::Numbered;
                }
                text_continues = if item.kind == BlockKind::Image { false } else { tc };
                text_math_until = None;
                note_math_until = None;
                while stack.last().is_some_and(|(i, _)| *i >= indent) {
                    stack.pop();
                }
                let parent = stack.last().or(sections.last()).map(|(_, p)| p.clone());
                let path = attach(&mut roots, parent.as_deref(), item);
                stack.push((indent, path));
                paragraph = None;
            }
        }
    }
    flush_pending_break(&mut roots, &stack, &paragraph, &mut text_continues);
    roots
}

/// Split a `[…]` tag block off a bullet's first line.
///
/// Returns the body without the block and the parsed [`Tags`]. Anything that is not a
/// well-formed block from the closed vocabulary is left verbatim, so ordinary text ending in
/// `[1]`, `[note]`, `[id:见上]` or a link never loses characters. `\\[star]` escapes a block.
fn split_tags(s: &str) -> (Cow<'_, str>, Tags) {
    if let Some((body, tags)) = trailing_tags(s) {
        return (Cow::Borrowed(body), tags);
    }
    if let Some((body, tags)) = leading_tags(s) {
        return (Cow::Borrowed(body), tags);
    }
    if let Some(body) = escaped_block(s) {
        return (Cow::Owned(body), Tags::default());
    }
    (Cow::Borrowed(s), Tags::default())
}

/// A `[…]` block at the end of the line (canonical form).
fn trailing_tags(s: &str) -> Option<(&str, Tags)> {
    let body = s.strip_suffix(']')?;
    let open = body.rfind('[')?;
    let before = &body[..open];
    if !before.is_empty() && !before.ends_with(char::is_whitespace) {
        return None;
    }
    let block = &body[open + 1..];
    if block.contains(['[', ']']) || is_protected_at(s, open) {
        return None;
    }
    Some((before.trim_end(), parse_tag_block(block)?))
}

/// A `[…]` block at the start of the line, followed by whitespace or nothing (patch-friendly form).
fn leading_tags(s: &str) -> Option<(&str, Tags)> {
    let rest = s.strip_prefix('[')?;
    let close = rest.find(']')?;
    let after = &rest[close + 1..];
    if !after.is_empty() && !after.starts_with(char::is_whitespace) {
        return None;
    }
    let block = &rest[..close];
    if block.contains(['[', ']']) {
        return None;
    }
    Some((after.trim_start(), parse_tag_block(block)?))
}

/// `\\[star]` keeps a tag-shaped group as text: the backslash goes, everything else stays.
fn escaped_block(s: &str) -> Option<String> {
    let blocked = |at: usize, block: &str| s[..at].ends_with('\\') && !s[..at].ends_with("\\\\") && parse_tag_block(block).is_some();
    let drop_escape = |at: usize| {
        let mut out = String::with_capacity(s.len() - 1);
        out.push_str(&s[..at - 1]);
        out.push_str(&s[at..]);
        out
    };
    if let Some(body) = s.strip_suffix(']') {
        if let Some(open) = body.rfind('[') {
            if !body[open + 1..].contains(['[', ']']) && blocked(open, &body[open + 1..]) {
                return Some(drop_escape(open));
            }
        }
    }
    if let Some(rest) = s.strip_prefix("\\[") {
        if let Some(close) = rest.find(']') {
            if !rest[..close].contains(['[', ']']) && blocked(1, &rest[..close]) {
                return Some(drop_escape(1));
            }
        }
    }
    None
}

/// Whether byte `at` falls inside code, math or a link target, where a `[` is not a tag block.
fn is_protected_at(s: &str, at: usize) -> bool {
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < at && i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'`' => {
                let mut j = i + 1;
                while j < b.len() && b[j] != b'`' {
                    j += 1;
                }
                if j >= at {
                    return true;
                }
                i = j + 1;
            }
            b'$' => {
                let delim = if b.get(i + 1) == Some(&b'$') { 2 } else { 1 };
                let mut j = i + delim;
                while j < b.len() {
                    if b[j] == b'\\' {
                        j += 2;
                        continue;
                    }
                    if b[j] == b'$' && (delim == 1 || b.get(j + 1) == Some(&b'$')) {
                        break;
                    }
                    j += 1;
                }
                if j >= at {
                    return true;
                }
                i = j + delim;
            }
            b'[' => {
                // `[label](url)`: the bracket group belongs to a link, not to a tag block.
                let mut j = i + 1;
                while j < b.len() && b[j] != b']' {
                    j += 1;
                }
                if j < b.len() && b.get(j + 1) == Some(&b'(') {
                    let mut k = j + 2;
                    while k < b.len() && b[k] != b')' {
                        k += 1;
                    }
                    if k >= at {
                        return true;
                    }
                    i = k + 1;
                    continue;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    false
}

fn valid_label(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn valid_ref(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Parse the inside of a `[…]` block into [`Tags`]. `None` means "not a tag block": the caller
/// keeps the brackets as text.
fn parse_tag_block(block: &str) -> Option<Tags> {
    let mut tags = Tags::default();
    for entry in block.split(',') {
        let entry = entry.trim();
        if entry.is_empty() {
            return None;
        }
        match entry.split_once(':') {
            Some((key, value)) => {
                let value = value.trim();
                match key.trim() {
                    "id" => {
                        if !valid_label(value) {
                            return None;
                        }
                        tags.label = Some(value.to_string());
                    }
                    "at" | "after" | "parent" | "mirror" => {
                        if !valid_ref(value) {
                            return None;
                        }
                        let v = Some(value.to_string());
                        match key.trim() {
                            "at" => tags.at = v,
                            "after" => tags.after = v,
                            "parent" => tags.parent = v,
                            _ => tags.mirror = v,
                        }
                    }
                    "index" => tags.index = Some(value.parse::<usize>().ok()?),
                    "kind" => tags.kind = Some(BlockKind::from_name(value)?),
                    "image" => {
                        if value.is_empty() || value.contains(['[', ']', ',']) {
                            return None;
                        }
                        tags.image = Some(value.to_string());
                    }
                    _ => return None,
                }
            }
            None => match entry {
                "star" => tags.star = true,
                "unstar" => tags.unstar = true,
                "collapsed" => tags.collapsed = Some(true),
                "expanded" => tags.collapsed = Some(false),
                "done" => tags.done = true,
                "open" => tags.open = true,
                "unmirror" => tags.unmirror = true,
                "delete" => tags.delete = true,
                _ => return None,
            },
        }
    }
    Some(tags)
}

/// Escape body text that would otherwise be read back as a tag block (`[star]` → `\\[star]`).
fn escape_text_tags(s: &str) -> Cow<'_, str> {
    if let Some(body) = s.strip_suffix(']') {
        if let Some(open) = body.rfind('[') {
            let before = &body[..open];
            let block = &body[open + 1..];
            if (before.is_empty() || before.ends_with(char::is_whitespace))
                && !block.contains(['[', ']'])
                && parse_tag_block(block).is_some()
            {
                return Cow::Owned(format!("{}\\[{}", &s[..open], &s[open + 1..]));
            }
        }
    }
    if let Some(rest) = s.strip_prefix('[') {
        if let Some(close) = rest.find(']') {
            let after = &rest[close + 1..];
            let block = &rest[..close];
            if (after.is_empty() || after.starts_with(char::is_whitespace))
                && !block.contains(['[', ']'])
                && parse_tag_block(block).is_some()
            {
                return Cow::Owned(format!("\\[{}", &s[1..]));
            }
        }
    }
    Cow::Borrowed(s)
}

/// Render [`Tags`] back as the canonical trailing `[…]` block (with its two-space separator).
fn tags_suffix(tags: &Tags, mirror: Option<String>, kind: BlockKind, body_empty: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(v) = &tags.label {
        parts.push(format!("id:{v}"));
    }
    for (name, value) in [("at", &tags.at), ("after", &tags.after), ("parent", &tags.parent)] {
        if let Some(v) = value {
            parts.push(format!("{name}:{v}"));
        }
    }
    if let Some(i) = tags.index {
        parts.push(format!("index:{i}"));
    }
    if let Some(v) = &mirror {
        parts.push(format!("mirror:{v}"));
    }
    // H1–H3, todo, quote, numbered and code already show in the body marker; only a paragraph
    // needs a tag to survive.
    if kind == BlockKind::Paragraph {
        parts.push("kind:paragraph".into());
    }
    if let Some(v) = &tags.image {
        if kind != BlockKind::Image {
            parts.push(format!("image:{v}"));
        }
    }
    if tags.star {
        parts.push("star".into());
    }
    if tags.unstar {
        parts.push("unstar".into());
    }
    match tags.collapsed {
        Some(true) => parts.push("collapsed".into()),
        Some(false) => parts.push("expanded".into()),
        None => {}
    }
    if tags.unmirror {
        parts.push("unmirror".into());
    }
    if tags.done {
        parts.push("done".into());
    }
    if tags.open {
        parts.push("open".into());
    }
    if tags.delete {
        parts.push("delete".into());
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("{}[{}]", if body_empty { " " } else { "  " }, parts.join(", "))
    }
}

fn parse_line<Id>(s: &str) -> Item<Id> {
    let (s, tags) = split_tags(s);
    let s = s.as_ref();
    let mut it = Item::default();
    if let Some(rest) = s.strip_prefix("![") {
        if let Some((caption, after)) = rest.split_once("](") {
            if let Some(path) = after.strip_suffix(')').filter(|p| !p.is_empty() && !p.contains(char::is_whitespace)) {
                it.kind = BlockKind::Image;
                it.text = caption.to_string();
                it.image = path.to_string();
                it.tags = tags;
                return it;
            }
        }
    }
    let mut s = s;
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
    if let Some(kind) = tags.kind {
        it.kind = kind;
    }
    if let Some(collapsed) = tags.collapsed {
        it.collapsed = collapsed;
    }
    if let Some(path) = &tags.image {
        it.kind = BlockKind::Image;
        it.image = path.clone();
    }
    let mut tags = tags;
    tags.image = None;
    it.tags = tags;
    it
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn option_1_fenced_display_math_handles_pure_fences_compact_blocks_and_rejects_midline_or_list_leaks() {
        // 1. Pure left-aligned `$$` fences allow internal blank lines AND `- x` lines.
        let pure_math = "$$\n\\begin{aligned}\nf(x) &= x^2 + 1 \\\\\n\n- g(x) &= - x\n\\end{aligned}\n$$";
        let items = vec![
            Item::<String> { text: pure_math.into(), note: "proof sketch".into(), ..Default::default() },
            Item {
                text: "Quote line 1\n\nQuote line 3".into(),
                note: "> cited source".into(),
                kind: BlockKind::Quote,
                ..Default::default()
            },
            Item {
                text: "Path C:\\\nnext line\n\nlast line".into(),
                note: "note body".into(),
                kind: BlockKind::Paragraph,
                ..Default::default()
            },
        ];
        let md = to_markdown(&items);
        let parsed: Vec<Item> = parse_text(&md);
        assert_eq!(parsed[0], items[0]);
        assert_eq!(parsed[1], items[1]);
        assert_eq!(parsed[2].text, items[2].text);
        assert_eq!(parsed[2].note, items[2].note);

        // 2. Compact left-aligned `$$\begin{aligned}...\end{aligned}$$` without `- ` or blank lines round-trips.
        let compact_math = "$$\\begin{aligned}\na &= 1 \\\\\nb &= 2\n\\end{aligned}$$";
        let compact_item = vec![Item::<String>::new(compact_math)];
        let compact_md = to_markdown(&compact_item);
        assert!(!compact_md.contains("\\\\\\\n"), "compact left-aligned math should not gain hard-break backslashes");
        assert_eq!(parse_text::<String>(&compact_md), compact_item);

        // 3. Compact non-pure `$$...` containing `- ` lines splits `- ` as child bullets!
        let non_pure_with_bullets = "- $$var = 1\n  - child one\n  - child two$$\n";
        let split: Vec<Item> = parse_text(non_pure_with_bullets);
        assert_eq!(split.len(), 1);
        assert_eq!(split[0].text, "$$var = 1");
        assert_eq!(split[0].children.len(), 2);
        assert_eq!(split[0].children[0].text, "child one");
        assert_eq!(split[0].children[1].text, "child two$$");

        // 4. Wikipedia real-world `$$` literals (`Arli$$`, `用$$取代$`, Perl `$$var`) never merge items.
        let wiki_corpus = "\
- Wikipedia
  - Bob Costas
    - Recurring guest role on the HBO series Arli$$.
    - Another paragraph in Bob Costas.
  - Michael Tollin (Arli$$)
    - Produced Arli$$, Smallville, and One Tree Hill.
    - 1996–2002: Arli$$ (TV series)
  - Perl References
    - $foo = \\$bar; print $$foo;
    - $$var = '1';
    - }
    - print $$var;
";
        let wiki_parsed: Vec<Item> = parse_text(wiki_corpus);
        assert_eq!(Item::count(&wiki_parsed), 12);

        // 5. Mid-line Shift-Enter `Prefix $$\na = 1\n$$` in memory still round-trips via hard breaks.
        let midline_item = vec![Item::<String>::new("Prefix $$\na = 1\n$$")];
        let midline_md = to_markdown(&midline_item);
        assert_eq!(parse_text::<String>(&midline_md), midline_item);
    }

    #[test]
    fn clipboard_fenced_display_math_predicate_matches_option_1() {
        assert!(is_fenced_display_math_block("$$\n\\begin{aligned}\na &= 1 \\\\\n\n- b &= 2\n\\end{aligned}\n$$"));
        assert!(is_fenced_display_math_block("$$\\begin{aligned}\na &= 1 \\\\\nb &= 2\n\\end{aligned}$$"));
        assert!(!is_fenced_display_math_block("$$var = 1\n- child 1\n- child 2$$"));
        assert!(!is_fenced_display_math_block("$$\na = 1\n$$\n- second bullet"));
        assert!(!is_fenced_display_math_block("Prefix $$\na = 1\n$$"));
    }

    #[test]
    fn plain_text_strips_inline_markers_while_keeping_code_and_math() {
        let items = vec![
            Item::<String>::new("Hello **bold** [site](https://flowie.org) {red}hot{/} ==mark== $x^2$"),
            Item { text: "let a = *b*;".into(), kind: BlockKind::Code, ..Default::default() },
        ];
        assert_eq!(to_plain_text(&items), "Hello bold site hot mark $x^2$\nlet a = *b*;\n");
    }

    #[test]
    fn tag_block_parses_every_field_and_round_trips() {
        let md =
            "- 正文  [id:q5, at:3f9a1c, after:4aa07b, parent:556677, index:2, mirror:778899, kind:paragraph, star, unstar, collapsed, delete]\n";
        let items: Vec<Item> = parse_text(md);
        let it = &items[0];
        assert_eq!(it.text, "正文");
        assert_eq!(it.tags.label.as_deref(), Some("q5"));
        assert_eq!(it.tags.at.as_deref(), Some("3f9a1c"));
        assert_eq!(it.tags.after.as_deref(), Some("4aa07b"));
        assert_eq!(it.tags.parent.as_deref(), Some("556677"));
        assert_eq!(it.tags.index, Some(2));
        assert_eq!(it.tags.mirror.as_deref(), Some("778899"));
        assert_eq!(it.tags.kind, Some(BlockKind::Paragraph));
        assert_eq!(it.kind, BlockKind::Paragraph);
        assert!(it.tags.star && it.tags.unstar && it.tags.delete);
        assert_eq!(it.tags.collapsed, Some(true));
        assert!(it.collapsed);
        assert_eq!(parse_text::<String>(&to_markdown(&items)), items);
    }

    #[test]
    fn tag_block_keeps_unknown_blocks_literal() {
        for text in ["见 [1]", "见 [note]", "见 [id:见上]", "见 [a, b]", "见 [star", "见 ]star["] {
            let items: Vec<Item> = parse_text(&format!("- {text}\n"));
            assert_eq!(items[0].text, text, "{text} should stay literal");
            assert!(items[0].tags.is_empty());
        }
    }

    #[test]
    fn tag_block_does_not_steal_links_code_or_math() {
        let items: Vec<Item> = parse_text("- 见 [文档](flowie:3f9a1c)\n- `[star]`\n- $[a,b]$\n");
        assert_eq!(items[0].text, "见 [文档](flowie:3f9a1c)");
        assert_eq!(items[1].text, "`[star]`");
        assert_eq!(items[2].text, "$[a,b]$");
        assert!(items.iter().all(|i| i.tags.is_empty()));
    }

    #[test]
    fn tag_block_flags_collapsed_expanded_and_image() {
        let items: Vec<Item> = parse_text("- 折  [collapsed]\n- 展  [expanded]\n- 细杆示意  [image:真题/x.png]\n");
        assert!(items[0].collapsed);
        assert!(!items[1].collapsed);
        assert_eq!(items[2].kind, BlockKind::Image);
        assert_eq!(items[2].image, "真题/x.png");
        assert_eq!(items[2].text, "细杆示意");
        assert_eq!(parse_text::<String>(&to_markdown(&items)), items);
    }

    #[test]
    fn kind_tag_shows_in_the_body_marker_instead_of_the_tag_block() {
        let items: Vec<Item> = parse_text("- 标题  [kind:h2]\n");
        assert_eq!(items[0].kind, BlockKind::H2);
        assert_eq!(to_markdown(&items), "- ## 标题\n");
    }

    #[test]
    fn a_mirror_from_opml_survives_the_markdown_export() {
        let items = vec![Item::<String> { mirror_of: Some("0123456789abcdef0123456789abcdef".into()), ..Default::default() }];
        let md = to_markdown(&items);
        assert_eq!(md, "- [mirror:0123456789abcdef0123456789abcdef]\n");
        let parsed: Vec<Item> = parse_text(&md);
        assert_eq!(parsed[0].tags.mirror.as_deref(), Some("0123456789abcdef0123456789abcdef"));
    }

    #[test]
    fn escaped_tag_block_stays_text() {
        let items: Vec<Item> = parse_text("- 见 \\[star]\n- \\[at:3f9a1c] 正文\n");
        assert_eq!(items[0].text, "见 [star]");
        assert!(items[0].tags.is_empty());
        assert_eq!(items[1].text, "[at:3f9a1c] 正文");
        assert!(items[1].tags.is_empty());
    }

    #[test]
    fn read_style_note_lines_lose_their_marker() {
        let items: Vec<Item> = parse_text("- 正文\n  > 备注一\n  > 备注二\n- > 引用\n  > 引用的第二行\n");
        assert_eq!(items[0].note, "备注一\n备注二");
        assert_eq!(items[1].kind, BlockKind::Quote);
        assert_eq!(items[1].text, "引用\n引用的第二行", "a quote keeps `>` for its own continuation");
        assert!(items[1].note.is_empty());
    }

    #[test]
    fn document_mode_comes_from_front_matter() {
        let patch = "---\noutline-md: 1\nmode: patch\n---\n\n- [at:3f9a1c] 新正文\n";
        let doc: Document = parse_document(patch);
        assert_eq!(doc.mode, Mode::Patch);
        assert_eq!(doc.items.len(), 1);
        assert_eq!(doc.items[0].text, "新正文");
        assert_eq!(doc.items[0].tags.at.as_deref(), Some("3f9a1c"));

        let insert: Document = parse_document("- 普通\n");
        assert_eq!(insert.mode, Mode::Insert);

        // A `---` block without Outline MD keys stays ordinary content.
        let plain: Vec<Item> = parse_text("---\ntitle: x\n---\n");
        assert_eq!(plain.len(), 3);
    }
}
