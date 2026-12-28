//! Inline markup parser and text highlight matching for outline items.
//!
//! Stored bullet text stays plain markdown-lite; [`parse`] and [`parse_markup`] split it into
//! styled [`Run`]s and foldable [`Span`]s without allocating copies of the underlying text.
//!
//! Supported inline syntax:
//! - Emphasis & decoration: `**bold**`, `*italic*` / `_italic_`, `~~strike~~`, `==highlight==`,
//!   `{red|orange|yellow|green|blue|purple|gray}…{/}` color spans
//! - Code & math: `` `code` ``, `$inline math$`, `$$display math$$`
//! - Links & metadata: `[label](url)` (including internal `flowie:<32-hex-id>` links), bare
//!   `http(s)://` URLs, `#tag`, `@mention`, ISO Gregorian dates (`YYYY-MM-DD`)
//! - Backslash escapes for `$ * _ ` [ ] # @ ~ \ = {`
//!
//! # Example
//!
//! ```
//! use outlinemd::markup::{parse, plain_text, Kind};
//!
//! let raw = "Ship **v2** on 2026-11-17 #release";
//! let runs = parse(raw);
//! assert!(runs.iter().any(|r| r.bold && &raw[r.range.clone()] == "v2"));
//! assert!(runs.iter().any(|r| r.kind == Kind::Date && &raw[r.range.clone()] == "2026-11-17"));
//! assert!(runs.iter().any(|r| r.kind == Kind::Tag && &raw[r.range.clone()] == "#release"));
//! assert_eq!(plain_text(raw), "Ship v2 on 2026-11-17 #release");
//! ```

use std::borrow::Cow;
use std::ops::Range;

/// Kind of an inline [`Run`] produced by [`parse`] or [`parse_markup`].
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// Ordinary prose text.
    Text,
    /// Syntax characters (`**`, `[`, `](url)`, …): hidden when rendered, dimmed when editing.
    Marker,
    /// Inline `` `code` `` content.
    Code,
    /// Whole `$…$` / `$$…$$` span; `source` is the LaTeX range inside the delimiters.
    Math {
        /// Byte range of the LaTeX source inside the `$` or `$$` delimiters.
        source: Range<usize>,
        /// `true` for `$$…$$` display math, `false` for `$…$` inline math.
        display: bool,
    },
    /// Clickable link label (from `[label](url)`) or bare `http(s)://` URL.
    Link {
        /// Target URL string.
        url: String,
    },
    /// `#tag` token.
    Tag,
    /// `@mention` token.
    Mention,
    /// Valid Gregorian ISO date (`YYYY-MM-DD`).
    Date,
}

/// Text colors usable as `{name}…{/}`.
pub const COLORS: [&str; 7] = ["red", "orange", "yellow", "green", "blue", "purple", "gray"];

/// A styled byte slice of an inline-markup string.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// Byte range into the original input string.
    pub range: Range<usize>,
    /// Semantic kind of this run.
    pub kind: Kind,
    /// Whether `**bold**` is active.
    pub bold: bool,
    /// Whether `*italic*` or `_italic_` is active.
    pub italic: bool,
    /// Whether `~~strike~~` is active.
    pub strike: bool,
    /// Whether `==highlight==` is active.
    pub highlight: bool,
    /// Optional color index into [`COLORS`].
    pub color: Option<u8>,
}

impl Run {
    fn looks_like(&self, other: &Run) -> bool {
        let look = |r: &Run| (r.bold, r.italic, r.strike, r.highlight, r.color);
        self.kind == other.kind && look(self) == look(other)
    }
}

/// Whether `c` is allowed in the body of a `#tag` or `@mention`.
pub fn is_tag_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-' || c == '/'
}

/// Whether a `#tag` or `@mention` can start after `prev`: at the start, or after whitespace, an
/// opening bracket or quote, or Chinese punctuation. Directly after a word it is text.
///
/// ```
/// use outlinemd::markup::can_start_tag;
///
/// assert!(can_start_tag(None) && can_start_tag(Some(' ')) && can_start_tag(Some('。')));
/// assert!(!can_start_tag(Some('a')) && !can_start_tag(Some('看')) && !can_start_tag(Some('.')));
/// ```
pub fn can_start_tag(prev: Option<char>) -> bool {
    prev.is_none_or(|c| c.is_whitespace() || "([{\"'".contains(c) || is_cjk_punct(c))
}

/// Whether `body` (the text after `#` or `@`) is a well-formed tag name.
///
/// Allows `/` as a hierarchy separator (e.g. `work/backend` or `父/子`),
/// while rejecting empty segments such as leading `/`, trailing `/`, or `//`.
///
/// ```
/// use outlinemd::markup::is_valid_tag_body;
///
/// assert!(is_valid_tag_body("work"));
/// assert!(is_valid_tag_body("work/backend/api"));
/// assert!(is_valid_tag_body("父/子"));
/// assert!(!is_valid_tag_body(""));
/// assert!(!is_valid_tag_body("/work"));
/// assert!(!is_valid_tag_body("work/"));
/// assert!(!is_valid_tag_body("work//api"));
/// ```
pub fn is_valid_tag_body(body: &str) -> bool {
    !body.is_empty() && body.chars().all(is_tag_char) && body.split('/').all(|seg| !seg.is_empty())
}

/// Iterate the non-empty `/`-separated hierarchy segments of a `#tag` or `@mention`.
///
/// ```
/// use outlinemd::markup::tag_segments;
///
/// let segs: Vec<_> = tag_segments("#父/子/孙").collect();
/// assert_eq!(segs, vec!["父", "子", "孙"]);
/// ```
pub fn tag_segments(tag: &str) -> impl Iterator<Item = &str> {
    let body = tag.strip_prefix(['#', '@']).unwrap_or(tag);
    body.split('/').filter(|seg| !seg.is_empty())
}

/// Nesting depth of a `#tag` (`0` for `#work`, `1` for `#work/api`, `2` for `#work/api/v2`).
/// `@mention` tokens are flat and always have depth `0`.
///
/// ```
/// use outlinemd::markup::tag_depth;
///
/// assert_eq!(tag_depth("#work"), 0);
/// assert_eq!(tag_depth("#work/api"), 1);
/// assert_eq!(tag_depth("#父/子/孙"), 2);
/// assert_eq!(tag_depth("@alice"), 0);
/// ```
pub fn tag_depth(tag: &str) -> usize {
    if !tag.starts_with('#') {
        return 0;
    }
    tag_segments(tag).count().saturating_sub(1)
}

/// Immediate parent of a hierarchical `#tag`, or `None` for top-level tags and `@mention`s.
///
/// ```
/// use outlinemd::markup::tag_parent;
///
/// assert_eq!(tag_parent("#work"), None);
/// assert_eq!(tag_parent("#work/api"), Some("#work"));
/// assert_eq!(tag_parent("#父/子/孙"), Some("#父/子"));
/// assert_eq!(tag_parent("@team/alice"), None);
/// ```
pub fn tag_parent(tag: &str) -> Option<&str> {
    if !tag.starts_with('#') {
        return None;
    }
    let trimmed = tag.trim_end_matches('/');
    let idx = trimmed.rfind('/')?;
    (idx > 1).then(|| &trimmed[..idx])
}

/// All strict ancestor prefixes of a hierarchical `#tag`, from root to immediate parent.
///
/// ```
/// use outlinemd::markup::tag_ancestors;
///
/// assert!(tag_ancestors("#work").is_empty());
/// assert_eq!(tag_ancestors("#work/backend/api"), vec!["#work", "#work/backend"]);
/// assert_eq!(tag_ancestors("#父/子/孙"), vec!["#父", "#父/子"]);
/// ```
pub fn tag_ancestors(tag: &str) -> Vec<&str> {
    if !tag.starts_with('#') {
        return Vec::new();
    }
    let trimmed = tag.trim_end_matches('/');
    let mut out = Vec::new();
    let mut prev_slash = 0usize;
    for (idx, ch) in trimmed.char_indices().skip(1) {
        if ch == '/' {
            if idx > prev_slash + 1 {
                out.push(&trimmed[..idx]);
            }
            prev_slash = idx;
        }
    }
    out
}

/// Split a tag into `(muted_parent_prefix_with_slash, leaf_label)` for hierarchical display.
///
/// Top-level tags and `@mention`s return `("", tag)`.
///
/// ```
/// use outlinemd::markup::tag_split_hierarchy;
///
/// assert_eq!(tag_split_hierarchy("#work"), ("", "#work"));
/// assert_eq!(tag_split_hierarchy("#work/backend/api"), ("#work/backend/", "api"));
/// assert_eq!(tag_split_hierarchy("#父/子"), ("#父/", "子"));
/// assert_eq!(tag_split_hierarchy("@alice"), ("", "@alice"));
/// ```
pub fn tag_split_hierarchy(tag: &str) -> (&str, &str) {
    if !tag.starts_with('#') {
        return ("", tag);
    }
    let trimmed = tag.trim_end_matches('/');
    if let Some(idx) = trimmed.rfind('/') {
        if idx > 1 && idx + 1 < trimmed.len() {
            return (&trimmed[..=idx], &trimmed[idx + 1..]);
        }
    }
    ("", tag)
}

/// Whether folded `candidate_lower` satisfies folded `query_lower` under hierarchical `#tag` rules.
///
/// - Exact match always succeeds (`#work` matches `#work`, `@ann` matches `@ann`).
/// - For `#` tags, a parent query matches any descendant separated by `/` (`#work` matches
///   `#work/api`, `#父` matches `#父/子`), while preserving segment boundaries (`#work` does
///   not match `#workday`, `#父` does not match `#父亲`).
/// - A trailing `/` (`#work/`) matches descendants only, not the bare parent `#work`.
/// - `@mention` tokens remain exact-match only.
///
/// ```
/// use outlinemd::markup::tag_matches_hierarchy;
///
/// assert!(tag_matches_hierarchy("#work", "#work"));
/// assert!(tag_matches_hierarchy("#work/api", "#work"));
/// assert!(tag_matches_hierarchy("#父/子/孙", "#父"));
/// assert!(tag_matches_hierarchy("#父/子/孙", "#父/子"));
/// assert!(tag_matches_hierarchy("#父/子", "#父/"));
/// assert!(!tag_matches_hierarchy("#父", "#父/"));
/// assert!(!tag_matches_hierarchy("#workday", "#work"));
/// assert!(!tag_matches_hierarchy("#父亲", "#父"));
/// assert!(!tag_matches_hierarchy("@team/alice", "@team"));
/// ```
pub fn tag_matches_hierarchy(candidate_lower: &str, query_lower: &str) -> bool {
    if candidate_lower == query_lower {
        return true;
    }
    if !query_lower.starts_with('#') || !candidate_lower.starts_with('#') {
        return false;
    }
    if query_lower.ends_with('/') {
        query_lower.len() > 2 && candidate_lower.starts_with(query_lower) && candidate_lower.len() > query_lower.len()
    } else {
        query_lower.len() > 1
            && candidate_lower.starts_with(query_lower)
            && candidate_lower.as_bytes().get(query_lower.len()) == Some(&b'/')
            && candidate_lower.len() > query_lower.len() + 1
    }
}

/// Whether the two-character marker at the start of `s` begins a style: text follows it directly,
/// and the marker comes again.
fn opens_pair(s: &str) -> bool {
    let (marker, after) = s.split_at(2);
    !after.starts_with(char::is_whitespace) && after.contains(marker)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
}

/// Whether a URL or date right after `prev` is part of its word. Chinese puts no spaces between
/// words, so its characters don't count.
fn joins_word(prev: Option<char>) -> bool {
    prev.is_some_and(|c| is_word_char(c) && !is_cjk_or_fullwidth_punct(c))
}

/// Punctuation of Chinese and Japanese text, quotes and dashes included.
fn is_cjk_punct(c: char) -> bool {
    matches!(
        c,
        '\u{2014}'
            | '\u{2018}'..='\u{201F}'
            | '\u{2026}'
            | '\u{3001}'..='\u{3003}'
            | '\u{3008}'..='\u{3011}'
            | '\u{3014}'..='\u{301F}'
            | '\u{FF01}'..='\u{FF0F}'
            | '\u{FF1A}'..='\u{FF20}'
            | '\u{FF3B}'..='\u{FF40}'
            | '\u{FF5B}'..='\u{FF65}'
    )
}

/// Extract the opaque node identifier from an internal `flowie:<id>` link URL.
///
/// Valid identifiers contain exactly 32 ASCII hexadecimal digits, with optional `-`
/// UUID hyphens. Returns the identifier slice after `"flowie:"`, or `None` for
/// external URLs and malformed IDs.
///
/// ```
/// use outlinemd::markup::internal_link_id;
///
/// assert_eq!(
///     internal_link_id("flowie:c239e043175d4aa28788a118eaf4eb92"),
///     Some("c239e043175d4aa28788a118eaf4eb92"),
/// );
/// assert_eq!(
///     internal_link_id("flowie:c239e043-175d-4aa2-8788-a118eaf4eb92"),
///     Some("c239e043-175d-4aa2-8788-a118eaf4eb92"),
/// );
/// assert_eq!(internal_link_id("flowie:12"), None);
/// assert_eq!(internal_link_id("https://flowie.org"), None);
/// ```
pub fn internal_link_id(url: &str) -> Option<&str> {
    let id = url.strip_prefix("flowie:")?;
    let mut hex_digits = 0usize;
    for b in id.bytes() {
        if b == b'-' {
            continue;
        }
        if !b.is_ascii_hexdigit() {
            return None;
        }
        hex_digits += 1;
    }
    (hex_digits == 32).then_some(id)
}

/// A stretch of inline markup whose syntax characters can be folded away while editing.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    /// The whole span, syntax included.
    pub range: Range<usize>,
    /// The opening syntax (`**`, `{red}`, `[`, the `\` of an escape, …).
    pub open: Range<usize>,
    /// The closing syntax (`**`, `{/}`, `](url)`, …); `None` for escapes and for
    /// a style whose closing marker was taken by other markup.
    pub close: Option<Range<usize>>,
    /// What kind of foldable syntax this span represents.
    pub kind: SpanKind,
}

/// Classification of a foldable inline [`Span`].
#[derive(Debug, Clone, PartialEq)]
pub enum SpanKind {
    /// Bold, italic, strike, highlight or a color.
    Style,
    /// `\` plus the character it escapes.
    Escape,
    /// `` `code` ``.
    Code,
    /// `[label](url)`; `internal` is `true` when `url` matches [`internal_link_id`].
    Link {
        /// Byte range of the visible link label inside `[…]`.
        label: Range<usize>,
        /// Whether the target URL is a valid internal `flowie:<id>` reference.
        internal: bool,
    },
    /// `$…$` or `$$…$$` formula.
    Math {
        /// Byte range of the LaTeX source inside the delimiters.
        source: Range<usize>,
        /// `true` for `$$…$$` display math, `false` for `$…$` inline math.
        display: bool,
    },
}

impl Span {
    /// The span's syntax character byte ranges (opening marker, plus closing marker if present).
    pub fn markers(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        std::iter::once(self.open.clone()).chain(self.close.clone())
    }

    /// Whether an editor whose caret is at `at` (or composing text over it) shows this span as
    /// typed. A caret right against the outside counts, so the syntax a key would delete is in
    /// sight. Links never do: their address would push the rest of the line away.
    pub fn is_revealed_by(&self, at: &Range<usize>) -> bool {
        !matches!(self.kind, SpanKind::Link { .. }) && self.range.start <= at.end && at.start <= self.range.end
    }

    /// Whether the span has nothing between its markers (`****`, `{red}{/}`).
    pub fn is_empty(&self) -> bool {
        self.markers().map(|m| m.len()).sum::<usize>() == self.range.len()
    }
}

/// Parsed inline markup: styled [`Run`]s plus the foldable [`Span`]s they form.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Markup {
    /// Ordered, contiguous runs covering the input text.
    pub runs: Vec<Run>,
    /// Foldable spans in order of their closing marker.
    pub spans: Vec<Span>,
}

#[derive(Clone, Copy)]
enum Toggle {
    Bold,
    Italic,
    Strike,
    Highlight,
}

struct Parser<'a> {
    s: &'a str,
    runs: Vec<Run>,
    spans: Vec<Span>,
    bold: bool,
    italic: bool,
    strike: bool,
    highlight: bool,
    color: Option<u8>,
    /// Opening marker of each open toggle (by `Toggle`) and of the open color.
    opened: [Option<Range<usize>>; 5],
    text_start: usize,
}

impl<'a> Parser<'a> {
    fn flush(&mut self, upto: usize) {
        if upto > self.text_start {
            self.push(self.text_start..upto, Kind::Text);
        }
        self.text_start = upto;
    }

    fn push(&mut self, range: Range<usize>, kind: Kind) {
        if range.is_empty() {
            return;
        }
        // Merge adjacent plain text runs with identical style.
        if let Some(last) = self.runs.last_mut() {
            if last.kind == Kind::Text
                && kind == Kind::Text
                && last.range.end == range.start
                && (last.bold, last.italic, last.strike, last.highlight, last.color)
                    == (self.bold, self.italic, self.strike, self.highlight, self.color)
            {
                last.range.end = range.end;
                return;
            }
        }
        self.runs.push(Run {
            range,
            kind,
            bold: self.bold,
            italic: self.italic,
            strike: self.strike,
            highlight: self.highlight,
            color: self.color,
        });
    }

    fn emit(&mut self, at: usize, range: Range<usize>, kind: Kind) {
        self.flush(at);
        let end = range.end;
        self.push(range, kind);
        self.text_start = end;
    }

    /// The words of a web link, with the styles inside them. Anything else in there is part of
    /// the link.
    fn emit_label(&mut self, label: Range<usize>, url: &str) {
        let at = label.start;
        self.flush(at);
        let inner = parse_markup(&self.s[label.clone()]);
        for run in inner.runs {
            let range = at + run.range.start..at + run.range.end;
            let kind = if run.kind == Kind::Marker { Kind::Marker } else { Kind::Link { url: url.to_string() } };
            let run = Run {
                range,
                kind,
                bold: self.bold || run.bold,
                italic: self.italic || run.italic,
                strike: self.strike || run.strike,
                highlight: self.highlight || run.highlight,
                color: run.color.or(self.color),
            };
            match self.runs.last_mut() {
                Some(last) if run.kind != Kind::Marker && last.range.end == run.range.start && last.looks_like(&run) => {
                    last.range.end = run.range.end;
                }
                _ => self.runs.push(run),
            }
        }
        let shift = |r: Range<usize>| at + r.start..at + r.end;
        self.spans.extend(
            inner.spans.into_iter().filter(|sp| matches!(sp.kind, SpanKind::Style | SpanKind::Code | SpanKind::Escape)).map(|sp| Span {
                range: shift(sp.range),
                open: shift(sp.open),
                close: sp.close.map(shift),
                kind: sp.kind,
            }),
        );
        self.text_start = label.end;
    }

    fn flag(&mut self, t: Toggle) -> &mut bool {
        match t {
            Toggle::Bold => &mut self.bold,
            Toggle::Italic => &mut self.italic,
            Toggle::Strike => &mut self.strike,
            Toggle::Highlight => &mut self.highlight,
        }
    }

    fn emit_toggle(&mut self, at: usize, len: usize, t: Toggle) {
        let marker = at..at + len;
        if *self.flag(t) {
            self.flush(at);
            *self.flag(t) = false;
            self.emit(at, marker.clone(), Kind::Marker);
            self.close_span(t as usize, marker);
        } else {
            self.emit(at, marker.clone(), Kind::Marker);
            *self.flag(t) = true;
            self.opened[t as usize] = Some(marker);
        }
    }

    fn close_span(&mut self, slot: usize, close: Range<usize>) {
        if let Some(open) = self.opened[slot].take() {
            self.spans.push(Span { range: open.start..close.end, open, close: Some(close), kind: SpanKind::Style });
        }
    }

    /// Styles still open at the end (their closing marker went to other markup)
    /// run to the end of the text.
    fn finish(mut self) -> Markup {
        self.flush(self.s.len());
        let end = self.s.len();
        for open in self.opened.iter_mut().filter_map(Option::take) {
            self.spans.push(Span { range: open.start..end, open, close: None, kind: SpanKind::Style });
        }
        Markup { runs: self.runs, spans: self.spans }
    }

    fn prev_char(&self, i: usize) -> Option<char> {
        self.s[..i].chars().next_back()
    }
}

/// Parse inline markup in `s` into styled [`Run`]s.
///
/// ```
/// use outlinemd::markup::{parse, Kind};
///
/// let s = "see [docs](https://flowie.org)";
/// let runs = parse(s);
/// assert!(runs.iter().any(|r| matches!(&r.kind, Kind::Link { url } if url == "https://flowie.org")));
/// ```
pub fn parse(s: &str) -> Vec<Run> {
    parse_markup(s).runs
}

/// Like [`parse`], also pairing syntax markers into foldable [`Span`]s.
///
/// ```
/// use outlinemd::markup::{parse_markup, SpanKind};
///
/// let parsed = parse_markup("a **bold** $x^2$");
/// assert_eq!(parsed.spans.len(), 2);
/// assert_eq!(parsed.spans[0].kind, SpanKind::Style);
/// assert_eq!(parsed.spans[1].kind, SpanKind::Math { source: 12..15, display: false });
/// ```
pub fn parse_markup(s: &str) -> Markup {
    const COLOR: usize = 4;
    let mut p = Parser {
        s,
        runs: Vec::new(),
        spans: Vec::new(),
        bold: false,
        italic: false,
        strike: false,
        highlight: false,
        color: None,
        opened: Default::default(),
        text_start: 0,
    };
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        let c = rest.chars().next().unwrap();
        // Escapes: hide the backslash, keep the next char literal.
        if c == '\\' {
            if let Some(n) = rest[1..].chars().next() {
                if n.is_ascii_punctuation() {
                    p.emit(i, i..i + 1, Kind::Marker);
                    let end = i + 1 + n.len_utf8();
                    p.spans.push(Span { range: i..end, open: i..i + 1, close: None, kind: SpanKind::Escape });
                    i = end;
                    continue;
                }
            }
        }
        // Display math $$…$$
        if let Some(after) = rest.strip_prefix("$$") {
            if let Some(end) = after.find("$$") {
                if end > 0 {
                    let src = i + 2..i + 2 + end;
                    let full = i..src.end + 2;
                    p.emit(i, full.clone(), Kind::Math { source: src.clone(), display: true });
                    p.spans.push(Span {
                        range: full,
                        open: i..i + 2,
                        close: Some(src.end..src.end + 2),
                        kind: SpanKind::Math { source: src, display: true },
                    });
                    i = i + 2 + end + 2;
                    continue;
                }
            }
        }
        // Inline math $…$ (pandoc rules: no space after opening / before closing,
        // closing not followed by a digit — so "$5 and $6" stays text).
        if c == '$' {
            if let Some(end) = find_inline_math_end(s, i) {
                let src = i + 1..end;
                let full = i..end + 1;
                p.emit(i, full.clone(), Kind::Math { source: src.clone(), display: false });
                p.spans.push(Span {
                    range: full,
                    open: i..i + 1,
                    close: Some(end..end + 1),
                    kind: SpanKind::Math { source: src, display: false },
                });
                i = end + 1;
                continue;
            }
        }
        if c == '`' {
            if let Some(end) = rest[1..].find('`') {
                if end > 0 {
                    let start = i;
                    p.emit(start, start..start + 1, Kind::Marker);
                    p.emit(start + 1, start + 1..start + 1 + end, Kind::Code);
                    p.emit(start + 1 + end, start + 1 + end..start + 2 + end, Kind::Marker);
                    p.spans.push(Span {
                        range: start..start + 2 + end,
                        open: start..start + 1,
                        close: Some(start + 1 + end..start + 2 + end),
                        kind: SpanKind::Code,
                    });
                    i = start + 2 + end;
                    continue;
                }
            }
        }
        if c == '[' {
            if let Some((label_end, url_end)) = find_link(rest) {
                let target = &rest[label_end + 2..url_end];
                let url = target.split(char::is_whitespace).next().unwrap_or(target);
                let internal = internal_link_id(url).is_some();
                p.emit(i, i..i + 1, Kind::Marker);
                match internal {
                    true => p.emit(i + 1, i + 1..i + label_end, Kind::Link { url: url.to_string() }),
                    false => p.emit_label(i + 1..i + label_end, url),
                }
                p.emit(i + label_end, i + label_end..i + url_end + 1, Kind::Marker);
                p.spans.push(Span {
                    range: i..i + url_end + 1,
                    open: i..i + 1,
                    close: Some(i + label_end..i + url_end + 1),
                    kind: SpanKind::Link { label: i + 1..i + label_end, internal },
                });
                i += url_end + 1;
                continue;
            }
        }
        if (rest.starts_with("http://") || rest.starts_with("https://")) && !joins_word(p.prev_char(i)) {
            let mut len = rest.find(|c: char| c.is_whitespace() || "<>\"".contains(c) || is_cjk_punct(c)).unwrap_or(rest.len());
            while let Some(last) = rest[..len].chars().next_back() {
                // A `)` stays when its `(` is part of the address.
                let ends_sentence = ".,;:!?".contains(last) || last == ')' && unmatched_paren(&rest[..len]).is_some();
                if !ends_sentence {
                    break;
                }
                len -= 1;
            }
            let url = rest[..len].to_string();
            p.emit(i, i..i + len, Kind::Link { url });
            i += len;
            continue;
        }
        if (c == '#' || c == '@') && can_start_tag(p.prev_char(i)) {
            let body = rest[1..].find(|c: char| !is_tag_char(c)).unwrap_or(rest.len() - 1);
            if body > 0 {
                let kind = if c == '#' { Kind::Tag } else { Kind::Mention };
                p.emit(i, i..i + 1 + body, kind);
                i += 1 + body;
                continue;
            }
        }
        if rest.starts_with("==") && (p.highlight || opens_pair(rest)) {
            p.emit_toggle(i, 2, Toggle::Highlight);
            i += 2;
            continue;
        }
        if c == '{' {
            if p.color.is_some() && rest.starts_with("{/}") {
                p.flush(i);
                p.color = None;
                p.emit(i, i..i + 3, Kind::Marker);
                p.close_span(COLOR, i..i + 3);
                i += 3;
                continue;
            }
            if p.color.is_none() {
                if let Some(close) = rest.find('}') {
                    let name = &rest[1..close];
                    if let Some(ix) = COLORS.iter().position(|c| *c == name) {
                        if rest[close..].contains("{/}") {
                            p.emit(i, i..i + close + 1, Kind::Marker);
                            p.color = Some(ix as u8);
                            p.opened[COLOR] = Some(i..i + close + 1);
                            i += close + 1;
                            continue;
                        }
                    }
                }
            }
        }
        if c.is_ascii_digit() && !joins_word(p.prev_char(i)) {
            if let Some(len) = date_len(rest) {
                p.emit(i, i..i + len, Kind::Date);
                i += len;
                continue;
            }
        }
        if p.bold
            && p.italic
            && (rest.starts_with("***") || rest.starts_with("___"))
            && p.opened[Toggle::Italic as usize]
                .as_ref()
                .zip(p.opened[Toggle::Bold as usize].as_ref())
                .is_some_and(|(it, bd)| it.start > bd.start)
        {
            p.emit_toggle(i, 1, Toggle::Italic);
            i += 1;
            continue;
        }
        // Bold ends with the marker it began with.
        let bold_open = p.opened[Toggle::Bold as usize].clone().filter(|_| p.bold).map(|open| &s[open]);
        if rest.starts_with("**") && bold_open.map_or_else(|| rest[2..].contains("**"), |open| open == "**") {
            p.emit_toggle(i, 2, Toggle::Bold);
            i += 2;
            continue;
        }
        if rest.starts_with("__") {
            // Four or more are a blank to fill in.
            let row = rest.len() - rest.trim_start_matches('_').len();
            if row >= 4 {
                i += row;
                continue;
            }
            if bold_open.map_or_else(|| opens_pair(rest), |open| open == "__") {
                p.emit_toggle(i, 2, Toggle::Bold);
                i += 2;
                continue;
            }
        }
        if rest.starts_with("~~") && (p.strike || rest[2..].contains("~~")) {
            p.emit_toggle(i, 2, Toggle::Strike);
            i += 2;
            continue;
        }
        if c == '*' || c == '_' {
            let prev = p.prev_char(i);
            let next = rest[1..].chars().next();
            // `**` or `__` that isn't bold yet (still being typed) is not an empty italic.
            let can_open = !p.italic
                && next.is_some_and(|n| !n.is_whitespace() && n != c)
                && (c == '*' || prev.is_none_or(|ch| !is_word_char(ch)))
                && rest[1..].contains(c);
            let can_close = p.italic && prev.is_some_and(|ch| !ch.is_whitespace()) && (c == '*' || next.is_none_or(|ch| !is_word_char(ch)));
            if can_open || can_close {
                p.emit_toggle(i, 1, Toggle::Italic);
                i += 1;
                continue;
            }
        }
        i += c.len_utf8();
    }
    p.finish()
}

/// Length of a valid Gregorian ISO date (`YYYY-MM-DD`) at the start of `s`, if any.
///
/// ```
/// use outlinemd::markup::date_len;
///
/// assert_eq!(date_len("2024-02-29 leap"), Some(10));
/// assert_eq!(date_len("2025-02-29 invalid"), None);
/// ```
pub fn date_len(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.len() < 10 {
        return None;
    }
    let digits = |r: Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    if !(digits(0..4) && b[4] == b'-' && digits(5..7) && b[7] == b'-' && digits(8..10)) {
        return None;
    }
    if b.get(10).is_some_and(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let year: u32 = s[0..4].parse().ok()?;
    let month: u32 = s[5..7].parse().ok()?;
    let day: u32 = s[8..10].parse().ok()?;
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
            if leap {
                29
            } else {
                28
            }
        }
        _ => return None,
    };
    (1..=max_day).contains(&day).then_some(10)
}

fn is_cjk_or_fullwidth_punct(c: char) -> bool {
    matches!(
        c,
        '\u{3000}'..='\u{303F}'
            | '\u{3040}'..='\u{30FF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{FF00}'..='\u{FFEF}'
            | '\u{20000}'..='\u{2FA1F}'
    )
}

fn find_inline_math_end(s: &str, open: usize) -> Option<usize> {
    let after = s[open + 1..].chars().next()?;
    if after.is_whitespace() || after == '$' {
        return None;
    }
    if after.is_ascii_digit() {
        let mut k = open + 1;
        let bytes = s.as_bytes();
        while k < bytes.len() {
            if bytes[k].is_ascii_digit() {
                k += 1;
            } else if matches!(bytes[k], b'.' | b',') && bytes.get(k + 1).is_some_and(u8::is_ascii_digit) {
                k += 2;
            } else {
                break;
            }
        }
        if s[k..].chars().next().is_some_and(is_cjk_or_fullwidth_punct) {
            return None;
        }
    }
    let mut j = open + 1;
    while j < s.len() {
        let rest = &s[j..];
        let c = rest.chars().next()?;
        if c == '\\' {
            j += 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
            continue;
        }
        if c == '$' {
            let before = s[..j].chars().next_back()?;
            let next = rest[1..].chars().next();
            return (!before.is_whitespace() && next.is_none_or(|n| !n.is_ascii_digit())).then_some(j);
        }
        j += c.len_utf8();
    }
    None
}

/// The first `)` in the first word of `s` that no `(` before it opens.
fn unmatched_paren(s: &str) -> Option<usize> {
    let mut open = 0usize;
    for (i, c) in s.char_indices() {
        match c {
            '(' => open += 1,
            ')' if open == 0 => return Some(i),
            ')' => open -= 1,
            c if c.is_whitespace() => return None,
            _ => {}
        }
    }
    None
}

/// Where the `)` of `url "title")` is, when `s` starts with that.
fn titled_end(s: &str) -> Option<usize> {
    // An address that ends before the space leaves the title to a later link.
    let space = s.find(char::is_whitespace).filter(|&i| i > 0 && unmatched_paren(&s[..i]).is_none())?;
    let quoted = s[space..].trim_start_matches(' ');
    let quote = quoted.chars().next().filter(|c| "\"'".contains(*c))?;
    let after = &quoted[1 + quoted[1..].find(quote)? + 1..];
    after.starts_with(')').then_some(s.len() - after.len())
}

/// The address in the closing syntax of a link, `](url "title")`, and the title with the space
/// before it, empty without one. Whoever writes a new address keeps the title.
///
/// ```
/// use outlinemd::markup::link_target;
///
/// assert_eq!(link_target(r#"](https://a.org "Home")"#), ("https://a.org", r#" "Home""#));
/// assert_eq!(link_target("](https://a.org)"), ("https://a.org", ""));
/// ```
pub fn link_target(close: &str) -> (&str, &str) {
    let target = close.strip_prefix("](").and_then(|s| s.strip_suffix(')')).unwrap_or_default();
    target.split_at(target.find(char::is_whitespace).unwrap_or(target.len()))
}

/// For `[label](url)` or `[label](url "title")` at the start of `s`: (index of `]`, index of `)`).
fn find_link(s: &str) -> Option<(usize, usize)> {
    let close = s.find(']')?;
    if close < 2 || !s[close..].starts_with("](") {
        return None;
    }
    let target = &s[close + 2..];
    // Parentheses inside the address come in pairs; without that, the first `)` ends it.
    let url_end = close + 2 + titled_end(target).or_else(|| unmatched_paren(target)).or_else(|| target.find(')'))?;
    if url_end == close + 2 || titled_end(target).is_none() && s[close + 2..url_end].contains(char::is_whitespace) {
        return None;
    }
    Some((close, url_end))
}

/// Text with inline markers removed, e.g. for window titles and breadcrumbs.
pub fn plain_text(s: &str) -> String {
    plain_text_cow(s).into_owned()
}

/// Borrow marker-free labels for callers that only compare them. Tags, dates, bare links
/// and math retain their original text in `plain_text`.
pub fn plain_text_cow(s: &str) -> Cow<'_, str> {
    if s.bytes().any(|b| matches!(b, b'\\' | b'`' | b'[' | b'*' | b'_' | b'~' | b'=' | b'{')) {
        Cow::Owned(parse(s).into_iter().filter(|r| r.kind != Kind::Marker).map(|r| &s[r.range]).collect())
    } else {
        Cow::Borrowed(s)
    }
}

/// Marker-free plain text for `range` inside `full`, parsing `full` once so even partial
/// selections inside `**bold**`, `{red}text{/}` or `[label](url)` strip enclosing markers.
/// Leaves `code` blocks verbatim.
///
/// ```
/// use outlinemd::markup::plain_text_range;
///
/// assert_eq!(plain_text_range("a **bold** b", 3..9, false), "bold");
/// assert_eq!(plain_text_range("a **bold** b", 2..10, true), "**bold**");
/// ```
pub fn plain_text_range(full: &str, range: Range<usize>, code: bool) -> String {
    let start = full.floor_char_boundary(range.start.min(full.len()));
    let end = full.floor_char_boundary(range.end.min(full.len())).max(start);
    if start >= end {
        return String::new();
    }
    if code || !full.bytes().any(|b| matches!(b, b'\\' | b'`' | b'[' | b'*' | b'_' | b'~' | b'=' | b'{')) {
        return full[start..end].to_string();
    }
    let mut out = String::with_capacity(end - start);
    for run in parse(full) {
        if run.kind == Kind::Marker {
            continue;
        }
        let s = run.range.start.max(start);
        let e = run.range.end.min(end);
        if s < e {
            out.push_str(&full[s..e]);
        }
    }
    out
}

/// Byte ranges of `terms` inside `text` (case-insensitive), sorted and merged into
/// non-overlapping spans.
///
/// Each term is expected to be pre-lowercased (matching [`str::to_lowercase`]). Returns an empty
/// vector if lowercasing `text` changes its UTF-8 byte length so returned offsets are always valid
/// byte boundaries in `text`.
///
/// ```
/// use outlinemd::markup::find_highlights;
///
/// assert_eq!(find_highlights("Hello hello", &["hello".into()]), vec![0..5, 6..11]);
/// assert_eq!(find_highlights("Hello world", &["hello".into(), "lo wo".into()]), vec![0..8]);
/// ```
pub fn find_highlights(text: &str, terms: &[String]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    if terms.is_empty() {
        return out;
    }
    // Lowercasing may change byte lengths for some scripts; skip rather than return misaligned offsets.
    let lower = text.to_lowercase();
    if lower.len() != text.len() {
        return out;
    }
    for term in terms {
        if term.is_empty() {
            continue;
        }
        let mut start = 0;
        while let Some(pos) = lower[start..].find(term.as_str()) {
            let s = start + pos;
            out.push(s..s + term.len());
            start = s + term.len();
        }
    }
    out.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for r in out {
        if let Some(last) = merged.last_mut() {
            if r.start <= last.end {
                last.end = last.end.max(r.end);
                continue;
            }
        }
        merged.push(r);
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_link_id_validates_hex_and_hyphens() {
        let bare = "c239e043175d4aa28788a118eaf4eb92";
        let dashed = "c239e043-175d-4aa2-8788-a118eaf4eb92";
        assert_eq!(internal_link_id(&format!("flowie:{bare}")), Some(bare));
        assert_eq!(internal_link_id(&format!("flowie:{dashed}")), Some(dashed));
        assert_eq!(internal_link_id("flowie:12"), None);
        assert_eq!(internal_link_id("flowie:zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"), None);
        assert_eq!(internal_link_id("https://example.com"), None);
    }

    #[test]
    fn parse_markup_identifies_internal_links_math_and_styles() {
        let id = "c239e043175d4aa28788a118eaf4eb92";
        let raw = format!("see **bold** [page](flowie:{id}) [web](https://example.com) $x^2$");
        let parsed = parse_markup(&raw);
        assert!(parsed.spans.iter().any(|s| matches!(s.kind, SpanKind::Link { internal: true, .. })));
        assert!(parsed.spans.iter().any(|s| matches!(s.kind, SpanKind::Link { internal: false, .. })));
        assert!(parsed.spans.iter().any(|s| matches!(s.kind, SpanKind::Math { display: false, .. })));
        assert_eq!(plain_text(&raw), "see bold page web $x^2$");
    }

    /// What `s` shows with a style, one piece per run.
    fn styled(s: &str, is: fn(&Run) -> bool) -> String {
        let runs = parse(s);
        let pieces: Vec<&str> = runs.iter().filter(|r| r.kind != Kind::Marker && is(r)).map(|r| &s[r.range.clone()]).collect();
        pieces.join("|")
    }

    #[test]
    fn a_highlight_starts_right_at_its_text() {
        for (s, want) in [
            ("a == b && c == d", ""),
            ("==重点== 和 ==两个 词==", "重点|两个 词"),
            ("前==重点==后", "重点"),
            ("==typing ==", "typing "),
            ("a == b, ==c==", "c"),
        ] {
            assert_eq!(styled(s, |r| r.highlight), want, "{s}");
        }
        assert!(parse_markup("a====b").spans[0].is_empty());
    }

    #[test]
    fn underscores_make_bold_as_asterisks_do() {
        for (s, want) in [("__粗体__", "粗体"), ("这是__重点__内容", "重点"), ("a__b__c", "b"), ("姓名____ 年龄____", ""), ("__ a __", "")]
        {
            assert_eq!(styled(s, |r| r.bold), want, "{s}");
        }
        assert_eq!(styled("___both___ x", |r| r.bold && r.italic), "both");
        assert_eq!(styled("__a _b_ c__", |r| r.italic), "b");
    }

    #[test]
    fn addresses_keep_their_own_parentheses() {
        for (s, want) in [
            ("[Rust](https://w.org/Rust_(lang)) 好", "https://w.org/Rust_(lang)"),
            ("([a](https://a.org/x))", "https://a.org/x"),
            ("[a](https://a.org/f(g(x))/y)", "https://a.org/f(g(x))/y"),
            ("[a](https://a.org/(x) b)", "https://a.org/(x"),
            ("[a](https://a.org/(x)", "https://a.org/(x"),
            ("https://w.org/Rust_(lang)", "https://w.org/Rust_(lang)"),
            ("(见 https://w.org/Rust_(lang)).", "https://w.org/Rust_(lang)"),
            ("(https://a.org/x).", "https://a.org/x"),
        ] {
            let urls: Vec<_> =
                parse(s).into_iter().filter_map(|r| if let Kind::Link { url } = r.kind { Some(url) } else { None }).collect();
            assert_eq!(urls, [want], "{s}");
        }
    }

    #[test]
    fn links_may_have_a_title() {
        for s in [r#"[a](https://a.org "说明 (一)") b"#, "[a](https://a.org 'x')"] {
            assert_eq!(parse(s)[1].kind, Kind::Link { url: "https://a.org".into() }, "{s}");
        }
        assert_eq!(plain_text(r#"看[a](https://a.org "说明")。"#), "看a。");
        assert_eq!(plain_text(r#"[a](https://a.org)、[b](https://b.org "说明")"#), "a、b");
        assert!(parse_markup("[a](b c)").spans.is_empty());
    }

    #[test]
    fn a_backslash_hides_before_any_punctuation() {
        assert_eq!(plain_text(r"1\. a\-b \(c\) \==d\== \中 e\f \"), r"1. a-b (c) ==d== \中 e\f \");
    }

    #[test]
    fn words_of_a_web_link_take_styles() {
        let s = "看 [**粗** `x` #a](https://a.org) **[b](https://b.org)**";
        assert_eq!(plain_text(s), "看 粗 x #a b");
        assert_eq!(styled(s, |r| r.bold && matches!(r.kind, Kind::Link { .. })), "粗|b");
        let page = "[**a**](flowie:c239e043175d4aa28788a118eaf4eb92)";
        assert_eq!(plain_text(page), "**a**", "a page link shows the title it was given");
    }

    /// The tokens of `s` that stand for something.
    fn tokens(s: &str) -> Vec<&str> {
        parse(s).into_iter().filter(|r| !matches!(r.kind, Kind::Text | Kind::Marker)).map(|r| &s[r.range]).collect()
    }

    #[test]
    fn urls_dates_and_tags_stand_out_in_chinese_text() {
        for (s, want) in [
            ("见 https://flowie.org。下一句", &["https://flowie.org"][..]),
            ("（https://a.org/x，https://b.org）", &["https://a.org/x", "https://b.org"]),
            ("“https://a.org”和《https://b.org》", &["https://a.org", "https://b.org"]),
            ("官网https://flowie.org", &["https://flowie.org"]),
            ("https://zh.wikipedia.org/wiki/大纲 很长", &["https://zh.wikipedia.org/wiki/大纲"]),
            ("xhttps://a.org 3https://a.org", &[]),
            ("截止2026-12-28前", &["2026-12-28"]),
            ("（2026-12-28）", &["2026-12-28"]),
            ("abc2026-12-28 12026-12-28", &[]),
            ("完成了。#项目，@小林", &["#项目", "@小林"]),
            ("（#项目）“#标签”——@小林", &["#项目", "#标签", "@小林"]),
            ("看#项目 a#b 邮箱a@b.c x.#y", &[]),
        ] {
            assert_eq!(tokens(s), want, "{s}");
        }
    }

    #[test]
    fn find_highlights_merges_overlaps_and_skips_empty_terms() {
        assert_eq!(find_highlights("Hello hello", &["hello".into(), String::new()]), vec![0..5, 6..11]);
        assert_eq!(find_highlights("abcdef", &["abc".into(), "cde".into()]), vec![0..5]);
        assert!(find_highlights("hello", &[]).is_empty());
    }
}
