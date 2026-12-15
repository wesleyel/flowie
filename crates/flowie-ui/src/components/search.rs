//! Paper-ink presentation for desktop search result rows and ancestor paths.
//!
//! Display-only: the caller supplies visible labels, ancestor segments, query
//! highlight terms, and selection state, and owns search queries, navigation,
//! keyboard shortcuts, and IME state.

use std::ops::Range;
use std::rc::Rc;

use gpui::{div, prelude::*, px, AnyElement, App, FontWeight, HighlightStyle, Hsla, Rgba, StyledText, UnderlineStyle, Window};
use unicode_segmentation::UnicodeSegmentation;

use super::outline::header::HistoryTip;
use super::palette::{PaletteIntent, PaletteLayout, PaletteShortcut, SaveSearchAction};
use super::{Icon, IconButton, PaperRow, VisualIcon, VisualIconSlot};
use crate::ui::icons::{MD, SM};
use crate::ui::styled::{h_flex, StyledExt};
use crate::ui::theme::{ActiveTheme, Theme};

const SEP: &str = " › ";
const SEP_COLS: usize = 3;
const ELLIPSIS: &str = "…";
const ELLIPSIS_COLS: usize = 1;
const MIN_ROOT_COLS: usize = 6;
const MIN_PARENT_COLS: usize = 6;
const MAX_TITLE_GRAPHEMES: usize = 120;
const EXCERPT_LEAD_GRAPHEMES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchResultKind {
    /// Outline node match with an optional structured ancestor path.
    Node { starred: bool },
    /// Saved search entry matching the active query.
    SavedSearch,
    /// Action row (for example "Search for …" or "New page …"), rendered without match wash.
    Action,
}

/// Borrowed display projection of one visible desktop search result row.
pub struct SearchResultRow<'a> {
    pub position: usize,
    pub revision: u64,
    pub active: bool,
    pub disabled: bool,
    pub checked: bool,
    pub kind: SearchResultKind,
    pub icon: VisualIcon,
    pub label: &'a str,
    /// Fallback subtitle when no ancestor segments are shown.
    pub detail: &'a str,
    /// Ordered ancestor segments from top-level down to immediate parent.
    pub ancestors: &'a [String],
    /// Lowercased query terms to highlight in matched result titles.
    pub highlight_terms: &'a [String],
    pub shortcut: Option<&'a str>,
    /// Optional trailing star toggle for saving/removing a search query right from results.
    pub save_star: Option<SaveSearchAction>,
}

/// Linearly interpolate both RGB and alpha so ink steps work identically on
/// alpha-derived default themes and opaque custom hex themes.
fn mix_ink(base: Hsla, target: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0., 1.);
    let a = Rgba::from(base);
    let b = Rgba::from(target);
    Hsla::from(Rgba { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a + (b.a - a.a) * t })
}

/// The command label and its explanation share one mark. A PaperRow rests on
/// the sheet itself and can acquire a hover wash without rerendering the text.
#[derive(Clone, Copy)]
pub(super) struct MatchInk {
    pub hit: HighlightStyle,
    pub quiet: Hsla,
    detail: Hsla,
}

impl MatchInk {
    pub(super) fn resolve(theme: Theme, active: bool, disabled: bool) -> Self {
        let c = theme.colors;
        if disabled {
            return Self { hit: HighlightStyle::default(), quiet: c.faint, detail: c.faint };
        }
        // One bounded pair per UI thread. Key by actual paint, not theme id:
        // accent changes and custom overrides can retain the same name.
        type Key = ([Hsla; 7], bool, bool);
        thread_local! {
            static LAST: std::cell::Cell<Option<(Key, [MatchInk; 2])>> = const { std::cell::Cell::new(None) };
        }
        let high = theme.id.starts_with("high-contrast");
        let key = ([c.bg, c.hover, c.row_selected, c.search_hit, c.text, c.muted, c.accent], theme.dark, high);
        LAST.with(|cache| {
            if let Some((_, pair)) = cache.get().filter(|(old, _)| *old == key) {
                return pair[usize::from(active)];
            }
            let floor = if high { 7. } else { 4.5 };
            let pair = [false, true].map(|selected| Self::derive(&theme, selected, floor));
            cache.set(Some((key, pair)));
            pair[usize::from(active)]
        })
    }

    fn derive(theme: &Theme, active: bool, floor: f32) -> Self {
        use crate::ui::theme::color::{black, contrast_ratio, over, white};

        let c = theme.colors;
        let row = over(c.bg, if active { c.row_selected } else { c.hover });
        let legible = |ink, bg| contrast_ratio(ink, bg) >= floor;
        let fits = |ink, wash| legible(ink, over(row, wash)) && (active || legible(ink, over(c.bg, wash)));
        let mut wash = c.search_hit;
        let mut text = c.text;
        if !fits(text, wash) {
            wash.a *= 0.55;
            let stronger = if theme.dark { white(1.) } else { black(1.) };
            if !fits(text, wash) && fits(stronger, wash) {
                text = stronger;
            }
        }
        let hit = HighlightStyle {
            color: Some(text),
            background_color: Some(wash),
            font_weight: Some(if active { FontWeight::BOLD } else { FontWeight::SEMIBOLD }),
            underline: active.then(|| UnderlineStyle { thickness: px(1.), color: Some(c.accent.opacity(0.65)), wavy: false }),
            ..HighlightStyle::default()
        };
        let raised = mix_ink(c.muted, c.text, if theme.dark { 0.36 } else { 0.28 });
        let auxiliary = if legible(raised, row) { raised } else { c.text };
        let quiet = if legible(c.muted, row) { c.muted } else { auxiliary };
        Self { hit, quiet, detail: if active { auxiliary } else { quiet } }
    }
}

/// Resolved Paper-ink tiers for one search result row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RowInk {
    pub icon: Hsla,
    pub title: Hsla,
    pub title_weight: FontWeight,
    pub hit: HighlightStyle,
    pub path_ancestor: Hsla,
    pub path_parent: Hsla,
    pub path_separator: Hsla,
    pub detail: Hsla,
    pub shortcut: Hsla,
}

impl RowInk {
    pub(crate) fn resolve(theme: Theme, kind: SearchResultKind, active: bool, disabled: bool) -> Self {
        let c = theme.colors;
        if disabled {
            return Self {
                icon: c.faint,
                title: c.faint,
                title_weight: FontWeight::NORMAL,
                hit: HighlightStyle::default(),
                path_ancestor: c.faint,
                path_parent: c.faint,
                path_separator: c.faint,
                detail: c.faint,
                shortcut: c.faint,
            };
        }
        let paint = MatchInk::resolve(theme, active, false);
        if active {
            let sep_t = if theme.dark { 0.6 } else { 0.5 };
            let anc_t = if theme.dark { 0.28 } else { 0.22 };
            let par_t = if theme.dark { 0.52 } else { 0.45 };
            return Self {
                icon: c.accent,
                title: c.text,
                title_weight: FontWeight::SEMIBOLD,
                hit: paint.hit,
                path_ancestor: mix_ink(c.muted, c.text, anc_t),
                path_parent: mix_ink(c.muted, c.text, par_t),
                path_separator: mix_ink(c.faint, c.muted, sep_t),
                detail: paint.detail,
                shortcut: paint.detail,
            };
        }
        let icon = match kind {
            SearchResultKind::Node { starred: true } => c.star,
            _ => c.muted,
        };
        let parent_t = if theme.dark { 0.24 } else { 0.22 };
        Self {
            icon,
            title: c.text,
            title_weight: FontWeight::NORMAL,
            hit: paint.hit,
            path_ancestor: c.muted,
            path_parent: mix_ink(c.muted, c.text, parent_t),
            path_separator: c.faint,
            detail: paint.detail,
            shortcut: paint.detail,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CompactPath {
    pub text: String,
    pub separators: Vec<Range<usize>>,
    pub elided: Option<Range<usize>>,
    pub immediate_parent: Option<Range<usize>>,
}

impl CompactPath {
    fn empty() -> Self {
        Self { text: String::new(), separators: Vec::new(), elided: None, immediate_parent: None }
    }
}

fn first_non_empty_line(text: &str) -> &str {
    text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default()
}

fn preview_line(text: &str) -> String {
    let line = first_non_empty_line(text);
    match line.grapheme_indices(true).nth(MAX_TITLE_GRAPHEMES) {
        Some((cut, _)) => format!("{}{ELLIPSIS}", &line[..cut]),
        None => line.to_owned(),
    }
}

fn char_columns(c: char) -> usize {
    let cp = c as u32;
    let wide = matches!(
        cp,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0x303E
            | 0x3040..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFD
    );
    if wide {
        2
    } else {
        1
    }
}

fn grapheme_columns(g: &str) -> usize {
    g.chars().map(char_columns).max().unwrap_or(1)
}

pub(crate) fn display_columns(text: &str) -> usize {
    text.graphemes(true).map(grapheme_columns).sum()
}

pub(super) fn clip_columns(text: &str, max_cols: usize) -> String {
    if max_cols == 0 {
        return String::new();
    }
    // Keep the last cut that leaves room for an ellipsis. Exact fits stay
    // untouched; oversized titles need only the first overflowing cluster.
    let mut used = 0;
    let mut cut = 0;
    for (idx, g) in text.grapheme_indices(true) {
        used += grapheme_columns(g);
        if used > max_cols {
            let trimmed = text[..cut].trim_end();
            return format!("{trimmed}{ELLIPSIS}");
        }
        if used <= max_cols - ELLIPSIS_COLS {
            cut = idx + g.len();
        }
    }
    text.to_owned()
}

fn build_compact_path(parts: &[String], elided_index: Option<usize>) -> CompactPath {
    let mut text = String::new();
    let mut separators = Vec::with_capacity(parts.len().saturating_sub(1));
    let mut elided = None;
    let mut immediate_parent = None;
    let last = parts.len().saturating_sub(1);
    for (idx, part) in parts.iter().enumerate() {
        if idx > 0 {
            let sep_start = text.len();
            text.push_str(SEP);
            separators.push(sep_start..text.len());
        }
        let start = text.len();
        text.push_str(part);
        let range = start..text.len();
        if elided_index == Some(idx) {
            elided = Some(range);
        } else if idx == last && !range.is_empty() {
            immediate_parent = Some(range);
        }
    }
    CompactPath { text, separators, elided, immediate_parent }
}

/// Compact a structured ancestor trail into a single-line budget while keeping
/// the immediate parent clear and preserving top-level context on desktop widths.
pub(crate) fn compact_ancestors(segments: &[String], budget_cols: usize, narrow: bool) -> CompactPath {
    let clean: Vec<&str> = segments.iter().map(|s| first_non_empty_line(s)).filter(|s| !s.is_empty()).collect();
    if clean.is_empty() || budget_cols == 0 {
        return CompactPath::empty();
    }
    if clean.len() == 1 {
        let text = clip_columns(clean[0], budget_cols);
        let end = text.len();
        return CompactPath { text, separators: Vec::new(), elided: None, immediate_parent: (end > 0).then_some(0..end) };
    }

    let widths: Vec<usize> = clean.iter().map(|s| display_columns(s)).collect();
    let full_cols: usize = widths.iter().sum::<usize>() + SEP_COLS * (clean.len() - 1);
    if full_cols <= budget_cols {
        let owned: Vec<String> = clean.iter().map(|s| (*s).to_owned()).collect();
        return build_compact_path(&owned, None);
    }

    let last = clean.len() - 1;
    if narrow {
        let parent_budget = budget_cols.saturating_sub(ELLIPSIS_COLS + SEP_COLS);
        if parent_budget < 4 {
            let text = clip_columns(clean[last], budget_cols);
            let end = text.len();
            return CompactPath { text, separators: Vec::new(), elided: None, immediate_parent: (end > 0).then_some(0..end) };
        }
        let parent = clip_columns(clean[last], parent_budget);
        return build_compact_path(&[ELLIPSIS.to_owned(), parent], Some(0));
    }

    let min_root = widths[0].min(MIN_ROOT_COLS);
    if clean.len() == 2 {
        let avail = budget_cols.saturating_sub(SEP_COLS);
        if avail < min_root + MIN_PARENT_COLS {
            let parent_budget = budget_cols.saturating_sub(ELLIPSIS_COLS + SEP_COLS).max(4);
            let parent = clip_columns(clean[last], parent_budget);
            return build_compact_path(&[ELLIPSIS.to_owned(), parent], Some(0));
        }
        let parent_floor = (avail * 3 / 5).max(avail.saturating_sub(widths[0]));
        let parent_cols = widths[1].min(parent_floor).min(avail - min_root);
        let root_cols = avail - parent_cols;
        return build_compact_path(&[clip_columns(clean[0], root_cols), clip_columns(clean[1], parent_cols)], None);
    }

    let middle_overhead = SEP_COLS + ELLIPSIS_COLS + SEP_COLS;
    if budget_cols < middle_overhead + min_root + MIN_PARENT_COLS {
        let parent_budget = budget_cols.saturating_sub(ELLIPSIS_COLS + SEP_COLS).max(4);
        let parent = clip_columns(clean[last], parent_budget);
        return build_compact_path(&[ELLIPSIS.to_owned(), parent], Some(0));
    }

    if widths[0] + widths[last] + middle_overhead <= budget_cols {
        let mut tail: Vec<String> = vec![clean[last].to_owned()];
        let mut remaining = budget_cols - (widths[0] + widths[last] + middle_overhead);
        for i in (1..last).rev() {
            let need = widths[i] + SEP_COLS;
            if need <= remaining {
                tail.push(clean[i].to_owned());
                remaining -= need;
            } else {
                break;
            }
        }
        tail.reverse();
        let mut parts = Vec::with_capacity(tail.len() + 2);
        parts.push(clean[0].to_owned());
        parts.push(ELLIPSIS.to_owned());
        parts.extend(tail);
        return build_compact_path(&parts, Some(1));
    }

    let avail = budget_cols - middle_overhead;
    let parent_floor = (avail * 3 / 5).max(avail.saturating_sub(widths[0]));
    let parent_cols = widths[last].min(parent_floor).min(avail - min_root);
    let root_cols = avail - parent_cols;
    let parts = [clip_columns(clean[0], root_cols), ELLIPSIS.to_owned(), clip_columns(clean[last], parent_cols)];
    build_compact_path(&parts, Some(1))
}

pub(crate) fn path_column_budget(layout: PaletteLayout, theme: &Theme, reserve_shortcut: bool) -> usize {
    let scale = theme.ui_scale.max(0.5);
    let sheet_w = f32::from(layout.width());
    let chrome = (if layout.is_stacked() { 53. } else { 59. }) * scale;
    let key_reserve = if reserve_shortcut { f32::from(layout.key_limit()) + 4. * scale } else { 0. };
    let avail_px = (sheet_w - chrome - key_reserve).max(96. * scale);
    let col_px = (f32::from(theme.font_size.caption) * 0.62).max(6.);
    ((avail_px / col_px).floor() as usize).clamp(18, 72)
}

pub(super) fn title_column_budget(layout: PaletteLayout, theme: &Theme, keys: &PaletteShortcut, reserve_icon: bool) -> usize {
    let budget = path_column_budget(layout, theme, keys.trailing.is_some());
    (budget * 3 / 4).saturating_sub(usize::from(reserve_icon) * 4).max(8)
}

fn folded_cluster_len(cluster: &str) -> usize {
    cluster.chars().flat_map(char::to_lowercase).map(char::len_utf8).sum()
}

/// Case-insensitive byte ranges of `terms` inside `text`, sorted and merged.
/// Always produces valid, non-overlapping UTF-8 char-boundary ranges even when
/// Unicode case folding changes byte lengths (for example `İ` or `ẞ`).
pub(crate) fn find_match_ranges(text: &str, terms: &[String]) -> Vec<Range<usize>> {
    if text.is_empty() || terms.is_empty() {
        return Vec::new();
    }
    // Only the bounded, visible excerpt needs byte mapping. Keep styling
    // stops on whole graphemes, including combining marks and joined emoji.
    let folded = text.to_lowercase();
    let mut byte_map = Vec::with_capacity(folded.len());
    for (idx, cluster) in text.grapheme_indices(true) {
        let len = folded_cluster_len(cluster);
        byte_map.extend(std::iter::repeat_n(idx..idx + cluster.len(), len));
    }

    let mut raw: Vec<Range<usize>> = Vec::new();
    for term in terms {
        let needle = term.trim();
        if needle.is_empty() {
            continue;
        }
        let needle_folded = needle.to_lowercase();
        for (start, _) in folded.match_indices(&needle_folded) {
            raw.push(byte_map[start].start..byte_map[start + needle_folded.len() - 1].end);
        }
    }

    raw.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::new();
    for r in raw {
        if let Some(prev) = merged.last_mut() {
            if r.start <= prev.end {
                prev.end = prev.end.max(r.end);
                continue;
            }
        }
        merged.push(r);
    }
    merged
}

// Command names can differ immediately after a shared match. Keep that
// next cluster through both the shaping cap and the narrower title lane.
#[derive(Clone, Copy)]
enum TitleContext {
    Result,
    Command,
}

// Translate the leading hit in folded bytes back to the original clusters.
// Do not build a byte map for an entire pasted paragraph. Leave room for
// the continuation marker when a row renders this preview a second time.
fn preview_start(line: &str, hit: Range<usize>, continuation: bool, context: TitleContext) -> usize {
    let mut folded = 0;
    let mut start = None;
    for (i, (byte, cluster)) in line.grapheme_indices(true).enumerate() {
        folded += folded_cluster_len(cluster);
        if folded <= hit.start {
            continue;
        }
        let (first, at) = *start.get_or_insert((i, byte));
        if folded >= hit.end {
            let after = usize::from(matches!(context, TitleContext::Command) && byte + cluster.len() < line.len());
            if i + usize::from(continuation) + after < MAX_TITLE_GRAPHEMES {
                return 0;
            }
            let lead = EXCERPT_LEAD_GRAPHEMES.min(MAX_TITLE_GRAPHEMES.saturating_sub(i - first + 2 + after));
            return line[..at].grapheme_indices(true).rev().take(lead).last().map_or(at, |(idx, _)| idx);
        }
    }
    0
}

/// Project a plain-text bullet to a single-line, bounded label for the
/// result index. Prefer the line with the most distinct query terms, breaking
/// ties in reading order. A leading ellipsis marks a Shift-Enter continuation.
/// The supplied terms are already lowercased and deduplicated by the owner.
pub fn result_label(plain: &str, terms: &[String]) -> String {
    project_label(plain, terms, TitleContext::Result)
}

/// Project a filtered command title once, without changing its catalog name.
pub fn command_result_label(plain: &str, terms: &[String]) -> String {
    project_label(plain, terms, TitleContext::Command)
}

fn project_label(plain: &str, terms: &[String], context: TitleContext) -> String {
    // Ordinary titles and previously projected short labels need no scan.
    if plain.len() <= MAX_TITLE_GRAPHEMES && !plain.contains('\n') {
        return plain.trim().to_string();
    }
    let first = first_non_empty_line(plain);
    if terms.is_empty() {
        return preview_line(first);
    }
    let mut best = (first, 0, None, false);
    for (i, line) in plain.lines().map(str::trim).filter(|line| !line.is_empty()).enumerate() {
        let folded = line.to_lowercase();
        let mut score = 0;
        let mut earliest = usize::MAX..usize::MAX;
        for term in terms.iter().filter(|term| !term.is_empty()) {
            if let Some(at) = folded.find(term) {
                score += 1;
                let end = at + term.len();
                if at < earliest.start || (at == earliest.start && end > earliest.end) {
                    earliest = at..end;
                }
            }
        }
        if score > best.1 {
            best = (line, score, Some(earliest), i != 0);
            if score == terms.len() {
                break;
            }
        }
    }
    let (line, _, hit, continuation) = best;
    let start = hit
        .filter(|_| line.len() + usize::from(continuation) > MAX_TITLE_GRAPHEMES)
        .map_or(0, |range| preview_start(line, range, continuation, context));
    let text = preview_line(&line[start..]);
    if continuation || start > 0 {
        format!("{ELLIPSIS}{text}")
    } else {
        text
    }
}

/// Keep the first hit inside the actual title lane, not just somewhere in
/// the 120-grapheme shaping cap. Wide glyphs consume two display columns.
pub(super) fn title_excerpt(label: &str, terms: &[String], columns: usize) -> (String, Vec<Range<usize>>) {
    fit_title(result_label(label, terms), terms, columns, TitleContext::Result)
}

/// The command list already holds a bounded preview. Fit it without
/// searching the original name again on each frame.
pub(super) fn command_title_excerpt(text: String, terms: &[String], columns: usize) -> (String, Vec<Range<usize>>) {
    fit_title(text, terms, columns, TitleContext::Command)
}

fn fit_title(mut text: String, terms: &[String], columns: usize, context: TitleContext) -> (String, Vec<Range<usize>>) {
    let mut hits = find_match_ranges(&text, terms);
    if let Some(hit) = hits.first() {
        let after = match context {
            TitleContext::Result => 0,
            TitleContext::Command => text[hit.end..].graphemes(true).next().map_or(0, grapheme_columns),
        };
        let columns = columns.saturating_sub(after);
        if display_columns(&text[..hit.end]) > columns {
            let lead = EXCERPT_LEAD_GRAPHEMES.min(columns / 4).min(columns.saturating_sub(display_columns(&text[hit.clone()]) + 1) / 2);
            let start = text[..hit.start].grapheme_indices(true).rev().take(lead).last().map_or(hit.start, |(i, _)| i);
            if start > 0 {
                text = format!("{ELLIPSIS}{}", text[start..].trim_start());
                hits = find_match_ranges(&text, terms);
            }
        }
    }
    (text, hits)
}

fn path_highlights(compact: &CompactPath, ink: RowInk) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::with_capacity(compact.separators.len() + 2);
    let sep_style = HighlightStyle { color: Some(ink.path_separator), ..HighlightStyle::default() };
    for sep in &compact.separators {
        highlights.push((sep.clone(), sep_style));
    }
    if let Some(elided) = &compact.elided {
        highlights.push((elided.clone(), sep_style));
    }
    if let Some(parent) = &compact.immediate_parent {
        highlights.push((parent.clone(), HighlightStyle { color: Some(ink.path_parent), ..HighlightStyle::default() }));
    }
    highlights.sort_by_key(|(r, _)| r.start);
    highlights
}

fn paint_compact_path(compact: CompactPath, ink: RowInk) -> AnyElement {
    let highlights = path_highlights(&compact, ink);
    let el = div().flex_1().truncate_line().text_color(ink.path_ancestor);
    if highlights.is_empty() {
        el.child(compact.text).into_any_element()
    } else {
        el.child(StyledText::new(compact.text).with_highlights(highlights)).into_any_element()
    }
}

/// Common text lane for search hits and command matches. Ranges refer to
/// grapheme boundaries in the displayed excerpt, not the full source string.
pub(super) fn match_line(text: String, hits: Vec<Range<usize>>, style: HighlightStyle) -> gpui::Div {
    let line = div().truncate_line();
    if hits.is_empty() {
        line.child(text)
    } else {
        line.child(StyledText::new(text).with_highlights(hits.into_iter().map(|r| (r, style))))
    }
}

impl SearchResultRow<'_> {
    pub fn paint(self, layout: PaletteLayout, cx: &App, on_intent: impl Fn(&PaletteIntent, &mut Window, &mut App) + 'static) -> AnyElement {
        let Self {
            position,
            revision,
            active,
            disabled,
            checked,
            kind,
            icon,
            label,
            detail,
            ancestors,
            highlight_terms,
            shortcut,
            save_star,
        } = self;
        let theme = cx.theme();
        let ink = RowInk::resolve(theme, kind, active, disabled);
        let apply_highlights = !disabled && !matches!(kind, SearchResultKind::Action) && !highlight_terms.is_empty();
        let terms = if apply_highlights { highlight_terms } else { &[] };
        let keys = layout.shortcut(shortcut, ink.shortcut, &theme);
        let title_columns = title_column_budget(layout, &theme, &keys, save_star.is_some() || checked);
        let (title_text, title_hits) = title_excerpt(label, terms, title_columns);

        let title = h_flex()
            .min_w_0()
            .gap_1()
            .font_weight(ink.title_weight)
            .text_color(ink.title)
            .line_height(px((19. * theme.ui_scale).round()))
            .child(match_line(title_text, title_hits, ink.hit))
            .when(checked, |line| line.child(Icon::new("check").size(SM).color(ink.icon)));

        let stacked = layout.is_stacked();
        let on_second_line = keys.second_line.is_some();
        let has_ancestors = matches!(kind, SearchResultKind::Node { .. }) && !ancestors.is_empty();
        let has_second_line = has_ancestors || !detail.is_empty() || on_second_line;

        let second_line_content: Option<AnyElement> = has_second_line.then(|| {
            if has_ancestors {
                let budget = path_column_budget(layout, &theme, on_second_line);
                let compact = compact_ancestors(ancestors, budget, stacked);
                paint_compact_path(compact, ink)
            } else {
                div().flex_1().truncate_line().text_color(ink.detail).child(preview_line(detail)).into_any_element()
            }
        });

        let body = div().v_flex().flex_1().min_w_0().child(title).when_some(second_line_content, |col, secondary| {
            col.child(
                h_flex()
                    .min_w_0()
                    .gap_1()
                    .text_size(theme.font_size.caption)
                    .font_weight(FontWeight::NORMAL)
                    .line_height(px((16. * theme.ui_scale).round()))
                    .text_color(ink.detail)
                    .child(secondary)
                    .children(keys.second_line),
            )
        });

        // GPUI retains a press by element id until release. A replacement
        // result at this position must not inherit a previous query's press.
        let mut row_id = [0u8; 20];
        row_id[..4].copy_from_slice(b"srch");
        row_id[4..12].copy_from_slice(&revision.to_le_bytes());
        row_id[12..].copy_from_slice(&(position as u64).to_le_bytes());

        let on_intent = Rc::new(on_intent);
        let on_pick = Rc::clone(&on_intent);
        PaperRow::new(row_id, active)
            .disabled(disabled)
            .h(layout.row_height())
            .w_full()
            .child(VisualIconSlot::new(icon).size(MD).color(ink.icon).dimmed(disabled))
            .child(body)
            .when_some(save_star, |row, save| {
                let on_star = Rc::clone(&on_intent);
                let tip: gpui::SharedString = save.label.into();
                let star_color = if save.saved { theme.colors.star } else { ink.icon };
                row.child(
                    div()
                        .id(("palette-row-star-wrap", position))
                        .flex_none()
                        .role(gpui::Role::Button)
                        .aria_label(save.label)
                        .tooltip(move |_, cx| {
                            let text = tip.clone();
                            cx.new(|_| HistoryTip(text)).into()
                        })
                        .child(
                            IconButton::tool(("palette-row-star", position), "star")
                                .color(star_color)
                                .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    on_star(&PaletteIntent::ToggleSavedSearchRow { position, revision }, window, cx);
                                }),
                        ),
                )
            })
            .children(keys.trailing)
            .on_click(move |_, window, cx| on_pick(&PaletteIntent::Pick { position, revision }, window, cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::color::ColorOverrides;

    fn segs(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    fn contrast_distance(color: Hsla, bg: Hsla) -> f32 {
        let fg = Rgba::from(color);
        let bg = Rgba::from(bg);
        let r = bg.r + (fg.r - bg.r) * fg.a;
        let g = bg.g + (fg.g - bg.g) * fg.a;
        let b = bg.b + (fg.b - bg.b) * fg.a;
        (r - bg.r).abs() + (g - bg.g).abs() + (b - bg.b).abs()
    }

    #[test]
    fn desktop_long_ancestor_path_preserves_root_and_nearest_parents() {
        let deep = segs(&["Engineering", "Frontend", "Desktop", "Paper Redesign", "Search Overlay", "Result Rows"]);
        let compact = compact_ancestors(&deep, 52, false);
        assert_eq!(compact.text, "Engineering › … › Search Overlay › Result Rows");
        assert!(display_columns(&compact.text) <= 52);
        let elided = compact.elided.as_ref().expect("middle elision marker");
        assert_eq!(&compact.text[elided.clone()], "…");
        let parent = compact.immediate_parent.as_ref().expect("immediate parent span");
        assert_eq!(&compact.text[parent.clone()], "Result Rows");
        assert_eq!(compact.separators.len(), 3);
        for sep in &compact.separators {
            assert_eq!(&compact.text[sep.clone()], " › ");
        }
    }

    #[test]
    fn template_notice_shares_the_search_column_boundaries() {
        for (text, limit, expected) in [
            ("", 0, ""),
            ("A", 0, ""),
            ("A", 1, "A"),
            ("AB", 1, "…"),
            ("文", 1, "…"),
            ("文", 2, "文"),
            ("，。", 3, "，…"),
            ("，。", 4, "，。"),
            ("a  ", 3, "a  "),
            ("a  文", 4, "a…"),
            ("e\u{301}甲", 2, "e\u{301}…"),
            ("👨‍👩‍👧‍👦甲", 3, "👨‍👩‍👧‍👦…"),
        ] {
            assert_eq!(clip_columns(text, limit), expected, "{text:?} at {limit}");
        }
    }

    #[test]
    fn long_cjk_and_giant_segments_compact_within_column_budget_with_ellipsis() {
        let cjk = segs(&["工作空间", "产品设计", "桌面端重构", "搜索体验", "结果列表"]);
        let compact = compact_ancestors(&cjk, 34, false);
        assert_eq!(compact.text, "工作空间 › … › 搜索体验 › 结果列表");
        assert!(display_columns(&compact.text) <= 34);

        let narrow = compact_ancestors(&cjk, 24, true);
        assert_eq!(narrow.text, "… › 结果列表");
        assert!(display_columns(&narrow.text) <= 24);

        let giant = segs(&["VeryLongTopLevelWorkspaceFolderName", "Middle", "ImmediateParentNodeTitleThatExceedsLimit"]);
        let clipped = compact_ancestors(&giant, 42, false);
        assert!(display_columns(&clipped.text) <= 42);
        assert!(clipped.text.contains(" › … › "));
        assert!(clipped.text.ends_with('…'));

        let emoji = segs(&[&format!("{}tail", "👩‍💻".repeat(12))]);
        let emoji_clipped = compact_ancestors(&emoji, 13, false);
        assert_eq!(emoji_clipped.text, format!("{}…", "👩‍💻".repeat(6)));
    }

    #[test]
    fn literal_separator_inside_segment_and_blank_ancestors_stay_intact() {
        let with_sep = segs(&["Design › v2", "", "  \n  ", "Notes\nSecondLine"]);
        let compact = compact_ancestors(&with_sep, 40, false);
        assert_eq!(compact.text, "Design › v2 › Notes");
        assert_eq!(compact.separators.len(), 1);
        let sep = &compact.separators[0];
        assert_eq!(&compact.text[sep.clone()], " › ");
        assert_eq!(&compact.text[..sep.start], "Design › v2");
        assert_eq!(&compact.text[sep.end..], "Notes");
    }

    #[test]
    fn match_ranges_handle_multi_word_overlap_cjk_and_unicode_case_expansion() {
        let terms = segs(&["pro", "ject", "note"]);
        let ranges = find_match_ranges("Project Notes", &terms);
        assert_eq!(ranges, vec![0..7, 8..12]);
        assert_eq!(&"Project Notes"[ranges[0].clone()], "Project");
        assert_eq!(&"Project Notes"[ranges[1].clone()], "Note");

        let cjk = find_match_ranges("关于另外一件事", &segs(&["另外"]));
        assert_eq!(cjk.len(), 1);
        assert_eq!(&"关于另外一件事"[cjk[0].clone()], "另外");

        // Turkish dotted İ expands in UTF-8 length when lowercased; ranges stay char-boundary safe.
        let turkish = "İstanbul Search";
        let t_ranges = find_match_ranges(turkish, &segs(&["search", "i"]));
        assert_eq!(t_ranges.len(), 2);
        assert_eq!(&turkish[t_ranges[0].clone()], "İ");
        assert_eq!(&turkish[t_ranges[1].clone()], "Search");
    }

    #[test]
    fn late_match_in_long_bullet_windows_excerpt_around_hit() {
        let prefix = "alpha ".repeat(24);
        let long_label = format!("{prefix}saffron4701 trailing context");
        let (excerpt, hits) = title_excerpt(&long_label, &segs(&["saffron4701"]), 48);
        assert!(excerpt.starts_with('…'));
        assert_eq!(hits.len(), 1);
        assert_eq!(&excerpt[hits[0].clone()], "saffron4701");
    }

    #[test]
    fn continuation_hit_survives_the_preview_boundary_and_a_second_projection() {
        let word = "saffron-very-long-4701";
        let terms = segs(&[word]);
        for prefix in ["x", "İ", "👩‍💻"] {
            for count in [MAX_TITLE_GRAPHEMES - word.len(), 108] {
                let raw = format!("Title\n{}{word} tail", prefix.repeat(count));
                let label = result_label(&raw, &terms);
                assert!(label.contains(word), "lost the tail of the match: {label}");
                let (text, hits) = title_excerpt(&label, &terms, 48);
                assert_eq!(hits.len(), 1, "{text}");
                assert_eq!(&text[hits[0].clone()], word);
                assert!(display_columns(&text[..hits[0].end]) <= 48);
            }
        }
    }

    #[test]
    fn command_deep_hit_keeps_one_cluster_at_the_preview_boundary_only_when_present() {
        let terms = segs(&["归档"]);
        for (heading, marker) in [("", ""), ("标题\n", "…")] {
            for count in [117, 118, 119] {
                for (cluster, tail) in [("文", "甲"), ("e\u{301}", "👨‍👩‍👧‍👦"), ("👨‍👩‍👧‍👦", "e\u{301}"), ("文", "")]
                {
                    let prefix = cluster.repeat(count);
                    let raw = format!("{heading}{prefix}归档{tail}");
                    let label = command_result_label(&raw, &terms);
                    let fits = count + 2 + usize::from(!marker.is_empty()) + usize::from(!tail.is_empty()) <= 120;
                    let expected =
                        if fits { format!("{marker}{prefix}归档{tail}") } else { format!("…{}归档{tail}", cluster.repeat(8)) };
                    assert_eq!(label, expected);
                    if tail.is_empty() {
                        assert_eq!(label, result_label(&raw, &terms));
                    }
                    let (text, hits) = command_title_excerpt(label, &terms, 12);
                    assert_eq!(&text[hits[0].end..], tail);
                    assert!(display_columns(&text) <= 12);
                }
            }
        }
        let prefix = "文".repeat(118);
        assert_eq!(result_label(&format!("{prefix}归档甲"), &terms), format!("{prefix}归档…"));
    }

    #[test]
    fn best_line_respects_query_terms_without_losing_the_normal_page_name() {
        let plain = "\n  Agenda \n  Lunch time \n  Check TRAIN time \n  Train time later";
        assert_eq!(result_label(plain, &[]), "Agenda");
        assert_eq!(result_label(plain, &segs(&["elsewhere"])), "Agenda");
        assert_eq!(result_label(plain, &segs(&["time", "train"])), "…Check TRAIN time");
        assert_eq!(result_label(plain, &segs(&["agenda", "lunch"])), "Agenda");
    }

    #[test]
    fn title_lane_keeps_late_cjk_hits_and_graphemes_visible_in_each_width() {
        for cols in [12, 22, 44] {
            let label = format!("标题\n{}车票明细", "👩‍💻".repeat(48));
            let (excerpt, hits) = title_excerpt(&label, &segs(&["车票"]), cols);
            assert!(excerpt.starts_with('…'));
            assert_eq!(&excerpt[hits[0].clone()], "车票");
            assert!(display_columns(&excerpt[..hits[0].end]) <= cols);
            assert!(!excerpt.contains("…\u{200d}"));
        }
    }

    #[test]
    fn highlights_cover_whole_clusters_and_the_last_expanding_letter() {
        for (text, needle, expected) in
            [("Aİx", "ai", "Aİ"), ("e\u{301}clair", "e", "e\u{301}"), ("👩‍💻 project", "💻", "👩‍💻"), ("ΟΣ", "ος", "ΟΣ")]
        {
            let hits = find_match_ranges(text, &segs(&[needle]));
            assert_eq!(&text[hits[0].clone()], expected);
        }
    }

    #[test]
    fn path_highlights_are_sorted_non_overlapping_and_valid_boundaries() {
        let deep = segs(&["Workspace", "2026", "Engineering", "Paper", "Search"]);
        let compact = compact_ancestors(&deep, 36, false);
        let ink = RowInk::resolve(Theme::light(), SearchResultKind::Node { starred: false }, true, false);
        let spans = path_highlights(&compact, ink);
        let mut cursor = 0;
        for (range, _) in &spans {
            assert!(range.start >= cursor, "overlapping or unsorted span: {range:?} after {cursor}");
            assert!(range.start < range.end && range.end <= compact.text.len());
            assert!(compact.text.is_char_boundary(range.start) && compact.text.is_char_boundary(range.end));
            cursor = range.end;
        }
    }

    #[test]
    fn palette_hits_stay_legible_over_the_paper_row_in_every_builtin_theme() {
        use crate::ui::theme::color::{contrast_ratio, over};
        use crate::ui::theme::{ThemeOptions, ThemeRegistry, ACCENTS};

        let registry = ThemeRegistry::builtin();
        for entry in registry.themes() {
            let floor = if entry.id.starts_with("high-contrast") { 7. } else { 4.5 };
            for accent in std::iter::once("").chain(ACCENTS.iter().map(|(name, _, _)| *name)) {
                let theme = registry.resolve(&ThemeOptions { theme: entry.id, dark: entry.dark, accent, ..Default::default() });
                let c = theme.colors;
                for (state, bg, active) in
                    [("rest", c.bg, false), ("hover", over(c.bg, c.hover), false), ("active", over(c.bg, c.row_selected), true)]
                {
                    let ink = RowInk::resolve(theme, SearchResultKind::Node { starred: false }, active, false);
                    let command = MatchInk::resolve(theme, active, false);
                    assert_eq!(command.hit, ink.hit);
                    assert!(contrast_ratio(command.quiet, bg) >= floor, "{} {accent} {state}: command", entry.id);
                    if contrast_ratio(c.muted, bg) >= floor && (active || contrast_ratio(c.muted, over(c.bg, c.hover)) >= floor) {
                        assert_eq!(command.quiet, c.muted);
                    }
                    let mark = ink.hit.background_color.unwrap();
                    let text = ink.hit.color.unwrap();
                    let ratio = contrast_ratio(text, over(bg, mark));
                    assert!(ratio >= floor, "{} {accent} {state}: hit {ratio:.2}", entry.id);
                    assert!(contrast_ratio(ink.detail, bg) >= floor, "{} {accent} {state}: detail", entry.id);
                    assert!(mark.a > 0. && mark.a <= c.search_hit.a);
                    if !theme.dark {
                        assert_eq!((text, mark), (c.text, c.search_hit));
                    }
                }
            }
        }
    }

    #[test]
    fn keyboard_selection_lifts_ink_hierarchy_in_light_dark_and_custom_themes() {
        let (ov, errors) = ColorOverrides::parse([("bg", "#faf6ee"), ("text", "#2b241d"), ("muted", "#786e62"), ("faint", "#b5ab9e")]);
        assert!(errors.is_empty());
        let mut paper = Theme::light();
        paper.colors = crate::ui::theme::Colors::derive(false, &ov);

        for theme in [Theme::light(), Theme::dark(), paper] {
            let bg = theme.colors.bg;
            let resting = RowInk::resolve(theme, SearchResultKind::Node { starred: false }, false, false);
            let active = RowInk::resolve(theme, SearchResultKind::Node { starred: false }, true, false);
            let starred = RowInk::resolve(theme, SearchResultKind::Node { starred: true }, false, false);
            let disabled = RowInk::resolve(theme, SearchResultKind::Node { starred: false }, true, true);

            // Resting hierarchy: separator < ancestor < immediate parent < title.
            assert!(contrast_distance(resting.path_separator, bg) < contrast_distance(resting.path_ancestor, bg));
            assert!(contrast_distance(resting.path_ancestor, bg) < contrast_distance(resting.path_parent, bg));
            assert!(contrast_distance(resting.path_parent, bg) < contrast_distance(resting.title, bg));

            // Keyboard selection lifts path and auxiliary ink while preserving strict hierarchy.
            assert!(contrast_distance(active.path_separator, bg) > contrast_distance(resting.path_separator, bg));
            assert!(contrast_distance(active.path_ancestor, bg) > contrast_distance(resting.path_ancestor, bg));
            assert!(contrast_distance(active.path_parent, bg) > contrast_distance(resting.path_parent, bg));
            assert!(contrast_distance(active.path_separator, bg) < contrast_distance(active.path_ancestor, bg));
            assert!(contrast_distance(active.path_ancestor, bg) < contrast_distance(active.path_parent, bg));
            assert!(contrast_distance(active.path_parent, bg) < contrast_distance(active.title, bg));

            // Weight & match emphasis step up cleanly on keyboard selection.
            assert_eq!(resting.title_weight, FontWeight::NORMAL);
            assert_eq!(active.title_weight, FontWeight::SEMIBOLD);
            assert_eq!(resting.hit.font_weight, Some(FontWeight::SEMIBOLD));
            assert_eq!(active.hit.font_weight, Some(FontWeight::BOLD));
            assert!(resting.hit.underline.is_none());
            assert!(active.hit.underline.is_some());

            // Icon states: starred rests in star ink, active moves to accent, disabled stays faint.
            assert_eq!(starred.icon, theme.colors.star);
            assert_eq!(active.icon, theme.colors.accent);
            assert_eq!(disabled.title, theme.colors.faint);
            assert_eq!(disabled.path_parent, theme.colors.faint);
            assert_eq!(disabled.hit, HighlightStyle::default());
        }
    }

    #[test]
    fn column_budget_scales_between_wide_and_narrow_layouts() {
        let theme = Theme::light();
        let wide = PaletteLayout::measure(gpui::size(px(1280.), px(800.)), 1.);
        let narrow = PaletteLayout::measure(gpui::size(px(320.), px(600.)), 1.);
        let wide_cols = path_column_budget(wide, &theme, false);
        let narrow_cols = path_column_budget(narrow, &theme, false);
        let narrow_with_key = path_column_budget(narrow, &theme, true);
        assert!(wide_cols > narrow_cols);
        assert!(narrow_cols >= narrow_with_key);
        assert!(narrow_with_key >= 18);
    }
}
