//! Multi-segment wrapped line layout and GPUI element for rows containing folded
//! `$…$` / `$$…$$` math formulas alongside styled text and inline pills. A row at rest and
//! the same row being edited use this one layout, so opening the editor moves no glyph.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    fill, point, px, size, AnyElement, App, AvailableSpace, Bounds, Element, ElementId, Font, GlobalElementId, Hsla, InspectorElementId,
    IntoElement, LayoutId, Pixels, Point, ShapedLine, SharedString, Size, Style as LayoutStyle, TextAlign, TextRun, Window,
};
use mathglyph::MathLayout;

use crate::config::MathAlign;
use crate::text::editor::{
    leading_pill_icon, paint_pill_icon, pill_left_reserve, pill_right_reserve, AnnotationBand, PILL_CAP_PAD_X, PILL_OUTER_GAP,
};
use crate::text::rich::{self, CaretFoot, EditMap, Piece, PillSpan, MATH_SCALE};

/// Successive tokens can be slices of the same highlight. An inline
/// formula has no display bytes, but its ink must break the highlight.
#[derive(Default)]
struct LineAnnotations {
    strokes: Vec<Stroke>,
    after_math: usize,
}

struct Stroke {
    end: usize,
    x: Range<Pixels>,
    bg: Hsla,
    caps: [bool; 2],
}

impl LineAnnotations {
    fn math_boundary(&mut self) {
        self.after_math = self.strokes.len();
    }

    fn extend(&mut self, display: Range<usize>, x: Range<Pixels>, bg: Hsla, caps: [bool; 2]) {
        if x.end <= x.start {
            return;
        }
        // An overlaid search hit can separate matching slices in paint order.
        let mut previous = self.strokes[self.after_math..].iter_mut().rev();
        if let Some(last) = previous.find(|s| s.end == display.start && s.bg == bg && (s.x.end - x.start).abs() < px(0.5)) {
            last.end = display.end;
            last.x.end = x.end;
            last.caps[1] = caps[1];
        } else {
            self.strokes.push(Stroke { end: display.end, x, bg, caps });
        }
    }
}

enum LineSeg {
    Text {
        x: Pixels,
        left_pad: Pixels,
        right_pad: Pixels,
        width: Pixels,
        shaped: ShapedLine,
        disp_range: Range<usize>,
        raw_map: Vec<(usize, usize, usize)>,
        raw_range: Range<usize>,
        pills: Vec<PillSpan>,
    },
    Math {
        x: Pixels,
        width: Pixels,
        paint_offset: Point<Pixels>,
        font_size: Pixels,
        laid: Result<Option<Arc<MathLayout>>, ShapedLine>,
        raw_range: Range<usize>,
        display: bool,
    },
}

impl LineSeg {
    fn x(&self) -> Pixels {
        match self {
            Self::Text { x, .. } | Self::Math { x, .. } => *x,
        }
    }

    fn width(&self) -> Pixels {
        match self {
            Self::Text { width, .. } | Self::Math { width, .. } => *width,
        }
    }

    fn raw_range(&self) -> &Range<usize> {
        match self {
            Self::Text { raw_range, .. } | Self::Math { raw_range, .. } => raw_range,
        }
    }
}

struct VisualLine {
    y: Pixels,
    height: Pixels,
    text_y_offset: Pixels,
    raw_range: Range<usize>,
    hard_break: bool,
    segs: Vec<LineSeg>,
}

/// Laid-out multi-segment editor lines combining shaped text tokens and `MathLayout` boxes.
pub struct SegmentedLayout {
    bounds: Cell<Bounds<Pixels>>,
    wrap_width: Option<Pixels>,
    pub font_size: Pixels,
    pub line_height: Pixels,
    raw_len: usize,
    lines: Vec<VisualLine>,
}

#[derive(Clone)]
enum PreItem {
    Text {
        shaped: ShapedLine,
        disp_range: Range<usize>,
        raw_map: Vec<(usize, usize, usize)>,
        raw_range: Range<usize>,
        pills: Vec<PillSpan>,
        left_pad: Pixels,
        right_pad: Pixels,
    },
    InlineMath {
        laid: Result<Option<Arc<MathLayout>>, ShapedLine>,
        raw_range: Range<usize>,
        width: Pixels,
        ascent: Pixels,
        depth: Pixels,
        font_size: Pixels,
    },
    DisplayMath {
        laid: Result<Option<Arc<MathLayout>>, ShapedLine>,
        raw_range: Range<usize>,
        math_width: Pixels,
        height: Pixels,
        font_size: Pixels,
    },
    Newline {
        raw_offset: usize,
    },
}

/// Warning icons that follow the formulas they are about.
#[derive(Default)]
struct Badges {
    size: Size<Pixels>,
    items: Vec<(usize, AnyElement)>,
}

impl Badges {
    /// The room kept after the formula at `raw_start`, if it has a badge.
    fn reserve(&self, raw_start: usize, display: bool) -> Pixels {
        match self.items.iter().any(|(start, _)| *start == raw_start) {
            true => self.size.width + if display { px(6.) } else { px(1.) },
            false => px(0.),
        }
    }
}

/// Caret boundary nearest `x` in `shaped`. GPUI's `closest_index_for_x` returns the
/// line's end for any `x` past the first glyph of a one-glyph multi-byte line (a lone
/// CJK token here), which pushed the caret one character to the right.
fn closest_caret_index(shaped: &ShapedLine, x: Pixels) -> usize {
    let glyphs = shaped.runs.iter().flat_map(|r| r.glyphs.iter()).map(|g| (g.index, g.position.x));
    let mut best = (0, x.abs());
    for (ix, gx) in glyphs.chain(std::iter::once((shaped.len, shaped.width))) {
        let d = (gx - x).abs();
        if d < best.1 {
            best = (ix, d);
        }
    }
    best.0
}

fn slice_raw_map(map: &[(usize, usize, usize)], range: &Range<usize>) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    for &(d, r, len) in map {
        let a = d.max(range.start);
        let b = (d + len).min(range.end);
        if a < b {
            out.push((a - range.start, r + (a - d), b - a));
        }
    }
    out
}

fn effective_text_raw_range(raw_map: &[(usize, usize, usize)], disp_range: &Range<usize>, edit_map: &EditMap) -> Range<usize> {
    let mut start = raw_map.first().map_or(0, |&(_, r, _)| r);
    let mut end = raw_map.last().map_or(start, |&(_, r, len)| r + len);
    if let Some(link) = edit_map.atom_opening_in_display(disp_range) {
        start = start.min(link.start);
    }
    if let Some(link) = edit_map.atom_closing_in_display(disp_range) {
        end = end.max(link.end);
    }
    start..end
}

/// A wrap token before shaping: its range in the text and the room its pill caps need.
struct Token {
    range: Range<usize>,
    pills: Vec<PillSpan>,
    left_pad: Pixels,
    right_pad: Pixels,
}

/// Shape `tokens` in the context of their neighbours, as an ordinary row is shaped, then cut the
/// line at the token edges. Shaped one by one, tokens lose kerning, and a pair of Chinese
/// punctuation marks the font closes up in an ordinary row stands wide apart. Only the gap
/// around a pill separates text.
fn shape_tokens(text: &str, runs: &[TextRun], tokens: &[Token], font_size: Pixels, window: &Window) -> Vec<ShapedLine> {
    let mut out = Vec::with_capacity(tokens.len());
    let joined = |a: &Token, b: &Token| a.right_pad == px(0.) && b.left_pad == px(0.) && a.pills.is_empty() == b.pills.is_empty();
    for group in tokens.chunk_by(joined) {
        let range = group[0].range.start..group[group.len() - 1].range.end;
        let line = SharedString::from(text[range.clone()].to_string());
        let shaped = window.text_system().shape_line(line, font_size, &rich::slice_runs(runs, range.clone()), None);
        let mut cursor = shaped.cursor();
        out.extend(group.iter().map(|token| cursor.take_until(token.range.end - range.start)));
    }
    out
}

/// Measure the same shaped tokens and resolved math boxes used by the actual
/// segmented row. The height-map predictor uses this only for formula rows.
#[allow(clippy::too_many_arguments)]
pub fn measure_formula_row(
    pieces: &[Piece],
    map: &EditMap,
    raw_len: usize,
    font: &Font,
    font_size: Pixels,
    line_height: Pixels,
    wrap_width: Pixels,
    badge_size: Size<Pixels>,
    window: &Window,
) -> Pixels {
    let items = pieces
        .iter()
        .filter_map(|piece| match piece {
            Piece::Math { raw_range, source, layout, diagnostics, .. }
                if !diagnostics.is_empty() || (layout.is_none() && !source.trim().is_empty()) =>
            {
                Some((raw_range.start, gpui::div().into_any_element()))
            }
            _ => None,
        })
        .collect();
    let badges = Badges { size: badge_size, items };
    let pre = build_pre_items(pieces, map, font, font_size, line_height, &badges, window);
    // Alignment changes only x positions, not the wrapping or height.
    SegmentedLayout::build(&pre, map, raw_len, font, font_size, line_height, MathAlign::Center, Some(wrap_width), window).size().height
}

fn build_pre_items(
    pieces: &[Piece],
    edit_map: &EditMap,
    font: &Font,
    font_size: Pixels,
    line_height: Pixels,
    badges: &Badges,
    window: &Window,
) -> Vec<PreItem> {
    let mfs = f32::from(font_size) * MATH_SCALE;
    let mut items = Vec::new();
    let mut global_disp = 0usize;
    for piece in pieces {
        match piece {
            Piece::Text { text, runs, map, pills, .. } => {
                let mut part_start = 0usize;
                let mut iter = text.match_indices('\n').map(|(i, _)| (i, true)).chain(std::iter::once((text.len(), false)));
                for (part_end, has_nl) in &mut iter {
                    let part = part_start..part_end;
                    if !part.is_empty() {
                        let part_pills = rich::slice_pills(pills, part.clone());
                        let tokens: Vec<Token> = rich::tokens_preserving_pills(&text[part.clone()], &part_pills)
                            .into_iter()
                            .map(|rel| {
                                let range = (part.start + rel.start)..(part.start + rel.end);
                                let pills = rich::slice_pills(pills, range.clone());
                                Token {
                                    left_pad: pill_left_reserve(&pills, font_size),
                                    right_pad: pill_right_reserve(&pills, range.len()),
                                    pills,
                                    range,
                                }
                            })
                            .collect();
                        let shaped = shape_tokens(text, runs, &tokens, font_size, window);
                        for (tok, shaped) in tokens.into_iter().zip(shaped) {
                            let disp_range = (global_disp + tok.range.start)..(global_disp + tok.range.end);
                            let raw_map = slice_raw_map(map, &tok.range);
                            let raw_range = effective_text_raw_range(&raw_map, &disp_range, edit_map);
                            items.push(PreItem::Text {
                                shaped,
                                disp_range,
                                raw_map,
                                raw_range,
                                pills: tok.pills,
                                left_pad: tok.left_pad,
                                right_pad: tok.right_pad,
                            });
                        }
                    }
                    if has_nl {
                        let nl_raw = map
                            .iter()
                            .find(|&&(d, _, len)| part_end >= d && part_end < d + len)
                            .map(|&(d, r, _)| r + (part_end - d))
                            .unwrap_or_else(|| map.last().map_or(0, |&(_, r, len)| r + len));
                        items.push(PreItem::Newline { raw_offset: nl_raw });
                        part_start = part_end + 1;
                    }
                }
                global_disp += text.len();
            }
            Piece::Math { source, display, raw_range, layout, font_choice, .. } => {
                let laid = if layout.is_none() && source.trim().is_empty() {
                    Ok(None)
                } else {
                    let resolved = layout.clone().or_else(|| rich::layout_math_with_font(source, *display, *font_choice).ok());
                    match resolved {
                        Some(l) => Ok(Some(l)),
                        None => Err({
                            let fallback_str = source.replace(['\n', '\r'], " ");
                            let run = TextRun {
                                len: fallback_str.len(),
                                font: font.clone(),
                                color: gpui::red(),
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            };
                            window.text_system().shape_line(SharedString::from(fallback_str), px(mfs), &[run], None)
                        }),
                    }
                };
                let badge = badges.reserve(raw_range.start, *display);
                match laid {
                    Ok(Some(laid)) if *display => {
                        let math_width = px(laid.width * mfs) + badge;
                        let height = (px(laid.total_height() * mfs) + px(8.)).max(line_height);
                        items.push(PreItem::DisplayMath {
                            laid: Ok(Some(laid)),
                            raw_range: raw_range.clone(),
                            math_width,
                            height,
                            font_size: px(mfs),
                        });
                    }
                    Ok(Some(laid)) => {
                        items.push(PreItem::InlineMath {
                            width: px(laid.width * mfs) + px(2.) + badge,
                            ascent: px(laid.height * mfs),
                            depth: px(laid.depth * mfs),
                            laid: Ok(Some(laid)),
                            raw_range: raw_range.clone(),
                            font_size: px(mfs),
                        });
                    }
                    Ok(None) if *display => {
                        items.push(PreItem::DisplayMath {
                            laid: Ok(None),
                            raw_range: raw_range.clone(),
                            math_width: px(48.),
                            height: line_height + px(8.),
                            font_size: px(mfs),
                        });
                    }
                    Ok(None) => {
                        items.push(PreItem::InlineMath {
                            width: px(20.),
                            ascent: line_height * 0.72,
                            depth: line_height * 0.16,
                            laid: Ok(None),
                            raw_range: raw_range.clone(),
                            font_size: px(mfs),
                        });
                    }
                    Err(shaped) => {
                        if *display {
                            let math_width = shaped.width + badge;
                            let height = (shaped.ascent + shaped.descent + px(8.)).max(line_height);
                            items.push(PreItem::DisplayMath {
                                laid: Err(shaped),
                                raw_range: raw_range.clone(),
                                math_width,
                                height,
                                font_size: px(mfs),
                            });
                        } else {
                            items.push(PreItem::InlineMath {
                                width: shaped.width + px(2.) + badge,
                                ascent: shaped.ascent,
                                depth: shaped.descent,
                                laid: Err(shaped),
                                raw_range: raw_range.clone(),
                                font_size: px(mfs),
                            });
                        }
                    }
                }
            }
        }
    }
    items
}

enum PendingSeg {
    Text {
        x: Pixels,
        left_pad: Pixels,
        right_pad: Pixels,
        width: Pixels,
        shaped: ShapedLine,
        disp_range: Range<usize>,
        raw_map: Vec<(usize, usize, usize)>,
        raw_range: Range<usize>,
        pills: Vec<PillSpan>,
    },
    InlineMath {
        x: Pixels,
        width: Pixels,
        ascent: Pixels,
        depth: Pixels,
        font_size: Pixels,
        laid: Result<Option<Arc<MathLayout>>, ShapedLine>,
        raw_range: Range<usize>,
    },
}

impl PendingSeg {
    fn raw_range(&self) -> &Range<usize> {
        match self {
            Self::Text { raw_range, .. } | Self::InlineMath { raw_range, .. } => raw_range,
        }
    }
}

impl SegmentedLayout {
    #[allow(clippy::too_many_arguments)]
    fn build(
        pre: &[PreItem],
        edit_map: &EditMap,
        raw_len: usize,
        font: &Font,
        font_size: Pixels,
        line_height: Pixels,
        math_align: MathAlign,
        wrap_width: Option<Pixels>,
        window: &Window,
    ) -> Self {
        let ref_run =
            TextRun { len: 1, font: font.clone(), color: gpui::black(), background_color: None, underline: None, strikethrough: None };
        let ref_line = window.text_system().shape_line(" ".into(), font_size, &[ref_run], None);
        let base_from_top = (line_height - ref_line.ascent - ref_line.descent) * 0.5 + ref_line.ascent;
        let base_from_bottom = line_height - base_from_top;

        let mut lines: Vec<VisualLine> = Vec::new();
        let mut cur_y = px(0.);
        let mut cur_x = px(0.);
        let mut pending: Vec<PendingSeg> = Vec::new();
        let mut line_raw_start: usize = 0;
        let mut has_open_logical_line = true;
        let mut just_closed_display_math_end: Option<usize> = None;

        let flush_pending = |pending: &mut Vec<PendingSeg>,
                             lines: &mut Vec<VisualLine>,
                             cur_y: &mut Pixels,
                             cur_x: &mut Pixels,
                             raw_start: usize,
                             raw_end_override: Option<usize>,
                             hard_break: bool| {
            let mut extra_above = px(0.);
            let mut extra_below = px(0.);
            for seg in pending.iter() {
                if let PendingSeg::InlineMath { ascent, depth, .. } = seg {
                    extra_above = extra_above.max((*ascent - base_from_top).max(px(0.)));
                    extra_below = extra_below.max((*depth - base_from_bottom).max(px(0.)));
                }
            }
            let height = line_height + extra_above + extra_below;
            let baseline_y = extra_above + base_from_top;
            let seg_start = pending.first().map_or(raw_start, |s| s.raw_range().start.min(raw_start));
            let seg_end = pending.last().map_or(seg_start, |s| s.raw_range().end);
            let raw_end = raw_end_override.map_or(seg_end, |e| e.max(seg_end));
            let segs = std::mem::take(pending)
                .into_iter()
                .map(|s| match s {
                    PendingSeg::Text { x, left_pad, right_pad, width, shaped, disp_range, raw_map, raw_range, pills } => {
                        LineSeg::Text { x, left_pad, right_pad, width, shaped, disp_range, raw_map, raw_range, pills }
                    }
                    PendingSeg::InlineMath { x, width, ascent, font_size, laid, raw_range, .. } => LineSeg::Math {
                        x,
                        width,
                        paint_offset: point(x + px(1.), *cur_y + baseline_y - ascent),
                        font_size,
                        laid,
                        raw_range,
                        display: false,
                    },
                })
                .collect();
            lines.push(VisualLine { y: *cur_y, height, text_y_offset: extra_above, raw_range: seg_start..raw_end, hard_break, segs });
            *cur_y += height;
            *cur_x = px(0.);
        };

        for item in pre {
            match item {
                PreItem::Newline { raw_offset } => {
                    if just_closed_display_math_end == Some(*raw_offset) {
                        just_closed_display_math_end = None;
                        line_raw_start = raw_offset + 1;
                        has_open_logical_line = true;
                        continue;
                    }
                    just_closed_display_math_end = None;
                    flush_pending(&mut pending, &mut lines, &mut cur_y, &mut cur_x, line_raw_start, Some(*raw_offset), true);
                    line_raw_start = raw_offset + 1;
                    has_open_logical_line = true;
                }
                PreItem::DisplayMath { laid, raw_range, math_width, height, font_size } => {
                    if !pending.is_empty() {
                        flush_pending(&mut pending, &mut lines, &mut cur_y, &mut cur_x, line_raw_start, Some(raw_range.start), true);
                        line_raw_start = raw_range.start;
                    }
                    let x = match (math_align, wrap_width) {
                        (MathAlign::Center, Some(avail)) => ((avail - *math_width) * 0.5).max(px(0.)),
                        _ => px(0.),
                    };
                    let start = line_raw_start.min(raw_range.start);
                    lines.push(VisualLine {
                        y: cur_y,
                        height: *height,
                        text_y_offset: (*height - line_height) * 0.5,
                        raw_range: start..raw_range.end,
                        hard_break: true,
                        segs: vec![LineSeg::Math {
                            x,
                            width: *math_width,
                            paint_offset: point(x, cur_y + px(4.)),
                            font_size: *font_size,
                            laid: laid.clone(),
                            raw_range: raw_range.clone(),
                            display: true,
                        }],
                    });
                    cur_y += *height;
                    cur_x = px(0.);
                    line_raw_start = raw_range.end;
                    has_open_logical_line = false;
                    just_closed_display_math_end = Some(raw_range.end);
                }
                PreItem::InlineMath { laid, raw_range, width, ascent, depth, font_size } => {
                    just_closed_display_math_end = None;
                    has_open_logical_line = true;
                    if let Some(avail) = wrap_width {
                        if !pending.is_empty() && cur_x + *width > avail {
                            let prev_end = pending.last().map(|s| s.raw_range().end);
                            flush_pending(&mut pending, &mut lines, &mut cur_y, &mut cur_x, line_raw_start, prev_end, false);
                            line_raw_start = prev_end.unwrap_or(raw_range.start);
                        }
                    }
                    let x = cur_x;
                    cur_x += *width;
                    pending.push(PendingSeg::InlineMath {
                        x,
                        width: *width,
                        ascent: *ascent,
                        depth: *depth,
                        font_size: *font_size,
                        laid: laid.clone(),
                        raw_range: raw_range.clone(),
                    });
                }
                PreItem::Text { shaped, disp_range, raw_map, raw_range, pills, left_pad, right_pad } => {
                    just_closed_display_math_end = None;
                    has_open_logical_line = true;
                    let mut cur_shaped = shaped.clone();
                    let mut cur_disp = disp_range.clone();
                    let mut cur_map = raw_map.clone();
                    let mut cur_pills = pills.clone();
                    let mut cur_raw = raw_range.clone();
                    let mut cur_left_pad = *left_pad;
                    let mut cur_right_pad = *right_pad;

                    loop {
                        if let Some(avail) = wrap_width {
                            if !pending.is_empty() && cur_x + cur_left_pad + cur_shaped.width + cur_right_pad > avail {
                                let prev_end = pending.last().map(|s| s.raw_range().end);
                                flush_pending(&mut pending, &mut lines, &mut cur_y, &mut cur_x, line_raw_start, prev_end, false);
                                line_raw_start = prev_end.unwrap_or(cur_raw.start);
                            }
                            if pending.is_empty()
                                && cur_left_pad + cur_shaped.width + cur_right_pad > avail
                                && cur_shaped.text.chars().nth(1).is_some()
                            {
                                let full_len = cur_shaped.len();
                                let mut cut = 0usize;
                                for (idx, ch) in cur_shaped.text.char_indices() {
                                    let end = idx + ch.len_utf8();
                                    let end_pad = if end == full_len { cur_right_pad } else { px(0.) };
                                    if cur_left_pad + cur_shaped.x_for_index(end) + end_pad <= avail || cut == 0 {
                                        cut = end;
                                    } else {
                                        break;
                                    }
                                }
                                if cut > 0 && cut < full_len {
                                    let (head_shaped, tail_shaped) = cur_shaped.split_at(cut);
                                    let head_disp = cur_disp.start..(cur_disp.start + cut);
                                    let tail_disp = (cur_disp.start + cut)..cur_disp.end;
                                    let head_map = slice_raw_map(&cur_map, &(0..cut));
                                    let tail_map = slice_raw_map(&cur_map, &(cut..full_len));
                                    let head_raw = effective_text_raw_range(&head_map, &head_disp, edit_map);
                                    let tail_raw = effective_text_raw_range(&tail_map, &tail_disp, edit_map);
                                    let head_pills = rich::slice_pills(&cur_pills, 0..cut);
                                    let tail_pills = rich::slice_pills(&cur_pills, cut..full_len);
                                    let head_right_pad = pill_right_reserve(&head_pills, cut);
                                    let tail_left_pad = pill_left_reserve(&tail_pills, font_size);
                                    let tail_right_pad = pill_right_reserve(&tail_pills, full_len - cut);
                                    let w = cur_left_pad + head_shaped.width + head_right_pad;
                                    pending.push(PendingSeg::Text {
                                        x: px(0.),
                                        left_pad: cur_left_pad,
                                        right_pad: head_right_pad,
                                        width: w,
                                        shaped: head_shaped,
                                        disp_range: head_disp,
                                        raw_map: head_map,
                                        raw_range: head_raw.clone(),
                                        pills: head_pills,
                                    });
                                    flush_pending(
                                        &mut pending,
                                        &mut lines,
                                        &mut cur_y,
                                        &mut cur_x,
                                        line_raw_start,
                                        Some(head_raw.end),
                                        false,
                                    );
                                    line_raw_start = head_raw.end.min(tail_raw.start);
                                    cur_shaped = tail_shaped;
                                    cur_disp = tail_disp;
                                    cur_map = tail_map;
                                    cur_pills = tail_pills;
                                    cur_raw = tail_raw;
                                    cur_left_pad = tail_left_pad;
                                    cur_right_pad = tail_right_pad;
                                    continue;
                                }
                            }
                        }
                        let x = cur_x;
                        let w = cur_left_pad + cur_shaped.width + cur_right_pad;
                        cur_x += w;
                        pending.push(PendingSeg::Text {
                            x,
                            left_pad: cur_left_pad,
                            right_pad: cur_right_pad,
                            width: w,
                            shaped: cur_shaped,
                            disp_range: cur_disp,
                            raw_map: cur_map,
                            raw_range: cur_raw,
                            pills: cur_pills,
                        });
                        break;
                    }
                }
            }
        }

        if !pending.is_empty() || has_open_logical_line || lines.is_empty() {
            flush_pending(&mut pending, &mut lines, &mut cur_y, &mut cur_x, line_raw_start, Some(raw_len), false);
        } else if let Some(last) = lines.last_mut() {
            last.raw_range.end = last.raw_range.end.max(raw_len);
        }

        Self { bounds: Cell::new(Bounds::default()), wrap_width, font_size, line_height, raw_len, lines }
    }

    pub fn bounds(&self) -> Bounds<Pixels> {
        self.bounds.get()
    }

    fn size(&self) -> Size<Pixels> {
        let total_h = self.lines.last().map_or(self.line_height, |l| l.y + l.height);
        let max_w = self
            .wrap_width
            .unwrap_or_else(|| self.lines.iter().filter_map(|l| l.segs.last().map(|s| s.x() + s.width())).fold(px(0.), Pixels::max));
        size(max_w, total_h)
    }

    fn line_index_for_raw(&self, raw_ix: usize) -> usize {
        self.lines.iter().rposition(|l| l.raw_range.start <= raw_ix).unwrap_or(0)
    }

    fn line_x_for_raw(&self, line: &VisualLine, raw_ix: usize, map: &EditMap) -> (Pixels, Pixels, Pixels) {
        if line.segs.is_empty() {
            return (px(0.), line.y + line.text_y_offset, self.line_height);
        }
        for (idx, seg) in line.segs.iter().enumerate() {
            let next_start = line.segs.get(idx + 1).map(|s| s.raw_range().start);
            let claims = next_start.is_none_or(|ns| raw_ix < ns) || raw_ix <= seg.raw_range().end;
            if !claims {
                continue;
            }
            match seg {
                LineSeg::Text { x, left_pad, width, shaped, disp_range, raw_range, .. } => {
                    let px_x = if raw_ix <= raw_range.start {
                        *x
                    } else if raw_ix >= raw_range.end {
                        *x + *width
                    } else {
                        let disp = map.to_display(raw_ix).clamp(disp_range.start, disp_range.end);
                        *x + *left_pad + shaped.x_for_index(disp - disp_range.start)
                    };
                    return (px_x, line.y + line.text_y_offset, self.line_height);
                }
                LineSeg::Math { x, width, raw_range, display, .. } => {
                    let (y, h) = if *display { (line.y, line.height) } else { (line.y + line.text_y_offset, self.line_height) };
                    let px_x = if raw_ix <= raw_range.start {
                        *x
                    } else if raw_ix >= raw_range.end || raw_range.is_empty() {
                        *x + *width
                    } else {
                        let frac = (raw_ix - raw_range.start) as f32 / raw_range.len() as f32;
                        *x + *width * frac
                    };
                    return (px_x, y, h);
                }
            }
        }
        let last = line.segs.last().expect("non-empty segs");
        (last.x() + last.width(), line.y + line.text_y_offset, self.line_height)
    }

    pub fn position_for_raw(&self, raw_ix: usize, map: &EditMap) -> Option<(Point<Pixels>, Pixels)> {
        let bounds = self.bounds.get();
        let raw_ix = raw_ix.min(self.raw_len);
        let line = self.lines.get(self.line_index_for_raw(raw_ix))?;
        let (x, y, h) = self.line_x_for_raw(line, raw_ix, map);
        Some((point(bounds.origin.x + x, bounds.origin.y + y), h))
    }

    fn line_content_start(line: &VisualLine) -> usize {
        line.segs.first().map_or(line.raw_range.start, |seg| seg.raw_range().start)
    }

    fn line_content_end(line: &VisualLine) -> usize {
        line.segs.last().map_or(line.raw_range.end, |seg| seg.raw_range().end)
    }

    /// Horizontal window-space span `(x0, x1)` of non-empty `range` on `self.lines[line_ix]`,
    /// or `None` when `range` does not cover `line_ix`.
    ///
    /// Soft-wrap boundaries are decided by visible segment content (`segs`) rather than hidden
    /// delimiters, so a selection ending on closing markers right before a soft wrap stays at the
    /// upper line's glyph end instead of filling trailing whitespace or spilling onto the next line.
    fn line_selection_x(&self, line_ix: usize, range: &Range<usize>, map: &EditMap, bounds: Bounds<Pixels>) -> Option<(Pixels, Pixels)> {
        let s = range.start.min(self.raw_len);
        let e = range.end.min(self.raw_len);
        if s >= e {
            return None;
        }
        let line = self.lines.get(line_ix)?;
        let prev = line_ix.checked_sub(1).and_then(|p| self.lines.get(p));
        let next = self.lines.get(line_ix + 1);
        let content_start = Self::line_content_start(line);
        let content_end = Self::line_content_end(line);
        let prev_soft = prev.is_some_and(|p| !p.hard_break);
        let next_soft = !line.hard_break && next.is_some();
        let prev_has_nl = prev.is_some_and(|p| p.hard_break && p.raw_range.end < line.raw_range.start);
        let next_has_nl = line.hard_break && next.is_some_and(|n| line.raw_range.end < n.raw_range.start);

        if let Some(p) = prev {
            if prev_soft {
                if e <= content_start {
                    return None;
                }
            } else if prev_has_nl {
                if e < line.raw_range.start {
                    return None;
                }
            } else if e <= content_start.max(p.raw_range.end) {
                return None;
            }
        }

        if let Some(n) = next {
            let next_c_start = Self::line_content_start(n);
            if next_soft {
                if s >= content_end && e > next_c_start {
                    return None;
                }
            } else if next_has_nl {
                if s > line.raw_range.end || (s == line.raw_range.end && e < n.raw_range.start) {
                    return None;
                }
            } else if s >= content_end && e > next_c_start {
                return None;
            }
        }

        let started_on_prev = match prev {
            None => false,
            Some(p) if prev_soft => s < Self::line_content_end(p),
            Some(p) if prev_has_nl => s <= p.raw_range.end,
            Some(p) => s < Self::line_content_end(p),
        };
        let continues_to_next = match next {
            None => false,
            Some(n) if next_soft => e > Self::line_content_start(n),
            Some(n) if next_has_nl => e >= n.raw_range.start,
            Some(n) => e > Self::line_content_start(n),
        };

        let x0 = if started_on_prev { bounds.left() } else { bounds.origin.x + self.line_x_for_raw(line, s, map).0 };
        let x1 = if continues_to_next { bounds.right() } else { bounds.origin.x + self.line_x_for_raw(line, e, map).0 };
        Some((x0, x1))
    }

    fn raw_range_quads(&self, range: &Range<usize>, map: &EditMap, bounds: Bounds<Pixels>) -> Vec<Bounds<Pixels>> {
        if range.is_empty() {
            return Vec::new();
        }
        let mut quads = Vec::new();
        for (line_ix, line) in self.lines.iter().enumerate() {
            if let Some((x0, x1)) = self.line_selection_x(line_ix, range, map, bounds) {
                if x1 > x0 {
                    quads.push(Bounds::new(point(x0, bounds.origin.y + line.y), size(x1 - x0, line.height)));
                }
            }
        }
        quads
    }

    pub fn selection_bounds(&self, sel_raw: &Range<usize>, map: &EditMap) -> Option<Bounds<Pixels>> {
        let bounds = self.bounds.get();
        let mut first: Option<(usize, Pixels, Pixels)> = None;
        let mut last: Option<(usize, Pixels, Pixels)> = None;
        for line_ix in 0..self.lines.len() {
            if let Some((x0, x1)) = self.line_selection_x(line_ix, sel_raw, map, bounds) {
                if first.is_none() {
                    first = Some((line_ix, x0, x1));
                }
                last = Some((line_ix, x0, x1));
            }
        }
        let (first_ix, fx0, fx1) = first?;
        let (last_ix, _, _) = last?;
        let first_line = &self.lines[first_ix];
        let last_line = &self.lines[last_ix];
        let top = bounds.origin.y + first_line.y;
        if first_ix == last_ix {
            let left = fx0.min(fx1);
            let right = fx0.max(fx1).max(left + px(1.));
            Some(Bounds::new(point(left, top), size(right - left, first_line.height)))
        } else {
            let height = last_line.y + last_line.height - first_line.y;
            Some(Bounds::new(point(bounds.left(), top), size(bounds.size.width, height)))
        }
    }

    fn is_soft_wrapped(&self, line_ix: usize) -> bool {
        !self.lines[line_ix].hard_break && line_ix + 1 < self.lines.len()
    }

    fn line_end_raw(&self, line_ix: usize, map: &EditMap, raw_len: usize) -> usize {
        let line = &self.lines[line_ix];
        if self.is_soft_wrapped(line_ix) {
            if let Some(LineSeg::Text { shaped, raw_map, .. }) = line.segs.last() {
                let trimmed = shaped.text.trim_end().len();
                if trimmed < shaped.len() {
                    return map.snap(rich::display_to_raw(raw_map, trimmed).min(raw_len), true);
                }
            }
        }
        map.snap(line.raw_range.end.min(raw_len), true)
    }

    fn raw_for_x_on_line(&self, line_ix: usize, rel_x: Pixels, caret_snap: bool, map: &EditMap, raw_len: usize) -> usize {
        let line = &self.lines[line_ix];
        if line.segs.is_empty() {
            return map.snap(line.raw_range.start.min(raw_len), false);
        }
        let first = &line.segs[0];
        if rel_x <= first.x() {
            if line_ix == 0 && line.raw_range.start == 0 {
                return 0;
            }
            return match first {
                LineSeg::Text { disp_range, raw_map, .. } => {
                    if map.has_atom_at_display(disp_range.start) {
                        map.to_raw(disp_range.start).min(raw_len)
                    } else {
                        map.snap(rich::display_to_raw(raw_map, 0).min(raw_len), false)
                    }
                }
                LineSeg::Math { raw_range, .. } => raw_range.start.min(raw_len),
            };
        }
        for seg in &line.segs {
            if rel_x <= seg.x() + seg.width() {
                return match seg {
                    LineSeg::Math { x, width, raw_range, .. } => {
                        if rel_x - *x < *width * 0.5 {
                            raw_range.start.min(raw_len)
                        } else {
                            raw_range.end.min(raw_len)
                        }
                    }
                    LineSeg::Text { x, left_pad, shaped, disp_range, raw_map, pills, .. } => {
                        let sx = (rel_x - (*x + *left_pad)).max(px(0.));
                        let local =
                            if caret_snap { closest_caret_index(shaped, sx) } else { shaped.index_for_x(sx).unwrap_or(shaped.len()) };
                        let disp = disp_range.start + local;
                        if map.has_atom_at_display(disp) {
                            map.to_raw(disp).min(raw_len)
                        } else {
                            let mut raw = rich::display_to_raw(raw_map, local).min(raw_len);
                            raw = map.snap(raw, local > 0);
                            // A joined punctuation pair used to be two segments. At a
                            // hidden style seam (e.g. **丁**。), keep the old right affinity.
                            let joined = raw_map.len() > 1 && pills.is_empty() && rich::chinese_punctuation_seam(&shaped.text, local);
                            if local == shaped.len() || joined {
                                raw = map.skip_hidden_right(raw);
                            }
                            raw.min(raw_len)
                        }
                    }
                };
            }
        }
        self.line_end_raw(line_ix, map, raw_len)
    }

    pub fn index_for_point(&self, p: Point<Pixels>, caret_snap: bool, map: &EditMap, raw_len: usize) -> usize {
        let bounds = self.bounds.get();
        if self.lines.is_empty() || p.y < bounds.top() {
            return 0;
        }
        let rel_y = p.y - bounds.origin.y;
        let Some(line_ix) = self.lines.iter().position(|l| rel_y <= l.y + l.height) else {
            return raw_len;
        };
        let rel_x = p.x - bounds.origin.x;
        self.raw_for_x_on_line(line_ix, rel_x, caret_snap, map, raw_len)
    }

    pub fn display_index_at_point(&self, p: Point<Pixels>) -> Option<usize> {
        let bounds = self.bounds.get();
        if p.y < bounds.top() || p.y > bounds.bottom() {
            return None;
        }
        let rel_y = p.y - bounds.origin.y;
        let line = self.lines.iter().find(|l| rel_y >= l.y && rel_y <= l.y + l.height)?;
        let rel_x = p.x - bounds.origin.x;
        for seg in &line.segs {
            if let LineSeg::Text { x, left_pad, right_pad, width, shaped, disp_range, .. } = seg {
                if rel_x >= *x && rel_x <= *x + *width {
                    if (*left_pad > px(0.) && rel_x < *x + PILL_OUTER_GAP) || (*right_pad > px(0.) && rel_x > *x + *width - PILL_OUTER_GAP)
                    {
                        continue;
                    }
                    let local = if rel_x < *x + *left_pad {
                        0
                    } else if rel_x >= *x + *left_pad + shaped.width {
                        shaped.text.char_indices().next_back().map_or(0, |(i, _)| i)
                    } else {
                        shaped.index_for_x(rel_x - (*x + *left_pad))?
                    };
                    return Some(disp_range.start + local);
                }
            }
        }
        None
    }

    pub fn math_at_point(&self, p: Point<Pixels>) -> Option<Range<usize>> {
        let bounds = self.bounds.get();
        if p.y < bounds.top() || p.y > bounds.bottom() {
            return None;
        }
        let rel_y = p.y - bounds.origin.y;
        let line = self.lines.iter().find(|l| rel_y >= l.y && rel_y <= l.y + l.height)?;
        let rel_x = p.x - bounds.origin.x;
        for seg in &line.segs {
            if let LineSeg::Math { x, width, raw_range, .. } = seg {
                if rel_x >= *x && rel_x <= *x + *width {
                    return Some(raw_range.clone());
                }
            }
        }
        None
    }

    /// The start of the formula a press at `p` on a row at rest is for: a display formula takes
    /// its whole line.
    pub fn pressed_math(&self, p: Point<Pixels>) -> Option<usize> {
        let bounds = self.bounds.get();
        let rel_y = p.y - bounds.origin.y;
        let line = self.lines.iter().find(|l| rel_y >= l.y && rel_y <= l.y + l.height)?;
        match line.segs.as_slice() {
            [LineSeg::Math { raw_range, display: true, .. }] => Some(raw_range.start),
            _ => self.math_at_point(p).map(|range| range.start),
        }
    }

    /// Where the badge of the formula at `raw_start` goes, relative to the layout.
    fn badge_origin(&self, raw_start: usize, badge: Size<Pixels>) -> Option<Point<Pixels>> {
        self.lines.iter().find_map(|line| {
            line.segs.iter().find_map(|seg| match seg {
                LineSeg::Math { x, width, raw_range, .. } if raw_range.start == raw_start => {
                    let y = line.y + line.text_y_offset + (self.line_height - badge.height) * 0.5;
                    Some(point(*x + *width - badge.width, y))
                }
                _ => None,
            })
        })
    }

    pub fn link_at_point(&self, p: Point<Pixels>, map: &EditMap) -> Option<Range<usize>> {
        let bounds = self.bounds.get();
        if p.y < bounds.top() || p.y > bounds.bottom() {
            return None;
        }
        let rel_y = p.y - bounds.origin.y;
        let line = self.lines.iter().find(|l| rel_y >= l.y && rel_y <= l.y + l.height)?;
        let rel_x = p.x - bounds.origin.x;
        for seg in &line.segs {
            if let LineSeg::Text { x, left_pad, right_pad, width, shaped, disp_range, .. } = seg {
                if rel_x >= *x && rel_x <= *x + *width {
                    if (*left_pad > px(0.) && rel_x < *x + PILL_OUTER_GAP) || (*right_pad > px(0.) && rel_x > *x + *width - PILL_OUTER_GAP)
                    {
                        continue;
                    }
                    let local = if rel_x < *x + *left_pad {
                        0
                    } else if rel_x >= *x + *left_pad + shaped.width {
                        shaped.text.char_indices().next_back().map_or(0, |(i, _)| i)
                    } else {
                        shaped.index_for_x(rel_x - (*x + *left_pad))?
                    };
                    let disp = disp_range.start + local;
                    return map.atom_at_display(disp).or_else(|| map.atom_at_display(disp + 1));
                }
            }
        }
        None
    }

    /// Whether carets at raw offsets `a` and `b` show on the same visual line.
    pub fn same_line(&self, a: usize, b: usize) -> bool {
        self.line_index_for_raw(a) == self.line_index_for_raw(b)
    }

    pub fn move_y(&self, text: &str, caret: usize, dy: Pixels, map: &EditMap) -> Option<usize> {
        if self.lines.is_empty() || dy == Pixels::ZERO {
            return None;
        }
        let caret = caret.min(text.len());
        let line_ix = self.line_index_for_raw(caret);
        let cur_line = &self.lines[line_ix];
        let (rel_x, _, _) = self.line_x_for_raw(cur_line, caret, map);
        let target_y = cur_line.y + cur_line.height * 0.5 + dy;
        let target_ix = if dy < Pixels::ZERO {
            if line_ix == 0 {
                return None;
            }
            if target_y < px(0.) {
                if (-dy) > self.line_height * 1.5 {
                    0
                } else {
                    return None;
                }
            } else {
                let hit = self.lines.iter().position(|l| target_y <= l.y + l.height).unwrap_or(0);
                hit.min(line_ix - 1)
            }
        } else {
            if line_ix + 1 >= self.lines.len() {
                return None;
            }
            let total_h = self.lines.last().map_or(px(0.), |l| l.y + l.height);
            if target_y > total_h {
                if dy > self.line_height * 1.5 {
                    self.lines.len() - 1
                } else {
                    return None;
                }
            } else {
                let hit = self.lines.iter().position(|l| target_y <= l.y + l.height).unwrap_or(self.lines.len() - 1);
                hit.max(line_ix + 1)
            }
        };
        Some(self.raw_for_x_on_line(target_ix, rel_x, true, map, text.len()))
    }

    pub fn visual_line_edge(&self, text: &str, caret: usize, map: &EditMap, forward: bool) -> usize {
        if text.is_empty() || self.lines.is_empty() {
            return 0;
        }
        let line_ix = self.line_index_for_raw(caret.min(text.len()));
        if forward {
            self.line_end_raw(line_ix, map, text.len())
        } else {
            map.snap(self.lines[line_ix].raw_range.start.min(text.len()), false)
        }
    }
}

type OnPainted = Box<dyn FnOnce(Rc<SegmentedLayout>, Bounds<Pixels>, &mut Window, &mut App)>;

/// GPUI element rendering a multi-segment row: folded math, styled text and pills, and while it
/// is edited the selection and caret.
pub struct SegmentedText {
    pieces: Vec<Piece>,
    map: EditMap,
    raw_len: usize,
    font: Font,
    font_size: Pixels,
    line_height: Pixels,
    text_color: Hsla,
    math_align: MathAlign,
    pill_radius: Pixels,
    sel_raw: Range<usize>,
    marked_raw: Option<Range<usize>>,
    caret_raw: usize,
    caret_color: Hsla,
    sel_color: Hsla,
    show_caret: bool,
    autoscroll: bool,
    caret_foot: CaretFoot,
    badges: Badges,
    on_painted: Option<OnPainted>,
}

impl SegmentedText {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        pieces: Vec<Piece>,
        map: EditMap,
        raw_len: usize,
        font: Font,
        font_size: Pixels,
        line_height: Pixels,
        text_color: Hsla,
        math_align: MathAlign,
        pill_radius: Pixels,
        sel_raw: Range<usize>,
        marked_raw: Option<Range<usize>>,
        caret_raw: usize,
        caret_color: Hsla,
        sel_color: Hsla,
        show_caret: bool,
        autoscroll: bool,
        on_painted: impl FnOnce(Rc<SegmentedLayout>, Bounds<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            pieces,
            map,
            raw_len,
            font,
            font_size,
            line_height,
            text_color,
            math_align,
            pill_radius,
            sel_raw,
            marked_raw,
            caret_raw,
            caret_color,
            sel_color,
            show_caret,
            autoscroll,
            caret_foot: CaretFoot::None,
            badges: Badges::default(),
            on_painted: Some(Box::new(on_painted)),
        }
    }

    pub fn with_caret_foot(mut self, foot: CaretFoot) -> Self {
        self.caret_foot = foot;
        self
    }

    /// A row at rest: no selection, caret or composition.
    #[allow(clippy::too_many_arguments)]
    pub fn resting(
        pieces: Vec<Piece>,
        map: EditMap,
        raw_len: usize,
        font: Font,
        font_size: Pixels,
        line_height: Pixels,
        text_color: Hsla,
        math_align: MathAlign,
        pill_radius: Pixels,
        on_painted: impl FnOnce(Rc<SegmentedLayout>, Bounds<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        let none = gpui::transparent_black();
        Self::new(
            pieces,
            map,
            raw_len,
            font,
            font_size,
            line_height,
            text_color,
            math_align,
            pill_radius,
            0..0,
            None,
            0,
            none,
            none,
            false,
            false,
            on_painted,
        )
    }

    /// Put a badge of `size` after each formula in `badges`, given by the raw offset it starts at.
    /// Pass the same ones at rest and while editing, or the text after a formula moves.
    pub fn with_badges(mut self, size: Size<Pixels>, badges: Vec<(usize, AnyElement)>) -> Self {
        self.badges = Badges { size, items: badges };
        self
    }

    fn paint_raw_range(&self, layout: &SegmentedLayout, range: &Range<usize>, color: Hsla, bounds: Bounds<Pixels>, window: &mut Window) {
        for quad in layout.raw_range_quads(range, &self.map, bounds) {
            window.paint_quad(fill(quad, color));
        }
    }
}

fn line_pill_strokes(line: &VisualLine, origin_x: Pixels) -> Vec<Stroke> {
    let mut marks = LineAnnotations::default();
    for (i, segment) in line.segs.iter().enumerate() {
        let LineSeg::Text { x, left_pad, width, shaped, disp_range, pills, .. } = segment else {
            marks.math_boundary();
            continue;
        };
        let has_outer_icon_at_0 = leading_pill_icon(pills).is_some();
        for pill in pills {
            let span = &pill.disp_range;
            let text_x = origin_x + *x + *left_pad;
            let mut left = text_x + shaped.x_for_index(span.start);
            let mut right = text_x + shaped.x_for_index(span.end);
            if span.start == 0 && pill.cap_left && (pill.icon.is_some() || !has_outer_icon_at_0) {
                left = origin_x + *x + PILL_OUTER_GAP;
            }
            if span.end == shaped.len() && pill.cap_right {
                right = origin_x + *x + *width - PILL_OUTER_GAP;
            }
            let display = (disp_range.start + span.start)..(disp_range.start + span.end);
            // Soft wrapping closes the exposed end, not interior token seams.
            let first = pill.cap_left || (i == 0 && span.start == 0);
            let last = pill.cap_right || (i + 1 == line.segs.len() && span.end == shaped.len());
            marks.extend(display, left..right, pill.bg, [first, last]);
        }
    }
    marks.strokes
}

impl Element for SegmentedText {
    type RequestLayoutState = Rc<RefCell<Option<Rc<SegmentedLayout>>>>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let state: Rc<RefCell<Option<Rc<SegmentedLayout>>>> = Rc::new(RefCell::new(None));
        let pre = Rc::new(build_pre_items(&self.pieces, &self.map, &self.font, self.font_size, self.line_height, &self.badges, window));
        let map = self.map.clone();
        let raw_len = self.raw_len;
        let font = self.font.clone();
        let font_size = self.font_size;
        let line_height = self.line_height;
        let math_align = self.math_align;
        let state_measure = state.clone();

        let layout_id = window.request_measured_layout(LayoutStyle::default(), move |known_dimensions, available_space, window, _cx| {
            let wrap_width = known_dimensions.width.or(match available_space.width {
                AvailableSpace::Definite(x) => Some(x),
                _ => None,
            });
            if let Some(cached) = state_measure.borrow().as_ref() {
                if cached.wrap_width == wrap_width {
                    return cached.size();
                }
            }
            let built = Rc::new(SegmentedLayout::build(&pre, &map, raw_len, &font, font_size, line_height, math_align, wrap_width, window));
            let sz = built.size();
            *state_measure.borrow_mut() = Some(built);
            sz
        });
        (layout_id, state)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(seg) = state.borrow().as_ref() {
            seg.bounds.set(bounds);
            let badge = self.badges.size;
            for (raw_start, element) in &mut self.badges.items {
                if let Some(at) = seg.badge_origin(*raw_start, badge) {
                    element.prepaint_as_root(bounds.origin + at, badge.map(AvailableSpace::Definite), window, cx);
                }
            }
            if self.autoscroll {
                if let Some((pt, lh)) = seg.position_for_raw(self.caret_raw, &self.map) {
                    window.request_autoscroll(Bounds::new(pt, size(px(1.), lh)));
                }
            }
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(seg) = state.borrow().clone() else { return };
        seg.bounds.set(bounds);
        let lh = seg.line_height;
        let band = AnnotationBand::new(seg.font_size, lh, self.pill_radius);

        // 1. Use the ordinary editor's paint metrics on each visual line.
        for line in &seg.lines {
            let y = bounds.origin.y + line.y + line.text_y_offset;
            for stroke in line_pill_strokes(line, bounds.origin.x) {
                band.paint_bounds(y, stroke.x, stroke.caps, stroke.bg, window);
            }
        }

        // 2. Selection and IME marked-text highlights.
        self.paint_raw_range(&seg, &self.sel_raw, self.sel_color, bounds, window);
        if let Some(marked) = &self.marked_raw {
            self.paint_raw_range(&seg, marked, self.sel_color.opacity(0.5), bounds, window);
        }

        // 3. Text runs & glyphs, leading capsule icons, and folded KaTeX formulas.
        for line in &seg.lines {
            for s in &line.segs {
                match s {
                    LineSeg::Text { x, left_pad, shaped, pills, .. } => {
                        let y = bounds.origin.y + line.y + line.text_y_offset;
                        if let Some((icon, color)) = leading_pill_icon(pills) {
                            let icon_x = bounds.origin.x + *x + PILL_OUTER_GAP + PILL_CAP_PAD_X;
                            paint_pill_icon(icon, icon_x, y, seg.font_size, lh, color, window, cx);
                        }
                        let origin = point(bounds.origin.x + *x + *left_pad, y);
                        let _ = shaped.paint_background(origin, lh, TextAlign::Left, None, window, cx);
                        let _ = shaped.paint(origin, lh, TextAlign::Left, None, window, cx);
                    }
                    LineSeg::Math { paint_offset, font_size, laid, .. } => match laid {
                        Ok(Some(laid)) => mathglyph::paint(laid, bounds.origin + *paint_offset, *font_size, self.text_color, window),
                        Ok(None) => {}
                        Err(shaped) => {
                            let _ = shaped.paint(bounds.origin + *paint_offset, *font_size, TextAlign::Left, None, window, cx);
                        }
                    },
                }
            }
        }

        let badge = self.badges.size;
        for (raw_start, element) in &mut self.badges.items {
            if seg.badge_origin(*raw_start, badge).is_some() {
                element.paint(window, cx);
            }
        }

        // 4. 2px active caret.
        if self.show_caret {
            if let Some((p, h)) = seg.position_for_raw(self.caret_raw, &self.map) {
                self.caret_foot.paint_caret(p, h, self.caret_color, window);
            }
        }

        if let Some(cb) = self.on_painted.take() {
            cb(seg, bounds, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::IntoElement as _;

    #[test]
    fn highlight_joins_text_slices_but_never_paints_across_a_formula() {
        let bg = gpui::black();
        let mut line = LineAnnotations::default();
        line.extend(0..1, px(0.)..px(7.), bg, [true, false]);
        line.extend(1..2, px(7.)..px(14.), bg, [false, true]);
        assert_eq!(line.strokes.len(), 1);
        assert_eq!(line.strokes[0].caps, [true, true]);
        // The formula occupies 12px but contributes zero display bytes.
        line.math_boundary();
        line.extend(2..3, px(26.)..px(33.), bg, [true, true]);
        assert_eq!(line.strokes.len(), 2);
        assert_eq!(line.strokes[0].x, px(0.)..px(14.));
        assert_eq!(line.strokes[1].x, px(26.)..px(33.));
        // Even an empty or repaired formula is a semantic boundary.
        line.math_boundary();
        line.extend(3..4, px(33.)..px(40.), bg, [true, true]);
        assert_eq!(line.strokes.len(), 3);
    }

    #[gpui::test]
    fn capsule_layout_reserves_padding_and_icon_space_without_neighbor_overlap(cx: &mut gpui::TestAppContext) {
        use crate::text::editor::pill_icon_metrics;
        let (_, cx) = cx.add_window_view(|_, _| gpui::EmptyView);
        let theme = crate::ui::theme::Theme::light();
        let font = gpui::font("Inter");
        let font_size = px(15.);
        let line_height = px(24.);
        let band = AnnotationBand::new(font_size, line_height, theme.radius.sm);
        let style = rich::Style {
            theme: &theme,
            font: font.clone(),
            color: theme.colors.text,
            completed: false,
            highlights: &[],
            code: false,
            overdue_before: Some("2099-01-01"),
        };
        let cases = [
            "!!2026-12-20正式上线",
            "!!#项目/设计!!",
            "前@alex后",
            "前[设计规范](flowie:0123456789abcdef0123456789abcdef)后",
            "前==周五决定==后",
            "前`code`后",
            "#a#b",
            "$x^2$!!2026-12-20后",
        ];

        cx.update(|window, _| {
            for raw in cases {
                for (edit, wrap_width) in [(false, None), (true, None), (true, Some(px(95.)))] {
                    let (pieces, map) = if edit {
                        let ev = rich::build_edit(raw, &(0..0), None, &style);
                        (ev.pieces, ev.map)
                    } else {
                        rich::build_display(raw, &style)
                    };
                    let pre = build_pre_items(&pieces, &map, &font, font_size, line_height, &Badges::default(), window);
                    let layout =
                        SegmentedLayout::build(&pre, &map, raw.len(), &font, font_size, line_height, MathAlign::Center, wrap_width, window);
                    layout.bounds.set(Bounds::new(point(px(0.), px(0.)), layout.size()));

                    for line in &layout.lines {
                        let y = line.y + line.text_y_offset;
                        let glyph_runs: Vec<(usize, Range<Pixels>)> = line
                            .segs
                            .iter()
                            .enumerate()
                            .map(|(ix, seg)| match seg {
                                LineSeg::Text { x, left_pad, shaped, .. } => {
                                    let gx = *x + *left_pad;
                                    (ix, gx..(gx + shaped.width))
                                }
                                LineSeg::Math { x, width, .. } => (ix, *x..(*x + *width)),
                            })
                            .collect();

                        for stroke in line_pill_strokes(line, px(0.)) {
                            let sx = stroke.x.clone();
                            let (pill_rect, _) = band.exact_bounds(y, stroke.x, stroke.caps);
                            for (seg_ix, seg) in line.segs.iter().enumerate() {
                                let LineSeg::Text { x, left_pad, shaped, pills, .. } = seg else { continue };
                                let seg_left = *x + *left_pad;
                                let seg_right = seg_left + shaped.width;
                                // Neighboring non-pill glyph runs on the same line never intersect the pill rect.
                                if pills.is_empty() {
                                    let (_, run_x) = &glyph_runs[seg_ix];
                                    assert!(
                                        pill_rect.right() <= run_x.start || pill_rect.left() >= run_x.end,
                                        "pill {pill_rect:?} overlaps neighbor glyph run {run_x:?} in `{raw}` (edit={edit})"
                                    );
                                } else if sx.start <= seg_left && seg_right <= sx.end {
                                    let min_left =
                                        if pills.iter().any(|p| p.disp_range.start == 0 && p.cap_left) { *x + PILL_OUTER_GAP } else { *x };
                                    assert!(
                                        pill_rect.left() >= min_left - px(0.01) && pill_rect.left() <= seg_left + px(0.01),
                                        "pill left edge out of reserved bounds in `{raw}`: pill={pill_rect:?}, seg_x={x:?}"
                                    );
                                    if leading_pill_icon(pills).is_some() {
                                        let icon_left = *x + PILL_OUTER_GAP + PILL_CAP_PAD_X + px(1.);
                                        let icon_right = icon_left + pill_icon_metrics(font_size).0;
                                        assert!(
                                            icon_left >= pill_rect.left() && icon_right <= seg_left,
                                            "icon {icon_left:?}..{icon_right:?} must sit inside pill {pill_rect:?} before text {seg_left:?}"
                                        );
                                    }
                                }
                            }
                        }
                    }

                    // Caret and hit-test offsets remain valid for `"!!2026-12-20正式上线"`.
                    if raw == "!!2026-12-20正式上线" && wrap_width.is_none() {
                        let c0 = layout.position_for_raw(0, &map).unwrap().0.x;
                        let c_bang = layout.position_for_raw(2, &map).unwrap().0.x;
                        let c_after = layout.position_for_raw(12, &map).unwrap().0.x;
                        assert!(c_bang > c0);
                        assert!(c_after > c_bang + pill_icon_metrics(font_size).2);
                        assert_eq!(layout.display_index_at_point(point(c_bang + PILL_OUTER_GAP + px(2.), px(12.))), Some(2));
                        assert_eq!(layout.display_index_at_point(point(c_after - PILL_OUTER_GAP - px(1.), px(12.))), Some(11));
                        assert_eq!(layout.index_for_point(point(c_after + px(1.), px(12.)), true, &map, raw.len()), 12);
                    }
                }
            }
        });
    }

    #[gpui::test]
    fn formula_height_prediction_matches_wrapped_render_for_both_fonts(cx: &mut gpui::TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| gpui::EmptyView);
        let raw = r"prefix $\frac{x}{y}$ suffix $$\int_0^1 x\,dx$$ final";
        for choice in mathglyph::MathFontChoice::ALL {
            let theme = crate::ui::theme::Theme { math_font: choice, ..crate::ui::theme::Theme::light() };
            let font = gpui::font(theme.fonts.content);
            let style = rich::Style {
                theme: &theme,
                font: font.clone(),
                color: theme.colors.text,
                completed: false,
                highlights: &[],
                code: false,
                overdue_before: None,
            };
            let (pieces, map) = rich::build_display(raw, &style);
            cx.update(|window, _| {
                let (font_size, line_height) = (px(15.), px(24.));
                let badge_size = gpui::size(px(18.), px(16.));
                let pre = build_pre_items(&pieces, &map, &font, font_size, line_height, &Badges::default(), window);
                for width in [px(70.), px(180.), px(480.)] {
                    let rendered = SegmentedLayout::build(
                        &pre,
                        &map,
                        raw.len(),
                        &font,
                        font_size,
                        line_height,
                        MathAlign::Center,
                        Some(width),
                        window,
                    );
                    let predicted = measure_formula_row(&pieces, &map, raw.len(), &font, font_size, line_height, width, badge_size, window);
                    assert_eq!(predicted, rendered.size().height, "same metrics for {choice:?}, width {width:?}");
                }
            });
        }
    }

    #[gpui::test]
    fn opening_the_editor_moves_no_glyph(cx: &mut gpui::TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| gpui::EmptyView);
        let theme = crate::ui::theme::Theme::light();
        let font = gpui::font("Inter");
        let style = rich::Style {
            theme: &theme,
            font: font.clone(),
            color: theme.colors.text,
            completed: false,
            highlights: &[],
            code: false,
            overdue_before: None,
        };
        let (size, line) = (px(15.), px(24.));
        let cjk = "整理「需求」，**评审**：（第一轮）。 #项目/设计 之后再看";
        let pills = "Plan **bold** and `code` before !!2026-12-20!! with @alex";
        let math = r"能量 $E=mc^2$，破损 $\frac{1$ 之后 $$\int_0^1 x\,dx$$ 末尾";
        for raw in [cjk, pills, math] {
            cx.update(|window, _| {
                // The caret is at the end, out of every marker, so nothing is unfolded.
                let edit = rich::build_edit(raw, &(raw.len()..raw.len()), None, &style);
                let rest = rich::build_display(raw, &style);
                let badges = |pieces: &[Piece]| Badges {
                    size: gpui::size(px(18.), px(16.)),
                    items: pieces
                        .iter()
                        .filter_map(|piece| match piece {
                            Piece::Math { raw_range, diagnostics, .. } if !diagnostics.is_empty() => {
                                Some((raw_range.start, gpui::Empty.into_any_element()))
                            }
                            _ => None,
                        })
                        .collect(),
                };
                for width in [None, Some(px(320.)), Some(px(140.))] {
                    let [a, b] = [(&rest.0, &rest.1), (&edit.pieces, &edit.map)].map(|(pieces, map)| {
                        let pre = build_pre_items(pieces, map, &font, size, line, &badges(pieces), window);
                        let layout = SegmentedLayout::build(&pre, map, raw.len(), &font, size, line, MathAlign::Center, width, window);
                        raw.char_indices().map(|(ix, _)| layout.position_for_raw(ix, map)).collect::<Vec<_>>()
                    });
                    assert_eq!(a, b, "`{raw}` at {width:?}");
                }
            });
        }
    }

    #[gpui::test]
    fn text_beside_a_pill_is_shaped_like_an_ordinary_row(cx: &mut gpui::TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| gpui::EmptyView);
        let font = gpui::font("Inter");
        let run = TextRun {
            len: "他说：「好。」 ".len(),
            font: font.clone(),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let text = "他说：「好。」 ";
        cx.update(|window, _| {
            let whole = window.text_system().shape_line(text.into(), px(15.), std::slice::from_ref(&run), None);
            let tokens: Vec<Token> = rich::tokens(text)
                .into_iter()
                .map(|range| Token { range, pills: Vec::new(), left_pad: px(0.), right_pad: px(0.) })
                .collect();
            assert!(tokens.len() > 4);
            let mut x = px(0.);
            for (token, shaped) in tokens.iter().zip(shape_tokens(text, &[run], &tokens, px(15.), window)) {
                assert_eq!(shaped.text.as_ref(), &text[token.range.clone()]);
                assert_eq!(x, whole.x_for_index(token.range.start));
                x += shaped.width;
            }
            assert_eq!(x, whole.width);
        });
    }

    #[gpui::test]
    fn cjk_punctuation_wraps_with_the_previous_glyph_and_keeps_raw_hits(cx: &mut gpui::TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| gpui::EmptyView);
        let theme = crate::ui::theme::Theme::light();
        let font = gpui::font("Inter");
        let style = rich::Style {
            theme: &theme,
            font: font.clone(),
            color: theme.colors.text,
            completed: false,
            highlights: &[],
            code: false,
            overdue_before: None,
        };
        for raw in ["**甲**乙丙丁。戊 $x$ #归档", "甲乙丙**丁**。戊 $x$ #归档", "甲乙丙《**丁**》。戊 $x$ #归档"]
        {
            let dot = raw.find('。').unwrap();
            let prev = raw.find('丁').unwrap();
            cx.update(|window, _| {
                let edit = rich::build_edit(raw, &(dot..dot), None, &style);
                for (pieces, map) in [rich::build_display(raw, &style), (edit.pieces, edit.map)] {
                    let pre = build_pre_items(&pieces, &map, &font, px(15.), px(24.), &Badges::default(), window);
                    let layout =
                        |width| SegmentedLayout::build(&pre, &map, raw.len(), &font, px(15.), px(24.), MathAlign::Center, width, window);
                    // Force the old break immediately before the stop, independent of font metrics.
                    let width = layout(None).position_for_raw(dot, &map).unwrap().0.x + px(0.25);
                    let wrapped = layout(Some(width));
                    wrapped.bounds.set(Bounds::new(point(px(0.), px(0.)), wrapped.size()));
                    assert_eq!(wrapped.line_index_for_raw(prev), 1);
                    assert_eq!(wrapped.line_index_for_raw(dot), 1);
                    for offset in [prev, dot] {
                        let (p, h) = wrapped.position_for_raw(offset, &map).unwrap();
                        let hit = point(p.x + px(0.5), p.y + h * 0.5);
                        assert_eq!(wrapped.index_for_point(hit, true, &map, raw.len()), offset, "{raw}");
                        assert_eq!(wrapped.display_index_at_point(hit), Some(map.to_display(offset)));
                    }
                }
            });
        }
    }

    #[gpui::test]
    fn home_and_end_respect_hard_breaks_after_hidden_markers(cx: &mut gpui::TestAppContext) {
        use crate::text::editor::EditLayout;
        let (_, cx) = cx.add_window_view(|_, _| gpui::EmptyView);
        let theme = crate::ui::theme::Theme::light();
        let font = gpui::font("Inter");
        let style = rich::Style {
            theme: &theme,
            font: font.clone(),
            color: theme.colors.text,
            completed: false,
            highlights: &[],
            code: false,
            overdue_before: None,
        };
        // Inline math forces the segmented editor; the bold closing markers are folded away.
        for raw in ["**a**\nb $x$", "**甲**\n乙 $x$", "a\nb $x$", "**a**\n\nb $x$"] {
            let newline_offsets = raw.match_indices('\n').map(|(i, _)| i).collect::<Vec<_>>();
            let caret = newline_offsets.last().unwrap() + 1;
            cx.update(|window, _| {
                let ev = rich::build_edit(raw, &(caret..caret), None, &style);
                for (pieces, map) in [rich::build_display(raw, &style), (ev.pieces, ev.map)] {
                    let pre = build_pre_items(&pieces, &map, &font, px(15.), px(24.), &Badges::default(), window);
                    let mapped_newlines = pre
                        .iter()
                        .filter_map(|item| match item {
                            PreItem::Newline { raw_offset } => Some(*raw_offset),
                            _ => None,
                        })
                        .collect::<Vec<_>>();
                    assert_eq!(mapped_newlines, newline_offsets, "newline bytes in {raw:?}");
                    let layout = SegmentedLayout::build(&pre, &map, raw.len(), &font, px(15.), px(24.), MathAlign::Center, None, window);
                    let editor = EditLayout::Segmented(Rc::new(layout));
                    // Exercise the same visual-line-edge operation used by the Home/End handlers.
                    let mut start = 0;
                    for &newline in &newline_offsets {
                        assert_eq!(editor.visual_line_edge(raw, start, &map, true), newline, "End in {raw:?}");
                        start = newline + 1;
                        assert_eq!(editor.visual_line_edge(raw, start, &map, false), start, "Home in {raw:?}");
                    }
                    let after_first_char = caret + raw[caret..].chars().next().unwrap().len_utf8();
                    assert_eq!(editor.visual_line_edge(raw, after_first_char, &map, false), caret, "Home from text in {raw:?}");
                }
            });
        }
    }

    #[gpui::test]
    fn soft_wrapped_hidden_markers_preserve_contiguous_lines_and_selection_bounds(cx: &mut gpui::TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
        let theme = crate::ui::theme::Theme::light();
        let font = gpui::font("Inter");
        let font_size = px(15.);
        let line_height = px(24.);
        let style = rich::Style {
            theme: &theme,
            font: font.clone(),
            color: theme.colors.text,
            completed: false,
            highlights: &[],
            code: false,
            overdue_before: None,
        };
        let raw = "hello **world** #tag **secondline**";

        cx.update(|window, _| {
            let ev = rich::build_edit(raw, &(0..0), None, &style);
            let pre = build_pre_items(&ev.pieces, &ev.map, &font, font_size, line_height, &Badges::default(), window);
            let layout = Rc::new(SegmentedLayout::build(
                &pre,
                &ev.map,
                raw.len(),
                &font,
                font_size,
                line_height,
                MathAlign::Center,
                Some(px(110.)),
                window,
            ));
            layout.bounds.set(Bounds::new(point(px(10.), px(20.)), layout.size()));
            assert!(layout.lines.len() >= 2, "expected soft wrap across multiple visual lines");
            assert!(layout.is_soft_wrapped(0), "soft-wrapped rich text without `\\n` must report soft wrap");

            let edit_layout = crate::text::editor::EditLayout::Segmented(layout);
            let bold_start = raw.find("world").unwrap();
            let sel_box = edit_layout.selection_bounds(&(bold_start..bold_start + 5), &ev.map).expect("selection bounds");
            assert!(sel_box.size.width > px(0.) && sel_box.size.height >= line_height);
            assert!(edit_layout.selection_bounds(&(bold_start..bold_start), &ev.map).is_none());
        });
    }

    #[gpui::test]
    fn selection_bounds_and_highlight_respect_soft_wraps_hidden_markers_and_tall_math(cx: &mut gpui::TestAppContext) {
        use gpui::{div, prelude::*, Context, Render};

        struct SegProbe {
            raw: &'static str,
            sel: Range<usize>,
            fold_sel: Option<Range<usize>>,
            width: Pixels,
            sel_color: Hsla,
            last_seg: Option<Rc<SegmentedLayout>>,
            last_map: Option<EditMap>,
        }

        impl Render for SegProbe {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let theme = crate::ui::theme::Theme::light();
                let font = gpui::font("Inter");
                let font_size = px(15.);
                let line_height = px(24.);
                let style = rich::Style {
                    theme: &theme,
                    font: font.clone(),
                    color: theme.colors.text,
                    completed: false,
                    highlights: &[],
                    code: false,
                    overdue_before: None,
                };
                let build_sel = self.fold_sel.as_ref().unwrap_or(&self.sel);
                let ev = rich::build_edit(self.raw, build_sel, None, &style);
                let map = ev.map.clone();
                self.last_map = Some(map.clone());
                let entity = cx.entity();
                div().w(self.width).child(SegmentedText::new(
                    ev.pieces,
                    map,
                    self.raw.len(),
                    font,
                    font_size,
                    line_height,
                    theme.colors.text,
                    MathAlign::Center,
                    theme.radius.sm,
                    self.sel.clone(),
                    None,
                    self.sel.end,
                    theme.colors.caret,
                    self.sel_color,
                    false,
                    false,
                    move |seg, _, _, app| {
                        entity.update(app, |this, _| {
                            this.last_seg = Some(seg);
                        });
                    },
                ))
            }
        }

        let sel_marker_color = gpui::hsla(0.31, 0.85, 0.45, 0.4);
        let (probe, cx) = cx.add_window_view(|_, _| SegProbe {
            raw: "hello **world** #tag",
            sel: 6..15,
            fold_sel: None,
            width: px(102.),
            sel_color: sel_marker_color,
            last_seg: None,
            last_map: None,
        });

        // 1. `hello **world** #tag` wrapping right after `world` (`w = 102`, `w = 48`, `w = 110`):
        //    selecting `6..15` (`"**world**"`) must NOT extend selection highlight into trailing blank
        //    space and must NOT include the next wrapped line (`#tag`) in `selection_bounds`.
        for width in [px(102.), px(48.), px(110.)] {
            probe.update(cx, |p, cx| {
                p.raw = "hello **world** #tag";
                p.sel = 6..15;
                p.fold_sel = None;
                p.width = width;
                cx.notify();
            });
            cx.update(|window, app| window.draw(app).clear(app));
            cx.update(|_, app| {
                let p = probe.read(app);
                let seg = p.last_seg.clone().expect("painted segmented layout");
                let map = p.last_map.as_ref().expect("edit map");
                let editor_bounds = seg.bounds();
                let quads = seg.raw_range_quads(&(6..15), map, editor_bounds);
                let edit_layout = crate::text::editor::EditLayout::Segmented(seg.clone());
                let sb = edit_layout.selection_bounds(&(6..15), map).expect("selection bounds for 6..15");

                assert_eq!(quads.len(), 1, "expected a single selection highlight quad for `6..15` at width {width:?}: {quads:?}");
                assert_eq!(sb.size.height, px(24.), "6..15 must stay single-line at width {width:?}: {sb:?}");
                assert!(
                    quads[0].right() < editor_bounds.right() - px(1.),
                    "highlight {quads:?} must not extend across trailing whitespace to right edge {:?} at width {width:?}",
                    editor_bounds.right()
                );
                assert_eq!(sb, quads[0], "selection_bounds must match the single painted highlight quad at width {width:?}");
            });
        }

        // 2. Soft-wrap boundary endpoints in `Segmented`: at `w = 110`, soft wrap falls right at raw 16
        //    (between `"hello **world** "` on line 0 and `"#tag"` on line 1).
        cx.update(|_, app| {
            let p = probe.read(app);
            let seg = p.last_seg.clone().expect("segmented layout at w=110");
            let map = p.last_map.as_ref().expect("edit map");
            let bounds = seg.bounds();
            let edit_layout = crate::text::editor::EditLayout::Segmented(seg);

            // `end == 16` stays at the end of upper line 0.
            let upper = edit_layout.selection_bounds(&(0..16), map).expect("0..16 bounds");
            assert_eq!(upper.origin.y, bounds.origin.y);
            assert_eq!(upper.size.height, px(24.));

            // `start == 16` starts on lower line 1 (`#tag`).
            let lower = edit_layout.selection_bounds(&(16..20), map).expect("16..20 bounds");
            assert_eq!(lower.origin.y, bounds.origin.y + px(24.));
            assert_eq!(lower.size.height, px(24.));
        });

        // 3. Tall inline formula and folded display formula lines: `selection_bounds` covers full `line.height`.
        for (raw, sel, fold_sel, line_ix) in [
            (r"calc $\frac{\int_0^1 x^2\,dx}{\sqrt{1+x^4}}$ done", 0..4, None, 0usize),
            (r"calc $\frac{\int_0^1 x^2\,dx}{\sqrt{1+x^4}}$ done", 45..49, None, 0usize),
            (r"intro $$\frac{\int_0^1 x^2\,dx}{\sqrt{1+x^4}}$$ outro", 6..47, Some(0..0), 1usize),
        ] {
            probe.update(cx, |p, cx| {
                p.raw = raw;
                p.sel = sel.clone();
                p.fold_sel = fold_sel;
                p.width = px(420.);
                cx.notify();
            });
            cx.update(|window, app| window.draw(app).clear(app));
            cx.update(|_, app| {
                let p = probe.read(app);
                let seg = p.last_seg.clone().expect("math segmented layout");
                let map = p.last_map.as_ref().expect("math edit map");
                let bounds = seg.bounds();
                let target_line = &seg.lines[line_ix];
                assert!(
                    target_line.height > seg.line_height,
                    "expected tall math line > {:?}, got {:?} for `{raw}`",
                    seg.line_height,
                    target_line.height
                );
                let edit_layout = crate::text::editor::EditLayout::Segmented(seg.clone());
                let sb = edit_layout.selection_bounds(&sel, map).expect("math line selection bounds");
                assert_eq!(sb.origin.y, bounds.origin.y + target_line.y);
                assert_eq!(sb.size.height, target_line.height);
            });
        }
    }
}
