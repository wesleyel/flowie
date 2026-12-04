//! Turns a bullet's raw text into styled runs. Display mode hides markup
//! characters and renders math; edit mode shows only the markup around the
//! caret/selection (internal `flowie:` links always stay folded).

use std::ops::Range;

use flowie_core::markup::{self, Kind};
use flowie_core::search::find_highlights;
use gpui::{Font, FontStyle, FontWeight, Hsla, SharedString, StrikethroughStyle, TextRun, UnderlineStyle};

use crate::ui::theme::Theme;

#[derive(Clone, Debug)]
pub enum Click {
    Tag(String),
    Link(String),
    Node(flowie_core::NodeId),
    Date(String),
}

/// A piece of displayed content.
pub enum Piece {
    Text {
        text: String,
        runs: Vec<TextRun>,
        /// (display offset, raw offset, len) for mapping clicks back to the raw text.
        map: Vec<(usize, usize, usize)>,
        clicks: Vec<(Range<usize>, Click)>,
    },
    Math {
        source: SharedString,
        display: bool,
    },
}

pub struct Style<'a> {
    pub theme: &'a Theme,
    pub font: Font,
    pub color: Hsla,
    pub completed: bool,
    pub highlights: &'a [String],
    /// Code blocks: no markup, monospace.
    pub code: bool,
}

fn code_font(theme: &Theme) -> Font {
    gpui::font(theme.fonts.mono)
}

/// Inline code keeps the platform's lighter inline face unless the user picked a code font.
fn inline_code_font(theme: &Theme) -> Font {
    if theme.fonts.mono == crate::platform::MONO_FONT {
        gpui::font(crate::platform::INLINE_CODE_FONT)
    } else {
        gpui::font(theme.fonts.mono)
    }
}

struct Builder<'a> {
    style: &'a Style<'a>,
    raw: &'a str,
    hits: Vec<Range<usize>>,
    pieces: Vec<Piece>,
    text: String,
    runs: Vec<TextRun>,
    map: Vec<(usize, usize, usize)>,
    clicks: Vec<(Range<usize>, Click)>,
}

impl<'a> Builder<'a> {
    /// Append raw[range] with the given run template, split at search hits.
    fn push(&mut self, range: Range<usize>, template: &TextRun, click: Option<Click>) {
        if range.is_empty() {
            return;
        }
        let disp_start = self.text.len();
        self.text.push_str(&self.raw[range.clone()]);
        self.map.push((disp_start, range.start, range.len()));
        if let Some(c) = click {
            self.clicks.push((disp_start..self.text.len(), c));
        }
        let mut cuts = vec![range.start, range.end];
        for h in &self.hits {
            for p in [h.start, h.end] {
                if p > range.start && p < range.end {
                    cuts.push(p);
                }
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        for w in cuts.windows(2) {
            let (s, e) = (w[0], w[1]);
            let hit = self.hits.iter().any(|h| h.start <= s && e <= h.end);
            let mut run = template.clone();
            run.len = e - s;
            if hit {
                run.background_color = Some(self.style.theme.colors.search_hit);
            }
            self.runs.push(run);
        }
    }

    fn flush_text(&mut self) {
        if !self.text.is_empty() {
            self.pieces.push(Piece::Text {
                text: std::mem::take(&mut self.text),
                runs: std::mem::take(&mut self.runs),
                map: std::mem::take(&mut self.map),
                clicks: std::mem::take(&mut self.clicks),
            });
        }
    }
}

fn template(style: &Style, run: &markup::Run) -> TextRun {
    let (bold, italic, strike) = (run.bold, run.italic, run.strike);
    let mut font = style.font.clone();
    if bold {
        font.weight = FontWeight::BOLD;
    }
    if italic {
        font.style = FontStyle::Italic;
    }
    let color = match run.color {
        Some(c) if !style.completed => style.theme.colors.palette()[c as usize % 7],
        _ => style.color,
    };
    TextRun {
        len: 0,
        font,
        color,
        background_color: run.highlight.then_some(style.theme.colors.mark),
        underline: None,
        strikethrough: (strike || style.completed).then(|| StrikethroughStyle { thickness: gpui::px(1.), color: Some(style.color) }),
    }
}

struct Span {
    /// Whole span including opening and closing markers.
    range: Range<usize>,
    /// Marker sub-ranges belonging to this span (1 or 2 ranges).
    markers: [Option<Range<usize>>; 2],
}

struct ParsedMarkers {
    /// Internal links (`[label](flowie:ID)`): the whole link and its label.
    internal_links: Vec<(Range<usize>, Range<usize>)>,
    /// External links (`[label](url)` where `url` is not a valid `flowie:ID`).
    external_links: Vec<Range<usize>>,
    /// Foldable markup spans (`**`, `*`/`_`, `~~`, `` ` ``, `==`, `{color}...{/}`, `\`, external links).
    spans: Vec<Span>,
}

fn parse_markers(raw: &str, runs: &[markup::Run]) -> ParsedMarkers {
    let mut internal_links = Vec::new();
    let mut external_links = Vec::new();
    let mut spans = Vec::new();
    let (mut bold, mut italic, mut strike, mut highlight) = (None, None, None, None);
    let mut color: Option<Range<usize>> = None;

    let close_toggle = |slot: &mut Option<Range<usize>>, r: Range<usize>, spans: &mut Vec<Span>| match slot.take() {
        Some(open) => spans.push(Span { range: open.start..r.end, markers: [Some(open), Some(r)] }),
        None => *slot = Some(r),
    };

    let mut i = 0;
    while i < runs.len() {
        let run = &runs[i];
        if run.kind != Kind::Marker {
            i += 1;
            continue;
        }
        let tok = &raw[run.range.clone()];
        match tok {
            "\\" => {
                let next_end = run.range.end + raw[run.range.end..].chars().next().map_or(0, char::len_utf8);
                spans.push(Span { range: run.range.start..next_end, markers: [Some(run.range.clone()), None] });
            }
            "`" => {
                if runs.get(i + 1).is_some_and(|r| r.kind == Kind::Code)
                    && runs.get(i + 2).is_some_and(|r| r.kind == Kind::Marker && &raw[r.range.clone()] == "`")
                {
                    let close = runs[i + 2].range.clone();
                    spans.push(Span { range: run.range.start..close.end, markers: [Some(run.range.clone()), Some(close)] });
                    i += 3;
                    continue;
                }
            }
            "[" => {
                if let (Some(mid), Some(close_run)) = (runs.get(i + 1), runs.get(i + 2)) {
                    if let Kind::Link { url } = &mid.kind {
                        if close_run.kind == Kind::Marker && run.range.end == mid.range.start && mid.range.end == close_run.range.start {
                            let link_range = run.range.start..close_run.range.end;
                            let internal = url.strip_prefix("flowie:").is_some_and(|id| id.parse::<flowie_core::NodeId>().is_ok());
                            if internal {
                                internal_links.push((link_range, mid.range.clone()));
                            } else {
                                external_links.push(link_range.clone());
                                spans.push(Span { range: link_range, markers: [Some(run.range.clone()), Some(close_run.range.clone())] });
                            }
                            i += 3;
                            continue;
                        }
                    }
                }
            }
            "**" => close_toggle(&mut bold, run.range.clone(), &mut spans),
            "~~" => close_toggle(&mut strike, run.range.clone(), &mut spans),
            "==" => close_toggle(&mut highlight, run.range.clone(), &mut spans),
            "*" | "_" => close_toggle(&mut italic, run.range.clone(), &mut spans),
            "{/}" => {
                if let Some(open) = color.take() {
                    spans.push(Span { range: open.start..run.range.end, markers: [Some(open), Some(run.range.clone())] });
                }
            }
            _ if tok.starts_with('{') => color = Some(run.range.clone()),
            _ => {}
        }
        i += 1;
    }

    for open in [bold, italic, strike, highlight, color].into_iter().flatten() {
        spans.push(Span { range: open.start..raw.len(), markers: [Some(open), None] });
    }

    ParsedMarkers { internal_links, external_links, spans }
}

fn span_active(range: &Range<usize>, sel: &Range<usize>) -> bool {
    if sel.is_empty() {
        range.start < sel.start && sel.start < range.end
    } else {
        sel.start < range.end && range.start < sel.end
    }
}

enum FoldMode<'a> {
    ExpandAll,
    FoldAll,
    AtSelection(&'a Range<usize>),
}

fn hidden_state(
    raw: &str,
    runs: &[markup::Run],
    mode: FoldMode<'_>,
) -> (Vec<(Range<usize>, Range<usize>)>, Vec<Range<usize>>, Vec<Range<usize>>) {
    let parsed = parse_markers(raw, runs);
    let mut hidden_markers = Vec::new();
    for (link, label) in &parsed.internal_links {
        if label.start > link.start {
            hidden_markers.push(link.start..label.start);
        }
        if link.end > label.end {
            hidden_markers.push(label.end..link.end);
        }
    }
    let active = |r: &Range<usize>| match mode {
        FoldMode::ExpandAll => true,
        FoldMode::FoldAll => false,
        FoldMode::AtSelection(sel) => span_active(r, sel),
    };
    for span in &parsed.spans {
        if !active(&span.range) {
            for m in span.markers.iter().flatten() {
                hidden_markers.push(m.clone());
            }
        }
    }
    hidden_markers.sort_unstable_by_key(|r| r.start);
    let folded_links = parsed.external_links.into_iter().filter(|r| !active(r)).collect();
    (parsed.internal_links, hidden_markers, folded_links)
}

/// How the editor's raw text maps to what it shows. Markers outside the
/// caret/selection are folded, and internal `flowie:` links always stay folded
/// with the caret treating each as one character.
#[derive(Clone, Debug, Default)]
pub struct EditMap {
    raw_len: usize,
    /// Visible raw ranges as (display offset, raw offset, len).
    segs: Vec<(usize, usize, usize)>,
    /// Each internal link's raw range and its label's display range.
    atoms: Vec<(Range<usize>, Range<usize>)>,
    /// External links currently folded (raw ranges), treated as units by word motion.
    folded_links: Vec<Range<usize>>,
}

impl EditMap {
    pub fn column(&self, raw: &str, offset: usize) -> usize {
        let display = self.to_display(offset);
        self.segs
            .iter()
            .map(|&(start, source, length)| raw[source..source + display.saturating_sub(start).min(length)].chars().count())
            .sum()
    }

    pub fn offset_for_column(&self, raw: &str, mut column: usize) -> usize {
        for &(start, source, length) in &self.segs {
            let segment = &raw[source..source + length];
            if let Some((offset, _)) = segment.char_indices().nth(column) {
                let disp = start + offset;
                if disp == 0 {
                    return 0;
                }
                if let Some((link, label)) = self.atoms.iter().find(|(_, d)| d.start <= disp && disp <= d.end) {
                    return if disp - label.start <= label.end - disp { link.start } else { link.end };
                }
                return source + offset;
            }
            column -= segment.chars().count();
        }
        raw.len()
    }

    /// Build an `EditMap` showing all markup except internal `flowie:` links.
    pub fn new(raw: &str, code: bool) -> EditMap {
        Self::with_mode(raw, code, FoldMode::ExpandAll)
    }

    /// Build an `EditMap` with all foldable markers hidden (for non-active rows).
    pub fn folded(raw: &str, code: bool) -> EditMap {
        Self::with_mode(raw, code, FoldMode::FoldAll)
    }

    /// Build an `EditMap` expanding only the markers touched by `sel`.
    pub fn for_selection(raw: &str, code: bool, sel: &Range<usize>) -> EditMap {
        Self::with_mode(raw, code, FoldMode::AtSelection(sel))
    }

    fn with_mode(raw: &str, code: bool, mode: FoldMode<'_>) -> EditMap {
        if code {
            return EditMap { raw_len: raw.len(), segs: vec![(0, 0, raw.len())], atoms: Vec::new(), folded_links: Vec::new() };
        }
        let runs = markup::parse(raw);
        let (internal_links, hidden, folded_links) = hidden_state(raw, &runs, mode);
        let mut segs = Vec::new();
        let (mut at, mut disp) = (0, 0);
        for m in hidden {
            if m.start > at {
                segs.push((disp, at, m.start - at));
                disp += m.start - at;
            }
            at = m.end;
        }
        if at < raw.len() {
            segs.push((disp, at, raw.len() - at));
        }
        if segs.is_empty() {
            segs.push((0, 0, 0));
        }
        let atoms = internal_links
            .into_iter()
            .map(|(link, label)| {
                let d0 = Self::raw_to_display_in(&segs, label.start);
                (link, d0..d0 + label.len())
            })
            .collect();
        EditMap { raw_len: raw.len(), segs, atoms, folded_links }
    }

    fn raw_to_display_in(segs: &[(usize, usize, usize)], raw: usize) -> usize {
        segs.iter().rev().find(|&&(_, r, _)| r <= raw).map_or(0, |&(d, r, len)| d + (raw - r).min(len))
    }

    /// Where raw offset `raw` shows (hidden link syntax: at the label's edge).
    pub fn to_display(&self, raw: usize) -> usize {
        if let Some((link, label)) = self.atoms.iter().find(|(l, _)| l.start < raw && raw < l.end) {
            // Inside a link's hidden syntax or label: clamp into the label.
            let first = self.segs.iter().find(|&&(d, _, _)| d == label.start).map_or(link.start + 1, |&(_, r, _)| r);
            return label.start + raw.saturating_sub(first).min(label.len());
        }
        Self::raw_to_display_in(&self.segs, raw)
    }

    /// The raw offset for display offset `disp`, never inside an internal link:
    /// a point on an internal link's label goes to whichever end is nearer.
    pub fn to_raw(&self, disp: usize) -> usize {
        if disp == 0 {
            return 0;
        }
        let disp_end = self.segs.last().map_or(0, |&(d, _, len)| d + len);
        if disp >= disp_end {
            return self.raw_len;
        }
        if let Some((link, label)) = self.atoms.iter().find(|(_, d)| d.start <= disp && disp <= d.end) {
            return if disp - label.start <= label.end - disp { link.start } else { link.end };
        }
        self.segs.iter().find(|&&(d, _, len)| d <= disp && disp <= d + len).map_or(self.raw_len, |&(d, r, _)| r + (disp - d))
    }

    /// The link whose label shows at display offset `disp` (strictly inside it).
    pub fn atom_at_display(&self, disp: usize) -> Option<Range<usize>> {
        self.atoms.iter().find(|(_, d)| d.start < disp && disp < d.end).map(|(l, _)| l.clone())
    }

    /// Move a raw offset out of any internal link: to its start (`forward` false) or end.
    pub fn snap(&self, raw: usize, forward: bool) -> usize {
        match self.atoms.iter().find(|(l, _)| l.start < raw && raw < l.end) {
            Some((l, _)) if forward => l.end,
            Some((l, _)) => l.start,
            None => raw,
        }
    }

    /// Move a raw offset out of any internal link or currently-folded external link,
    /// used by word navigation/deletion so it doesn't land inside hidden URLs.
    pub fn snap_word(&self, raw: usize, forward: bool) -> usize {
        let raw = self.snap(raw, forward);
        match self.folded_links.iter().find(|l| l.start < raw && raw < l.end) {
            Some(l) if forward => l.end,
            Some(l) => l.start,
            None => raw,
        }
    }
}

/// Build the pieces for `raw`. In `edit` mode the result is a single text
/// piece covering every byte of `raw` except hidden syntax of internal links.
pub fn build(raw: &str, edit: bool, style: &Style) -> Vec<Piece> {
    build_with(raw, edit, FoldMode::ExpandAll, style)
}

/// Build the edit-mode piece for `raw`, expanding only markers touched by `sel`
/// (internal `flowie:` links always stay folded).
pub fn build_edit(raw: &str, sel: &Range<usize>, style: &Style) -> Vec<Piece> {
    build_with(raw, true, FoldMode::AtSelection(sel), style)
}

fn build_with(raw: &str, edit: bool, mode: FoldMode<'_>, style: &Style) -> Vec<Piece> {
    let theme = style.theme;
    let mut b = Builder {
        style,
        raw,
        hits: find_highlights(raw, style.highlights),
        pieces: Vec::new(),
        text: String::new(),
        runs: Vec::new(),
        map: Vec::new(),
        clicks: Vec::new(),
    };
    if style.code {
        let mut t = template(
            style,
            &markup::Run {
                range: 0..raw.len(),
                kind: Kind::Text,
                bold: false,
                italic: false,
                strike: false,
                highlight: false,
                color: None,
            },
        );
        t.font = code_font(style.theme);
        b.push(0..raw.len(), &t, None);
        b.flush_text();
        if b.pieces.is_empty() && edit {
            b.pieces.push(Piece::Text { text: String::new(), runs: Vec::new(), map: Vec::new(), clicks: Vec::new() });
        }
        return b.pieces;
    }
    let runs = markup::parse(raw);
    let hidden = if edit { hidden_state(raw, &runs, mode).1 } else { Vec::new() };
    for run in runs {
        let mut t = template(style, &run);
        match &run.kind {
            Kind::Text => b.push(run.range, &t, None),
            Kind::Marker => {
                let hide = hidden.binary_search_by_key(&run.range.start, |r| r.start).is_ok();
                if edit && !hide {
                    t.color = theme.colors.marker;
                    b.push(run.range, &t, None);
                }
            }
            Kind::Code => {
                t.font = inline_code_font(style.theme);
                t.background_color = Some(theme.colors.code_bg);
                b.push(run.range, &t, None);
            }
            Kind::Math { source, display } => {
                if edit {
                    t.font = code_font(style.theme);
                    t.color = theme.colors.accent;
                    b.push(run.range.clone(), &t, None);
                } else {
                    b.flush_text();
                    b.pieces.push(Piece::Math { source: raw[source.clone()].to_string().into(), display: *display });
                }
            }
            Kind::Link { url } => {
                t.color = theme.colors.link;
                let internal = url.strip_prefix("flowie:").and_then(|id| id.parse::<flowie_core::NodeId>().ok());
                t.underline = Some(UnderlineStyle {
                    thickness: gpui::px(1.),
                    color: Some(theme.colors.link.opacity(if internal.is_some() { 0.0 } else { 0.4 })),
                    wavy: false,
                });
                if internal.is_some() {
                    t.background_color = Some(theme.colors.link.opacity(0.08));
                }
                let click = match internal {
                    Some(id) => Click::Node(id),
                    None => Click::Link(url.clone()),
                };
                b.push(run.range, &t, Some(click));
            }
            Kind::Date => {
                t.color = theme.colors.date;
                t.background_color = Some(theme.colors.date_bg);
                let d = raw[run.range.clone()].to_string();
                b.push(run.range, &t, Some(Click::Date(d)));
            }
            Kind::Tag | Kind::Mention => {
                t.color = theme.colors.tag;
                t.background_color = Some(theme.colors.tag_bg);
                let tag = raw[run.range.clone()].to_string();
                b.push(run.range, &t, Some(Click::Tag(tag)));
            }
        }
    }
    b.flush_text();
    if edit && b.pieces.is_empty() {
        b.pieces.push(Piece::Text { text: String::new(), runs: Vec::new(), map: Vec::new(), clicks: Vec::new() });
    }
    b.pieces
}

/// Map a display offset inside a text piece back to a raw offset.
pub fn display_to_raw(map: &[(usize, usize, usize)], disp: usize) -> usize {
    for &(d, r, len) in map {
        if disp >= d && disp <= d + len {
            return r + (disp - d);
        }
    }
    map.last().map(|&(_, r, len)| r + len).unwrap_or(0)
}

/// Split a styled text into word-ish tokens (for wrapping around inline math):
/// runs of non-space characters plus trailing spaces; each CJK character alone.
pub fn tokens(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut in_space = false;
    for (i, c) in text.char_indices() {
        let cjk = is_cjk(c);
        if i > start && (cjk || (in_space && !c.is_whitespace())) {
            out.push(start..i);
            start = i;
        }
        in_space = c.is_whitespace();
        if cjk {
            let end = i + c.len_utf8();
            out.push(start..end);
            start = end;
            in_space = false;
        }
    }
    if start < text.len() {
        out.push(start..text.len());
    }
    out
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x2FA1F)
}

/// Slice runs to a sub-range of their text.
pub fn slice_runs(runs: &[TextRun], range: Range<usize>) -> Vec<TextRun> {
    let mut out = Vec::new();
    let mut pos = 0;
    for r in runs {
        let (s, e) = (pos, pos + r.len);
        pos = e;
        let (a, b) = (s.max(range.start), e.min(range.end));
        if a < b {
            let mut r = r.clone();
            r.len = b - a;
            out.push(r);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "c239e043175d4aa28788a118eaf4eb92";

    #[test]
    fn vertical_columns_ignore_hidden_link_syntax() {
        let raw = format!("前[中文](flowie:{:032x})后", 1);
        let map = EditMap::new(&raw, false);
        let end = raw.find('后').unwrap();
        assert_eq!(map.column(&raw, end), 3);
        assert_eq!(map.offset_for_column(&raw, 3), end);
        assert_eq!(map.offset_for_column(&raw, 2), "前".len());
    }

    #[test]
    fn internal_links_show_their_label_and_act_as_one_character() {
        let raw = format!("see [alpha](flowie:{ID}) end");
        let link = 4..raw.len() - 4;
        let m = EditMap::new(&raw, false);
        // Shown: "see alpha end".
        assert_eq!(m.to_display(0), 0);
        assert_eq!(m.to_display(4), 4);
        assert_eq!(m.to_display(link.end), 9);
        assert_eq!(m.to_display(raw.len()), "see alpha end".len());
        // Inside the label maps into it; inside the hidden syntax, to its edge.
        assert_eq!(m.to_display(6), 5);
        assert_eq!(m.to_display(link.end - 3), 9);
        // Back to raw: never inside the link.
        assert_eq!(m.to_raw(4), link.start);
        assert_eq!(m.to_raw(5), link.start);
        assert_eq!(m.to_raw(8), link.end);
        assert_eq!(m.to_raw(9), link.end);
        assert_eq!(m.to_raw(10), link.end + 1);
        assert_eq!(m.atom_at_display(6), Some(link.clone()));
        assert_eq!(m.atom_at_display(4), None);
        assert_eq!(m.snap(link.start + 3, false), link.start);
        assert_eq!(m.snap(link.start + 3, true), link.end);
        assert_eq!(m.snap(2, true), 2);
    }

    #[test]
    fn other_text_maps_one_to_one() {
        for raw in ["", "plain **bold** [web](https://example.com)", "[bad](flowie:12)"] {
            let m = EditMap::new(raw, false);
            for i in 0..=raw.len() {
                assert_eq!((m.to_display(i), m.to_raw(i)), (i, i), "{raw:?} at {i}");
            }
        }
        // Code blocks show links raw.
        let raw = format!("[a](flowie:{ID})");
        let m = EditMap::new(&raw, true);
        assert_eq!(m.to_display(raw.len()), raw.len());
    }

    #[test]
    fn link_at_the_end() {
        let raw = format!("[a](flowie:{ID})");
        let m = EditMap::new(&raw, false);
        assert_eq!(m.to_display(raw.len()), 1);
        assert_eq!(m.to_raw(1), raw.len());
        assert_eq!(m.to_raw(0), 0);
    }

    fn edit_shown(raw: &str, sel: Range<usize>) -> String {
        let theme = Theme::light();
        let style = Style {
            theme: &theme,
            font: gpui::font(theme.fonts.content),
            color: theme.colors.text,
            completed: false,
            highlights: &[],
            code: false,
        };
        let pieces = build_edit(raw, &sel, &style);
        assert_eq!(pieces.len(), 1);
        match &pieces[0] {
            Piece::Text { text, runs, .. } => {
                assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), text.len());
                text.clone()
            }
            Piece::Math { .. } => panic!("edit mode must produce a single text piece"),
        }
    }

    #[test]
    fn edit_expands_only_the_markup_around_the_caret_and_folds_external_links() {
        let raw = format!("see **bold** *it* _un_ ~~del~~ `cd` ==hi== {{red}}co{{/}} \\* [web](https://example.com) [in](flowie:{ID}) end");
        // Caret outside all spans: every marker and external/internal link URL is folded.
        let folded = "see bold it un del cd hi co * web in end";
        assert_eq!(edit_shown(&raw, 0..0), folded);
        assert_eq!(EditMap::for_selection(&raw, false, &(0..0)).to_display(raw.len()), folded.len());

        // Caret strictly inside **bold**: only ** expands.
        let bold_in = raw.find("bold").unwrap() + 2;
        assert_eq!(edit_shown(&raw, bold_in..bold_in), "see **bold** it un del cd hi co * web in end");

        // Caret strictly inside {red}co{/}: only {red}...{/} expands.
        let color_in = raw.find("co{").unwrap() + 1;
        assert_eq!(edit_shown(&raw, color_in..color_in), "see bold it un del cd hi {red}co{/} * web in end");

        // Caret strictly inside `\\*`: only `\\` expands.
        let esc_in = raw.find("\\*").unwrap() + 1;
        assert_eq!(edit_shown(&raw, esc_in..esc_in), "see bold it un del cd hi co \\* web in end");

        // Caret strictly inside the external link's label or URL: only that external link expands.
        let with_web = "see bold it un del cd hi co * [web](https://example.com) in end";
        let web_in = raw.find("web").unwrap() + 1;
        assert_eq!(edit_shown(&raw, web_in..web_in), with_web);
        let url_in = raw.find("example.com").unwrap();
        assert_eq!(edit_shown(&raw, url_in..url_in), with_web);

        // Caret at exact outer edge of a span stays folded.
        let web_start = raw.find("[web]").unwrap();
        let web_end = raw.find(") [in]").unwrap() + 1;
        assert_eq!(edit_shown(&raw, web_start..web_start), folded);
        assert_eq!(edit_shown(&raw, web_end..web_end), folded);
        // Non-empty selection touching only the outside doesn't expand; overlapping inside does.
        assert_eq!(edit_shown(&raw, web_start - 1..web_start), folded);
        assert_eq!(edit_shown(&raw, web_start + 1..web_start + 4), with_web);
    }

    #[test]
    fn nested_markup_expands_from_outer_to_inner_while_internal_links_stay_folded() {
        let raw = format!("**bold *it* [web](https://x.y) [in](flowie:{ID})**");
        assert_eq!(edit_shown(&raw, 0..0), "bold it web in");
        let on_bold = raw.find("bold").unwrap() + 1;
        assert_eq!(edit_shown(&raw, on_bold..on_bold), "**bold it web in**");
        let on_it = raw.find("it").unwrap() + 1;
        assert_eq!(edit_shown(&raw, on_it..on_it), "**bold *it* web in**");
        let on_web = raw.find("web").unwrap() + 1;
        assert_eq!(edit_shown(&raw, on_web..on_web), "**bold *it* [web](https://x.y) in**".replace("*it*", "it"));
    }

    #[test]
    fn folded_map_handles_edges_columns_and_word_snapping() {
        let raw = "**ab** [web](https://example.com/path) cd";
        let map = EditMap::folded(raw, false);
        // Display: "ab web cd"
        assert_eq!(map.to_raw(0), 0);
        assert_eq!(map.to_raw("ab web cd".len()), raw.len());
        assert_eq!(map.offset_for_column(raw, 0), 0);
        assert_eq!(map.offset_for_column(raw, 1), 3); // **a|b**
        assert_eq!(map.offset_for_column(raw, 2), 6); // **ab**| [web](...)
                                                      // Clicking inside a folded external link's label maps inside it so it can expand.
        let in_web = map.to_raw(4); // "ab w|eb cd"
        assert!(in_web > raw.find("[web]").unwrap() && in_web < raw.find(" cd").unwrap());
        // Word motion snaps out of folded external links, but not once expanded.
        let link_start = raw.find("[web]").unwrap();
        let link_end = raw.find(" cd").unwrap();
        let inside_url = raw.find("example").unwrap();
        assert_eq!(map.snap(inside_url, false), inside_url);
        assert_eq!(map.snap_word(inside_url, false), link_start);
        assert_eq!(map.snap_word(inside_url, true), link_end);

        let expanded = EditMap::for_selection(raw, false, &(inside_url..inside_url));
        assert_eq!(expanded.snap_word(inside_url, false), inside_url);
    }
}
