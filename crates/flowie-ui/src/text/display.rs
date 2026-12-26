//! Shared rich-text + inline/display math display renderer (`flowie-ui`).
//!
//! Unifies `PilledText` token assembly, tolerant math layout resolution,
//! baseline alignment, and interactive or static math slot rendering across
//! outline rows (`editor_view`) and footer backlink previews.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    canvas, div, prelude::*, px, AnyElement, App, Bounds, Div, ElementId, Font, Hsla, MouseButton, MouseDownEvent, Pixels, Point,
    SharedString, TextLayout, TextRun, Window,
};
use mathglyph::{math, MathLayout, RepairDiagnostic};

use crate::config::MathAlign;
use crate::text::editor::{caret_index_for_position, pill_left_reserve, pill_right_reserve, PilledText, PILL_OUTER_GAP};
use crate::text::rich::{self, Click, Piece, PillSpan, MATH_SCALE};

/// How inline and display math formulas are positioned relative to surrounding text tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathDisplayLayout {
    /// Compact inline flow with left-aligned display math and no baseline lift.
    /// Used in dense preview rows such as footer backlinks.
    Compact,
    /// Baseline-aligned inline math with `extra_depth` descender room and
    /// configurable display-math alignment. Used in primary outline rows.
    BaselineAligned { align: MathAlign },
}

/// Style and layout options for [`render_rich_pieces`] and [`render_rich_pieces_with`].
pub struct RichDisplayOptions<'a> {
    pub font: &'a Font,
    pub font_size: f32,
    pub line_h: f32,
    pub color: Hsla,
    pub pill_radius: Pixels,
    pub math_layout: MathDisplayLayout,
}

/// Resolved metadata for a displayed math piece, passed to host badge and click hooks.
pub struct RichMathPiece {
    pub source: SharedString,
    pub display: bool,
    pub raw_range: Range<usize>,
    pub diagnostics: Arc<[RepairDiagnostic]>,
    pub hard_error: Option<SharedString>,
}

/// Optional click target attached to a displayed math piece. Clicking the left half of
/// the formula reports `raw_range.start`; clicking the right half reports `raw_range.end`.
pub struct RichMathClick {
    pub id: ElementId,
    pub on_click: Box<dyn Fn(usize, &MouseDownEvent, &mut Window, &mut App) + 'static>,
}

/// One tokenized `PilledText` chunk produced while rendering a `Piece::Text`
/// alongside math formulas.
pub struct RichTextToken {
    pub target: RichTextTarget,
    pub extra_depth: Pixels,
    pub element: Div,
}

/// Hit geometry for one displayed text fragment. The flex child index includes
/// math slots, which keep their own handlers and must never count as text.
#[derive(Clone)]
pub struct RichTextTarget {
    pub child_index: usize,
    start: usize,
    layout: TextLayout,
    map: Rc<Vec<(usize, usize, usize)>>,
    pub clicks: Rc<Vec<(Range<usize>, Click)>>,
    leading_icon_pad: Pixels,
    trailing_pill_pad: Pixels,
    last_glyph_offset: usize,
}

impl RichTextTarget {
    /// Glyph under the pointer, including the exposed caps but not the clear gutter.
    pub fn glyph(&self, pos: Point<Pixels>) -> Option<usize> {
        let b = self.layout.bounds();
        if pos.y >= b.top() && pos.y <= b.bottom() {
            if self.leading_icon_pad > px(0.) && pos.x >= b.left() - self.leading_icon_pad + PILL_OUTER_GAP && pos.x < b.left() {
                return Some(self.start);
            }
            if self.trailing_pill_pad > px(0.) && pos.x > b.right() && pos.x <= b.right() + self.trailing_pill_pad - PILL_OUTER_GAP {
                return Some(self.start + self.last_glyph_offset);
            }
        }
        self.layout.index_for_position(pos).ok().map(|i| self.start + i)
    }

    pub fn raw_glyph(&self, disp: usize) -> Option<usize> {
        rich::glyph_to_raw(&self.map, disp)
    }

    pub fn raw_caret(&self, pos: Point<Pixels>) -> usize {
        let caret = match caret_index_for_position(&self.layout, pos) {
            Ok(i) | Err(i) => self.start + i,
        };
        rich::display_to_raw(&self.map, caret)
    }
}

enum ResolvedPiece {
    Text {
        text: String,
        runs: Vec<TextRun>,
        map: Vec<(usize, usize, usize)>,
        clicks: Vec<(Range<usize>, Click)>,
        pills: Vec<PillSpan>,
    },
    Math {
        source: SharedString,
        display: bool,
        raw_range: Range<usize>,
        laid: Result<Arc<MathLayout>, String>,
        diagnostics: Arc<[RepairDiagnostic]>,
    },
}

fn resolve_pieces(pieces: Vec<Piece>) -> Vec<ResolvedPiece> {
    pieces
        .into_iter()
        .map(|piece| match piece {
            Piece::Text { text, runs, map, clicks, pills } => ResolvedPiece::Text { text, runs, map, clicks, pills },
            Piece::Math { source, display, raw_range, layout, diagnostics } => {
                let (laid, diagnostics) = match layout {
                    Some(l) => (Ok(l), diagnostics),
                    None => match rich::layout_math_tolerant(&source, display) {
                        Ok(tol) => (Ok(tol.layout), tol.diagnostics),
                        Err(e) => (Err(e), Arc::from([])),
                    },
                };
                ResolvedPiece::Math { source, display, raw_range, laid, diagnostics }
            }
        })
        .collect()
}

/// Compare two internal link IDs canonically (32 hex digits, ignoring UUID hyphens and ASCII case).
pub fn same_internal_link_id(a: &str, b: &str) -> bool {
    let mut ai = a.bytes().filter(|&c| c != b'-').map(|c| c.to_ascii_lowercase());
    let mut bi = b.bytes().filter(|&c| c != b'-').map(|c| c.to_ascii_lowercase());
    loop {
        match (ai.next(), bi.next()) {
            (Some(x), Some(y)) if x == y => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

/// Render `Piece::Text` and `Piece::Math` slices into inline/block GPUI elements with
/// default static token rendering and no click handlers.
pub fn render_rich_pieces(
    pieces: Vec<Piece>,
    opts: &RichDisplayOptions<'_>,
    window: &Window,
    render_math_badge: impl FnMut(&RichMathPiece) -> Option<AnyElement>,
) -> Vec<AnyElement> {
    render_rich_pieces_with(pieces, opts, window, |tok| tok.element.into_any_element(), render_math_badge, |_| None)
}

/// Render `Piece::Text` and `Piece::Math` slices using one shared token-assembly and
/// math-layout loop, allowing callers to wrap text tokens with pointer handlers, attach
/// diagnostic warning badges, and install math click handlers.
pub fn render_rich_pieces_with(
    pieces: Vec<Piece>,
    opts: &RichDisplayOptions<'_>,
    window: &Window,
    mut decorate_token: impl FnMut(RichTextToken) -> AnyElement,
    mut render_math_badge: impl FnMut(&RichMathPiece) -> Option<AnyElement>,
    mut math_click: impl FnMut(&RichMathPiece) -> Option<RichMathClick>,
) -> Vec<AnyElement> {
    let resolved = resolve_pieces(pieces);
    let fs = px(opts.font_size);
    let line_h_px = px(opts.line_h);
    let mfs = opts.font_size * MATH_SCALE;

    let (base_from_bottom, extra_depth) = match opts.math_layout {
        MathDisplayLayout::Compact => (px(0.), px(0.)),
        MathDisplayLayout::BaselineAligned { .. } => {
            let ref_run = TextRun {
                len: 1,
                font: opts.font.clone(),
                color: opts.color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let ref_line = window.text_system().layout_line(" ", fs, &[ref_run], None);
            let base_from_bottom = (line_h_px - ref_line.ascent - ref_line.descent) / 2. + ref_line.descent;
            let extra_depth = resolved
                .iter()
                .filter_map(|p| match p {
                    ResolvedPiece::Math { display: false, laid: Ok(l), .. } => Some((px(l.depth * mfs) - base_from_bottom).max(px(0.))),
                    _ => None,
                })
                .fold(px(0.), Pixels::max);
            (base_from_bottom, extra_depth)
        }
    };

    let mut children: Vec<AnyElement> = Vec::new();
    for piece in resolved {
        match piece {
            ResolvedPiece::Text { text, runs, map, clicks, pills } => {
                let map = Rc::new(map);
                let clicks = Rc::new(clicks);
                for tok in rich::tokens_preserving_pills(&text, &pills) {
                    let start = tok.start;
                    let s = text[tok.clone()].to_string();
                    let r = rich::slice_runs(&runs, tok.clone());
                    let p = rich::slice_pills(&pills, tok);
                    let leading_icon_pad = pill_left_reserve(&p, fs);
                    let trailing_pill_pad = pill_right_reserve(&p, s.len());
                    let last_glyph_offset = s.char_indices().next_back().map_or(0, |(i, _)| i);
                    let styled = PilledText::new(s, r, p, opts.pill_radius);
                    let layout = styled.layout().clone();
                    let element = div()
                        .h(line_h_px)
                        .when(leading_icon_pad > px(0.), |d| d.pl(leading_icon_pad))
                        .when(trailing_pill_pad > px(0.), |d| d.pr(trailing_pill_pad))
                        .child(styled);
                    children.push(decorate_token(RichTextToken {
                        target: RichTextTarget {
                            child_index: children.len(),
                            start,
                            layout,
                            map: Rc::clone(&map),
                            clicks: Rc::clone(&clicks),
                            leading_icon_pad,
                            trailing_pill_pad,
                            last_glyph_offset,
                        },
                        extra_depth,
                        element,
                    }));
                }
            }
            ResolvedPiece::Math { source, display, raw_range, laid, diagnostics } => {
                let hard_error = laid.as_ref().err().map(|e| SharedString::from(e.clone()));
                let info = RichMathPiece { source: source.clone(), display, raw_range: raw_range.clone(), diagnostics, hard_error };
                let warn_badge = render_math_badge(&info);
                let click = math_click(&info);
                let pad = match opts.math_layout {
                    MathDisplayLayout::Compact => px(0.),
                    MathDisplayLayout::BaselineAligned { .. } if display => px(0.),
                    MathDisplayLayout::BaselineAligned { .. } => match &laid {
                        Ok(layout) => (base_from_bottom + extra_depth - px(layout.depth * mfs)).max(px(0.)),
                        Err(_) => extra_depth,
                    },
                };
                let math_el = math(source, display).font_size(px(mfs)).color(opts.color).with_layout(laid);

                match (opts.math_layout, click) {
                    (MathDisplayLayout::Compact, None) => {
                        if display {
                            children.push(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .py_1()
                                    .child(math_el)
                                    .children(warn_badge)
                                    .into_any_element(),
                            );
                        } else if let Some(badge) = warn_badge {
                            children
                                .push(div().px(px(1.)).flex().items_center().gap(px(1.)).child(math_el).child(badge).into_any_element());
                        } else {
                            children.push(div().px(px(1.)).child(math_el).into_any_element());
                        }
                    }
                    (layout_mode, Some(RichMathClick { id, on_click })) => {
                        let align = match layout_mode {
                            MathDisplayLayout::Compact => MathAlign::Left,
                            MathDisplayLayout::BaselineAligned { align } => align,
                        };
                        let math_bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
                        let mb_record = Rc::clone(&math_bounds);
                        let el = div()
                            .relative()
                            .child(math_el)
                            .child(canvas(move |b, _, _| mb_record.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                            .into_any_element();
                        let on_click: Rc<dyn Fn(usize, &MouseDownEvent, &mut Window, &mut App)> = Rc::from(on_click);
                        let make_handler =
                            |bounds: Rc<Cell<Bounds<Pixels>>>, cb: Rc<dyn Fn(usize, &MouseDownEvent, &mut Window, &mut App)>| {
                                let range = raw_range.clone();
                                move |ev: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                                    let b = bounds.get();
                                    let raw_ix = if ev.position.x - b.origin.x < b.size.width * 0.5 { range.start } else { range.end };
                                    cb(raw_ix, ev, window, cx);
                                }
                            };
                        if display {
                            let row = div()
                                .id(id)
                                .w_full()
                                .flex()
                                .py_1()
                                .child(div().flex().items_center().gap(px(6.)).child(el).children(warn_badge));
                            let row = match align {
                                MathAlign::Center => row.justify_center(),
                                MathAlign::Left => row.justify_start(),
                            };
                            children.push(
                                row.on_mouse_down(MouseButton::Left, make_handler(Rc::clone(&math_bounds), Rc::clone(&on_click)))
                                    .on_mouse_down(MouseButton::Right, make_handler(math_bounds, on_click))
                                    .into_any_element(),
                            );
                        } else {
                            let math_hit = div()
                                .id(id)
                                .min_h(line_h_px)
                                .flex()
                                .flex_col()
                                .justify_end()
                                .pb(pad)
                                .px(px(1.))
                                .child(el)
                                .on_mouse_down(MouseButton::Left, make_handler(Rc::clone(&math_bounds), Rc::clone(&on_click)))
                                .on_mouse_down(MouseButton::Right, make_handler(math_bounds, on_click))
                                .into_any_element();
                            if let Some(badge) = warn_badge {
                                children.push(
                                    div()
                                        .flex()
                                        .items_end()
                                        .gap(px(1.))
                                        .child(math_hit)
                                        .child(div().pb(extra_depth).h(line_h_px).flex().items_center().child(badge))
                                        .into_any_element(),
                                );
                            } else {
                                children.push(math_hit);
                            }
                        }
                    }
                    (MathDisplayLayout::BaselineAligned { align }, None) => {
                        if display {
                            let row = div()
                                .w_full()
                                .flex()
                                .py_1()
                                .child(div().flex().items_center().gap(px(6.)).child(math_el).children(warn_badge));
                            let row = match align {
                                MathAlign::Center => row.justify_center(),
                                MathAlign::Left => row.justify_start(),
                            };
                            children.push(row.into_any_element());
                        } else {
                            let math_slot =
                                div().min_h(line_h_px).flex().flex_col().justify_end().pb(pad).px(px(1.)).child(math_el).into_any_element();
                            if let Some(badge) = warn_badge {
                                children.push(
                                    div()
                                        .flex()
                                        .items_end()
                                        .gap(px(1.))
                                        .child(math_slot)
                                        .child(div().pb(extra_depth).h(line_h_px).flex().items_center().child(badge))
                                        .into_any_element(),
                                );
                            } else {
                                children.push(math_slot);
                            }
                        }
                    }
                }
            }
        }
    }
    children
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_internal_link_id_matches_case_and_uuid_hyphens() {
        let bare = "c239e043175d4aa28788a118eaf4eb92";
        let dashed_upper = "C239E043-175D-4AA2-8788-A118EAF4EB92";
        let other = "c239e043175d4aa28788a118eaf4eb93";
        assert!(same_internal_link_id(bare, dashed_upper));
        assert!(same_internal_link_id(dashed_upper, bare));
        assert!(!same_internal_link_id(bare, other));
        assert!(!same_internal_link_id(bare, "c239e043"));
    }
}
