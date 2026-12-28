//! Rich-text edit, copy, formatting, and split mapping over inline markup.
//!
//! Editors show inline syntax (`**`, `*`, `_`, `~~`, `==`, `{color}…{/}`, `` ` ``, `\`) only
//! around the caret. What is shown is edited as typed. Where it is hidden, raw byte selections and
//! deletions can straddle one side of a paired span or empty a span's visible content.
//! These GPUI-free helpers preserve underlying Markdown data and keep paired
//! markers balanced across edits, clipboard copy, format toggling, and line splits.

use std::ops::Range;

use flowie_core::markup::{self, Span, SpanKind, TextEdit};

/// Result of applying a text edit over hidden rich-text markup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RichTextEdit {
    /// Updated raw Markdown text with paired markers balanced and emptied spans cleaned up.
    pub text: String,
    /// Byte range inside `text` occupied by the newly inserted text (`end` is the new caret).
    pub inserted_range: Range<usize>,
}

/// How Return splits a rich-text bullet after removing any selected range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RichSplit {
    /// Split at the visual start of the bullet (insert an empty bullet before it, keeping text intact).
    AtStart { text: String },
    /// Split at the visual end of the bullet (insert an empty bullet after/under it, keeping text intact).
    AtEnd { text: String },
    /// Split inside the bullet into balanced `head` and `tail` strings, placing the caret at
    /// `tail_caret` on the new bullet.
    Middle { head: String, tail: String, tail_caret: usize },
}

fn has_potential_markup(s: &str) -> bool {
    s.bytes().any(|b| matches!(b, b'\\' | b'`' | b'[' | b'*' | b'_' | b'~' | b'=' | b'{' | b'$'))
}

/// Whether `span`'s syntax markers are hidden in always-rich editing mode.
/// Empty spans (`****`, `{red}{/}`) stay visible, and math spans keep their atomic handling.
pub fn is_folded_rich_span(span: &Span) -> bool {
    !span.is_empty() && !matches!(span.kind, SpanKind::Math { .. })
}

fn is_atomic_span(raw: &str, span: &Span) -> bool {
    matches!(span.kind, SpanKind::Link { internal: true, .. })
        || matches!(&span.kind, SpanKind::Math { source, .. } if !raw[source.clone()].trim().is_empty())
}

fn is_edit_span(raw: &str, span: &Span) -> bool {
    is_folded_rich_span(span) || is_atomic_span(raw, span)
}

fn inner_range(span: &Span) -> Range<usize> {
    let close_start = span.close.as_ref().map_or(span.range.end, |c| c.start);
    span.open.end..close_start
}

fn snap_point_out_of_hidden(raw: &str, pos: usize, spans: &[&Span]) -> usize {
    for sp in spans {
        if sp.kind == SpanKind::Escape && pos == sp.open.end {
            return sp.open.start;
        }
        if is_atomic_span(raw, sp) && sp.range.start < pos && pos < sp.range.end {
            return if pos - sp.range.start <= sp.range.end - pos { sp.range.start } else { sp.range.end };
        }
        for m in sp.markers() {
            if m.start < pos && pos < m.end {
                return if pos - m.start <= m.end - pos { m.start } else { m.end };
            }
        }
    }
    pos
}

/// Replace `range` in `old` with `new`, keeping hidden inline markup balanced and removing
/// wrapper markers whose entire visible content was deleted.
pub fn apply_rich_edit(old: &str, range: Range<usize>, new: &str, code: bool) -> RichTextEdit {
    apply_rich_edit_with_reopened(old, range, new, code, None).0
}

/// [`apply_rich_edit`] where the syntax touching `reveal` is in sight: an edit inside it goes
/// character by character. The two halves of a color still go together, since half of `{red}`
/// means nothing.
pub fn apply_revealed_edit(old: &str, range: Range<usize>, new: &str, code: bool, reveal: Option<&Range<usize>>) -> RichTextEdit {
    if let (Some(at), true, false) = (reveal, new.is_empty(), code) {
        if let Some(edit) = drop_whole_marker(old, &range, at) {
            return edit;
        }
    }
    apply_rich_edit_with_reopened(old, range, new, code, reveal).0
}

fn is_color_span(raw: &str, span: &Span) -> bool {
    span.kind == SpanKind::Style && raw[span.open.clone()].starts_with('{')
}

/// Deleting part of a visible color marker takes the color off; deleting part of a pair with
/// nothing in it (`**|**`) takes the pair.
fn drop_whole_marker(raw: &str, range: &Range<usize>, reveal: &Range<usize>) -> Option<RichTextEdit> {
    if range.is_empty() || !has_potential_markup(raw) {
        return None;
    }
    let parsed = markup::parse_markup(raw);
    // An empty formula or code is not a span yet.
    let at = range.end;
    if reveal.end == at && !parsed.spans.iter().any(|sp| sp.range.start == at || sp.range.end == at) {
        let pair = ["$$", "$", "`"].into_iter().find(|d| raw[..at].ends_with(d) && raw[at..].starts_with(d));
        if let Some(d) = pair {
            let start = at - d.len();
            return Some(RichTextEdit { text: [&raw[..start], &raw[at + d.len()..]].concat(), inserted_range: start..start });
        }
    }
    let span = parsed.spans.iter().find(|sp| {
        sp.kind == SpanKind::Style
            && sp.is_revealed_by(reveal)
            && (is_color_span(raw, sp) || sp.is_empty())
            && sp.markers().any(|m| m.start <= range.start && range.end <= m.end)
    })?;
    let close = span.close.clone()?;
    let text = [&raw[..span.open.start], &raw[span.open.end..close.start], &raw[close.end..]].concat();
    let at = if range.start < span.open.end { span.open.start } else { close.start - span.open.len() };
    Some(RichTextEdit { text, inserted_range: at..at })
}

fn apply_rich_edit_with_reopened(
    old: &str,
    range: Range<usize>,
    new: &str,
    code: bool,
    reveal: Option<&Range<usize>>,
) -> (RichTextEdit, usize) {
    let mut s = old.floor_char_boundary(range.start.min(old.len()));
    let mut e = old.floor_char_boundary(range.end.min(old.len())).max(s);

    // An insertion at either raw edge cannot be inside a marker or atom.
    // Even a hidden escape opener must have a literal character after it.
    if code || (s == e && (s == 0 || s == old.len())) || !has_potential_markup(old) {
        let mut text = String::with_capacity(old.len() - (e - s) + new.len());
        text.push_str(&old[..s]);
        let ins_start = text.len();
        text.push_str(new);
        let ins_end = text.len();
        text.push_str(&old[e..]);
        return (RichTextEdit { text, inserted_range: ins_start..ins_end }, 0);
    }

    let parsed = markup::parse_markup(old);
    let in_sight =
        |sp: &Span| reveal.is_some_and(|at| sp.is_revealed_by(at)) && sp.range.start <= s && e <= sp.range.end && !is_color_span(old, sp);
    let spans: Vec<&Span> = parsed.spans.iter().filter(|sp| is_edit_span(old, sp) && !in_sight(sp)).collect();

    if s == e {
        let pos = snap_point_out_of_hidden(old, s, &spans);
        let mut text = String::with_capacity(old.len() + new.len());
        text.push_str(&old[..pos]);
        let ins_start = text.len();
        text.push_str(new);
        let ins_end = text.len();
        text.push_str(&old[pos..]);
        return (RichTextEdit { text, inserted_range: ins_start..ins_end }, 0);
    }

    // Text replacing the end of a style keeps it, as if typed after deleting the selection. Code
    // and links end before their closing marker.
    let keeps_end = |sp: &Span, s: usize, e: usize| {
        let inner = inner_range(sp);
        !new.is_empty() && !is_atomic_non_nesting_span(sp) && sp.close.is_some() && inner.start < s && s < e && e == inner.end
    };

    // Expand `s..e` to avoid slicing mid-marker, mid-internal-link, or mid-math, and clean up emptied spans.
    loop {
        let prev = (s, e);
        for sp in &spans {
            if is_atomic_span(old, sp) {
                if sp.range.start < s && s < sp.range.end {
                    s = sp.range.start;
                }
                if sp.range.start < e && e < sp.range.end {
                    e = sp.range.end;
                }
            }
            for m in sp.markers() {
                if m.start < s && s < m.end {
                    s = m.start;
                }
                if m.start < e && e < m.end {
                    e = m.end;
                }
            }
        }
        for sp in &spans {
            if !(s < sp.range.end && sp.range.start < e) {
                continue;
            }
            if sp.kind == SpanKind::Escape {
                let esc_char = sp.open.end..sp.range.end;
                if s < esc_char.end && esc_char.start < e {
                    s = s.min(sp.range.start);
                    e = e.max(sp.range.end);
                } else {
                    s = s.min(sp.range.start);
                }
                continue;
            }
            let inner = inner_range(sp);
            let left_survives = inner.start < s && s < sp.range.end;
            let right_survives = (e < inner.end && sp.range.start < e) || keeps_end(sp, s, e);
            match (left_survives, right_survives) {
                (false, false) => {
                    if new.is_empty() || s < inner.start || e > inner.end {
                        s = s.min(sp.range.start);
                        e = e.max(sp.range.end);
                    }
                }
                (true, false) => {
                    e = e.max(sp.range.end);
                }
                (false, true) => {
                    s = s.min(sp.range.start);
                }
                (true, true) => {}
            }
        }
        if (s, e) == prev {
            break;
        }
    }

    let mut closes: Vec<Range<usize>> = Vec::new();
    let mut opens: Vec<Range<usize>> = Vec::new();
    for sp in &spans {
        if !(s < sp.range.end && sp.range.start < e) {
            continue;
        }
        let inner = inner_range(sp);
        let left_survives = inner.start < s && s < sp.range.end;
        let right_survives = (e < inner.end && sp.range.start < e) || keeps_end(sp, s, e);
        if sp.kind != SpanKind::Escape && left_survives && !right_survives {
            if let Some(close) = &sp.close {
                closes.push(close.clone());
            }
        }
        if !left_survives && right_survives {
            opens.push(sp.open.clone());
        }
    }
    closes.sort_unstable_by_key(|r| r.start);
    closes.dedup();
    opens.sort_unstable_by_key(|r| r.start);
    opens.dedup();

    let reopened_len: usize = opens.iter().map(Range::len).sum();
    let extra: usize = closes.iter().map(Range::len).sum::<usize>() + reopened_len;
    let mut text = String::with_capacity(old.len() - (e - s) + new.len() + extra);
    text.push_str(&old[..s]);
    for c in closes {
        text.push_str(&old[c]);
    }
    let ins_start = text.len();
    text.push_str(new);
    let ins_end = text.len();
    for o in opens {
        text.push_str(&old[o]);
    }
    text.push_str(&old[e..]);
    (RichTextEdit { text, inserted_range: ins_start..ins_end }, reopened_len)
}

/// Extract a self-contained, balanced Markdown substring for `range` in `raw` (for Copy / Kill).
pub fn copy_rich_range(raw: &str, range: Range<usize>, code: bool) -> String {
    let s = raw.floor_char_boundary(range.start.min(raw.len()));
    let e = raw.floor_char_boundary(range.end.min(raw.len())).max(s);
    if s >= e {
        return String::new();
    }
    if code || (s == 0 && e == raw.len()) || !has_potential_markup(raw) {
        return raw[s..e].to_string();
    }
    let head_trimmed = if e < raw.len() { apply_rich_edit(raw, e..raw.len(), "", false).text } else { raw.to_string() };
    if s == 0 {
        return head_trimmed;
    }
    let s_clamped = head_trimmed.floor_char_boundary(s.min(head_trimmed.len()));
    if s_clamped == 0 {
        return head_trimmed;
    }
    apply_rich_edit(&head_trimmed, 0..s_clamped, "", false).text
}

/// [`copy_rich_range`] for a selection made where the syntax touching `reveal` shows: part of a
/// formula's source is text like any other.
pub fn copy_revealed_range(raw: &str, range: Range<usize>, code: bool, reveal: Option<&Range<usize>>) -> String {
    let part_of_source = !code
        && raw.contains('$')
        && reveal.is_some_and(|at| {
            markup::parse_markup(raw).spans.iter().any(|sp| {
                matches!(sp.kind, SpanKind::Math { .. })
                    && sp.is_revealed_by(at)
                    && sp.range.start <= range.start
                    && range.end <= sp.range.end
            })
        });
    match raw.get(range.clone()).filter(|_| part_of_source) {
        Some(source) => source.to_string(),
        None => copy_rich_range(raw, range, code),
    }
}

/// Normalize a selection before applying `recolor` so half-selected style delimiters do not
/// interleave with `{color}…{/}` markers.
pub fn normalize_color_range(raw: &str, sel: Range<usize>) -> Range<usize> {
    let mut s = raw.floor_char_boundary(sel.start.min(raw.len()));
    let mut e = raw.floor_char_boundary(sel.end.min(raw.len())).max(s);
    if s >= e || !has_potential_markup(raw) {
        return s..e;
    }
    let parsed = markup::parse_markup(raw);
    for sp in parsed.spans.iter().filter(|sp| is_edit_span(raw, sp) && sp.kind != SpanKind::Escape) {
        if is_atomic_span(raw, sp) {
            if s < sp.range.end && sp.range.start < e {
                s = s.min(sp.range.start);
                e = e.max(sp.range.end);
            }
            continue;
        }
        let inner = inner_range(sp);
        if s <= inner.start && inner.end <= e {
            s = s.min(sp.range.start);
            e = e.max(sp.range.end);
        } else {
            if sp.open.start <= s && s < sp.open.end && e <= inner.end {
                s = sp.open.end;
            }
            if let Some(close) = &sp.close {
                if inner.start <= s && close.start < e && e <= close.end {
                    e = close.start;
                }
            }
        }
    }
    s..e.max(s)
}

fn normalize_sel(raw: &str, sel: Range<usize>) -> Range<usize> {
    let (a, b) = if sel.start <= sel.end { (sel.start, sel.end) } else { (sel.end, sel.start) };
    let s = raw.floor_char_boundary(a.min(raw.len()));
    let e = raw.floor_char_boundary(b.min(raw.len())).max(s);
    s..e
}

fn is_atomic_non_nesting_span(span: &Span) -> bool {
    matches!(span.kind, SpanKind::Code | SpanKind::Math { .. } | SpanKind::Link { .. })
}

fn is_style_wrapper(open: &str, close: &str) -> bool {
    matches!((open, close), ("**", "**") | ("*", "*") | ("~~", "~~") | ("==", "=="))
}

fn all_hidden_in(spans: &[&Span], from: usize, to: usize) -> bool {
    if from >= to {
        return true;
    }
    let mut hidden: Vec<Range<usize>> = spans.iter().flat_map(|sp| sp.markers()).collect();
    hidden.sort_unstable_by_key(|r| r.start);
    let mut cur = from;
    for m in hidden {
        if m.end <= cur {
            continue;
        }
        if m.start > cur {
            return false;
        }
        cur = cur.max(m.end);
        if cur >= to {
            return true;
        }
    }
    cur >= to
}

/// Whether `s..e` lies strictly outside every folded marker (either disjoint from a span or
/// completely inside the inner content of `SpanKind::Style` spans).
fn selection_avoids_markers(spans: &[&Span], s: usize, e: usize) -> bool {
    spans.iter().all(|sp| {
        if e <= sp.range.start || sp.range.end <= s {
            return true;
        }
        sp.kind == SpanKind::Style && {
            let inner = inner_range(sp);
            inner.start <= s && e <= inner.end
        }
    })
}

fn strip_matching_spans(s: &str, open: &str, close: &str) -> String {
    if !has_potential_markup(s) {
        return s.to_string();
    }
    let parsed = markup::parse_markup(s);
    let mut drop_ranges: Vec<Range<usize>> = Vec::new();
    for sp in parsed.spans.iter().filter(|sp| is_folded_rich_span(sp)) {
        if span_matches_delims(s, sp, open, close) {
            drop_ranges.push(sp.open.clone());
            if let Some(c) = &sp.close {
                drop_ranges.push(c.clone());
            }
        }
    }
    if drop_ranges.is_empty() {
        return s.to_string();
    }
    drop_ranges.sort_unstable_by_key(|r| r.start);
    drop_ranges.dedup();
    let mut out = String::with_capacity(s.len());
    let mut pos = 0;
    for r in drop_ranges {
        if r.start > pos {
            out.push_str(&s[pos..r.start]);
        }
        pos = pos.max(r.end);
    }
    if pos < s.len() {
        out.push_str(&s[pos..]);
    }
    out
}

/// The marker the editor writes for the style `marker` stands for: `_` is `*`, `__` is `**`.
fn usual_marker(marker: &str) -> &str {
    match marker {
        "_" => "*",
        "__" => "**",
        other => other,
    }
}

pub(crate) fn span_matches_delims(raw: &str, sp: &Span, open: &str, close: &str) -> bool {
    usual_marker(&raw[sp.open.clone()]) == open && sp.close.as_ref().is_some_and(|c| usual_marker(&raw[c.clone()]) == close)
}

fn noop_edit(sel: Range<usize>) -> TextEdit {
    TextEdit { range: sel.start..sel.start, insert: String::new(), sel }
}

fn unwrap_style_span(raw: &str, sp: &Span, sel: Range<usize>) -> TextEdit {
    let inner = inner_range(sp);
    let close = sp.close.as_ref().expect("unwrap_style_span requires closing marker");
    let mut out = String::with_capacity(raw.len() - sp.open.len() - close.len());
    out.push_str(&raw[..sp.open.start]);
    out.push_str(&raw[inner.start..inner.end]);
    out.push_str(&raw[close.end..]);
    let shift = sp.open.len();
    TextEdit { range: 0..raw.len(), insert: out, sel: (sel.start - shift)..(sel.end - shift) }
}

fn toggle_inside_matching_style(raw: &str, sp: &Span, s: usize, e: usize) -> TextEdit {
    let inner = inner_range(sp);
    let close = sp.close.as_ref().expect("matching style span must be closed");
    let open_m = &raw[sp.open.clone()];
    let close_m = &raw[close.clone()];
    let mid_left = s > inner.start && raw[..s].chars().next_back().is_some_and(char::is_alphanumeric);
    let mid_right = e < inner.end && raw[e..].chars().next().is_some_and(char::is_alphanumeric);
    // Underscores don't open or close in the middle of a word: switch the split halves to `*`.
    let (open_m, close_m) = if mid_left || mid_right { (usual_marker(open_m), usual_marker(close_m)) } else { (open_m, close_m) };

    let mut out = String::with_capacity(raw.len() + close_m.len() + open_m.len());
    let (sel_start, sel_end) = if s == inner.start {
        out.push_str(&raw[..sp.open.start]);
        let start = out.len();
        out.push_str(&raw[s..e]);
        let end = out.len();
        out.push_str(open_m);
        out.push_str(&raw[e..close.start]);
        out.push_str(close_m);
        out.push_str(&raw[close.end..]);
        (start, end)
    } else if e == inner.end {
        out.push_str(&raw[..sp.open.start]);
        out.push_str(open_m);
        out.push_str(&raw[sp.open.end..s]);
        out.push_str(close_m);
        let start = out.len();
        out.push_str(&raw[s..e]);
        let end = out.len();
        out.push_str(&raw[close.end..]);
        (start, end)
    } else {
        out.push_str(&raw[..sp.open.start]);
        out.push_str(open_m);
        out.push_str(&raw[sp.open.end..s]);
        out.push_str(close_m);
        let start = out.len();
        out.push_str(&raw[s..e]);
        let end = out.len();
        out.push_str(open_m);
        out.push_str(&raw[e..close.start]);
        out.push_str(close_m);
        out.push_str(&raw[close.end..]);
        (start, end)
    };
    TextEdit { range: 0..raw.len(), insert: out, sel: sel_start..sel_end }
}

/// An inline style as its opening and closing markers.
pub type StyleMarkers = (&'static str, &'static str);

/// The styles typed text can carry before there is any text to wrap. Code comes first: nothing
/// nests inside it, so it has to be the innermost wrapper.
const CARET_STYLES: [StyleMarkers; 5] = [("`", "`"), ("**", "**"), ("*", "*"), ("~~", "~~"), ("==", "==")];

/// The style `open`/`close` stand for, when it can apply to text not typed yet.
pub fn caret_style(open: &str, close: &str) -> Option<StyleMarkers> {
    CARET_STYLES.into_iter().find(|style| *style == (open, close))
}

/// What a format command does at a bare caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaretToggle {
    /// The same place on screen has a raw offset with the wanted styles: move the caret there.
    Step(usize),
    /// The style applies to the text typed next.
    Pending,
    /// The caret is inside code, a link or a formula, which can't hold the style.
    Refused,
}

/// Toggle a style at a bare caret without writing empty markers into the text.
pub fn toggle_at_caret(raw: &str, pos: usize, style: StyleMarkers) -> CaretToggle {
    restyle_at_caret(raw, pos, |wanted| match wanted.iter().position(|open| open == style.0) {
        Some(ix) => {
            wanted.remove(ix);
        }
        None => wanted.push(style.0.to_string()),
    })
}

fn color_marker(color: u8) -> Option<String> {
    markup::COLORS.get(color as usize).map(|name| format!("{{{name}}}"))
}

/// Give the caret `color` (`None` for no color) without writing empty markers.
pub fn color_at_caret(raw: &str, pos: usize, color: Option<u8>) -> CaretToggle {
    restyle_at_caret(raw, pos, |wanted| {
        wanted.retain(|open| !open.starts_with('{'));
        wanted.extend(color.and_then(color_marker));
    })
}

/// Take every style and color off the caret.
pub fn plain_at_caret(raw: &str, pos: usize) -> CaretToggle {
    restyle_at_caret(raw, pos, |wanted| {
        wanted.retain(|open| !open.starts_with('{') && !CARET_STYLES.iter().any(|style| style.0 == open.as_str()));
    })
}

/// The styles and color text typed at `pos` would take.
pub fn styles_at_caret(raw: &str, pos: usize) -> (Vec<StyleMarkers>, Option<u8>) {
    if !has_potential_markup(raw) {
        return (Vec::new(), None);
    }
    let parsed = markup::parse_markup(raw);
    let around: Vec<&str> = parsed
        .spans
        .iter()
        .filter(|sp| is_folded_rich_span(sp) && sp.kind != SpanKind::Escape)
        .filter(|sp| inner_range(sp).start <= pos && pos <= inner_range(sp).end)
        .map(|sp| usual_marker(&raw[sp.open.clone()]))
        .collect();
    let color = (0..markup::COLORS.len() as u8).find(|&c| color_marker(c).is_some_and(|m| around.contains(&m.as_str())));
    (CARET_STYLES.into_iter().filter(|style| around.contains(&style.0)).collect(), color)
}

fn restyle_at_caret(raw: &str, pos: usize, change: impl FnOnce(&mut Vec<String>)) -> CaretToggle {
    if !has_potential_markup(raw) {
        return CaretToggle::Pending;
    }
    let pos = raw.floor_char_boundary(pos.min(raw.len()));
    let parsed = markup::parse_markup(raw);
    let spans: Vec<&Span> = parsed.spans.iter().filter(|sp| is_folded_rich_span(sp) && sp.kind != SpanKind::Escape).collect();
    // The opening markers around an offset.
    let around = |at: usize| -> Vec<String> {
        let mut open: Vec<String> = spans
            .iter()
            .filter(|sp| inner_range(sp).start <= at && at <= inner_range(sp).end)
            .map(|sp| usual_marker(&raw[sp.open.clone()]).to_string())
            .collect();
        open.sort_unstable();
        open
    };
    let mut wanted = around(pos);
    change(&mut wanted);
    wanted.sort_unstable();
    let step = spans
        .iter()
        .flat_map(|sp| sp.markers())
        .flat_map(|m| [m.start, m.end])
        .filter(|&at| at != pos && all_hidden_in(&spans, at.min(pos), at.max(pos)) && around(at) == wanted)
        .min_by_key(|at| at.abs_diff(pos));
    if let Some(at) = step {
        return CaretToggle::Step(at);
    }
    if parsed.spans.iter().any(|sp| is_atomic_non_nesting_span(sp) && sp.range.start < pos && pos < sp.range.end) {
        return CaretToggle::Refused;
    }
    CaretToggle::Pending
}

/// Insert `new` at `pos` and toggle `styles` over it. Leading spaces stay outside the markers,
/// since `* a*` is not italic. A style the surrounding markup can't take is left out.
pub fn insert_styled(raw: &str, pos: usize, new: &str, styles: &[StyleMarkers]) -> RichTextEdit {
    let mut edit = apply_rich_edit(raw, pos..pos, new, false);
    let mut range = edit.inserted_range.clone();
    range.start += new.len() - new.trim_start().len();
    // Text that brings its own markup keeps it: toggling over it could switch styles off.
    if range.is_empty() || !markup::parse_markup(new).spans.is_empty() {
        return edit;
    }
    let plain = markup::plain_text(&edit.text);
    for style in CARET_STYLES.into_iter().filter(|style| styles.contains(style)) {
        let toggled = rich_toggle_wrap(&edit.text, range.clone(), style.0, style.1);
        let text = toggled.apply(&edit.text);
        if text != edit.text && markup::plain_text(&text) == plain {
            range = toggled.sel;
            edit.text = text;
        }
    }
    // A later style wraps the markers of an earlier one: come back to the letters themselves.
    let typed = new.trim_start();
    if let Some(at) = edit.text[range.clone()].find(typed) {
        range = range.start + at..range.start + at + typed.len();
    }
    edit.inserted_range = range;
    edit
}

/// Color text just inserted at `range`. Code can't hold color markers, so they go around it.
/// Returns the new text and where the caret after `range` now is.
pub fn color_inserted(raw: &str, range: Range<usize>, color: Option<u8>) -> (String, usize) {
    let recolored = markup::recolor(raw, normalize_color_range(raw, range.clone()), color);
    let caret = recolored.map(range.end);
    (recolored.text, caret)
}

/// Take bold, italic, strikethrough, highlight, code and color off `sel`. Links and formulas stay.
/// Returns the new text and selection.
pub fn clear_styles(raw: &str, sel: Range<usize>) -> (String, Range<usize>) {
    let mut text = raw.to_string();
    let mut sel = sel;
    let plain = markup::plain_text(raw);
    for (open, close) in CARET_STYLES {
        // A partly styled selection becomes fully styled first, then plain.
        for _ in 0..2 {
            let styled = markup::parse_markup(&text)
                .spans
                .iter()
                .any(|sp| span_matches(&text, sp, open) && inner_range(sp).start < sel.end && sel.start < inner_range(sp).end);
            if !styled {
                break;
            }
            let edit = rich_toggle_wrap(&text, sel.clone(), open, close);
            let next = edit.apply(&text);
            if markup::plain_text(&next) != plain {
                break;
            }
            text = next;
            sel = edit.sel;
        }
    }
    if markup::colors_in(&text, sel.clone()).iter().any(Option::is_some) {
        let recolored = markup::recolor(&text, normalize_color_range(&text, sel), None);
        return (recolored.text, recolored.range);
    }
    (text, sel)
}

fn span_matches(raw: &str, span: &Span, open: &str) -> bool {
    span.close.is_some() && usual_marker(&raw[span.open.clone()]) == open
}

/// The offset just past the style that ends where the formatted text `sel` ends.
pub fn style_exit(raw: &str, sel: &Range<usize>) -> Option<usize> {
    markup::parse_markup(raw).spans.iter().find_map(|sp| {
        let close = sp.close.as_ref()?;
        (matches!(sp.kind, SpanKind::Style | SpanKind::Code) && inner_range(sp) == *sel).then_some(close.end)
    })
}

/// Toggle `open`/`close` inline formatting over `sel` when markers are hidden:
/// - Shrinks `sel` inwards past outer hidden markers matching `(open, close)` and expands across
///   fully covered inner spans so drag-selections (`**bold`, `**bold**`, `bold**`) unwrap cleanly.
/// - With an empty selection right against an active `open`/`close` marker boundary, steps the
///   caret across that hidden delimiter (or removes an empty `open+close` pair) so the user can
///   exit inline formatting from the keyboard.
/// - Safely refuses unsupported nesting (inside or partially overlapping code, math, or links)
///   and avoids duplicating outer style markers when toggling inside another style span.
pub fn rich_toggle_wrap(raw: &str, sel: Range<usize>, open: &str, close: &str) -> TextEdit {
    let norm = normalize_sel(raw, sel);
    let (mut s, mut e) = (norm.start, norm.end);
    let is_math = matches!((open, close), ("$", "$") | ("$$", "$$"));
    let is_code = open == "`" && close == "`";
    let is_style = is_style_wrapper(open, close);
    if is_style && s < e {
        let picked = &raw[s..e];
        let words = s + picked.len() - picked.trim_start().len()..s + picked.trim_end().len();
        let is_plain = || {
            !markup::parse_markup(raw)
                .spans
                .iter()
                .any(|sp| span_matches_delims(raw, sp, open, close) && s < sp.range.end && sp.range.start < e)
        };
        // Spaces at the ends stay outside: `* a*` and `== a==` are not styles.
        if words.start < words.end && words != (s..e) && is_plain() {
            (s, e) = (words.start, words.end);
        }
    }
    if !has_potential_markup(raw) {
        return markup::toggle_wrap(raw, s..e, open, close);
    }

    let parsed = markup::parse_markup(raw);
    let folded_spans: Vec<&Span> = parsed.spans.iter().filter(|sp| is_edit_span(raw, sp)).collect();

    if s == e {
        if parsed.spans.iter().any(|sp| is_atomic_non_nesting_span(sp) && sp.range.start < s && s < sp.range.end) {
            return noop_edit(norm);
        }
        if is_math {
            return markup::toggle_wrap(raw, s..e, open, close);
        }
        // Cancel an empty `****` / `====` pair when toggled again from inside its midpoint.
        if !open.is_empty() && s >= open.len() && raw[..s].ends_with(open) && raw[s..].starts_with(close) {
            for sp in &parsed.spans {
                if sp.is_empty() && sp.open == (s - open.len()..s) && sp.close.as_ref() == Some(&(s..s + close.len())) {
                    let start = sp.range.start;
                    return TextEdit { range: sp.range.clone(), insert: String::new(), sel: start..start };
                }
            }
        }
        // Step out of an active folded span matching `(open, close)` when at its inner boundary,
        // or step back into an adjacent matching span when at its outer boundary (instead of
        // inserting a redundant empty `****` right beside `**bold**`).
        for sp in &folded_spans {
            if !span_matches_delims(raw, sp, open, close) {
                continue;
            }
            if let Some(c) = &sp.close {
                if s == c.start {
                    return TextEdit { range: c.end..c.end, insert: String::new(), sel: c.end..c.end };
                }
            }
            if s == sp.open.end {
                return TextEdit { range: sp.open.start..sp.open.start, insert: String::new(), sel: sp.open.start..sp.open.start };
            }
        }
        for sp in &folded_spans {
            if !span_matches_delims(raw, sp, open, close) {
                continue;
            }
            if let Some(c) = &sp.close {
                if s == c.end {
                    return TextEdit { range: c.start..c.start, insert: String::new(), sel: c.start..c.start };
                }
            }
            if s == sp.open.start {
                return TextEdit { range: sp.open.end..sp.open.end, insert: String::new(), sel: sp.open.end..sp.open.end };
            }
        }
        let pos = snap_point_out_of_hidden(raw, s, &folded_spans);
        return markup::toggle_wrap(raw, pos..pos, open, close);
    }

    // Non-empty selection: normalize boundary markers so drag selections unwrap/wrap cleanly.
    loop {
        let prev = (s, e);
        for sp in &folded_spans {
            if is_atomic_span(raw, sp) {
                if s < sp.range.end && sp.range.start < e {
                    s = s.min(sp.range.start);
                    e = e.max(sp.range.end);
                }
                continue;
            }
            if sp.kind == SpanKind::Escape {
                let esc = sp.open.end..sp.range.end;
                if s <= esc.start && esc.end <= e {
                    s = s.min(sp.range.start);
                }
                continue;
            }
            let inner = inner_range(sp);
            let same_delim = span_matches_delims(raw, sp, open, close);
            if same_delim {
                if sp.open.start <= s && s < sp.open.end && sp.open.end < e {
                    s = sp.open.end;
                }
                if let Some(c) = &sp.close {
                    if s < c.start && c.start < e && e <= c.end {
                        e = c.start;
                    }
                }
            } else if !is_math && s <= inner.start && inner.end <= e {
                s = s.min(sp.range.start);
                e = e.max(sp.range.end);
            } else {
                // Half-selected non-matching marker with zero content on the outside: trim inwards.
                if sp.open.start <= s && s < sp.open.end && e <= inner.end && sp.open.end < e {
                    s = sp.open.end;
                }
                if let Some(c) = &sp.close {
                    if inner.start <= s && c.start < e && e <= c.end && s < c.start {
                        e = c.start;
                    }
                }
            }
        }
        if (s, e) == prev {
            break;
        }
    }

    // Reject unsupported atomic nesting or partial overlaps with code, math, or links.
    for sp in &parsed.spans {
        if !(s < sp.range.end && sp.range.start < e) {
            continue;
        }
        if is_atomic_non_nesting_span(sp) {
            let exact_unwrap =
                !matches!(sp.kind, SpanKind::Link { .. }) && span_matches_delims(raw, sp, open, close) && inner_range(sp) == (s..e);
            let full_wrap = is_style && s <= sp.range.start && sp.range.end <= e;
            if !exact_unwrap && !full_wrap {
                return noop_edit(norm);
            }
        }
    }

    // Exact unwrap of a matching outer span (including when adjacent markers sit inside its delimiters).
    for sp in &parsed.spans {
        if !(is_folded_rich_span(sp) || (is_math && matches!(sp.kind, SpanKind::Math { .. }))) {
            continue;
        }
        if span_matches_delims(raw, sp, open, close) {
            let inner = inner_range(sp);
            if inner == (s..e) {
                let inner_str = &raw[s..e];
                let start = sp.range.start;
                return TextEdit { range: sp.range.clone(), insert: inner_str.to_string(), sel: start..start + inner_str.len() };
            }
            if sp.kind == SpanKind::Style
                && sp.close.is_some()
                && inner.start <= s
                && e <= inner.end
                && all_hidden_in(&folded_spans, inner.start, s)
                && all_hidden_in(&folded_spans, e, inner.end)
            {
                return unwrap_style_span(raw, sp, s..e);
            }
        }
    }

    if is_math {
        if selection_avoids_markers(&folded_spans, s, e) {
            return markup::toggle_wrap(raw, s..e, open, close);
        }
        let plain = markup::plain_text_range(raw, s..e, false);
        if plain.is_empty() {
            return noop_edit(norm);
        }
        let wrapped = format!("{open}{plain}{close}");
        let edited = apply_rich_edit(raw, s..e, &wrapped, false);
        let sel_start = edited.inserted_range.start + open.len();
        return TextEdit { range: 0..raw.len(), insert: edited.text, sel: sel_start..sel_start + plain.len() };
    }

    // If `s..e` avoids every folded marker (plain text or strictly inside enclosing `Style` spans),
    // either un-wrap the selected slice from a matching enclosing style or wrap `raw[s..e]` directly
    // without duplicating outer markers.
    if selection_avoids_markers(&folded_spans, s, e) {
        if let Some(enclosing) = folded_spans.iter().copied().find(|sp| {
            sp.kind == SpanKind::Style
                && sp.close.is_some()
                && span_matches_delims(raw, sp, open, close)
                && inner_range(sp).start <= s
                && e <= inner_range(sp).end
        }) {
            return toggle_inside_matching_style(raw, enclosing, s, e);
        }

        if is_code && raw[s..e].contains('`') {
            return noop_edit(norm);
        }

        // Merge with an immediately adjacent same-delimiter `Style` span when safe (`**`, `~~`, `==`).
        if matches!(open, "**" | "~~" | "==") && open == close {
            let left_adj = folded_spans.iter().copied().find(|sp| {
                sp.kind == SpanKind::Style
                    && span_matches_delims(raw, sp, open, close)
                    && sp.close.as_ref().is_some_and(|c| c.end == s && &raw[c.clone()] == close)
                    && !(open == "**" && raw[..sp.close.as_ref().unwrap().start].ends_with('*'))
            });
            let right_adj = folded_spans.iter().copied().find(|sp| {
                sp.kind == SpanKind::Style
                    && span_matches_delims(raw, sp, open, close)
                    && sp.open.start == e
                    && &raw[sp.open.clone()] == open
                    && !(open == "**" && raw[sp.open.end..].starts_with('*'))
            });
            if left_adj.is_some() || right_adj.is_some() {
                let mut out = String::with_capacity(raw.len() + open.len() + close.len());
                let cut_left = left_adj.and_then(|sp| sp.close.as_ref()).map(|c| c.start);
                let cut_right = right_adj.map(|sp| sp.open.end);
                if let Some(cl) = cut_left {
                    out.push_str(&raw[..cl]);
                } else {
                    out.push_str(&raw[..s]);
                    out.push_str(open);
                }
                let sel_start = out.len();
                out.push_str(&raw[s..e]);
                let sel_end = out.len();
                if let Some(cr) = cut_right {
                    out.push_str(&raw[cr..]);
                } else {
                    out.push_str(close);
                    out.push_str(&raw[e..]);
                }
                return TextEdit { range: 0..raw.len(), insert: out, sel: sel_start..sel_end };
            }
        }

        let mut out = String::with_capacity(raw.len() + open.len() + close.len());
        out.push_str(&raw[..s]);
        out.push_str(open);
        let sel_start = out.len();
        out.push_str(&raw[s..e]);
        let sel_end = out.len();
        out.push_str(close);
        out.push_str(&raw[e..]);
        return TextEdit { range: 0..raw.len(), insert: out, sel: sel_start..sel_end };
    }

    if is_code {
        let plain = markup::plain_text_range(raw, s..e, false);
        if plain.is_empty() || plain.contains('`') {
            return noop_edit(norm);
        }
        let wrapped = format!("{open}{plain}{close}");
        let edited = apply_rich_edit(raw, s..e, &wrapped, false);
        let sel_start = edited.inserted_range.start + open.len();
        return TextEdit { range: 0..raw.len(), insert: edited.text, sel: sel_start..sel_start + plain.len() };
    }

    // `s..e` crosses one or more `Style`/`Escape` boundaries: extract balanced inner markup,
    // strip any inner spans already using `(open, close)` so they don't cancel, and re-balance.
    let balanced_label = copy_rich_range(raw, s..e, false);
    let inner_label = strip_matching_spans(&balanced_label, open, close);
    let wrapped = format!("{open}{inner_label}{close}");
    let edited = apply_rich_edit(raw, s..e, &wrapped, false);

    // If `apply_rich_edit` closed a matching left span right before `wrapped` (or reopened a
    // matching right span right after `wrapped`), merge the redundant `close+open` seam.
    if matches!(open, "**" | "~~" | "==") && open == close {
        let mut text = edited.text;
        let mut sel_start = edited.inserted_range.start + open.len();
        let mut sel_end = sel_start + inner_label.len();
        let seam_len = open.len() + close.len();

        let left_matched = folded_spans.iter().any(|sp| {
            sp.kind == SpanKind::Style
                && span_matches_delims(raw, sp, open, close)
                && inner_range(sp).start < s
                && s < sp.range.end
                && e >= inner_range(sp).end
        });
        if left_matched
            && edited.inserted_range.start >= close.len()
            && text[..edited.inserted_range.start].ends_with(close)
            && !(open == "**" && text[..edited.inserted_range.start - close.len()].ends_with('*'))
        {
            let cut = edited.inserted_range.start - close.len();
            text.replace_range(cut..cut + seam_len, "");
            sel_start -= seam_len;
            sel_end -= seam_len;
        }

        let right_matched = folded_spans.iter().any(|sp| {
            sp.kind == SpanKind::Style
                && span_matches_delims(raw, sp, open, close)
                && e < inner_range(sp).end
                && sp.range.start < e
                && s <= inner_range(sp).start
        });
        let right_seam_start = sel_end;
        if right_matched
            && text.len() >= right_seam_start + seam_len
            && text[right_seam_start..].starts_with(&format!("{close}{open}"))
            && !(open == "**" && text[right_seam_start + seam_len..].starts_with('*'))
        {
            text.replace_range(right_seam_start..right_seam_start + seam_len, "");
        }

        return TextEdit { range: 0..raw.len(), insert: text, sel: sel_start..sel_end };
    }

    let sel_start = edited.inserted_range.start + open.len();
    let sel_end = sel_start + inner_label.len();
    TextEdit { range: 0..raw.len(), insert: edited.text, sel: sel_start..sel_end }
}

/// Insert a `[label](https://)` Markdown link around `sel`, stripping any inline style markers from
/// the label so `[bold](https://)` never leaks literal asterisks, while keeping enclosing styles
/// intact and safely refusing to nest or split existing links, inline code, or math spans.
pub fn rich_insert_link(raw: &str, sel: Range<usize>) -> TextEdit {
    let norm = normalize_sel(raw, sel);
    let (s, e) = (norm.start, norm.end);
    if !has_potential_markup(raw) {
        if s < e && raw[s..e].contains(['[', ']']) {
            return noop_edit(norm);
        }
        return markup::insert_link(raw, s..e);
    }

    let parsed = markup::parse_markup(raw);
    let folded_spans: Vec<&Span> = parsed.spans.iter().filter(|sp| is_folded_rich_span(sp)).collect();

    if s == e {
        if parsed.spans.iter().any(|sp| is_atomic_non_nesting_span(sp) && sp.range.start < s && s < sp.range.end) {
            return noop_edit(norm);
        }
        let pos = snap_point_out_of_hidden(raw, s, &folded_spans);
        return markup::insert_link(raw, pos..pos);
    }

    if parsed.spans.iter().any(|sp| is_atomic_non_nesting_span(sp) && s < sp.range.end && sp.range.start < e) {
        return noop_edit(norm);
    }

    let plain_label =
        if selection_avoids_markers(&folded_spans, s, e) { raw[s..e].to_string() } else { markup::plain_text_range(raw, s..e, false) };
    if plain_label.contains(['[', ']']) {
        return noop_edit(norm);
    }
    let label = if plain_label.is_empty() { "link" } else { plain_label.as_str() };
    let link = format!("[{label}](https://)");

    if selection_avoids_markers(&folded_spans, s, e) {
        let mut out = String::with_capacity(raw.len() - (e - s) + link.len());
        out.push_str(&raw[..s]);
        let url_start = out.len() + 1 + label.len() + 2;
        out.push_str(&link);
        out.push_str(&raw[e..]);
        return TextEdit { range: 0..raw.len(), insert: out, sel: url_start..url_start + "https://".len() };
    }

    let edited = apply_rich_edit(raw, s..e, &link, false);
    let url_start = edited.inserted_range.start + 1 + label.len() + 2;
    TextEdit { range: 0..raw.len(), insert: edited.text, sel: url_start..url_start + "https://".len() }
}

/// Prepare a Return split on a rich-text row: deletes any non-empty `sel` cleanly, recognizes
/// visual start/end boundaries when surrounded only by hidden markers, and closes/reopens
/// active `SpanKind::Style` spans when splitting mid-span.
pub fn prepare_rich_split(raw: &str, sel: Range<usize>) -> RichSplit {
    let s = raw.floor_char_boundary(sel.start.min(raw.len()));
    let e = raw.floor_char_boundary(sel.end.min(raw.len())).max(s);
    let (clean, at) = if s < e {
        let edited = apply_rich_edit(raw, s..e, "", false);
        (edited.text, edited.inserted_range.start)
    } else {
        (raw.to_string(), s)
    };
    if clean.is_empty() {
        return RichSplit::AtStart { text: clean };
    }
    if !has_potential_markup(&clean) {
        if at == 0 {
            return RichSplit::AtStart { text: clean };
        }
        if at >= clean.len() {
            return RichSplit::AtEnd { text: clean };
        }
        return RichSplit::Middle { head: clean[..at].to_string(), tail: clean[at..].to_string(), tail_caret: 0 };
    }

    let parsed = markup::parse_markup(&clean);
    let folded_spans: Vec<&Span> = parsed.spans.iter().filter(|sp| is_folded_rich_span(sp)).collect();
    let edit_spans: Vec<&Span> = parsed.spans.iter().filter(|sp| is_edit_span(&clean, sp)).collect();
    let at = snap_point_out_of_hidden(&clean, at, &edit_spans);

    // Collect all hidden syntax marker byte ranges to test whether any visible bytes exist before/after `at`.
    let mut hidden: Vec<Range<usize>> = folded_spans.iter().flat_map(|sp| sp.markers()).collect();
    hidden.sort_unstable_by_key(|r| r.start);
    let all_hidden_in = |mut from: usize, to: usize| -> bool {
        for m in &hidden {
            if m.end <= from {
                continue;
            }
            if m.start > from {
                return false;
            }
            from = from.max(m.end);
            if from >= to {
                return true;
            }
        }
        from >= to
    };

    if all_hidden_in(0, at) {
        return RichSplit::AtStart { text: clean };
    }
    if all_hidden_in(at, clean.len()) {
        return RichSplit::AtEnd { text: clean };
    }

    let head = copy_rich_range(&clean, 0..at, false);
    let (tail_edit, tail_caret) = apply_rich_edit_with_reopened(&clean, 0..at, "", false, None);
    RichSplit::Middle { head, tail: tail_edit.text, tail_caret }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_in_a_styled_link_label_keeps_the_rest() {
        let raw = "看 [a**粗b**c](https://a.org) 后";
        let shown: Vec<Range<usize>> = markup::parse(raw)
            .into_iter()
            .filter(|r| r.kind != markup::Kind::Marker)
            .flat_map(|r| raw[r.range.clone()].char_indices().map(move |(i, c)| r.range.start + i..r.range.start + i + c.len_utf8()))
            .collect();
        for from in 0..shown.len() {
            for to in from..shown.len() {
                let text = apply_rich_edit(raw, shown[from].start..shown[to].end, "", false).text;
                let want: String = shown.iter().enumerate().filter(|(i, _)| *i < from || *i > to).map(|(_, r)| &raw[r.clone()]).collect();
                assert_eq!(markup::plain_text(&text), want, "{from}..={to}: {text}");
            }
        }
    }

    #[test]
    fn underscore_bold_toggles_like_asterisks() {
        for (raw, sel, want) in [
            ("a __bold__ b", 4..8, "a bold b"),
            ("a __bold__ b", 2..10, "a bold b"),
            ("a __bold__ b", 6..8, "a **bo**ld b"),
            ("a __x y z__ b", 6..7, "a __x __y__ z__ b"),
            ("__a__，b", 8..9, "__a__，**b**"),
        ] {
            assert_eq!(rich_toggle_wrap(raw, sel, "**", "**").apply(raw), want, "{raw}");
        }
        assert_eq!(styles_at_caret("a __bold__", 6).0, [("**", "**")]);
        assert_eq!(toggle_at_caret("a __bold__ b", 8, ("**", "**")), CaretToggle::Step(10));
    }

    #[test]
    fn spaces_picked_with_words_stay_outside_the_markers() {
        for (raw, sel, open, want) in [
            ("a hi b", 1..5, "==", "a ==|hi|== b"),
            ("a hi b", 1..4, "*", "a *|hi|* b"),
            ("~~x~~ hi b", 5..8, "==", "~~x~~ ==|hi|== b"),
            ("a ** hi ** b", 4..8, "**", "a | hi | b"),
            ("a   b", 1..4, "==", "a==|   |==b"),
        ] {
            let edit = rich_toggle_wrap(raw, sel, open, open);
            let text = edit.apply(raw);
            let shown = [&text[..edit.sel.start], "|", &text[edit.sel.clone()], "|", &text[edit.sel.end..]].concat();
            assert_eq!(shown, want);
        }
    }

    const BOLD: StyleMarkers = ("**", "**");
    const ITALIC: StyleMarkers = ("*", "*");
    const MARK: StyleMarkers = ("==", "==");
    const CODE: StyleMarkers = ("`", "`");

    #[test]
    fn syntax_in_sight_is_edited_as_typed() {
        for (raw, range, new, text, caret) in [
            // Characters of the markers are characters.
            ("a **b** c", 6..7, "", "a **b* c", 6),
            ("$x$", 2..3, "", "$x", 2),
            ("**b**", 4..5, "", "**b*", 4),
            // Typing outside a visible marker stays outside.
            ("**b**", 5..5, "x", "**b**x", 6),
            ("**b**", 3..3, "x", "**bx**", 4),
            ("**b**", 0..0, "x", "x**b**", 1),
            ("`c`", 3..3, "x", "`c`x", 4),
            // The last letter leaves the pair for the next one; Backspace there takes the pair.
            ("**b**", 2..3, "", "****", 2),
            ("a ****", 3..4, "", "a ", 2),
            ("$$", 0..1, "", "", 0),
            ("a $$$$ b", 3..4, "", "a  b", 2),
            ("``", 0..1, "", "", 0),
            ("$x$$y$", 2..3, "", "$x$y$", 2),
            // A color comes off whole from either end, and never stays empty.
            ("{red}b{/} c", 8..9, "", "b c", 1),
            ("{red}b{/} c", 4..5, "", "b c", 0),
            ("{red}b{/}", 5..6, "", "", 0),
            // An edit across several styles keeps each one whole.
            ("**ab** *cd*", 3..9, "x", "**a**x*d*", 6),
        ] {
            let caret_before = if new.is_empty() { range.end } else { range.start };
            let edit = apply_revealed_edit(raw, range.clone(), new, false, Some(&(caret_before..caret_before)));
            assert_eq!((edit.text.as_str(), edit.inserted_range.end), (text, caret), "{raw:?} {range:?} {new:?}");
        }
        // Out of sight the markers follow the text they wrap.
        assert_eq!(apply_revealed_edit("**b** c", 2..3, "", false, Some(&(7..7))).text, " c");
        assert_eq!(copy_revealed_range("a $x+y$ b", 3..5, false, Some(&(4..4))), "x+");
        assert_eq!(copy_revealed_range("a $x+y$ b", 0..5, false, Some(&(0..0))), copy_rich_range("a $x+y$ b", 0..5, false));
    }

    #[test]
    fn caret_toggle_steps_over_hidden_markers_or_waits_for_text() {
        use CaretToggle::{Pending, Refused, Step};
        for (raw, pos, style, expected) in [
            ("", 0, BOLD, Pending),
            ("plain", 2, BOLD, Pending),
            ("**ab**", 4, BOLD, Step(6)),
            ("**ab**", 6, BOLD, Step(4)),
            ("**ab**", 0, BOLD, Step(2)),
            ("**ab**", 3, BOLD, Pending),
            ("**ab**", 4, ITALIC, Pending),
            ("==ab==", 4, MARK, Step(6)),
            ("`ab`", 3, CODE, Step(4)),
            ("`ab`", 4, CODE, Step(3)),
            ("`ab`", 2, CODE, Refused),
            ("`ab`", 2, BOLD, Refused),
            ("***ab***", 5, ITALIC, Step(6)),
            ("_ab_", 3, ITALIC, Step(4)),
            ("[ab](https://x.org)", 2, BOLD, Refused),
        ] {
            assert_eq!(toggle_at_caret(raw, pos, style), expected, "{raw:?} at {pos} with {style:?}");
        }
    }

    #[test]
    fn styled_insertions_wrap_new_text_and_leave_the_caret_inside() {
        for (raw, pos, new, styles, text, caret) in [
            ("", 0, "字", &[BOLD][..], "**字**", 5),
            ("ab", 1, "x", &[MARK], "a==x==b", 4),
            // Switching a style off splits it.
            ("**ab**", 3, "x", &[BOLD], "**a**x**b**", 6),
            ("", 0, "x", &[BOLD, ITALIC], "***x***", 4),
            ("", 0, "x", &[CODE, MARK], "==`x`==", 4),
            ("a", 1, " x", &[ITALIC], "a *x*", 4),
            // Pasted markup keeps its own styles.
            ("", 0, "**x**", &[BOLD], "**x**", 5),
        ] {
            let edit = insert_styled(raw, pos, new, styles);
            assert_eq!((edit.text.as_str(), edit.inserted_range.end), (text, caret), "{raw:?} + {new:?}");
        }
        assert_eq!(style_exit("a **b** c", &(4..5)), Some(7));
        assert_eq!(style_exit("**a**b**c**", &(5..6)), None);
    }

    #[test]
    fn text_replacing_the_end_of_a_style_keeps_it() {
        for (raw, range, new, text) in [
            ("**abc**", 4..5, "x", "**abx**"),
            ("{red}==abc=={/} d", 9..10, "x", "{red}==abx=={/} d"),
            ("**ab** c", 3..8, "x", "**a**x"),
            ("**abc**", 4..5, "", "**ab**"),
            ("`abc`", 3..4, "x", "`ab`x"),
        ] {
            assert_eq!(apply_rich_edit(raw, range, new, false).text, text, "{raw:?}");
        }
    }

    #[test]
    fn caret_colors_step_or_wait_and_wrap_what_is_typed() {
        use CaretToggle::{Pending, Refused, Step};
        for (raw, pos, color, expected) in [
            ("plain", 2, Some(0), Pending),
            ("{red}ab{/}", 7, None, Step(10)),
            ("{red}ab{/}", 0, Some(0), Step(5)),
            ("{red}ab{/}", 7, Some(4), Pending),
            ("{red}ab{/}", 6, None, Pending),
            ("`ab`", 2, Some(0), Refused),
        ] {
            assert_eq!(color_at_caret(raw, pos, color), expected, "{raw:?} at {pos} with {color:?}");
        }
        for (raw, range, color, text, caret) in [
            ("a b", 2..3, Some(0), "a {red}b{/}", 8),
            ("**ab**", 2..4, Some(4), "{blue}**ab**{/}", 10),
            ("`ab`", 1..3, Some(0), "{red}`ab`{/}", 8),
            ("{red}abc{/}", 6..7, None, "{red}a{/}b{red}c{/}", 10),
        ] {
            assert_eq!(color_inserted(raw, range, color), (text.to_string(), caret), "{raw:?}");
        }
        assert_eq!(plain_at_caret("**{red}ab{/}**", 9), Step(14));
        assert_eq!(styles_at_caret("**{red}ab{/}**", 9), (vec![BOLD], Some(0)));
        assert_eq!(styles_at_caret("**ab** c", 7), (vec![], None));
    }

    #[test]
    fn clearing_styles_keeps_the_letters_links_and_formulas() {
        for (raw, sel, text, kept) in [
            ("**ab** cd", 2..4, "ab cd", "ab"),
            ("a **b** c", 0..9, "a b c", "a b c"),
            ("**abcd**", 4..6, "**ab**cd", "cd"),
            ("**{red}==ab=={/}**", 9..11, "ab", "ab"),
            ("{red}ab{/} cd", 0..13, "ab cd", "ab cd"),
            ("**[a](https://x.org)** $x^2$", 0..28, "[a](https://x.org) $x^2$", "[a](https://x.org) $x^2$"),
            ("plain", 0..5, "plain", "plain"),
        ] {
            let (out, sel) = clear_styles(raw, sel);
            assert_eq!((out.as_str(), &out[sel]), (text, kept), "{raw:?}");
        }
    }

    #[test]
    fn rich_edge_insertions_preserve_raw_bytes_and_caret_offsets() {
        let long = "第一句。**{red}中文{/}** 与 $x^2$；下一句。".repeat(256);
        for raw in [
            "",
            "末尾\\",
            "\\$",
            "末尾\\\\",
            "$x^2$",
            "$$a+b$$",
            "**{red}标题{/}**",
            "[页面](flowie:0123456789abcdef0123456789abcdef)",
            "前一句。\n后一句。$unclosed",
            &long,
        ] {
            for at in [0, raw.len()] {
                for new in ["中😀", "zhong", "$", ""] {
                    let mut expected = raw.to_owned();
                    expected.insert_str(at, new);
                    let (edit, reopened) = apply_rich_edit_with_reopened(raw, at..at, new, false, None);
                    assert_eq!(edit.text, expected);
                    assert_eq!(edit.inserted_range, at..at + new.len());
                    assert_eq!(reopened, 0);
                }
            }
        }

        // Normalize byte offsets before deciding whether this is a boundary.
        let raw = "中$x$";
        assert_eq!(apply_rich_edit(raw, 1..2, "a", false).text, "a中$x$");
        assert_eq!(apply_rich_edit(raw, 99..99, "b", false).inserted_range, raw.len()..raw.len() + 1);
    }

    #[test]
    fn rich_edge_insertions_still_snap_interior_points_and_expand_nonempty_ranges() {
        // The end of the label is still in the first half of the raw internal link.
        let link = "[页面](flowie:0123456789abcdef0123456789abcdef)";
        for (raw, pos, snapped) in [
            (link, "[页面".len(), 0),
            (link, link.len() - 1, link.len()),
            ("**{red}标题{/}**", 1, 0),
            ("前\\$", "前\\".len(), "前".len()),
            ("$x^2$", 3, 5),
        ] {
            let mut expected = raw.to_owned();
            expected.insert(snapped, '字');
            let edit = apply_rich_edit(raw, pos..pos, "字", false);
            assert_eq!(edit.text, expected);
            assert_eq!(edit.inserted_range, snapped..snapped + "字".len());
        }
        assert_eq!(apply_rich_edit("$x^2$。后句", 0..2, "新", false).text, "新。后句");
        assert_eq!(apply_rich_edit(link, 2..link.len(), "改", false).text, "改");
    }

    #[test]
    #[ignore = "timing, run with --release --ignored --nocapture"]
    fn rich_edge_insertions_measure_same_row_against_middle_and_code() {
        use std::hint::black_box;
        use std::time::Instant;

        let raw = "第一句。**{red}中文{/}** 与 $x^2$；下一句。".repeat(256);
        let len = raw.len();
        for (label, at, code) in [("head", 0, false), ("tail", len, false), ("middle", len / 2, false), ("code", len, true)] {
            let insert = || apply_rich_edit(black_box(raw.as_str()), at..at, "字", code);
            assert_eq!(insert().inserted_range, at..at + "字".len());
            let mut samples = [std::time::Duration::ZERO; 5];
            for sample in &mut samples {
                let start = Instant::now();
                for _ in 0..32 {
                    black_box(insert());
                }
                *sample = start.elapsed();
            }
            samples.sort_unstable();
            eprintln!("rich insert {label}: {len} bytes, median of five batches of 32: {:?}", samples[2]);
        }
    }

    #[test]
    fn deleting_inside_and_across_hidden_spans_keeps_markup_balanced_and_cleans_empties() {
        // Deleting the last char of a formatted span drops its empty wrapper markers.
        for (raw, del) in [
            ("see **a** end", 6..7),
            ("see *a* end", 5..6),
            ("see _a_ end", 5..6),
            ("see ~~a~~ end", 6..7),
            ("see ==a== end", 6..7),
            ("see {red}a{/} end", 9..10),
            ("see `a` end", 5..6),
            ("see [a](https://example.com) end", 5..6),
            ("see ***a*** end", 7..8),
        ] {
            let out = apply_rich_edit(raw, del, "", false);
            assert_eq!(out.text, "see  end", "failed for {raw:?}");
            assert_eq!(out.inserted_range, 4..4, "caret for {raw:?}");
        }

        // Replacing (non-empty `new`) the inner content of a double-clicked word preserves its formatting.
        let replaced = apply_rich_edit("see **bold** end", 6..10, "new", false);
        assert_eq!(replaced.text, "see **new** end");
        assert_eq!(replaced.inserted_range, 6..9);

        // Partial cross-span deletion preserves closing markers on the left and opening markers on the right.
        let cross = apply_rich_edit("see **bold** and *italic* end", 8..20, "", false);
        assert_eq!(cross.text, "see **bo***alic* end");
        assert_eq!(markup::plain_text(&cross.text), "see boalic end");

        // Typing/IME replacement over a cross-span selection places `inserted_range` strictly around `new`.
        let cross_ins = apply_rich_edit("see **bold** and *italic* end", 8..20, "zhong", false);
        assert_eq!(cross_ins.text, "see **bo**zhong*alic* end");
        assert_eq!(&cross_ins.text[cross_ins.inserted_range.clone()], "zhong");

        // Nested color + bold partial deletions preserve inner-to-outer closing / outer-to-inner opening order.
        let nested = "a **{red}hello{/} world** b";
        let cut_right = apply_rich_edit(nested, 12..27, "", false);
        assert_eq!(cut_right.text, "a **{red}hel{/}**");
        let cut_left = apply_rich_edit(nested, 0..12, "", false);
        assert_eq!(cut_left.text, "**{red}lo{/} world** b");
        let cut_all_red = apply_rich_edit(nested, 0..14, "", false);
        assert_eq!(cut_all_red.text, "** world** b");

        // Escaped literal deletion removes the hidden backslash together with the escaped character.
        let esc = apply_rich_edit("price \\$5 ok", 7..8, "", false);
        assert_eq!(esc.text, "price 5 ok");
        assert_eq!(esc.inserted_range, 6..6);
    }

    #[test]
    fn copy_rich_range_preserves_formatting_without_leaking_unmatched_markers() {
        let raw = "see **bold** and *italic* [Docs](https://example.com) \\$5 end";
        // Copying inside or across hidden markers produces valid balanced Markdown.
        assert_eq!(copy_rich_range(raw, 6..10, false), "**bold**");
        assert_eq!(copy_rich_range(raw, 4..10, false), "**bold**");
        assert_eq!(copy_rich_range(raw, 6..12, false), "**bold**");
        assert_eq!(copy_rich_range(raw, 6..8, false), "**bo**");
        assert_eq!(copy_rich_range(raw, 8..20, false), "**ld** and *it*");

        // External link label selection keeps the URL; selecting trailing plain text after `Docs` strips the URL.
        let docs_label = raw.find("Docs").unwrap();
        assert_eq!(copy_rich_range(raw, docs_label..docs_label + 4, false), "[Docs](https://example.com)");
        assert_eq!(copy_rich_range(raw, docs_label..docs_label + 2, false), "[Do](https://example.com)");
        let after_docs_label = docs_label + 4;
        assert_eq!(copy_rich_range(raw, after_docs_label..raw.len(), false), " \\$5 end");

        // Escaped character preserves its backslash even when selection started after `\`.
        let dollar = raw.find("$5").unwrap();
        assert_eq!(copy_rich_range(raw, dollar..dollar + 2, false), "\\$5");
    }

    #[test]
    fn rich_toggle_wrap_and_split_handle_hidden_marker_edges_and_nested_styles() {
        let raw = "see **bold** end";
        for sel in [6..10, 4..10, 6..12, 4..12] {
            let edit = rich_toggle_wrap(raw, sel, "**", "**");
            assert_eq!(edit.apply(raw), "see bold end");
            assert_eq!(edit.sel, 4..8);
        }

        // Exiting bold at the inner closing edge moves caret outside `**` without inserting `****`,
        // and toggling again at the outer edge re-enters the span cleanly.
        let exit = rich_toggle_wrap(raw, 10..10, "**", "**");
        assert_eq!(exit.apply(raw), raw);
        assert_eq!(exit.sel, 12..12);
        let reenter = rich_toggle_wrap(raw, 12..12, "**", "**");
        assert_eq!(reenter.apply(raw), raw);
        assert_eq!(reenter.sel, 10..10);
        let enter_start = rich_toggle_wrap("**bold**", 0..0, "**", "**");
        assert_eq!(enter_start.apply("**bold**"), "**bold**");
        assert_eq!(enter_start.sel, 2..2);

        // Cancelling empty `****` from its midpoint removes `****`.
        let cancel = rich_toggle_wrap("see **** end", 6..6, "**", "**");
        assert_eq!(cancel.apply("see **** end"), "see  end");
        assert_eq!(cancel.sel, 4..4);

        // Splitting at visual edges vs mid-style keeps both resulting bullets valid Markdown
        // and places `tail_caret` past reopened style openers so continued typing preserves formatting.
        assert_eq!(prepare_rich_split("**bold**", 2..2), RichSplit::AtStart { text: "**bold**".into() });
        assert_eq!(prepare_rich_split("**bold**", 6..6), RichSplit::AtEnd { text: "**bold**".into() });
        assert_eq!(
            prepare_rich_split("see **{red}bold world{/}** end", 15..15),
            RichSplit::Middle { head: "see **{red}bold{/}**".into(), tail: "**{red} world{/}** end".into(), tail_caret: 7 }
        );
        assert_eq!(
            prepare_rich_split("hello **world**", 6..6),
            RichSplit::Middle { head: "hello ".into(), tail: "**world**".into(), tail_caret: 0 }
        );
        assert_eq!(
            prepare_rich_split("hello **world**", 8..8),
            RichSplit::Middle { head: "hello ".into(), tail: "**world**".into(), tail_caret: 2 }
        );
    }

    #[test]
    fn counterexamples_nested_styles_atomic_spans_links_and_unicode() {
        let parsed_runs = |s: &str| -> Vec<(String, bool, bool, bool, bool, Option<u8>, Option<String>)> {
            markup::parse(s)
                .into_iter()
                .filter(|r| r.kind != markup::Kind::Marker)
                .map(|r| {
                    let url = match r.kind {
                        markup::Kind::Link { url } => Some(url),
                        _ => None,
                    };
                    (s[r.range].to_string(), r.bold, r.italic, r.strike, r.highlight, r.color, url)
                })
                .collect()
        };

        // 1. `see {red}hello{/} end` 10..13 bold: wraps `ell` cleanly inside `{red}...{/}` without duplicating `{red}{/}`.
        let red_raw = "see {red}hello{/} end";
        let red_edit = rich_toggle_wrap(red_raw, 10..13, "**", "**");
        let red_out = red_edit.apply(red_raw);
        assert_eq!(red_out, "see {red}h**ell**o{/} end");
        assert_eq!(red_edit.sel, 12..15);
        assert_eq!(markup::plain_text(&red_out), "see hello end");
        assert_eq!(
            parsed_runs(&red_out),
            vec![
                ("see ".into(), false, false, false, false, None, None),
                ("h".into(), false, false, false, false, Some(0), None),
                ("ell".into(), true, false, false, false, Some(0), None),
                ("o".into(), false, false, false, false, Some(0), None),
                (" end".into(), false, false, false, false, None, None),
            ]
        );
        let red_undo_toggle = rich_toggle_wrap(&red_out, red_edit.sel.clone(), "**", "**");
        assert_eq!(red_undo_toggle.apply(&red_out), red_raw);
        assert_eq!(red_undo_toggle.sel, 10..13);

        // 2. `see `code` end` 6..8 bold (and other unsupported formats): safely rejected as no-op.
        let code_raw = "see `code` end";
        for (open, close) in [("**", "**"), ("*", "*"), ("~~", "~~"), ("==", "=="), ("`", "`"), ("$", "$")] {
            let code_edit = rich_toggle_wrap(code_raw, 6..8, open, close);
            assert!(code_edit.range.is_empty() && code_edit.insert.is_empty(), "code {open} -> {code_edit:?}");
            assert_eq!(code_edit.sel, 6..8);
            assert_eq!(code_edit.apply(code_raw), code_raw);
        }
        let code_link = rich_insert_link(code_raw, 6..8);
        assert!(code_link.range.is_empty() && code_link.insert.is_empty());
        assert_eq!(code_link.sel, 6..8);
        // Normal ops on code span still work: exact code unwrap (`5..9`, `` ` ``) and full-span bold (`5..9`, `**`).
        let unwrap_code = rich_toggle_wrap(code_raw, 5..9, "`", "`");
        assert_eq!(unwrap_code.apply(code_raw), "see code end");
        assert_eq!(unwrap_code.sel, 4..8);
        let bold_code = rich_toggle_wrap(code_raw, 5..9, "**", "**");
        assert_eq!(bold_code.apply(code_raw), "see **`code`** end");
        assert_eq!(bold_code.sel, 6..12);

        // 3. `see **hello** end` 7..10 italic and bold: no `*****` / `****` empty markers or leaked delimiters.
        let bold_raw = "see **hello** end";
        let it_edit = rich_toggle_wrap(bold_raw, 7..10, "*", "*");
        let it_out = it_edit.apply(bold_raw);
        assert_eq!(it_out, "see **h*ell*o** end");
        assert_eq!(it_edit.sel, 8..11);
        assert_eq!(markup::plain_text(&it_out), "see hello end");
        assert_eq!(
            parsed_runs(&it_out),
            vec![
                ("see ".into(), false, false, false, false, None, None),
                ("h".into(), true, false, false, false, None, None),
                ("ell".into(), true, true, false, false, None, None),
                ("o".into(), true, false, false, false, None, None),
                (" end".into(), false, false, false, false, None, None),
            ]
        );
        let it_roundtrip = rich_toggle_wrap(&it_out, it_edit.sel.clone(), "*", "*");
        assert_eq!(it_roundtrip.apply(&it_out), bold_raw);
        assert_eq!(it_roundtrip.sel, 7..10);

        let unbold_edit = rich_toggle_wrap(bold_raw, 7..10, "**", "**");
        let unbold_out = unbold_edit.apply(bold_raw);
        assert_eq!(unbold_out, "see **h**ell**o** end");
        assert_eq!(unbold_edit.sel, 9..12);
        assert_eq!(markup::plain_text(&unbold_out), "see hello end");
        assert_eq!(
            parsed_runs(&unbold_out),
            vec![
                ("see ".into(), false, false, false, false, None, None),
                ("h".into(), true, false, false, false, None, None),
                ("ell".into(), false, false, false, false, None, None),
                ("o".into(), true, false, false, false, None, None),
                (" end".into(), false, false, false, false, None, None),
            ]
        );
        // Re-bolding `ell` merges cleanly back to `see **hello** end`.
        let rebold = rich_toggle_wrap(&unbold_out, unbold_edit.sel.clone(), "**", "**");
        assert_eq!(rebold.apply(&unbold_out), bold_raw);
        assert_eq!(rebold.sel, 7..10);

        // 4. `see **bold** end` 6..10 insert link: keeps outer bold, never leaks `**` into `[label](https://)`.
        let link_bold_raw = "see **bold** end";
        let lb_edit = rich_insert_link(link_bold_raw, 6..10);
        let lb_out = lb_edit.apply(link_bold_raw);
        assert_eq!(lb_out, "see **[bold](https://)** end");
        assert_eq!(markup::plain_text(&lb_out), "see bold end");
        assert_eq!(&lb_out[lb_edit.sel.clone()], "https://");
        assert_eq!(
            parsed_runs(&lb_out),
            vec![
                ("see ".into(), false, false, false, false, None, None),
                ("bold".into(), true, false, false, false, None, Some("https://".into())),
                (" end".into(), false, false, false, false, None, None),
            ]
        );
        // Drag-selecting the full `**bold**` (4..12) strips markers and makes a plain link.
        let lb_full = rich_insert_link(link_bold_raw, 4..12);
        assert_eq!(lb_full.apply(link_bold_raw), "see [bold](https://) end");
        assert_eq!(&lb_full.apply(link_bold_raw)[lb_full.sel.clone()], "https://");

        // 5. `see [Docs](https://a.com) end` 0..7 (incl. reversed 7..0) and 6..8: no nested links, URL leak, or split links.
        let link_raw = "see [Docs](https://a.com) end";
        for sel in [0..7, Range { start: 7, end: 0 }, 6..8, Range { start: 8, end: 6 }, 7..7, 5..9, 4..25, 0..link_raw.len()] {
            let norm = sel.start.min(sel.end)..sel.start.max(sel.end);
            let ins = rich_insert_link(link_raw, sel.clone());
            assert!(ins.range.is_empty() && ins.insert.is_empty(), "insert link {sel:?} -> {ins:?}");
            assert_eq!(ins.sel, norm, "insert link sel {sel:?}");
            assert_eq!(ins.apply(link_raw), link_raw);
        }
        for sel in [0..7, Range { start: 7, end: 0 }, 6..8, Range { start: 8, end: 6 }, 7..7] {
            let norm = sel.start.min(sel.end)..sel.start.max(sel.end);
            let wrap = rich_toggle_wrap(link_raw, sel.clone(), "**", "**");
            assert!(wrap.range.is_empty() && wrap.insert.is_empty(), "toggle wrap {sel:?} -> {wrap:?}");
            assert_eq!(wrap.sel, norm, "toggle wrap sel {sel:?}");
            assert_eq!(wrap.apply(link_raw), link_raw);
        }
        // Normal style formatting on the whole link label (`5..9`) still works, while atomic wraps (`code`/`math`) are refused.
        let bold_link = rich_toggle_wrap(link_raw, 5..9, "**", "**");
        let bold_link_out = bold_link.apply(link_raw);
        assert_eq!(bold_link_out, "see **[Docs](https://a.com)** end");
        assert_eq!(
            parsed_runs(&bold_link_out),
            vec![
                ("see ".into(), false, false, false, false, None, None),
                ("Docs".into(), true, false, false, false, None, Some("https://a.com".into())),
                (" end".into(), false, false, false, false, None, None),
            ]
        );
        let code_link_wrap = rich_toggle_wrap(link_raw, 5..9, "`", "`");
        assert!(code_link_wrap.range.is_empty() && code_link_wrap.insert.is_empty());

        // 6. Chinese + emoji + partial cross-span selections (forward & reversed).
        let cjk_raw = "前缀 **加粗🎉测试** 和 *斜体✨文字* 后缀";
        let cs = cjk_raw.find("测试").unwrap();
        let ce = cjk_raw.find("文字").unwrap() + "文字".len();
        // Partial cross-span strike (`~~`) balances left bold and right italic without corrupting UTF-8/emoji.
        let cjk_strike = rich_toggle_wrap(cjk_raw, ce..cs, "~~", "~~");
        let cjk_strike_out = cjk_strike.apply(cjk_raw);
        assert_eq!(cjk_strike_out, "前缀 **加粗🎉**~~**测试** 和 *斜体✨文字*~~ 后缀");
        assert_eq!(markup::plain_text(&cjk_strike_out), "前缀 加粗🎉测试 和 斜体✨文字 后缀");
        // Partial cross-span bold (`**`) across `**加粗🎉测试** 和 *斜体✨文字*` merges left bold seam and strips inner `**`.
        let cjk_bold = rich_toggle_wrap(cjk_raw, cs..ce, "**", "**");
        let cjk_bold_out = cjk_bold.apply(cjk_raw);
        assert_eq!(cjk_bold_out, "前缀 **加粗🎉测试 和 *斜体✨文字*** 后缀");
        assert_eq!(markup::plain_text(&cjk_bold_out), "前缀 加粗🎉测试 和 斜体✨文字 后缀");
        // Partial cross-span link insertion (`cs..ce`) strips `**` and `*` from label and balances remaining `**`.
        let cjk_link = rich_insert_link(cjk_raw, cs..ce);
        let cjk_link_out = cjk_link.apply(cjk_raw);
        assert_eq!(cjk_link_out, "前缀 **加粗🎉**[测试 和 斜体✨文字](https://) 后缀");
        assert_eq!(markup::plain_text(&cjk_link_out), "前缀 加粗🎉测试 和 斜体✨文字 后缀");
        assert_eq!(&cjk_link_out[cjk_link.sel.clone()], "https://");

        // Chinese + emoji inside color + bold, plus partial link overlap with CJK/emoji.
        let cjk_color = "看 {red}中文🚀内容{/} 完";
        let emoji_s = cjk_color.find("文🚀").unwrap();
        let emoji_e = emoji_s + "文🚀".len();
        let cjk_color_bold = rich_toggle_wrap(cjk_color, emoji_e..emoji_s, "**", "**");
        let cjk_color_bold_out = cjk_color_bold.apply(cjk_color);
        assert_eq!(cjk_color_bold_out, "看 {red}中**文🚀**内容{/} 完");
        assert_eq!(markup::plain_text(&cjk_color_bold_out), "看 中文🚀内容 完");

        let cjk_link_raw = "看 [中文🔗链接](https://a.com/路径) 完";
        let link_part_s = 0;
        let link_part_e = cjk_link_raw.find("🔗").unwrap() + "🔗".len();
        let cjk_link_reject = rich_insert_link(cjk_link_raw, link_part_e..link_part_s);
        assert!(cjk_link_reject.range.is_empty() && cjk_link_reject.insert.is_empty());
        assert_eq!(cjk_link_reject.sel, link_part_s..link_part_e);
        assert_eq!(cjk_link_reject.apply(cjk_link_raw), cjk_link_raw);

        // 7. User-visible literal square brackets (`[示例]`, `**[示例]**`, `\[示例\]`, `示例]`) refuse link insertion
        //    rather than silently stripping `[` / `]` or emitting unparseable `[示例]](https://)` syntax.
        for (raw, sel) in [
            ("见 [示例] 文", 4..12),
            ("见 [示例] 文", Range { start: 12, end: 4 }),
            ("见 [示例] 文", 0..16),
            ("见 **[示例]** 文", 6..14),
            ("见 **[示例]** 文", Range { start: 14, end: 6 }),
            ("见 **[示例]** 文", 4..16),
            ("**见 [示例] 文**", 6..14),
            ("见 \\[示例\\] 文", 4..14),
            ("见 **\\[示例\\]** 文", 6..16),
            ("见 示例] 文", 4..11),
        ] {
            let norm = sel.start.min(sel.end)..sel.start.max(sel.end);
            let res = rich_insert_link(raw, sel.clone());
            assert!(res.range.is_empty() && res.insert.is_empty(), "expected noop for {raw:?} {sel:?}, got {res:?}");
            assert_eq!(res.sel, norm, "preserved normalized sel for {raw:?} {sel:?}");
            assert_eq!(res.apply(raw), raw);
        }
    }

    #[test]
    fn math_spans_stay_atomic_while_unclosed_dollars_stay_plain() {
        let raw = "前 $x^2$ 中 $$y+1$$ 后 $unclosed";
        let m1 = raw.find("$x^2$").unwrap();
        let m2 = raw.find("$$y+1$$").unwrap();
        let unclosed = raw.find("$unclosed").unwrap();

        // Copy / delete spanning into math keeps whole formulas balanced and never leaks half `$` markers.
        assert_eq!(copy_rich_range(raw, 0..m1 + 5, false), "前 $x^2$");
        assert_eq!(copy_rich_range(raw, m1..m1 + 5, false), "$x^2$");
        assert_eq!(copy_rich_range(raw, 0..m1 + 2, false), "前 ");
        let del_m1 = apply_rich_edit(raw, m1..m1 + 2, "", false);
        assert_eq!(del_m1.text, "前  中 $$y+1$$ 后 $unclosed");

        // Unclosed `$unclosed` can still be edited character-by-character.
        let edit_unclosed = apply_rich_edit(raw, unclosed + 1..unclosed + 3, "X", false);
        assert_eq!(edit_unclosed.text, "前 $x^2$ 中 $$y+1$$ 后 $Xclosed");

        // Splitting never cuts a closed formula in half.
        assert_eq!(
            prepare_rich_split("前 $x^2$ 后", "前 ".len() + 2.."前 ".len() + 2),
            RichSplit::Middle { head: "前 ".into(), tail: "$x^2$ 后".into(), tail_caret: 0 }
        );
        assert_eq!(prepare_rich_split("**$x^2$**", 2..2), RichSplit::AtStart { text: "**$x^2$**".into() });
        assert_eq!(prepare_rich_split("**$x^2$**", 7..7), RichSplit::AtEnd { text: "**$x^2$**".into() });
        let _ = m2;
    }
}
