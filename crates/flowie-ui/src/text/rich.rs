//! Turns a bullet's raw text into styled runs. Display and edit mode both keep
//! inline markup hidden and rich styling rendered in place (with internal
//! `flowie:` links treated as atomic pills and active math formulas feeding the
//! formula preview strip).

use std::ops::Range;
use std::sync::Arc;

use gpui::{
    fill, point, px, size, Bounds, Font, FontStyle, FontWeight, Hsla, Pixels, Point, SharedString, StrikethroughStyle, TextRun,
    UnderlineStyle, Window,
};
use mathglyph::{MathFontChoice, MathLayout};
use outlinemd::markup::{self, find_highlights, Kind};
use unicode_segmentation::UnicodeSegmentation;

use crate::text::editor::PillIcon;
use crate::ui::theme::Theme;

pub const MATH_SCALE: f32 = 1.1;

/// Color of the error fragments [`layout_math`] renders inside malformed formulas.
pub const MATH_ERROR_COLOR: &str = "#dc2626";

/// Lay out `src` for display while returning full repair status and parser diagnostics.
pub fn layout_math_tolerant(src: &str, display: bool) -> Result<mathglyph::TolerantLayout, String> {
    layout_math_tolerant_with_font(src, display, MathFontChoice::Classic)
}

/// Preserve the requested choice even if mathglyph falls back for the whole formula.
pub fn layout_math_tolerant_with_font(src: &str, display: bool, choice: MathFontChoice) -> Result<mathglyph::TolerantLayout, String> {
    mathglyph::layout_tolerant_with_font(src, display, MATH_ERROR_COLOR, choice)
}

pub fn layout_math_with_font(src: &str, display: bool, choice: MathFontChoice) -> Result<Arc<MathLayout>, String> {
    layout_math_tolerant_with_font(src, display, choice).map(|t| t.layout)
}

/// Lay out `src` for display. Malformed LaTeX is rendered in place with its broken fragments
/// colored [`MATH_ERROR_COLOR`] instead of failing, so half-typed or invalid formulas keep their
/// shape; only hard resource limits (e.g. absurd nesting) return `Err`.
pub fn layout_math(src: &str, display: bool) -> Result<Arc<MathLayout>, String> {
    layout_math_tolerant(src, display).map(|t| t.layout)
}
/// Visual character cap for internal `flowie:` link pills in non-editing display mode.
pub const DISPLAY_LINK_MAX_CHARS: usize = 28;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Click {
    Tag(String),
    Link(String),
    /// Opaque internal node link identifier (the segment after `flowie:`).
    Node(String),
    Date(String),
}

pub use crate::text::editor::PillSpan;

/// A piece of displayed content.
pub enum Piece {
    Text {
        text: String,
        runs: Vec<TextRun>,
        /// (display offset, raw offset, len) for mapping clicks back to the raw text.
        map: Vec<(usize, usize, usize)>,
        clicks: Vec<(Range<usize>, Click)>,
        pills: Vec<PillSpan>,
    },
    Math {
        source: SharedString,
        display: bool,
        raw_range: Range<usize>,
        layout: Option<Arc<MathLayout>>,
        /// Requested font, even when the resolved layout uses Classic fallback.
        font_choice: MathFontChoice,
        diagnostics: Arc<[mathglyph::RepairDiagnostic]>,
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
    /// ISO date (`YYYY-MM-DD`, e.g. today): dates strictly before it highlight as overdue.
    pub overdue_before: Option<&'a str>,
}

fn code_font(theme: &Theme) -> Font {
    gpui::font(theme.fonts.mono)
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
    pills: Vec<PillSpan>,
}

impl<'a> Builder<'a> {
    fn push_pill(&mut self, range: Range<usize>, bg: Hsla, icon: Option<(PillIcon, Hsla)>) {
        if range.is_empty() {
            return;
        }
        if icon.is_none() {
            if let Some(prev) = self.pills.iter_mut().rev().find(|p| p.disp_range.end == range.start && p.bg == bg && p.icon.is_none()) {
                prev.disp_range.end = range.end;
                return;
            }
        }
        let mut pill = PillSpan::new(range, bg);
        if let Some((icon, color)) = icon {
            pill = pill.with_icon(icon, color);
        }
        self.pills.push(pill);
    }

    /// Append raw[range] with the given run template, split at search hits.
    fn push(
        &mut self,
        range: Range<usize>,
        template: &TextRun,
        click: Option<Click>,
        pill_bg: Option<Hsla>,
        pill_icon: Option<(PillIcon, Hsla)>,
    ) {
        if range.is_empty() {
            return;
        }
        let disp_start = self.text.len();
        self.text.push_str(&self.raw[range.clone()]);
        let disp_end = self.text.len();
        self.map.push((disp_start, range.start, range.len()));
        if let Some(c) = click {
            self.clicks.push((disp_start..disp_end, c));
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
        let search_hit = self.style.theme.colors.search_hit;
        if let Some(bg) = pill_bg {
            let all_hit = cuts.windows(2).all(|w| self.hits.iter().any(|h| h.start <= w[0] && w[1] <= h.end));
            if all_hit {
                self.push_pill(disp_start..disp_end, search_hit, pill_icon);
            } else {
                self.push_pill(disp_start..disp_end, bg, pill_icon);
                for w in cuts.windows(2) {
                    let (s, e) = (w[0], w[1]);
                    if self.hits.iter().any(|h| h.start <= s && e <= h.end) {
                        let ds = disp_start + (s - range.start);
                        let de = disp_start + (e - range.start);
                        self.push_pill(ds..de, search_hit, None);
                    }
                }
            }
            for w in cuts.windows(2) {
                let mut run = template.clone();
                run.len = w[1] - w[0];
                self.runs.push(run);
            }
        } else {
            for w in cuts.windows(2) {
                let (s, e) = (w[0], w[1]);
                let hit = self.hits.iter().any(|h| h.start <= s && e <= h.end);
                let mut run = template.clone();
                run.len = e - s;
                if hit {
                    run.background_color = Some(search_hit);
                }
                self.runs.push(run);
            }
        }
    }

    /// A formula as its source: quiet delimiters, and a wavy line under what LaTeX can't read.
    fn push_math_source(&mut self, math: &RevealedMath, template: &TextRun, mark_bg: Option<Hsla>) {
        let colors = &self.style.theme.colors;
        let marker = TextRun { color: colors.marker, ..template.clone() };
        let wrong = TextRun {
            color: colors.danger,
            underline: Some(UnderlineStyle { thickness: gpui::px(1.), color: Some(colors.danger), wavy: true }),
            ..template.clone()
        };
        self.push(math.range.start..math.source.start, &marker, None, mark_bg, None);
        let source = &self.raw[math.source.clone()];
        let mut at = 0;
        for bad in math_faults(source, math.display, self.style.theme.math_font) {
            if bad.start >= at {
                self.push(math.source.start + at..math.source.start + bad.start, template, None, mark_bg, None);
                self.push(math.source.start + bad.start..math.source.start + bad.end, &wrong, None, mark_bg, None);
                at = bad.end;
            }
        }
        self.push(math.source.start + at..math.source.end, template, None, mark_bg, None);
        self.push(math.source.end..math.range.end, &marker, None, mark_bg, None);
    }

    fn push_truncated_internal_link(&mut self, full_range: Range<usize>, keep_end: usize, template: &TextRun, id: String, bg: Hsla) {
        let disp_start = self.text.len();
        self.text.push_str(&self.raw[full_range.start..keep_end]);
        let ell_disp_start = self.text.len();
        self.text.push('…');
        let disp_end = self.text.len();
        self.map.push((disp_start, full_range.start, keep_end - full_range.start));
        // Map clicks on `'…'` safely inside the raw link label without overshooting into `](url)`.
        self.map.push((ell_disp_start, keep_end, '…'.len_utf8()));
        self.clicks.push((disp_start..disp_end, Click::Node(id)));

        let mut cuts = vec![full_range.start, keep_end];
        for h in &self.hits {
            for p in [h.start, h.end] {
                if p > full_range.start && p < keep_end {
                    cuts.push(p);
                }
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        let search_hit = self.style.theme.colors.search_hit;
        let tail_has_hit = self.hits.iter().any(|h| h.start < full_range.end && keep_end < h.end);
        let sub_hits: Vec<Range<usize>> = cuts
            .windows(2)
            .filter(|w| self.hits.iter().any(|h| h.start <= w[0] && w[1] <= h.end))
            .map(|w| {
                let ds = disp_start + (w[0] - full_range.start);
                let de = disp_start + (w[1] - full_range.start);
                ds..de
            })
            .collect();
        let all_hit = sub_hits.len() == cuts.windows(2).len() && tail_has_hit;
        if all_hit {
            self.push_pill(disp_start..disp_end, search_hit, None);
        } else {
            self.push_pill(disp_start..disp_end, bg, None);
            for r in sub_hits {
                self.push_pill(r, search_hit, None);
            }
            if tail_has_hit {
                self.push_pill(ell_disp_start..disp_end, search_hit, None);
            }
        }
        for w in cuts.windows(2) {
            let mut run = template.clone();
            run.len = w[1] - w[0];
            self.runs.push(run);
        }
        let mut ell_run = template.clone();
        ell_run.len = '…'.len_utf8();
        self.runs.push(ell_run);
    }

    fn flush_text(&mut self) {
        if !self.text.is_empty() {
            self.pieces.push(Piece::Text {
                text: std::mem::take(&mut self.text),
                runs: std::mem::take(&mut self.runs),
                map: std::mem::take(&mut self.map),
                clicks: std::mem::take(&mut self.clicks),
                pills: std::mem::take(&mut self.pills),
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
        background_color: None,
        underline: None,
        strikethrough: (strike || style.completed).then(|| StrikethroughStyle { thickness: gpui::px(1.), color: Some(style.color) }),
    }
}

/// Which syntax a view shows as typed.
#[derive(Clone, Copy)]
enum FoldMode<'a> {
    ExpandAll,
    FoldAll,
    /// Only what the caret at this place touches ([`markup::Span::is_revealed_by`]).
    Reveal(&'a Range<usize>),
}

impl<'a> FoldMode<'a> {
    fn at(reveal: Option<&'a Range<usize>>) -> Self {
        reveal.map_or(FoldMode::FoldAll, FoldMode::Reveal)
    }

    fn shows(self, span: &markup::Span) -> bool {
        match self {
            FoldMode::ExpandAll => true,
            FoldMode::FoldAll => false,
            FoldMode::Reveal(at) => span.is_revealed_by(at),
        }
    }
}

/// A formula shown as its source, and the result to show beside it.
#[derive(Clone, Debug, PartialEq)]
pub struct RevealedMath {
    /// The formula with its delimiters, in the raw text.
    pub range: Range<usize>,
    /// The LaTeX between them.
    pub source: Range<usize>,
    pub display: bool,
}

/// Which syntax an edit-mode view hides, from one parse.
struct Folding {
    /// Hidden raw ranges, sorted and disjoint (markers and folded math formulas).
    hidden: Vec<Range<usize>>,
    /// Hidden non-atomic syntax marker ranges (sorted, adjacent merged; excludes internal links and math).
    hidden_markers: Vec<Range<usize>>,
    /// Hidden backslash ranges of folded `SpanKind::Escape` spans (`\` in `\$`, `\*`, …).
    escape_opens: Vec<Range<usize>>,
    /// Closing marker ranges of folded external links and inline code,
    /// where a display click/cursor at the right edge should land outside the capsule.
    capsule_closes: Vec<Range<usize>>,
    /// Each internal link's raw range and its label's raw range.
    internal_links: Vec<(Range<usize>, Range<usize>)>,
    /// External links and math formulas currently folded (raw ranges), skipped by word motion.
    folded_links: Vec<Range<usize>>,
    /// Folded math formulas (raw ranges), counted as one column by vertical motion.
    folded_math: Vec<Range<usize>>,
    /// Pre-queried tolerant layouts (and diagnostics) for folded math formulas, keyed by raw start offset.
    math_layouts: Vec<(usize, mathglyph::TolerantLayout)>,
    /// Style markers longer than one character (`**`, `{red}`, `{/}`).
    tokens: Vec<Range<usize>>,
    /// Visible markers the caret passes or lands beside whole: `{red}` is a button, not text.
    fused: Vec<Range<usize>>,
    /// Formulas shown as source.
    revealed_math: Vec<RevealedMath>,
}

impl Folding {
    fn new(raw: &str, spans: &[markup::Span], mode: FoldMode, choice: Option<MathFontChoice>) -> Folding {
        let mut f = Folding {
            hidden: Vec::new(),
            hidden_markers: Vec::new(),
            escape_opens: Vec::new(),
            capsule_closes: Vec::new(),
            internal_links: Vec::new(),
            folded_links: Vec::new(),
            folded_math: Vec::new(),
            math_layouts: Vec::new(),
            tokens: Vec::new(),
            fused: Vec::new(),
            revealed_math: Vec::new(),
        };
        for span in spans {
            if span.kind == markup::SpanKind::Style {
                f.tokens.extend(span.markers().filter(|m| m.len() > 1));
            }
            if let markup::SpanKind::Link { label, internal: true } = &span.kind {
                // Internal links always fold as indivisible capsule atoms.
                f.internal_links.push((span.range.clone(), label.clone()));
                f.hidden.extend(span.markers());
                continue;
            }
            if let markup::SpanKind::Math { source, display } = &span.kind {
                let src = &raw[source.clone()];
                if src.trim().is_empty() {
                    continue;
                }
                if mode.shows(span) {
                    f.tokens.extend(span.markers().filter(|m| m.len() > 1));
                    f.revealed_math.push(RevealedMath { range: span.range.clone(), source: source.clone(), display: *display });
                    continue;
                }
                if let Some(tol) = choice.and_then(|font| layout_math_tolerant_with_font(src, *display, font).ok()) {
                    f.math_layouts.push((span.range.start, tol));
                }
                f.hidden.push(span.range.clone());
                f.folded_links.push(span.range.clone());
                f.folded_math.push(span.range.clone());
                continue;
            }
            // A span with nothing inside (`****`, `{red}{/}`) would vanish: keep it shown.
            if mode.shows(span) || span.is_empty() {
                if span.kind == markup::SpanKind::Style {
                    f.fused.extend(span.markers().filter(|m| raw[m.clone()].starts_with('{')));
                }
                continue;
            }
            f.hidden.extend(span.markers());
            f.hidden_markers.extend(span.markers());
            if span.kind == markup::SpanKind::Escape {
                f.escape_opens.push(span.open.clone());
            }
            if matches!(span.kind, markup::SpanKind::Link { .. } | markup::SpanKind::Code) {
                if let Some(close) = &span.close {
                    f.capsule_closes.push(close.clone());
                }
            }
            if matches!(span.kind, markup::SpanKind::Link { .. }) {
                f.folded_links.push(span.range.clone());
            }
        }
        f.hidden.sort_unstable_by_key(|r| r.start);
        f.hidden_markers.sort_unstable_by_key(|r| r.start);
        let mut merged_markers: Vec<Range<usize>> = Vec::with_capacity(f.hidden_markers.len());
        for m in f.hidden_markers {
            if let Some(last) = merged_markers.last_mut().filter(|l| m.start < l.end) {
                last.end = last.end.max(m.end);
            } else {
                merged_markers.push(m);
            }
        }
        f.hidden_markers = merged_markers;
        f.escape_opens.sort_unstable_by_key(|r| r.start);
        f.capsule_closes.sort_unstable_by_key(|r| r.start);
        f.folded_math.sort_unstable_by_key(|r| r.start);
        f.math_layouts.sort_unstable_by_key(|(s, _)| *s);
        f.tokens.sort_unstable_by_key(|r| r.start);
        f
    }
}

/// The parts of a formula LaTeX can't read, in order. A missing piece is marked on the character
/// before the gap.
fn math_faults(source: &str, display: bool, choice: MathFontChoice) -> Vec<Range<usize>> {
    let Ok(laid) = layout_math_tolerant_with_font(source, display, choice) else { return std::iter::once(0..source.len()).collect() };
    let mut faults: Vec<Range<usize>> = laid
        .diagnostics
        .iter()
        .filter_map(|d| {
            let start = source.floor_char_boundary(d.span.start.min(source.len()));
            let end = source.ceil_char_boundary(d.span.end.clamp(start, source.len()));
            if start < end {
                return Some(start..end);
            }
            source[..start].trim_end().char_indices().next_back().map(|(i, c)| i..i + c.len_utf8())
        })
        .collect();
    faults.sort_unstable_by_key(|r| (r.start, r.end));
    faults
}

/// Whether sorted, disjoint `hidden` covers `run`.
fn hides(hidden: &[Range<usize>], run: &Range<usize>) -> bool {
    let i = hidden.partition_point(|h| h.end <= run.start);
    hidden.get(i).is_some_and(|h| h.start <= run.start && run.end <= h.end)
}

/// A short stroke at the bottom of the caret, while a style waits for the text typed next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaretFoot {
    #[default]
    None,
    /// A style was switched on or off for the text typed next.
    Pending,
}

impl CaretFoot {
    /// Paint the caret at `origin` in a line `line_height` tall, with its foot.
    pub fn paint_caret(self, origin: Point<Pixels>, line_height: Pixels, color: Hsla, window: &mut Window) {
        let (left, width, foot) = (origin.x - px(0.5), px(2.), px(4.));
        let (top, height) = (origin.y + line_height * 0.12, line_height * 0.76);
        window.paint_quad(fill(Bounds::new(point(left, top), size(width, height)), color));
        if self == CaretFoot::Pending {
            let stroke = size(width + foot * 2., px(1.5));
            window.paint_quad(fill(Bounds::new(point(left - foot, top + height - px(1.5)), stroke), color));
        }
    }
}

/// How the editor's raw text maps to what it shows. Inline syntax shows only where the caret
/// is, and internal `flowie:` links act as indivisible atoms.
#[derive(Clone, Debug, Default)]
pub struct EditMap {
    raw_len: usize,
    /// Visible raw ranges as (display offset, raw offset, len).
    segs: Vec<(usize, usize, usize)>,
    /// Hidden non-atomic syntax marker ranges (sorted and merged).
    hidden_markers: Vec<Range<usize>>,
    /// Hidden backslash ranges of folded `SpanKind::Escape` spans.
    escape_opens: Vec<Range<usize>>,
    /// Closing marker ranges of folded external links and inline code.
    capsule_closes: Vec<Range<usize>>,
    /// Each internal link's raw range and its label's display range.
    atoms: Vec<(Range<usize>, Range<usize>)>,
    /// External links and math formulas currently folded (raw ranges), treated as units by word motion.
    folded_links: Vec<Range<usize>>,
    /// Folded math formulas (raw ranges), treated as one column by vertical column mapping.
    folded_math: Vec<Range<usize>>,
    /// Multi-character markers, which the caret passes in one step.
    tokens: Vec<Range<usize>>,
    /// Visible markers a click never lands inside.
    fused: Vec<Range<usize>>,
}

impl EditMap {
    pub fn column(&self, raw: &str, offset: usize) -> usize {
        let offset = raw.floor_char_boundary(offset.min(raw.len()));
        let display = self.to_display(offset);
        let text_cols: usize = self
            .segs
            .iter()
            .map(|&(start, source, length)| {
                let take = display.saturating_sub(start).min(length);
                if take == 0 {
                    0
                } else if take == length {
                    raw[source..source + length].graphemes(true).count()
                } else {
                    raw[source..source + length].grapheme_indices(true).take_while(|&(i, g)| i + g.len() <= take).count()
                }
            })
            .sum();
        let math_cols = self.folded_math.iter().filter(|m| m.end <= offset).count();
        text_cols + math_cols
    }

    pub fn offset_for_column(&self, raw: &str, mut column: usize) -> usize {
        let mut math_ix = 0;
        for &(start, source, length) in &self.segs {
            while let Some(m) = self.folded_math.get(math_ix).filter(|m| m.end <= source) {
                if column == 0 {
                    return m.start;
                }
                column -= 1;
                math_ix += 1;
                if column == 0 && length == 0 {
                    return m.end;
                }
            }
            let segment = &raw[source..source + length];
            let mut count = 0;
            for (offset, _) in segment.grapheme_indices(true) {
                if count == column {
                    let disp = start + offset;
                    if disp == 0 && math_ix == 0 {
                        return 0;
                    }
                    if let Some((link, label)) = self.atoms.iter().find(|(_, d)| d.start <= disp && disp <= d.end) {
                        return if disp - label.start <= label.end - disp { link.start } else { link.end };
                    }
                    return source + offset;
                }
                count += 1;
            }
            column -= count;
        }
        while let Some(m) = self.folded_math.get(math_ix) {
            if column == 0 {
                return m.start;
            }
            column -= 1;
            math_ix += 1;
            if column == 0 && self.folded_math.get(math_ix).is_none() {
                return m.end;
            }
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

    /// Build an `EditMap` for an edited row that shows the syntax touching `reveal`.
    pub fn revealing(raw: &str, code: bool, reveal: Option<&Range<usize>>) -> EditMap {
        Self::with_mode(raw, code, FoldMode::at(reveal))
    }

    fn with_mode(raw: &str, code: bool, mode: FoldMode) -> EditMap {
        if code {
            return EditMap { raw_len: raw.len(), segs: vec![(0, 0, raw.len())], ..EditMap::default() };
        }
        Self::from_folding(raw, Folding::new(raw, &markup::parse_markup(raw).spans, mode, None))
    }

    fn from_folding(raw: &str, folding: Folding) -> EditMap {
        let Folding {
            hidden, hidden_markers, escape_opens, capsule_closes, internal_links, folded_links, folded_math, tokens, fused, ..
        } = folding;
        let mut segs = Vec::new();
        let (mut at, mut disp) = (0, 0);
        for m in hidden {
            if m.start > at {
                segs.push((disp, at, m.start - at));
                disp += m.start - at;
            }
            at = at.max(m.end);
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
        EditMap { raw_len: raw.len(), segs, hidden_markers, escape_opens, capsule_closes, atoms, folded_links, folded_math, tokens, fused }
    }

    /// Where the shown text ends.
    pub fn display_len(&self) -> usize {
        self.segs.last().map_or(0, |&(d, _, len)| d + len)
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

    /// The raw offset for display offset `disp`, never inside an internal link or hidden marker:
    /// a point on an internal link's label goes to whichever end is nearer, and the trailing edge
    /// of a link or code (`[label](url)`, `` `code` ``) lands outside its closing marker.
    pub fn to_raw(&self, disp: usize) -> usize {
        if disp == 0 {
            return 0;
        }
        if disp >= self.display_len() {
            return self.raw_len;
        }
        if let Some((link, label)) = self.atoms.iter().find(|(_, d)| d.start <= disp && disp <= d.end) {
            return if disp - label.start <= label.end - disp { link.start } else { link.end };
        }
        let mut raw = self.segs.iter().find(|&&(d, _, len)| d <= disp && disp <= d + len).map_or(self.raw_len, |&(d, r, _)| r + (disp - d));
        while let Some(close) = self.capsule_closes.iter().find(|c| c.start == raw) {
            raw = close.end;
        }
        raw
    }

    /// The link whose label shows at display offset `disp` (strictly inside it).
    pub fn atom_at_display(&self, disp: usize) -> Option<Range<usize>> {
        self.atoms.iter().find(|(_, d)| d.start < disp && disp < d.end).map(|(l, _)| l.clone())
    }

    /// Whether any internal link's visible label touches `disp` (inclusive of both edges).
    pub fn has_atom_at_display(&self, disp: usize) -> bool {
        self.atoms.iter().any(|(_, d)| d.start <= disp && disp <= d.end)
    }

    /// Internal link whose visible label opens inside `disp_range`, so the segment starting that
    /// label claims the hidden `[` prefix (`link.start`) without spilling into preceding tokens.
    pub fn atom_opening_in_display(&self, disp_range: &Range<usize>) -> Option<Range<usize>> {
        self.atoms.iter().find(|(_, d)| !d.is_empty() && disp_range.contains(&d.start)).map(|(l, _)| l.clone())
    }

    /// Internal link whose visible label closes inside `disp_range`, so the segment ending that
    /// label claims the hidden `](flowie:…)` suffix (`link.end`) without spilling into trailing tokens.
    pub fn atom_closing_in_display(&self, disp_range: &Range<usize>) -> Option<Range<usize>> {
        self.atoms.iter().find(|(_, d)| !d.is_empty() && disp_range.start < d.end && d.end <= disp_range.end).map(|(l, _)| l.clone())
    }

    /// Raw byte index for a display glyph offset `disp` (returns an offset *inside* a visible
    /// internal link label rather than snapping to its ends), for capsule hit-testing.
    pub fn raw_inside_at_display(&self, disp: usize) -> Option<usize> {
        self.segs.iter().find(|&&(d, _, len)| d <= disp && disp < d + len).map(|&(d, r, _)| r + (disp - d))
    }

    /// Internal link or folded math atom ending exactly at `raw_end` (used by two-stage Backspace).
    pub fn atom_ending_at(&self, raw_end: usize) -> Option<Range<usize>> {
        self.atoms.iter().map(|(l, _)| l).chain(&self.folded_math).find(|l| l.end == raw_end).cloned()
    }

    /// Internal link or folded math atom starting exactly at `raw_start` (used by two-stage Delete).
    pub fn atom_starting_at(&self, raw_start: usize) -> Option<Range<usize>> {
        self.atoms.iter().map(|(l, _)| l).chain(&self.folded_math).find(|l| l.start == raw_start).cloned()
    }

    /// Move a raw offset out of any internal link, folded math formula, or hidden syntax marker:
    /// to its start (`forward` false) or end.
    pub fn snap(&self, raw: usize, forward: bool) -> usize {
        let raw = match self.atoms.iter().find(|(l, _)| l.start < raw && raw < l.end) {
            Some((l, _)) if forward => l.end,
            Some((l, _)) => l.start,
            None => raw,
        };
        let raw = match self.folded_math.iter().find(|m| m.start < raw && raw < m.end) {
            Some(m) if forward => m.end,
            Some(m) => m.start,
            None => raw,
        };
        let raw = match self.hidden_markers.iter().chain(&self.fused).find(|m| m.start < raw && raw < m.end) {
            Some(m) if forward => m.end,
            Some(m) => m.start,
            None => raw,
        };
        if let Some(esc) = self.escape_opens.iter().find(|e| e.end == raw) {
            return esc.start;
        }
        raw
    }

    /// Move a raw offset out of an internal link, folded math formula, or hidden syntax marker to
    /// its nearer side: a point in the `[` or label start goes before it, one in the label end or
    /// `](…)` after.
    pub fn snap_nearest(&self, raw: usize) -> usize {
        let raw = match self.atoms.iter().find(|(l, _)| l.start < raw && raw < l.end) {
            Some((l, label)) => {
                let (lo, hi) = (l.start + 1, l.start + 1 + label.len());
                if raw >= hi || (raw > lo && hi - raw < raw - lo) {
                    l.end
                } else {
                    l.start
                }
            }
            None => raw,
        };
        let raw = match self.folded_math.iter().find(|m| m.start < raw && raw < m.end) {
            Some(m) => {
                if raw - m.start <= m.end - raw {
                    m.start
                } else {
                    m.end
                }
            }
            None => raw,
        };
        let raw = match self.hidden_markers.iter().chain(&self.fused).find(|m| m.start < raw && raw < m.end) {
            Some(m) => {
                if raw - m.start <= m.end - raw {
                    m.start
                } else {
                    m.end
                }
            }
            None => raw,
        };
        if let Some(esc) = self.escape_opens.iter().find(|e| e.end == raw) {
            return esc.start;
        }
        raw
    }

    /// Step left over any adjacent hidden non-atomic syntax markers ending at (or containing) `raw`.
    pub fn skip_hidden_left(&self, mut raw: usize) -> usize {
        while let Some(m) = self.hidden_markers.iter().find(|m| m.start < raw && raw <= m.end) {
            raw = m.start;
        }
        raw
    }

    /// Step right over any adjacent hidden non-atomic syntax markers starting at (or containing) `raw`.
    pub fn skip_hidden_right(&self, mut raw: usize) -> usize {
        while let Some(m) = self.hidden_markers.iter().find(|m| m.start <= raw && raw < m.end) {
            raw = m.end;
        }
        raw
    }

    /// The raw offset a moved caret takes among those that share its place on screen, whichever
    /// way it came: typing continues the style of the character to its left, except that code and
    /// links never grow at their edges.
    pub fn settle(&self, raw: usize) -> usize {
        let left = self.skip_hidden_left(raw.min(self.raw_len));
        let right = self.skip_hidden_right(left);
        self.capsule_closes.iter().filter(|c| left <= c.start && c.end <= right).map(|c| c.end).max().unwrap_or(left)
    }

    /// Whether `raw` sits at the visual start of the line (no visible glyphs or folded math before it).
    pub fn is_at_visual_start(&self, raw: usize) -> bool {
        let raw = raw.min(self.raw_len);
        self.to_display(raw) == 0 && !self.folded_math.iter().any(|m| m.start < raw)
    }

    /// Whether `raw` sits at the visual end of the line (no visible glyphs or folded math after it).
    pub fn is_at_visual_end(&self, raw: usize) -> bool {
        let raw = raw.min(self.raw_len);
        self.to_display(raw) >= self.display_len() && !self.folded_math.iter().any(|m| m.end > raw)
    }

    fn visual_key(&self, raw: usize) -> (usize, usize) {
        let raw = raw.min(self.raw_len);
        let disp = self.to_display(raw);
        let math_ended = self.folded_math.iter().filter(|m| m.end <= raw).count();
        (disp, math_ended)
    }

    /// Previous distinct visual cursor boundary before `offset`, stepping across hidden markers in
    /// one keypress without getting stuck inside hidden syntax.
    pub fn prev_cursor(&self, raw: &str, offset: usize) -> usize {
        let mut pos = raw.floor_char_boundary(offset.min(raw.len()));
        if self.hidden_markers.is_empty() && self.atoms.is_empty() && self.folded_math.is_empty() && self.tokens.is_empty() {
            return raw[..pos].graphemes(true).next_back().map_or(0, |g| pos - g.len());
        }
        if self.is_at_visual_start(pos) {
            return 0;
        }
        let start_key = self.visual_key(pos);
        while pos > 0 {
            if let Some(m) = self.folded_math.iter().find(|m| m.start < pos && pos <= m.end) {
                pos = m.start;
            } else if let Some((l, _)) = self.atoms.iter().find(|(l, _)| l.start < pos && pos <= l.end) {
                pos = l.start;
            } else if let Some(h) = self.hidden_markers.iter().find(|h| h.start < pos && pos <= h.end) {
                pos = h.start;
            } else if let Some(t) = self.tokens.iter().find(|t| t.start < pos && pos <= t.end) {
                pos = t.start;
            } else if let Some(g) = raw[..pos].graphemes(true).next_back() {
                pos -= g.len();
            } else {
                pos = 0;
            }
            if self.visual_key(pos) < start_key {
                break;
            }
        }
        while let Some(esc) = self.escape_opens.iter().find(|e| e.end == pos) {
            pos = esc.start;
        }
        let skipped = self.skip_hidden_left(pos);
        if self.folded_math.iter().any(|m| m.end == skipped) {
            return skipped;
        }
        if self.is_at_visual_start(pos) {
            return 0;
        }
        pos
    }

    /// Next distinct visual cursor boundary after `offset`, stepping across hidden markers in
    /// one keypress without getting stuck inside hidden syntax.
    pub fn next_cursor(&self, raw: &str, offset: usize) -> usize {
        let mut pos = raw.floor_char_boundary(offset.min(raw.len()));
        if self.hidden_markers.is_empty() && self.atoms.is_empty() && self.folded_math.is_empty() && self.tokens.is_empty() {
            return raw[pos..].graphemes(true).next().map_or(raw.len(), |g| pos + g.len());
        }
        if self.is_at_visual_end(pos) {
            return raw.len();
        }
        let start_key = self.visual_key(pos);
        while pos < raw.len() {
            if let Some(m) = self.folded_math.iter().find(|m| m.start <= pos && pos < m.end) {
                pos = m.end;
            } else if let Some((l, _)) = self.atoms.iter().find(|(l, _)| l.start <= pos && pos < l.end) {
                pos = l.end;
            } else if let Some(h) = self.hidden_markers.iter().find(|h| h.start <= pos && pos < h.end) {
                pos = h.end;
            } else if let Some(t) = self.tokens.iter().find(|t| t.start <= pos && pos < t.end) {
                pos = t.end;
            } else if let Some(g) = raw[pos..].graphemes(true).next() {
                pos += g.len();
            } else {
                pos = raw.len();
            }
            if self.visual_key(pos) > start_key {
                break;
            }
        }
        while let Some(close) = self.capsule_closes.iter().find(|c| c.start == pos) {
            pos = close.end;
        }
        let skipped = self.skip_hidden_right(pos);
        if self.folded_math.iter().any(|m| m.start == skipped) {
            return skipped;
        }
        if self.is_at_visual_end(pos) {
            return raw.len();
        }
        pos
    }

    /// Move a raw offset out of any internal link, currently-folded external link
    /// or multi-character marker (`{red}`, `**`), used by word navigation/deletion
    /// so it doesn't land inside hidden URLs or tear markup apart.
    pub fn snap_word(&self, raw: usize, forward: bool) -> usize {
        let raw = self.snap(raw, forward);
        let within = |l: &&Range<usize>| l.start < raw && raw < l.end;
        match self.folded_links.iter().find(within).or_else(|| self.tokens.iter().find(within)) {
            Some(l) if forward => l.end,
            Some(l) => l.start,
            None => raw,
        }
    }

    pub fn tokens(&self) -> &[Range<usize>] {
        &self.tokens
    }
}

/// Build the pieces for `raw`. In `edit` mode the result is a single text
/// piece covering every byte of `raw` except hidden syntax of internal links.
pub fn build(raw: &str, edit: bool, style: &Style) -> Vec<Piece> {
    if !edit {
        return build_display(raw, style).0;
    }
    build_with(raw, true, FoldMode::ExpandAll, style)
}

/// Build the display-mode pieces and folded `EditMap` for `raw` from one parse.
pub fn build_display(raw: &str, style: &Style) -> (Vec<Piece>, EditMap) {
    if style.code {
        return (build_runs(raw, false, true, None, Vec::new(), &[], &[], &[], style), EditMap::new(raw, true));
    }
    let parsed = markup::parse_markup(raw);
    let folding = Folding::new(raw, &parsed.spans, FoldMode::FoldAll, Some(style.theme.math_font));
    let pieces = build_runs(raw, false, true, None, parsed.runs, &folding.hidden, &folding.math_layouts, &[], style);
    let map = EditMap::from_folding(raw, folding);
    (pieces, map)
}

/// The editor's view of a bullet being edited, built from one parse.
pub struct EditView {
    pub pieces: Vec<Piece>,
    /// How visible text maps to the raw text; the same as `EditMap::revealing`.
    pub map: EditMap,
    /// Formulas shown as source, whose results the editor shows beside them.
    pub math: Vec<RevealedMath>,
}

/// Build the edit-mode view of `raw`: rich text, with the syntax touching `reveal` shown as
/// typed. `sel` marks the links a selection covers.
pub fn build_edit(raw: &str, sel: &Range<usize>, reveal: Option<&Range<usize>>, style: &Style) -> EditView {
    let parsed = if style.code { markup::Markup::default() } else { markup::parse_markup(raw) };
    let folding = Folding::new(raw, &parsed.spans, FoldMode::at(reveal), Some(style.theme.math_font));
    let math = folding.revealed_math.clone();
    let pieces = build_runs(raw, true, false, Some(sel), parsed.runs, &folding.hidden, &folding.math_layouts, &math, style);
    let map = if style.code { EditMap::new(raw, true) } else { EditMap::from_folding(raw, folding) };
    let shown_text_len: usize = pieces
        .iter()
        .map(|p| match p {
            Piece::Text { text, .. } => text.len(),
            Piece::Math { .. } => 0,
        })
        .sum();
    debug_assert_eq!(shown_text_len, map.display_len(), "edit text and its map disagree for {raw:?}");
    EditView { pieces, map, math }
}

fn build_with(raw: &str, edit: bool, mode: FoldMode, style: &Style) -> Vec<Piece> {
    let parsed = if style.code { markup::Markup::default() } else { markup::parse_markup(raw) };
    // Display mode folds like an editor with no caret, so a click maps through `EditMap::folded`.
    let folding = Folding::new(raw, &parsed.spans, if edit { mode } else { FoldMode::FoldAll }, Some(style.theme.math_font));
    build_runs(raw, edit, !edit, None, parsed.runs, &folding.hidden, &folding.math_layouts, &[], style)
}

#[allow(clippy::too_many_arguments)]
fn build_runs(
    raw: &str,
    edit: bool,
    trunc_display_links: bool,
    active_sel: Option<&Range<usize>>,
    runs: Vec<markup::Run>,
    hidden: &[Range<usize>],
    math_layouts: &[(usize, mathglyph::TolerantLayout)],
    revealed_math: &[RevealedMath],
    style: &Style,
) -> Vec<Piece> {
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
        pills: Vec::new(),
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
        b.push(0..raw.len(), &t, None, None, None);
        b.flush_text();
        if b.pieces.is_empty() && edit {
            b.pieces.push(Piece::Text { text: String::new(), runs: Vec::new(), map: Vec::new(), clicks: Vec::new(), pills: Vec::new() });
        }
        return b.pieces;
    }
    for run in runs {
        let mut t = template(style, &run);
        let mark_bg = run.highlight.then_some(theme.colors.mark);
        match &run.kind {
            Kind::Text => b.push(run.range, &t, None, mark_bg, None),
            Kind::Marker => {
                if !hides(hidden, &run.range) {
                    if edit {
                        t.color = theme.colors.marker;
                    }
                    b.push(run.range, &t, None, None, None);
                }
            }
            Kind::Code => {
                t.font = code_font(style.theme);
                t.background_color = None;
                b.push(run.range, &t, None, Some(theme.colors.code_bg), None);
            }
            Kind::Math { source, display } => {
                if hides(hidden, &run.range) {
                    b.flush_text();
                    let tol = math_layouts.binary_search_by_key(&run.range.start, |(s, _)| *s).ok().map(|ix| &math_layouts[ix].1);
                    b.pieces.push(Piece::Math {
                        source: raw[source.clone()].to_string().into(),
                        display: *display,
                        raw_range: run.range,
                        layout: tol.map(|t| t.layout.clone()),
                        font_choice: theme.math_font,
                        diagnostics: tol.map_or_else(|| Arc::from([]), |t| t.diagnostics.clone()),
                    });
                } else {
                    if edit {
                        t.font = code_font(style.theme);
                    }
                    match revealed_math.iter().find(|m| m.range == run.range) {
                        Some(math) => b.push_math_source(math, &t, mark_bg),
                        None => b.push(run.range.clone(), &t, None, mark_bg, None),
                    }
                }
            }
            Kind::Link { url } => {
                t.color = theme.colors.link;
                let internal = markup::internal_link_id(url);
                // Internal references carry a wash. Only outward links
                // need the separate typographic cue of a hairline.
                t.underline = internal.is_none().then(|| UnderlineStyle {
                    thickness: gpui::px(1.),
                    color: Some(theme.colors.link.opacity(0.65)),
                    wavy: false,
                });
                let pill_bg = internal
                    .map(|_| {
                        t.background_color = None;
                        let link_end = run.range.end + 2 + url.len() + 1;
                        let selected = active_sel.is_some_and(|s| !s.is_empty() && s.start < run.range.start && s.end >= link_end);
                        if selected {
                            theme.colors.link.opacity(0.22)
                        } else {
                            theme.colors.link_bg
                        }
                    })
                    .or(mark_bg);
                if let (true, Some(id), Some(bg)) = (trunc_display_links, internal, pill_bg) {
                    if let Some((keep_offset, _)) = raw[run.range.clone()].char_indices().nth(DISPLAY_LINK_MAX_CHARS) {
                        let keep_end = run.range.start + keep_offset;
                        b.push_truncated_internal_link(run.range, keep_end, &t, id.to_string(), bg);
                        continue;
                    }
                }
                let click = match internal {
                    Some(id) => Click::Node(id.to_string()),
                    None => Click::Link(url.clone()),
                };
                b.push(run.range, &t, Some(click), pill_bg, None);
            }
            Kind::Date => {
                let d = &raw[run.range.clone()];
                let overdue = !style.completed && style.overdue_before.is_some_and(|today| d < today);
                t.color = if overdue { theme.colors.danger } else { theme.colors.date };
                t.background_color = None;
                let bg = if overdue { theme.colors.date_overdue_bg } else { theme.colors.date_bg };
                let icon = if overdue { PillIcon::Clock } else { PillIcon::Calendar };
                b.push(run.range.clone(), &t, Some(Click::Date(d.to_string())), Some(bg), Some((icon, t.color)));
            }
            Kind::Mention => {
                t.color = theme.colors.mention;
                t.background_color = None;
                let mention = raw[run.range.clone()].to_string();
                b.push(run.range, &t, Some(Click::Tag(mention)), Some(theme.colors.mention_bg), None);
            }
            Kind::Tag => {
                // Tags sit on a tinted surface. Lift only the default
                // secondary ink, leaving a theme's own tag colour intact.
                t.color = theme.colors.tag;
                if t.color == theme.colors.muted {
                    t.color.a += (theme.colors.text.a - t.color.a).max(0.) * 0.25;
                }
                t.background_color = None;
                let tag = raw[run.range.clone()].to_string();
                b.push(run.range, &t, Some(Click::Tag(tag)), Some(theme.colors.tag_bg), None);
            }
        }
    }
    b.flush_text();
    if edit && b.pieces.is_empty() {
        b.pieces.push(Piece::Text { text: String::new(), runs: Vec::new(), map: Vec::new(), clicks: Vec::new(), pills: Vec::new() });
    }
    b.pieces
}

/// Hit a visible glyph, not the insertion point before it. Adjacent
/// labels share a display boundary but have hidden syntax between them:
/// the first byte of the second label belongs to the second raw run.
/// The right edge of a piece has no glyph and must not activate a link.
pub fn glyph_to_raw(map: &[(usize, usize, usize)], disp: usize) -> Option<usize> {
    let count = map.partition_point(|&(start, _, _)| start <= disp);
    let &(start, raw, len) = map[..count].last()?;
    let offset = disp - start;
    (offset < len).then(|| raw + offset)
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

/// Max byte length for keeping a multi-word or CJK `PillSpan` in a single unbroken token
/// when interleaving text beside inline math; longer pills still split to allow soft wrapping.
const ATOMIC_PILL_MAX_BYTES: usize = 64;

/// A break suppressed for Chinese punctuation is still a caret boundary.
/// A multi-glyph prefix may consist of nested opening marks.
pub(super) fn chinese_punctuation_seam(text: &str, at: usize) -> bool {
    let Some((left, right)) = text.split_at_checked(at) else { return false };
    let (Some(a), Some(b)) = (left.chars().next_back(), right.chars().next()) else {
        return false;
    };
    let han = |c| matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}');
    if han(a) && han(b) {
        return false;
    }
    let opens = |c: char| "（《〈【「『〔［｛“‘".contains(c);
    let closes = |c: char| "。，、？！；：）》〉】」』〕］｝”’".contains(c);
    (closes(b) && (han(a) || closes(a))) || (opens(a) && (han(b) || opens(b)) && left.chars().all(opens))
}

/// The flex renderer and segmented editor must agree on soft breaks. Only
/// join short Chinese punctuation groups *inside* a text slice: never absorb
/// pill padding, a formula, a Latin word or an explicit line break.
fn wrap_tokens(text: &str) -> Vec<Range<usize>> {
    let mut ranges = tokens(text);
    ranges.dedup_by(|right, left| {
        // Keep an escape hatch for repeated punctuation in very narrow rows.
        if left.len() + right.len() > 16 || text[right.clone()].chars().nth(1).is_some() {
            return false;
        }
        let keep = chinese_punctuation_seam(&text[left.start..right.end], left.len());
        if keep {
            left.end = right.end;
        }
        keep
    });
    ranges
}

/// Tokenize `text` like `tokens`, keeping `PillSpan` ranges up to 64 bytes unbroken so spaces or
/// CJK characters inside links, tags, mentions, or inline code never split into overlapping quads,
/// while always isolating outer pill boundaries so padding never merges with neighboring text.
pub fn tokens_preserving_pills(text: &str, pills: &[PillSpan]) -> Vec<Range<usize>> {
    if pills.is_empty() {
        return wrap_tokens(text);
    }
    let mut atomic: Vec<Range<usize>> = Vec::new();
    let mut cuts: Vec<usize> = Vec::new();
    for p in pills {
        let s = p.disp_range.start.min(text.len());
        let e = p.disp_range.end.min(text.len());
        if s >= e || !text.is_char_boundary(s) || !text.is_char_boundary(e) {
            continue;
        }
        if e - s <= ATOMIC_PILL_MAX_BYTES {
            atomic.push(s..e);
        } else {
            if p.cap_left {
                cuts.push(s);
            }
            if p.cap_right {
                cuts.push(e);
            }
        }
    }
    atomic.sort_unstable_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(atomic.len());
    for r in atomic {
        let mut push_range = Some(r);
        if let Some(last) = merged.last_mut() {
            let cur = push_range.take().unwrap();
            if cur.start < last.end {
                let end = last.end.max(cur.end);
                if end - last.start <= ATOMIC_PILL_MAX_BYTES {
                    last.end = end;
                } else if last.end < cur.end {
                    push_range = Some(last.end..cur.end);
                }
            } else {
                push_range = Some(cur);
            }
        }
        if let Some(span) = push_range {
            merged.push(span);
        }
    }
    cuts.sort_unstable();
    cuts.dedup();
    let push_tokenized = |out: &mut Vec<Range<usize>>, from: usize, to: usize| {
        if from >= to {
            return;
        }
        let mut cur = from;
        for &cut in &cuts {
            if cut > cur && cut < to {
                for r in wrap_tokens(&text[cur..cut]) {
                    out.push((cur + r.start)..(cur + r.end));
                }
                cur = cut;
            }
        }
        for r in wrap_tokens(&text[cur..to]) {
            out.push((cur + r.start)..(cur + r.end));
        }
    };
    let mut out = Vec::new();
    let mut pos = 0usize;
    for span in merged {
        push_tokenized(&mut out, pos, span.start);
        out.push(span.clone());
        pos = span.end;
    }
    push_tokenized(&mut out, pos, text.len());
    out
}

/// Slice pill spans to a sub-range of their display text, rebasing offsets to `0` and
/// clearing inner caps when a multi-token pill is split across tokens.
pub fn slice_pills(pills: &[PillSpan], range: Range<usize>) -> Vec<PillSpan> {
    pills
        .iter()
        .filter_map(|p| {
            let a = p.disp_range.start.max(range.start);
            let b = p.disp_range.end.min(range.end);
            (a < b).then(|| {
                let cap_left = p.cap_left && a == p.disp_range.start;
                PillSpan {
                    disp_range: (a - range.start)..(b - range.start),
                    bg: p.bg,
                    cap_left,
                    cap_right: p.cap_right && b == p.disp_range.end,
                    icon: if cap_left { p.icon } else { None },
                }
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "c239e043175d4aa28788a118eaf4eb92";

    #[test]
    fn layout_math_renders_malformed_formulas_in_place() {
        for src in [r"\frac{a}{", r"x + \fr", r"\left( x", "x^"] {
            let laid = layout_math(src, false).unwrap_or_else(|e| panic!("`{src}`: {e}"));
            assert!(laid.width > 0.0, "`{src}`");
        }
        // A committed formula already in the primary cache is handed out as is.
        let committed = mathglyph::layout(r"\frac{a}{b}", false).unwrap();
        assert!(std::sync::Arc::ptr_eq(&committed, &layout_math(r"\frac{a}{b}", false).unwrap()));
    }

    #[test]
    fn requested_math_font_is_consistent_for_folded_display_and_edit() {
        let raw = r"prefix $\frac{x}{y}$ then $x+\text{中文}$";
        let measure = |choice| {
            let theme = Theme { math_font: choice, ..Theme::light() };
            let style = Style {
                theme: &theme,
                font: gpui::font(theme.fonts.content),
                color: theme.colors.text,
                completed: false,
                highlights: &[],
                code: false,
                overdue_before: None,
            };
            let (display, map) = build_display(raw, &style);
            let edit = build_edit(raw, &(0..0), None, &style);
            let layouts = |pieces: Vec<Piece>| {
                pieces
                    .into_iter()
                    .filter_map(|piece| match piece {
                        Piece::Math { layout: Some(layout), font_choice, .. } => {
                            assert_eq!(font_choice, choice);
                            Some(layout)
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            let rested = layouts(display);
            let edited = layouts(edit.pieces);
            assert_eq!(rested.len(), 2);
            for (a, b) in rested.iter().zip(&edited) {
                assert!(Arc::ptr_eq(a, b), "rest and edit must share the same math boxes");
            }
            assert_eq!(map.folded_math, edit.map.folded_math);
            (rested, map)
        };
        let (classic, old_map) = measure(MathFontChoice::Classic);
        let (stix, new_map) = measure(MathFontChoice::Stix);
        assert_eq!(classic[0].font_choice(), MathFontChoice::Classic);
        assert_eq!(stix[0].font_choice(), MathFontChoice::Stix);
        assert_ne!(classic[0].width, stix[0].width);
        assert_eq!(stix[1].font_choice(), MathFontChoice::Classic, "unsupported content must fall back as one formula");
        // Requested font identities may cache separate Arcs, but whole-formula fallback
        // must preserve the Classic scene geometry.
        assert_eq!((classic[1].width, classic[1].height, classic[1].depth), (stix[1].width, stix[1].height, stix[1].depth));
        assert_eq!(old_map.folded_math, new_map.folded_math);
        assert_eq!(old_map.segs, new_map.segs, "font selection must not affect source offsets");
        let (classic_again, _) = measure(MathFontChoice::Classic);
        assert!(Arc::ptr_eq(&classic[0], &classic_again[0]));
    }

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

    fn edit_shown(raw: &str, reveal: Option<Range<usize>>) -> String {
        let theme = Theme::light();
        let style = Style {
            theme: &theme,
            font: gpui::font(theme.fonts.content),
            color: theme.colors.text,
            completed: false,
            highlights: &[],
            code: false,
            overdue_before: None,
        };
        let view = build_edit(raw, &(0..0), reveal.as_ref(), &style);
        let text: String = view
            .pieces
            .into_iter()
            .map(|p| match p {
                Piece::Text { text, runs, .. } => {
                    assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), text.len());
                    text
                }
                Piece::Math { source, display, .. } => {
                    if display {
                        format!("[math:$${source}$$]")
                    } else {
                        format!("[math:${source}$]")
                    }
                }
            })
            .collect();
        assert_eq!(view.map.display_len(), EditMap::revealing(raw, false, reveal.as_ref()).display_len());
        text
    }

    #[test]
    fn only_the_syntax_touching_the_caret_shows() {
        let raw =
            format!("see **bold** *it* _un_ ~~del~~ `cd` ==hi== {{red}}co{{/}} \\* $x$ [web](https://example.com) [in](flowie:{ID}) end");
        let folded = "see bold it un del cd hi co * [math:$x$] web in end";
        assert_eq!(edit_shown(&raw, None), folded);
        assert_eq!(edit_shown(&raw, Some(0..0)), folded);
        for (typed, shown) in [
            ("**bold**", "bold"),
            ("*it*", "it"),
            ("_un_", "un"),
            ("~~del~~", "del"),
            ("`cd`", "cd"),
            ("==hi==", "hi"),
            ("{red}co{/}", "co"),
            ("\\*", " * "),
            ("$x$", "[math:$x$]"),
        ] {
            let start = raw.find(typed).unwrap();
            let expected = if typed == "\\*" { folded.replace(shown, " \\* ") } else { folded.replacen(shown, typed, 1) };
            for at in start..=start + typed.len() {
                assert_eq!(edit_shown(&raw, Some(at..at)), expected, "caret at {at} in {typed}");
            }
            assert_ne!(edit_shown(&raw, Some(start - 1..start - 1)), expected, "before {typed}");
        }
        // A link's address stays out of the line.
        for at in raw.find("[web]").unwrap()..raw.len() {
            assert_eq!(edit_shown(&raw, Some(at..at)), folded, "caret at {at}");
        }
        // Composed text shows everything it touches.
        let (bold, un) = (raw.find("bold").unwrap(), raw.find("un_").unwrap());
        assert_eq!(edit_shown(&raw, Some(bold..un)), folded.replace("bold it un", "**bold** *it* _un_"));
    }

    #[test]
    fn nested_syntax_shows_with_the_syntax_around_it() {
        let raw = "**bold *it* end** x";
        assert_eq!(edit_shown(raw, Some(3..3)), "**bold it end** x");
        assert_eq!(edit_shown(raw, Some(9..9)), "**bold *it* end** x");
        assert_eq!(edit_shown(raw, Some(raw.len()..raw.len())), "bold it end x");
    }

    #[test]
    fn a_shown_marker_is_one_step_and_a_color_is_one_button() {
        let raw = "a **b** {red}c{/}";
        let steps = |raw: &str, at: usize| {
            let map = EditMap::revealing(raw, false, Some(&(at..at)));
            (map.prev_cursor(raw, at), map.next_cursor(raw, at))
        };
        assert_eq!(steps(raw, 2), (1, 4), "over **");
        assert_eq!(steps(raw, 4), (2, 5));
        assert_eq!(steps(raw, 7), (5, 8));
        assert_eq!(steps(raw, 8), (7, 13), "over {{red}}");
        assert_eq!(steps(raw, 14), (13, 17), "over {{/}}");
        let map = EditMap::revealing(raw, false, Some(&(13..13)));
        assert_eq!((map.snap_nearest(9), map.snap_nearest(12)), (8, 13));
        // A click may land between two stars it can see.
        let map = EditMap::revealing(raw, false, Some(&(4..4)));
        assert_eq!(map.snap_nearest(3), 3);
    }

    #[test]
    fn a_formula_in_sight_marks_only_what_latex_cannot_read() {
        let theme = Theme::light();
        let style = Style {
            theme: &theme,
            font: gpui::font(theme.fonts.content),
            color: theme.colors.text,
            completed: false,
            highlights: &[],
            code: false,
            overdue_before: None,
        };
        let wrong = |raw: &str| -> String {
            let view = build_edit(raw, &(0..0), Some(&(1..1)), &style);
            assert_eq!(view.math.len(), 1, "{raw}");
            let Some(Piece::Text { text, runs, .. }) = view.pieces.first() else { panic!("expected text") };
            assert_eq!(text, raw);
            let mut at = 0;
            let mut found = String::new();
            for run in runs {
                if run.underline.is_some_and(|u| u.wavy) {
                    found.push_str(&text[at..at + run.len]);
                }
                at += run.len;
            }
            found
        };
        assert_eq!(wrong("$x^2$"), "");
        assert_eq!(wrong(r"$x + \fooo y$"), r"\fooo");
        assert!(!wrong(r"$\frac{a}{b$").is_empty());
    }

    #[test]
    fn folded_map_handles_edges_columns_capsule_affinity_cursor_steps_and_word_snapping() {
        let raw = "**ab** [web](https://example.com/path) ==hi== `cd` ef";
        let map = EditMap::folded(raw, false);
        // Display: "ab web hi cd ef"
        let display = "ab web hi cd ef";
        assert_eq!(map.display_len(), display.len());
        assert_eq!(map.to_raw(0), 0);
        assert_eq!(map.to_raw(display.len()), raw.len());
        assert_eq!(map.offset_for_column(raw, 0), 0);
        assert_eq!(map.offset_for_column(raw, 1), 3); // **a|b**
        assert_eq!(map.offset_for_column(raw, 2), 6); // **ab**| [web](...)

        // The trailing display edge of links and code maps outside closing syntax, a highlight's inside.
        let link_end = raw.find(" ==hi==").unwrap();
        let hi_end = raw.find(" `cd`").unwrap();
        let code_end = raw.find(" ef").unwrap();
        assert_eq!(map.to_raw("ab web".len()), link_end);
        assert_eq!(map.to_raw("ab web hi".len()), hi_end - "==".len());
        assert_eq!(map.to_raw("ab web hi cd".len()), code_end);

        // Snap and word motion always eject offsets out of hidden URLs and delimiters.
        let link_start = raw.find("[web]").unwrap();
        let inside_url = raw.find("example").unwrap();
        assert_eq!(map.snap(inside_url, false), link_start + "[web".len());
        assert_eq!(map.snap(inside_url, true), link_end);
        assert_eq!(map.snap_word(inside_url, false), link_start);
        assert_eq!(map.snap_word(inside_url, true), link_end);

        // Visual start/end and single-keypress cursor stepping never stall inside hidden markers.
        assert!(map.is_at_visual_start(0));
        assert!(map.is_at_visual_start(2));
        assert!(!map.is_at_visual_start(3));
        let mut cur = 0;
        let mut forward_steps = 0;
        while cur < raw.len() {
            let next = map.next_cursor(raw, cur);
            assert!(next > cur, "next_cursor stalled at {cur}");
            assert!(map.to_display(next) > map.to_display(cur), "next_cursor made zero visual progress {cur} -> {next}");
            cur = next;
            forward_steps += 1;
        }
        assert_eq!(forward_steps, display.chars().count());

        let mut back_steps = 0;
        while cur > 0 {
            let prev = map.prev_cursor(raw, cur);
            assert!(prev < cur, "prev_cursor stalled at {cur}");
            assert!(map.to_display(prev) < map.to_display(cur), "prev_cursor made zero visual progress {cur} -> {prev}");
            cur = prev;
            back_steps += 1;
        }
        assert_eq!(back_steps, display.chars().count());
    }

    #[test]
    fn a_settled_caret_depends_only_on_its_place() {
        for (raw, inside, settled) in [
            ("a **b** c", 7, 5),
            ("==b==", 5, 3),
            ("{red}b{/}c", 9, 6),
            ("`b` c", 2, 3),
            ("[b](https://x.org) c", 2, 18),
            // Code ends inside the bold around it.
            ("**`b`** c", 7, 5),
        ] {
            let map = EditMap::folded(raw, false);
            for from in [inside, settled, map.settle(settled)] {
                assert_eq!(map.settle(from), settled, "{raw:?} from {from}");
            }
        }
        // At the start of a style, typing continues the text before it.
        assert_eq!(EditMap::folded("a **b** c", false).settle(4), 2);
        assert_eq!(EditMap::folded("**b**", false).settle(2), 0);
        // Syntax in sight leaves the caret where it is.
        for at in 2..=7 {
            assert_eq!(EditMap::revealing("a **b** c", false, Some(&(at..at))).settle(at), at);
        }
    }

    #[test]
    fn markup_being_typed_stays_visible_until_closed() {
        // Unclosed `**` or `__` typed before its closing pair stays visible on screen.
        for raw in ["**", "**b", "see **bold end", "__x"] {
            assert_eq!(edit_shown(raw, None), raw);
            assert_eq!(edit_shown(raw, Some(raw.len()..raw.len())), raw);
        }
        // In `see **bold* end`, `*bold*` folds to italic while the unmatched leading `*` stays visible.
        assert_eq!(edit_shown("see **bold* end", None), "see *bold end");
        assert_eq!(edit_shown("see **bold* end", Some(11..11)), "see **bold* end");
    }

    #[test]
    fn empty_spans_never_fold_away() {
        for raw in ["x ****", "x {red}{/}", "x ~~~~"] {
            assert_eq!(edit_shown(raw, None), raw);
            assert_eq!(EditMap::folded(raw, false).display_len(), raw.len());
        }
    }

    #[test]
    fn folded_view_matches_the_rendered_text() {
        let raws = [
            format!("see **bold** *it* `c` {{red}}co{{/}} \\* [web](https://x.y) [in](flowie:{ID}) end"),
            "**a *b* c**".to_string(),
            "unclosed ** and `code **`".to_string(),
            "x ****".to_string(),
        ];
        let theme = Theme::light();
        let style = Style {
            theme: &theme,
            font: gpui::font(theme.fonts.content),
            color: theme.colors.text,
            completed: false,
            highlights: &[],
            code: false,
            overdue_before: None,
        };
        for raw in &raws {
            let (pieces, folded) = build_display(raw, &style);
            let shown: String = pieces
                .into_iter()
                .map(|p| match p {
                    Piece::Text { text, .. } => text,
                    Piece::Math { .. } => panic!("no math here"),
                })
                .collect();
            assert_eq!(folded.display_len(), shown.len(), "{raw:?}");
            assert_eq!(EditMap::folded(raw, false).display_len(), folded.display_len(), "{raw:?}");
        }
        assert_eq!(markup::plain_text(&raws[0]).len(), EditMap::folded(&raws[0], false).display_len());

        let code_style = Style { code: true, ..style };
        let (code_pieces, code_map) = build_display("**raw** $x$", &code_style);
        assert_eq!(code_pieces.len(), 1);
        assert_eq!(code_map.display_len(), "**raw** $x$".len());
    }

    #[test]
    fn clicks_snap_out_of_internal_links_to_the_nearer_side() {
        let raw = format!("see [alpha](flowie:{ID}) end");
        let link = 4..raw.len() - 4;
        let m = EditMap::folded(&raw, false);
        assert_eq!(m.snap_nearest(link.start + 1), link.start);
        assert_eq!(m.snap_nearest(link.start + 2), link.start);
        assert_eq!(m.snap_nearest(link.start + 5), link.end);
        // The `]` right after the label belongs to the far side.
        assert_eq!(m.snap_nearest(link.start + 6), link.end);
        assert_eq!(m.snap_nearest(2), 2);
    }

    #[test]
    fn word_motion_never_stops_inside_a_marker() {
        let raw = "{red}+++{/} world";
        let m = EditMap::folded(raw, false);
        assert_eq!(m.snap_word(1, false), 0);
        assert_eq!(m.snap_word(1, true), 5);
        assert_eq!(m.snap_word(9, false), 8);
        assert_eq!(m.snap_word(5, false), 5);

        // Stepping left across `\$` or `**\$5**` never lands between `\` and `$`.
        let esc_raw = "price \\$5";
        let esc_map = EditMap::folded(esc_raw, false);
        assert_eq!(esc_map.prev_cursor(esc_raw, 8), 6);
        assert_eq!(esc_map.snap_nearest(7), 6);

        let bold_esc = "a **\\$5**";
        let bold_esc_map = EditMap::folded(bold_esc, false);
        assert_eq!(bold_esc_map.prev_cursor(bold_esc, 6), 4);
    }

    #[test]
    fn tag_and_date_pills_highlight_overdue_todos_and_yield_to_search_hits() {
        let theme = Theme::light();
        let raw = "due 2026-12-06 today 2026-12-07 later 2026-12-08 #work @sam";
        let style = Style {
            theme: &theme,
            font: gpui::font(theme.fonts.content),
            color: theme.colors.text,
            completed: false,
            highlights: &[],
            code: false,
            overdue_before: Some("2026-12-07"),
        };
        let (pieces, _) = build_display(raw, &style);
        let Some(Piece::Text { text, runs, pills, .. }) = pieces.into_iter().next() else { panic!("expected text") };
        assert_eq!(text, raw, "pills never insert characters or shift glyph offsets");
        assert!(runs.iter().all(|r| r.background_color.is_none()), "tags and dates use PillSpan instead of flat TextRun backgrounds");

        assert_eq!(
            pills,
            vec![
                PillSpan::new(4..14, theme.colors.date_overdue_bg).with_icon(PillIcon::Clock, theme.colors.danger),
                PillSpan::new(21..31, theme.colors.date_bg).with_icon(PillIcon::Calendar, theme.colors.date),
                PillSpan::new(38..48, theme.colors.date_bg).with_icon(PillIcon::Calendar, theme.colors.date),
                PillSpan::new(49..54, theme.colors.tag_bg),
                PillSpan::new(55..59, theme.colors.mention_bg),
            ]
        );
        assert_eq!(runs[1].color, theme.colors.danger);
        assert_eq!(runs[3].color, theme.colors.date);
        assert_eq!(runs[5].color, theme.colors.date);

        // Search hit on a pill renders smoothly via PillSpan instead of a full-height TextRun box,
        // keeping pill continuity when a partial substring inside a chip matches.
        let hit_terms = vec!["2026-12-06".to_string()];
        let hit_style = Style { font: gpui::font(theme.fonts.content), highlights: &hit_terms, ..style };
        let edit = build_edit(raw, &(0..0), None, &hit_style);
        let Some(Piece::Text { runs: edit_runs, pills: edit_pills, .. }) = edit.pieces.first() else { panic!("expected text") };
        assert_eq!(edit_pills[0], PillSpan::new(4..14, theme.colors.search_hit).with_icon(PillIcon::Clock, theme.colors.danger));
        assert_eq!(edit_pills[1], PillSpan::new(21..31, theme.colors.date_bg).with_icon(PillIcon::Calendar, theme.colors.date));
        assert!(edit_runs.iter().all(|r| r.background_color.is_none()));

        let partial_terms = vec!["12-06".to_string()];
        let partial_style = Style { font: gpui::font(theme.fonts.content), highlights: &partial_terms, ..style };
        let partial_edit = build_edit(raw, &(0..0), None, &partial_style);
        let Some(Piece::Text { runs: p_runs, pills: p_pills, .. }) = partial_edit.pieces.first() else { panic!("expected text") };
        assert_eq!(p_pills[0], PillSpan::new(4..14, theme.colors.date_overdue_bg).with_icon(PillIcon::Clock, theme.colors.danger));
        assert_eq!(p_pills[1], PillSpan::new(9..14, theme.colors.search_hit));
        assert!(p_runs.iter().all(|r| r.background_color.is_none()));

        // Inline code, internal links, and ==highlight== also route their chip backgrounds through PillSpan.
        let chip_raw = format!("run `cargo test` on [Spec](flowie:{ID}) ==important==");
        let (chip_pieces, _) = build_display(&chip_raw, &style);
        let Some(Piece::Text { text: chip_text, runs: chip_runs, pills: chip_pills, .. }) = chip_pieces.into_iter().next() else {
            panic!("expected text");
        };
        assert_eq!(chip_text, "run cargo test on Spec important");
        assert!(chip_runs.iter().all(|r| r.background_color.is_none()));
        assert_eq!(
            chip_pills,
            vec![
                PillSpan::new(4..14, theme.colors.code_bg),
                PillSpan::new(18..22, theme.colors.link_bg),
                PillSpan::new(23..32, theme.colors.mark),
            ]
        );

        // Slicing pills to a token rebases offsets cleanly.
        assert_eq!(
            slice_pills(&pills, 48..60),
            vec![PillSpan::new(1..6, theme.colors.tag_bg), PillSpan::new(7..11, theme.colors.mention_bg)]
        );
    }

    #[test]
    fn adjacent_link_glyphs_use_their_own_run_not_the_caret_boundary() {
        let theme = Theme::light();
        let style = Style {
            theme: &theme,
            font: gpui::font(theme.fonts.content),
            color: theme.colors.text,
            completed: false,
            highlights: &[],
            code: false,
            overdue_before: None,
        };
        for prefix in ["", "前 $x$ "] {
            for (left, right, tail) in [("A", "B", ""), ("甲", "乙😀", "尾")] {
                let raw = format!("{prefix}[{left}](https://a.invalid)[{right}](https://b.invalid){tail}");
                let (pieces, _) = build_display(&raw, &style);
                assert_eq!(pieces.iter().any(|p| matches!(p, Piece::Math { .. })), !prefix.is_empty());
                let Some(Piece::Text { text, map, clicks, .. }) = pieces.last() else { panic!("expected adjacent links") };
                let [(a, _), (b, Click::Link(url))] = clicks.as_slice() else { panic!("expected two clickable labels") };
                assert_eq!(url, "https://b.invalid");
                assert_eq!(a.end, b.start);
                assert_eq!(&text[b.clone()], right);
                assert_eq!(glyph_to_raw(map, a.start), Some(prefix.len() + 1));
                // Insertion retains its existing affinity at the same display byte.
                assert_eq!(display_to_raw(map, b.start), raw.find(']').unwrap());
                let label = raw.rfind('[').unwrap() + 1;
                for (i, _) in right.char_indices() {
                    assert_eq!(glyph_to_raw(map, b.start + i), Some(label + i));
                }
                if !tail.is_empty() {
                    assert_eq!(glyph_to_raw(map, b.end), Some(raw.len() - tail.len()));
                }
                assert_eq!(glyph_to_raw(map, text.len()), None);
            }
        }
    }

    #[test]
    fn annotations_distinguish_actions_and_late_tasks_without_adding_bytes() {
        fn ink<'a>(text: &str, runs: &'a [TextRun], needle: &str) -> &'a TextRun {
            let index = text.find(needle).unwrap();
            let mut end = 0;
            runs.iter()
                .find(|run| {
                    end += run.len;
                    index < end
                })
                .unwrap()
        }

        let raw = format!("[A](flowie:{ID}) [B](https://example.invalid) #茶 @sam 2000-01-01 2000-01-02");
        let hit = vec![String::from("2000-01-01")];
        for theme in [Theme::light(), Theme::dark()] {
            let mut style = Style {
                theme: &theme,
                font: gpui::font(theme.fonts.content),
                color: theme.colors.text,
                completed: false,
                highlights: &hit,
                code: false,
                overdue_before: Some("2000-01-02"),
            };
            let (pieces, _) = build_display(&raw, &style);
            let [Piece::Text { text, runs, clicks, pills, .. }] = pieces.as_slice() else { panic!("expected one line") };
            assert_eq!(text, "A B #茶 @sam 2000-01-01 2000-01-02");
            assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), text.len());
            assert_eq!(clicks[0].1, Click::Node(ID.to_string()));
            assert!(matches!(clicks[1].1, Click::Link(_)));
            assert!(ink(text, runs, "A").underline.is_none());
            assert!(ink(text, runs, "B")
                .underline
                .as_ref()
                .is_some_and(|line| !line.wavy && line.color == Some(theme.colors.link.opacity(0.65))));
            assert_eq!(pills[0], PillSpan::new(0..1, theme.colors.link_bg));
            let tag = ink(text, runs, "#茶").color;
            if theme.colors.tag == theme.colors.muted && theme.colors.tag.a < theme.colors.text.a {
                assert!(tag.a > theme.colors.tag.a && tag.a < theme.colors.text.a);
            } else {
                assert_eq!(tag, theme.colors.tag);
            }
            assert_eq!(ink(text, runs, "@sam").color, theme.colors.mention);
            let late = text.find("2000-01-01").unwrap();
            assert!(
                pills.contains(&PillSpan::new(late..late + 10, theme.colors.search_hit).with_icon(PillIcon::Clock, theme.colors.danger))
            );
            assert!(ink(text, runs, "2000-01-01").underline.is_none());
            assert!(ink(text, runs, "2000-01-02").underline.is_none());

            style.completed = true;
            let edit = build_edit(&raw, &(raw.len()..raw.len()), None, &style);
            let Some(Piece::Text { text, runs, pills, .. }) = edit.pieces.first() else { panic!("expected editable line") };
            let done = ink(text, runs, "2000-01-01");
            assert!(done.underline.is_none() && done.strikethrough.is_some());
            assert!(pills.iter().any(|p| p.disp_range == (late..late + 10) && p.icon == Some((PillIcon::Calendar, theme.colors.date))));
        }
    }

    #[test]
    fn cjk_punctuation_keeps_its_neighbor_without_absorbing_pills_or_hard_breaks() {
        fn chunks<'a>(s: &'a str, pills: &[PillSpan]) -> Vec<&'a str> {
            tokens_preserving_pills(s, pills).into_iter().map(|r| &s[r]).collect()
        }
        assert_eq!(chunks("后边标点！甲，乙。《丙丁》？", &[]), ["后", "边", "标", "点！", "甲，", "乙。", "《丙", "丁》？"]);
        assert_eq!(chunks("甲\n。乙（丙）丁", &[]), ["甲", "\n", "。", "乙", "（丙）", "丁"]);
        assert_eq!(chunks("《「甲」》乙“丙”丁", &[]), ["《「甲」》", "乙", "“丙”", "丁"]);
        let repeated = "啊".to_owned() + &"！".repeat(256);
        let groups = chunks(&repeated, &[]);
        assert!(groups.iter().all(|g| g.len() <= 16));
        assert_eq!(groups.concat(), repeated);
        let text = "《标签》尾。";
        let pill = PillSpan::new("《".len().."《标签".len(), gpui::black());
        assert_eq!(chunks(text, &[pill]), ["《", "标签", "》", "尾。"]);
        for s in ["API v2.4.7 (draft)!", "中文正常换行", "🐦🇨🇳 emoji", "한글 かな", "甲 ！乙", "甲\n。"] {
            assert_eq!(tokens_preserving_pills(s, &[]), tokens(s), "{s}");
        }
    }

    #[test]
    fn math_line_preserves_spaced_and_cjk_pills_without_splitting() {
        let theme = Theme::light();
        let style = Style {
            theme: &theme,
            font: gpui::font(theme.fonts.content),
            color: theme.colors.text,
            completed: false,
            highlights: &[],
            code: false,
            overdue_before: None,
        };
        let raw = format!("Retention $R = e^{{-t/S}}$ see [Reading List](flowie:{ID}) and `cargo test` #设计测试");
        let (pieces, _) = build_display(&raw, &style);
        assert!(pieces.iter().any(|p| matches!(p, Piece::Math { .. })));
        let Some(Piece::Text { text, pills, .. }) = pieces.iter().rfind(|p| matches!(p, Piece::Text { .. })) else {
            panic!("expected trailing text piece");
        };
        let toks: Vec<&str> = tokens_preserving_pills(text, pills).into_iter().map(|r| &text[r]).collect();
        assert!(toks.contains(&"Reading List"), "spaced internal link stays a single token: {toks:?}");
        assert!(toks.contains(&"cargo test"), "spaced inline code stays a single token: {toks:?}");
        assert!(toks.contains(&"#设计测试"), "CJK tag stays a single token: {toks:?}");
        for r in tokens_preserving_pills(text, pills) {
            for p in slice_pills(pills, r) {
                assert!(p.cap_left && p.cap_right);
            }
        }

        // Edit mode preserves the same spaced link & code pills alongside folded math.
        let edit = build_edit(&raw, &(0..0), None, &style);
        let Some(Piece::Text { text: edit_text, pills: edit_pills, .. }) = edit.pieces.iter().rfind(|p| matches!(p, Piece::Text { .. }))
        else {
            panic!("expected trailing edit piece");
        };
        let edit_toks: Vec<&str> = tokens_preserving_pills(edit_text, edit_pills).into_iter().map(|r| &edit_text[r]).collect();
        assert!(edit_toks.contains(&"Reading List"), "edit mode keeps spaced internal link whole: {edit_toks:?}");

        // Over-long (>64 byte) pill splits cleanly with asymmetric outer caps only,
        // and still isolates adjacent prefix/suffix characters so padding stays separated.
        let long_pill = vec![PillSpan::new(0..70, theme.colors.tag_bg)];
        let left = slice_pills(&long_pill, 0..35);
        let right = slice_pills(&long_pill, 35..70);
        assert!((left[0].cap_left, left[0].cap_right) == (true, false));
        assert!((right[0].cap_left, right[0].cap_right) == (false, true));

        let prefixed = format!("!!{}after", "word ".repeat(15));
        let pre_end = prefixed.len() - "after".len();
        let pre_toks: Vec<&str> = tokens_preserving_pills(&prefixed, &[PillSpan::new(2..pre_end, theme.colors.tag_bg)])
            .into_iter()
            .map(|r| &prefixed[r])
            .collect();
        assert_eq!(pre_toks.first().copied(), Some("!!"));
        assert_eq!(pre_toks.last().copied(), Some("after"));
    }

    #[test]
    fn a_formula_shows_its_source_at_the_caret_while_unclosed_or_empty_stays_plain() {
        let raw = "前😀$x^2$中$$\\frac{1}{2}$$后";
        let expected = "前😀[math:$x^2$]中[math:$$\\frac{1}{2}$$]后";
        assert_eq!(edit_shown(raw, None), expected);
        assert_eq!(edit_shown(raw, Some(3..3)), expected);
        for ix in 7..=12 {
            assert_eq!(edit_shown(raw, Some(ix..ix)), expected.replace("[math:$x^2$]", "$x^2$"), "at {ix}");
        }
        for ix in 15..=raw.len() - 3 {
            assert_eq!(edit_shown(raw, Some(ix..ix)), "前😀[math:$x^2$]中$$\\frac{1}{2}$$后", "at {ix}");
        }

        // Empty `$$` / `$$$$`, whitespace-only `$$   $$`, unclosed `$x^2`, and escaped `\$y$`
        // never fold into math capsules.
        for stay_raw in ["x $$ y", "x $$$$ y", "x $$   $$ y", "x $unclosed y"] {
            assert_eq!(edit_shown(stay_raw, None), stay_raw, "{stay_raw:?}");
        }
        // Too deep to lay out, still a formula.
        let too_deep = format!("x ${}y{}$ z", "{".repeat(40), "}".repeat(40));
        assert!(edit_shown(&too_deep, None).starts_with("x [math:$"));
        // Malformed but recoverable LaTeX folds like any other formula and renders with red fragments.
        assert_eq!(edit_shown("x $\\frac{1$ y", None), "x [math:$\\frac{1$] y");
        assert_eq!(edit_shown("x \\$y$ z", None), "x $y$ z");

        // Display mode still emits Piece::Math for invalid LaTeX so MathElement can show the error in red.
        let theme = Theme::light();
        let style = Style {
            theme: &theme,
            font: gpui::font(theme.fonts.content),
            color: theme.colors.text,
            completed: false,
            highlights: &[],
            code: false,
            overdue_before: None,
        };
        let (disp_pieces, _) = build_display("bad $\\frac{1$ end", &style);
        assert!(disp_pieces.iter().any(|p| matches!(p, Piece::Math { .. })));
    }

    #[test]
    fn math_pieces_carry_repair_diagnostics_while_editing() {
        let theme = Theme::light();
        let style = Style {
            theme: &theme,
            font: gpui::font(theme.fonts.content),
            color: theme.colors.text,
            completed: false,
            highlights: &[],
            code: false,
            overdue_before: None,
        };

        let (broken_pieces, _) = build_display(r"x $\frac{a}{b$ y", &style);
        let broken_diag = broken_pieces
            .iter()
            .find_map(|p| match p {
                Piece::Math { diagnostics, .. } => Some(diagnostics.clone()),
                Piece::Text { .. } => None,
            })
            .expect("broken math piece");
        assert!(!broken_diag.is_empty());
        assert!(broken_diag.iter().all(|d| !d.message.trim().is_empty()));

        let (valid_pieces, _) = build_display(r"x $\frac{a}{b}$ y", &style);
        let valid_diag = valid_pieces
            .iter()
            .find_map(|p| match p {
                Piece::Math { diagnostics, .. } => Some(diagnostics.clone()),
                Piece::Text { .. } => None,
            })
            .expect("valid math piece");
        assert!(valid_diag.is_empty());

        let raw = r"a $x^2$ b $$\frac{a}{b$$";
        let view = build_edit(raw, &(4..4), Some(&(4..4)), &style);
        assert_eq!(view.pieces.iter().filter(|p| matches!(p, Piece::Math { .. })).count(), 1);
        assert_eq!(&raw[view.math[0].source.clone()], "x^2");
    }

    #[test]
    fn math_columns_and_word_snapping_handle_utf8_cjk_and_emoji() {
        let raw = "前😀$x^2$后";
        let map = EditMap::folded(raw, false);
        // Folded math is atomic in `snap`, `snap_nearest`, and `snap_word`.
        assert_eq!(map.snap(9, false), 7);
        assert_eq!(map.snap(9, true), 12);
        assert_eq!(map.snap_nearest(8), 7);
        assert_eq!(map.snap_nearest(11), 12);
        assert_eq!(map.snap_word(9, false), 7);
        assert_eq!(map.snap_word(9, true), 12);
        assert_eq!(map.atom_ending_at(12), Some(7..12));
        assert_eq!(map.atom_starting_at(7), Some(7..12));

        // Column mapping treats folded math as 1 column and never panics on non-char boundaries.
        let expected = [(0, 0), (3, 1), (7, 2), (12, 3), (15, 4)];
        for (byte_ix, col) in expected {
            assert_eq!(map.column(raw, byte_ix), col, "column at {byte_ix}");
            assert_eq!(map.offset_for_column(raw, col), byte_ix, "offset_for_column({col})");
        }
        for i in 0..=raw.len() {
            let _ = map.column(raw, i);
        }

        // Adjacent folded formulas with zero surrounding text also round-trip columns cleanly.
        let pair = "$a$$b$";
        let pair_map = EditMap::folded(pair, false);
        assert_eq!(pair_map.offset_for_column(pair, 0), 0);
        assert_eq!(pair_map.offset_for_column(pair, 1), 3);
        assert_eq!(pair_map.offset_for_column(pair, 2), 6);
        assert_eq!(pair_map.column(pair, 0), 0);
        assert_eq!(pair_map.column(pair, 3), 1);
        assert_eq!(pair_map.column(pair, 6), 2);
    }

    #[test]
    fn display_caps_long_internal_links_while_edit_stays_full_and_highlights_selected() {
        let theme = Theme::light();
        let long_label = "一二三四五六七八九十一二三四五六七八九十一二三四五六七八九十";
        assert_eq!(long_label.chars().count(), 30);
        let raw = format!("前[{long_label}](flowie:{ID})后");
        let link = 3..raw.len() - 3;
        let hl = vec!["三十".to_string()]; // Won't match; use tail chars instead:
        let _ = hl;
        let tail_hl = vec!["八九十".to_string()];
        let style = Style {
            theme: &theme,
            font: gpui::font(theme.fonts.content),
            color: theme.colors.text,
            completed: false,
            highlights: &tail_hl,
            code: false,
            overdue_before: None,
        };

        // Display mode truncates internal link label to 28 chars + `'…'`, maps clicks safely,
        // and surfaces tail search hits onto `'…'`.
        let (disp_pieces, disp_map) = build_display(&raw, &style);
        let Some(Piece::Text { text, runs, map, clicks, pills }) = disp_pieces.into_iter().next() else {
            panic!("expected display text");
        };
        let expected_kept: String = long_label.chars().take(DISPLAY_LINK_MAX_CHARS).collect();
        assert_eq!(text, format!("前{expected_kept}…后"));
        assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), text.len());
        let ell_disp = "前".len() + expected_kept.len();
        assert_eq!(disp_map.snap_nearest(display_to_raw(&map, ell_disp)), link.end);
        assert!(clicks.iter().any(|(r, c)| r.contains(&ell_disp) && *c == Click::Node(ID.to_string())));
        assert!(pills.iter().any(|p| p.disp_range.contains(&ell_disp) && p.bg == theme.colors.search_hit));

        // Edit mode preserves the full 30-char label (`build_edit` display_len invariant holds)
        // and boosts selected internal link pill opacity to 0.22.
        let unselected = build_edit(&raw, &(0..0), None, &style);
        let Some(Piece::Text { text: edit_txt, pills: unsel_pills, .. }) = unselected.pieces.into_iter().next() else {
            panic!("expected edit text");
        };
        assert_eq!(edit_txt, format!("前{long_label}后"));
        assert!(unsel_pills.iter().any(|p| p.bg == theme.colors.link_bg));

        let selected = build_edit(&raw, &link, None, &style);
        let Some(Piece::Text { pills: sel_pills, .. }) = selected.pieces.into_iter().next() else {
            panic!("expected selected edit text");
        };
        assert!(sel_pills.iter().any(|p| p.bg == theme.colors.link.opacity(0.22)));

        // EditMap raw_inside_at_display and edge helpers resolve internal link atoms.
        assert_eq!(selected.map.atom_ending_at(link.end), Some(link.clone()));
        assert_eq!(selected.map.atom_starting_at(link.start), Some(link.clone()));
        assert_eq!(selected.map.raw_inside_at_display("前".len()), Some(link.start + 1));
    }

    #[test]
    fn columns_count_extended_graphemes_and_never_split_clusters() {
        let raw = "e\u{0301}👨‍👩‍👧‍👦x";
        let map = EditMap::new(raw, false);
        let family_start = "e\u{0301}".len();
        let x_start = "e\u{0301}👨‍👩‍👧‍👦".len();

        // Combining sequence `e\u{0301}` and ZWJ emoji each count as 1 column.
        assert_eq!(map.column(raw, 0), 0);
        assert_eq!(map.column(raw, family_start), 1);
        assert_eq!(map.column(raw, x_start), 2);
        assert_eq!(map.column(raw, raw.len()), 3);

        // Mid-grapheme offsets floor to their enclosing grapheme's column without panicking.
        for mid in 1..family_start {
            assert_eq!(map.column(raw, mid), 0, "mid-combining offset {mid}");
        }
        for mid in (family_start + 1)..x_start {
            assert_eq!(map.column(raw, mid), 1, "mid-zwj offset {mid}");
        }

        // `offset_for_column` lands strictly on grapheme cluster boundaries.
        assert_eq!(map.offset_for_column(raw, 0), 0);
        assert_eq!(map.offset_for_column(raw, 1), family_start);
        assert_eq!(map.offset_for_column(raw, 2), x_start);
        assert_eq!(map.offset_for_column(raw, 3), raw.len());
        assert_eq!(map.offset_for_column(raw, 10), raw.len());

        // Works across folded markup and folded math too.
        let folded_raw = "**e\u{0301}**$x^2$👨‍👩‍👧‍👦!";
        let folded_map = EditMap::folded(folded_raw, false);
        let math_start = "**e\u{0301}**".len();
        let emoji_start = "**e\u{0301}**$x^2$".len();
        let bang_start = "**e\u{0301}**$x^2$👨‍👩‍👧‍👦".len();
        assert_eq!(folded_map.column(folded_raw, 0), 0);
        assert_eq!(folded_map.column(folded_raw, 3), 0); // between `e` and `\u{0301}`
        assert_eq!(folded_map.column(folded_raw, math_start), 1);
        assert_eq!(folded_map.column(folded_raw, emoji_start), 2);
        assert_eq!(folded_map.column(folded_raw, emoji_start + 4), 2); // mid-ZWJ
        assert_eq!(folded_map.column(folded_raw, bang_start), 3);
        assert_eq!(folded_map.column(folded_raw, folded_raw.len()), 4);
        assert_eq!(folded_map.offset_for_column(folded_raw, 0), 0);
        assert_eq!(folded_map.offset_for_column(folded_raw, 1), math_start);
        assert_eq!(folded_map.offset_for_column(folded_raw, 2), emoji_start);
        assert_eq!(folded_map.offset_for_column(folded_raw, 3), bang_start);
        assert_eq!(folded_map.offset_for_column(folded_raw, 4), folded_raw.len());
    }
}
