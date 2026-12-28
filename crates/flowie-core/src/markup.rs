//! Inline markup inside a bullet's text. The stored text stays plain
//! markdown-lite; this parser splits it into runs for rendering.
//!
//! Supported: `**bold**`, `*italic*` / `_italic_`, `~~strike~~`, `` `code` ``,
//! `[label](url)` (`flowie:ID` urls link to other bullets), bare
//! `http(s)://` URLs, `#tag`, `@mention`, dates `2026-11-17`,
//! `==highlight==`, `{red}colored text{/}`, `$inline math$`,
//! `$$display math$$`, and `\` escapes for `$ * _ ` [ # = {`.

use std::ops::Range;

pub use outlinemd::markup::{
    can_start_tag, date_len, internal_link_id, is_tag_char, is_valid_tag_body, link_title, parse, parse_markup, plain_text, plain_text_cow,
    plain_text_range, tag_ancestors, tag_depth, tag_matches_hierarchy, tag_parent, tag_segments, tag_split_hierarchy, Kind, Markup, Run,
    Span, SpanKind, COLORS,
};

/// The color after `current` when cycling: red, orange, …, gray, then none.
pub fn next_color(current: Option<u8>) -> Option<u8> {
    match current {
        None => Some(0),
        Some(i) if (i as usize) + 1 < COLORS.len() => Some(i + 1),
        Some(_) => None,
    }
}

/// Whether a run is a `{name}` or `{/}` color marker.
fn is_color_marker(s: &str, run: &Run) -> bool {
    run.kind == Kind::Marker && s[run.range.clone()].starts_with('{')
}

/// The pieces of `s` between color markers, each with its color. Plain text
/// is split at `cuts` so a range can recolor part of it; other runs (math,
/// links, code, …) stay whole.
fn color_atoms(s: &str, cuts: [usize; 2]) -> Vec<(Range<usize>, Option<u8>, bool)> {
    let mut out = Vec::new();
    for run in parse(s) {
        if is_color_marker(s, &run) {
            continue;
        }
        let content = run.kind != Kind::Marker;
        let mut start = run.range.start;
        if run.kind == Kind::Text {
            for cut in cuts {
                if cut > start && cut < run.range.end {
                    out.push((start..cut, run.color, content));
                    start = cut;
                }
            }
        }
        out.push((start..run.range.end, run.color, content));
    }
    out
}

fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

/// Colors of the text (not the markup) that `range` covers, in order.
pub fn colors_in(s: &str, range: Range<usize>) -> Vec<Option<u8>> {
    color_atoms(s, [range.start, range.end])
        .into_iter()
        .filter(|(r, _, content)| *content && overlaps(r, &range))
        .map(|(_, c, _)| c)
        .collect()
}

/// `s` with the text in `range` set to `color` (`None` removes it). Color
/// spans are rewritten around the range, so recoloring part of a colored
/// span splits it.
pub struct Recolored {
    pub text: String,
    /// Where the recolored text now is.
    pub range: Range<usize>,
    /// (old range, new start) of every piece that was kept.
    pieces: Vec<(Range<usize>, usize)>,
}

impl Recolored {
    /// Where an offset in the old text is in the new one.
    pub fn map(&self, old: usize) -> usize {
        for (r, new) in &self.pieces {
            if old <= r.end {
                return new + old.saturating_sub(r.start);
            }
        }
        self.text.len()
    }
}

pub fn recolor(s: &str, range: Range<usize>, color: Option<u8>) -> Recolored {
    let mut text = String::with_capacity(s.len() + 16);
    let mut pieces = Vec::new();
    let mut open: Option<u8> = None;
    let mut new_range: Option<Range<usize>> = None;
    for (r, old, _) in color_atoms(s, [range.start, range.end]) {
        let inside = overlaps(&r, &range);
        let c = if inside { color } else { old };
        if c != open {
            if open.is_some() {
                text.push_str("{/}");
            }
            if let Some(c) = c {
                text.push('{');
                text.push_str(COLORS[c as usize]);
                text.push('}');
            }
            open = c;
        }
        let start = text.len();
        text.push_str(&s[r.clone()]);
        if inside {
            let nr = new_range.get_or_insert(start..start);
            nr.end = text.len();
        }
        pieces.push((r, start));
    }
    if open.is_some() {
        text.push_str("{/}");
    }
    let range = new_range.unwrap_or(text.len()..text.len());
    Recolored { text, range, pieces }
}

/// A change to a bullet's text made by a format command: `range` of the old text becomes
/// `insert`, then `sel` (in the new text) is selected. Byte offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Range<usize>,
    pub insert: String,
    pub sel: Range<usize>,
}

impl TextEdit {
    /// `s` with the edit made.
    pub fn apply(&self, s: &str) -> String {
        let mut out = String::with_capacity(s.len() + self.insert.len());
        out.push_str(&s[..self.range.start]);
        out.push_str(&self.insert);
        out.push_str(&s[self.range.end..]);
        out
    }
}

fn count_surrounding_byte(s: &str, sel: &Range<usize>, ch: u8) -> (usize, usize) {
    let left = s.as_bytes()[..sel.start].iter().rev().take_while(|&&b| b == ch).count();
    let right = s.as_bytes()[sel.end..].iter().take_while(|&&b| b == ch).count();
    (left, right)
}

fn repeated_byte(s: &str) -> Option<u8> {
    let bytes = s.as_bytes();
    let &first = bytes.first()?;
    bytes.iter().all(|&b| b == first).then_some(first)
}

/// Bold, italic, code, …: wrap the selection `sel` of `s` in `open`/`close`, the text staying
/// selected, or put the pair around the caret, the caret between them. A selection already
/// wrapped in the pair is unwrapped instead.
pub fn toggle_wrap(s: &str, sel: Range<usize>, open: &str, close: &str) -> TextEdit {
    if s.contains('`') || s.contains('$') {
        for span in parse_markup(s).spans {
            if sel.start > span.range.start && sel.end < span.range.end {
                let allow_unwrap = match &span.kind {
                    SpanKind::Code => {
                        let content = span.open.end..span.close.as_ref().map_or(span.range.end, |c| c.start);
                        open == "`" && close == "`" && sel == content
                    }
                    SpanKind::Math { source, display } => {
                        let delim = if *display { "$$" } else { "$" };
                        open == delim && close == delim && sel == *source
                    }
                    _ => continue,
                };
                if !allow_unwrap {
                    return TextEdit { range: sel.start..sel.start, insert: String::new(), sel };
                }
            }
        }
    }
    let inner = &s[sel.clone()];
    let should_unwrap = if inner.is_empty() {
        false
    } else if open == "*" && close == "*" {
        let (left, right) = count_surrounding_byte(s, &sel, b'*');
        left % 2 == 1 && right % 2 == 1
    } else if open == "**" && close == "**" {
        let (left, right) = count_surrounding_byte(s, &sel, b'*');
        left >= 2 && right >= 2
    } else if open == close {
        if let Some(ch) = repeated_byte(open) {
            let (left, right) = count_surrounding_byte(s, &sel, ch);
            left == open.len() && right == close.len()
        } else {
            sel.start >= open.len() && s[..sel.start].ends_with(open) && s[sel.end..].starts_with(close)
        }
    } else {
        sel.start >= open.len() && s[..sel.start].ends_with(open) && s[sel.end..].starts_with(close)
    };
    if should_unwrap {
        let outer = sel.start - open.len()..sel.end + close.len();
        let start = outer.start;
        return TextEdit { range: outer, insert: inner.to_string(), sel: start..start + inner.len() };
    }
    let start = sel.start + open.len();
    TextEdit { insert: format!("{open}{inner}{close}"), sel: start..start + inner.len(), range: sel }
}

/// Insert Link: the selection (or `link`) becomes the label of `[label](https://)`, the
/// address selected to be typed over.
pub fn insert_link(s: &str, sel: Range<usize>) -> TextEdit {
    let label = if sel.is_empty() { "link" } else { &s[sel.clone()] };
    let start = sel.start + label.len() + 3;
    TextEdit { insert: format!("[{label}](https://)"), sel: start..start + "https://".len(), range: sel }
}

/// Whether `s` holds the shape of an ISO date (`DDDD-DD-DD`, digits) anywhere: a cheap test
/// before parsing it, since a dash alone is common in English text (a third of the bullets
/// in an English Wikipedia outline).
pub fn has_date_shape(s: &str) -> bool {
    let b = s.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    // `d` is the first dash of `YYYY-MM-DD`, so 4 <= d and d + 6 <= len.
    let mut from = 4;
    while from + 6 <= b.len() {
        let Some(rel) = memchr::memchr(b'-', &b[from..b.len() - 5]) else { return false };
        let d = from + rel;
        if b[d + 3] == b'-' && digits(d - 4..d) && digits(d + 1..d + 3) && digits(d + 4..d + 6) {
            return true;
        }
        from = d + 1;
    }
    false
}

/// All ISO dates in `s`.
pub fn dates(s: &str) -> Vec<&str> {
    if !has_date_shape(s) {
        return Vec::new();
    }
    parse(s).into_iter().filter(|r| r.kind == Kind::Date).map(|r| &s[r.range]).collect()
}

/// If `text` (trimmed) is an inline embedded query `{{query ...}}`, return the inner query
/// expression (trimmed). Matching on `query` is ASCII case-insensitive.
pub fn parse_inline_query(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    let inner = trimmed.strip_prefix("{{")?.strip_suffix("}}")?;
    if inner.contains("{{") || inner.contains("}}") {
        return None;
    }
    let prefix = inner.get(..5)?;
    if !prefix.eq_ignore_ascii_case("query") {
        return None;
    }
    let rest = &inner[5..];
    if rest.is_empty() {
        return Some("");
    }
    rest.chars().next()?.is_whitespace().then(|| rest.trim())
}

/// What `rewrite_links` does with one `[label](url)` link.
pub enum LinkEdit {
    Keep,
    /// Replace the link with its label (markup inside the label stays).
    Unlink,
    /// Point it somewhere else.
    Url(String),
}

/// `s` with each `[label](url)` link passed through `f` (bare web addresses
/// are left alone).
pub fn rewrite_links(s: &str, mut f: impl FnMut(&str) -> LinkEdit) -> String {
    if !s.contains("](") {
        return s.to_string();
    }
    let runs = parse(s);
    let mut out = String::with_capacity(s.len());
    let mut copied = 0;
    for (k, run) in runs.iter().enumerate() {
        let Kind::Link { url } = &run.kind else { continue };
        // `[` marker, the label, then the `](url)` marker.
        let open = run.range.start.checked_sub(1).filter(|&o| k > 0 && runs[k - 1].range == (o..run.range.start));
        let close =
            runs.get(k + 1).filter(|r| r.kind == Kind::Marker && r.range.start == run.range.end && s[r.range.clone()].starts_with("]("));
        let (Some(open), Some(close)) = (open, close) else { continue };
        match f(url) {
            LinkEdit::Keep => continue,
            LinkEdit::Unlink => {
                out.push_str(&s[copied..open]);
                out.push_str(&s[run.range.clone()]);
            }
            LinkEdit::Url(new) => {
                out.push_str(&s[copied..open]);
                out.push('[');
                out.push_str(&s[run.range.clone()]);
                out.push_str("](");
                out.push_str(&new);
                out.push_str(link_title(&s[close.range.clone()]));
                out.push(')');
            }
        }
        copied = close.range.end;
    }
    out.push_str(&s[copied..]);
    out
}

/// Byte ranges of every `#tag` or `@mention` in `s` that is `tag` (sigil included), compared
/// case-insensitively and as a whole tag, as tag search matches it: `#a` is not in `#a/b`.
pub fn tag_ranges(s: &str, tag: &str) -> Vec<Range<usize>> {
    let Some(sigil) = tag.bytes().next().filter(|b| matches!(b, b'#' | b'@')) else { return Vec::new() };
    if memchr::memchr(sigil, s.as_bytes()).is_none() {
        return Vec::new();
    }
    let want = tag.to_lowercase();
    parse(s)
        .into_iter()
        .filter(|r| matches!(r.kind, Kind::Tag | Kind::Mention) && s[r.range.clone()].to_lowercase() == want)
        .map(|r| r.range)
        .collect()
}

/// Byte ranges of occurrences of `tag` in `s`, matching `#tag` hierarchically (exact tag
/// plus the parent prefix of any `#tag/…` descendant) and `@mention` strictly by exact token.
///
/// For `#work` against `"#Work #work/sub #workday"`:
/// - `#Work` yields the range of `#Work`
/// - `#work/sub` yields the range of `#work` (stopping before `/sub` so rewriting preserves the child path)
/// - `#workday` is ignored.
pub fn tag_hierarchy_prefix_ranges(s: &str, tag: &str) -> Vec<Range<usize>> {
    let Some(sigil) = tag.bytes().next().filter(|b| matches!(b, b'#' | b'@')) else { return Vec::new() };
    if memchr::memchr(sigil, s.as_bytes()).is_none() {
        return Vec::new();
    }
    let want_body = tag[1..].trim_end_matches('/');
    if want_body.is_empty() {
        return Vec::new();
    }
    let is_hash = sigil == b'#';
    let want_segs: Vec<String> = want_body.split('/').map(str::to_lowercase).collect();
    let want_exact = tag.to_lowercase();

    parse(s)
        .into_iter()
        .filter_map(|r| {
            let matches_kind = matches!((is_hash, r.kind), (true, Kind::Tag) | (false, Kind::Mention));
            if !matches_kind {
                return None;
            }
            let raw = &s[r.range.clone()];
            if !is_hash {
                return (raw.to_lowercase() == want_exact).then_some(r.range);
            }
            let body = &raw[1..];
            let mut offset = 0usize;
            for (idx, want_seg) in want_segs.iter().enumerate() {
                let rest = &body[offset..];
                let seg_len = rest.find('/').unwrap_or(rest.len());
                let seg = &rest[..seg_len];
                if seg.to_lowercase() != *want_seg {
                    return None;
                }
                offset += seg_len;
                let has_more = offset < body.len();
                if idx + 1 < want_segs.len() {
                    if !has_more {
                        return None;
                    }
                    offset += 1; // skip '/'
                } else {
                    // Must either end the tag or sit right on a `/` child boundary (with a non-empty child).
                    if has_more && body[offset + 1..].is_empty() {
                        return None;
                    }
                }
            }
            Some(r.range.start..r.range.start + 1 + offset)
        })
        .collect()
}

/// `s` with every occurrence of `tag` (including `#tag/…` descendant prefixes for `#` tags;
/// see [`tag_hierarchy_prefix_ranges`]) replaced by `new`, or `None` if there is none.
pub fn rewrite_tags(s: &str, tag: &str, new: &str) -> Option<String> {
    let ranges = tag_hierarchy_prefix_ranges(s, tag);
    if ranges.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(s.len() + ranges.len() * new.len());
    let mut copied = 0;
    for r in ranges {
        out.push_str(&s[copied..r.start]);
        out.push_str(new);
        copied = r.end;
    }
    out.push_str(&s[copied..]);
    Some(out)
}

/// Rewrite the display label of any `[label](target_url)` link in `s` for which `f(label)`
/// returns `Some(new_label)`. Returns `None` when nothing in `s` changed.
pub fn rewrite_link_labels(s: &str, target_url: &str, mut f: impl FnMut(&str) -> Option<String>) -> Option<String> {
    fn digits(id: &str) -> impl Iterator<Item = u8> + '_ {
        id.bytes().filter(|&b| b != b'-').map(|b| b.to_ascii_lowercase())
    }

    // Only internal links have equivalent URL spellings. Keep the prefilter selective:
    // the other field (text or note) can be long and link to unrelated pages.
    let target_id = internal_link_id(target_url);
    let possible = match target_id {
        Some(id) => s.match_indices("flowie:").any(|(at, prefix)| {
            let tail = &s[at + prefix.len()..];
            tail.starts_with(id) || digits(tail).take(32).eq(digits(id))
        }),
        None => s.contains(target_url),
    };
    if !possible {
        return None;
    }
    let same_id = |url: &str| target_id.zip(internal_link_id(url)).is_some_and(|(a, b)| digits(a).eq(digits(b)));
    let runs = parse(s);
    let mut out: Option<String> = None;
    let mut copied = 0;
    for (k, run) in runs.iter().enumerate() {
        let Kind::Link { url } = &run.kind else { continue };
        if url != target_url && !same_id(url) {
            continue;
        }
        let open = run.range.start.checked_sub(1).filter(|&o| k > 0 && runs[k - 1].range == (o..run.range.start));
        let close =
            runs.get(k + 1).filter(|r| r.kind == Kind::Marker && r.range.start == run.range.end && s[r.range.clone()].starts_with("]("));
        let (Some(open), Some(close)) = (open, close) else { continue };
        let label = &s[run.range.clone()];
        let Some(new_label) = f(label) else { continue };
        if new_label == label {
            continue;
        }
        let buf = out.get_or_insert_with(|| String::with_capacity(s.len() + 16));
        buf.push_str(&s[copied..open]);
        buf.push('[');
        buf.push_str(&new_label);
        buf.push_str(&s[close.range.clone()]);
        copied = close.range.end;
    }
    if let Some(mut buf) = out {
        buf.push_str(&s[copied..]);
        Some(buf)
    } else {
        None
    }
}

/// Return both `(concept_stem_label, full_first_line_label)` derived from raw bullet markup text.
pub fn default_link_labels_for_text(raw: &str) -> (String, String) {
    let plain = plain_text(raw);
    let stem = default_link_label(&plain);
    let first_line = plain.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let mut full = String::with_capacity(first_line.len());
    let mut prev_space = true;
    for c in first_line.chars() {
        if c == '[' || c == ']' {
            continue;
        }
        if c.is_whitespace() {
            if !prev_space {
                full.push(' ');
                prev_space = true;
            }
        } else {
            full.push(c);
            prev_space = false;
        }
    }
    while full.ends_with(' ') {
        full.pop();
    }
    (stem, full)
}

const MAX_DEFAULT_LINK_LABEL_CHARS: usize = 36;
const CONCEPT_STEM_SEPARATORS: [&str; 5] = ["：", ": ", " — ", "——", " - "];

/// Derive a concise, readable link display label from a bullet's plain text.
/// Strips brackets, collapses whitespace on the first non-blank line, extracts a
/// 2–28 character concept stem before a definition separator (`：`, `: `, ` — `, `——`, ` - `)
/// when present, and otherwise truncates cleanly at punctuation or word boundaries.
pub fn default_link_label(plain: &str) -> String {
    let first_line = plain.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let mut cleaned = String::with_capacity(first_line.len());
    let mut prev_space = true;
    for c in first_line.chars() {
        if c == '[' || c == ']' {
            continue;
        }
        if c.is_whitespace() {
            if !prev_space {
                cleaned.push(' ');
                prev_space = true;
            }
        } else {
            cleaned.push(c);
            prev_space = false;
        }
    }
    while cleaned.ends_with(' ') {
        cleaned.pop();
    }
    if cleaned.is_empty() {
        return String::new();
    }

    let mut best_pos = usize::MAX;
    let mut best_stem: Option<&str> = None;
    for sep in CONCEPT_STEM_SEPARATORS {
        if let Some(pos) = cleaned.find(sep) {
            if pos < best_pos {
                let prefix = cleaned[..pos].trim();
                let chars = prefix.chars().count();
                if (2..=28).contains(&chars) && prefix.chars().any(char::is_alphanumeric) {
                    best_pos = pos;
                    best_stem = Some(prefix);
                }
            }
        }
    }
    if let Some(stem) = best_stem {
        return stem.to_string();
    }

    if cleaned.chars().count() <= MAX_DEFAULT_LINK_LABEL_CHARS {
        return cleaned;
    }

    let limit_byte = cleaned.char_indices().nth(MAX_DEFAULT_LINK_LABEL_CHARS).map_or(cleaned.len(), |(b, _)| b);
    let head = &cleaned[..limit_byte];
    let mut cut_byte = None;
    for (idx, (b, c)) in head.char_indices().enumerate() {
        if idx >= 14 {
            if matches!(c, ' ' | '，' | '。' | '；' | '、' | '！' | '？') {
                cut_byte = Some(b);
            } else if matches!(c, '）' | ')') {
                cut_byte = Some(b + c.len_utf8());
            }
        }
    }
    let slice = if let Some(b) = cut_byte {
        head[..b].trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '，' | '。' | '；' | '、' | '！' | '？'))
    } else {
        let fallback_byte = cleaned.char_indices().nth(32).map_or(cleaned.len(), |(b, _)| b);
        cleaned[..fallback_byte].trim_end()
    };
    if slice.is_empty() {
        let fallback: String = cleaned.chars().take(32).collect();
        format!("{fallback}…")
    } else {
        format!("{slice}…")
    }
}

/// Supported two-bracket internal link completion triggers (ASCII, Chinese fullwidth, and mixed IME pairs).
pub const LINK_OPEN_TRIGGERS: [&str; 4] = ["[[", "【【", "[【", "【["];

/// Whether `c` closes a link trigger (`]` or `】`).
pub fn is_link_close_bracket(c: char) -> bool {
    matches!(c, ']' | '】')
}

/// Find the rightmost active link trigger before the caret on a single line.
/// Returns `(byte_start_in_line, trigger_byte_len, query_byte_len)`.
pub fn rfind_link_trigger(line_before_caret: &str) -> Option<(usize, usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for trig in LINK_OPEN_TRIGGERS {
        if let Some(rel) = line_before_caret.rfind(trig) {
            if best.is_none_or(|(b, _)| rel > b) {
                best = Some((rel, trig.len()));
            }
        }
    }
    let (rel, trig_len) = best?;
    let query = &line_before_caret[rel + trig_len..];
    if matches!(query, "】" | "】】") {
        return Some((rel, trig_len, 0));
    }
    (!query.chars().any(is_link_close_bracket)).then_some((rel, trig_len, query.len()))
}

/// Byte length of up to two immediately adjacent closing brackets (`]` or `】`) after the caret.
pub fn link_trigger_close_bytes(after_caret: &str) -> usize {
    after_caret.chars().take(2).take_while(|&c| is_link_close_bracket(c)).map(char::len_utf8).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_shape_is_found_wherever_a_date_could_be() {
        for yes in ["2026-12-08", "on 2026-12-08", "2026-12-08 then", "a-b 2026-12-08", "日期 2026-02-30 无效也算形状", "--2026-12-08"]
        {
            assert!(has_date_shape(yes), "{yes}");
        }
        for no in ["", "2026-12-0", "well-known", "2026/12/08", "20261-2-08", "x-2026-1-08", "a 2026-12-0b", "一-二-三四五六七八九"]
        {
            assert!(!has_date_shape(no), "{no}");
        }
        // The shape alone is what's tested; the parser still checks the calendar.
        assert!(dates("due 2026-02-30").is_empty());
        assert_eq!(dates("well-known, due 2026-12-08."), ["2026-12-08"]);
    }

    #[test]
    fn parse_inline_query_extracts_trimmed_expr_and_rejects_non_queries() {
        assert_eq!(parse_inline_query("{{query is:todo is:open}}"), Some("is:todo is:open"));
        assert_eq!(parse_inline_query("  {{QUERY   #work -done }}  "), Some("#work -done"));
        assert_eq!(parse_inline_query("{{query}}"), Some(""));
        assert_eq!(parse_inline_query("{{query   }}"), Some(""));
        assert_eq!(parse_inline_query("{{queryfoo}}"), None);
        assert_eq!(parse_inline_query("prefix {{query #work}}"), None);
        assert_eq!(parse_inline_query("{{query #a}} {{query #b}}"), None);
        assert_eq!(parse_inline_query("{{date}}"), None);
        assert_eq!(parse_inline_query("plain text"), None);
    }
}
