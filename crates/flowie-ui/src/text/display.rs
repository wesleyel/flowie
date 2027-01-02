//! Rich text with inline and display math as wrapped flex items, for the dense previews in the
//! page footer. Outline rows use [`SegmentedText`](crate::text::segmented::SegmentedText),
//! which lays a row out the same at rest and while it is edited.

use std::ops::Range;
use std::sync::Arc;

use gpui::{div, prelude::*, px, AnyElement, Font, Hsla, Pixels, SharedString};
use mathglyph::{math, MathFontChoice, MathLayout, RepairDiagnostic};

use crate::text::editor::{pill_left_reserve, pill_right_reserve, PilledText};
use crate::text::rich::{self, Piece, MATH_SCALE};

/// Style options for [`render_rich_pieces`].
pub struct RichDisplayOptions<'a> {
    pub font: &'a Font,
    pub font_size: f32,
    pub line_h: f32,
    pub color: Hsla,
    pub pill_radius: Pixels,
}

/// Resolved metadata for a displayed math piece, passed to host badge and click hooks.
pub struct RichMathPiece {
    pub source: SharedString,
    pub display: bool,
    pub raw_range: Range<usize>,
    pub diagnostics: Arc<[RepairDiagnostic]>,
    pub hard_error: Option<SharedString>,
}

type LaidMath = (Result<Arc<MathLayout>, String>, Arc<[RepairDiagnostic]>);

fn resolve_math(
    source: &str,
    display: bool,
    choice: MathFontChoice,
    layout: Option<Arc<MathLayout>>,
    diagnostics: Arc<[RepairDiagnostic]>,
) -> LaidMath {
    match layout {
        Some(layout) => (Ok(layout), diagnostics),
        None => match rich::layout_math_tolerant_with_font(source, display, choice) {
            Ok(tolerant) => (Ok(tolerant.layout), tolerant.diagnostics),
            Err(e) => (Err(e), Arc::from([])),
        },
    }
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

/// Render `pieces` into flex items, one for each wrap token, with display math on a line of its
/// own. `render_math_badge` may put a warning after a formula.
pub fn render_rich_pieces(
    pieces: Vec<Piece>,
    opts: &RichDisplayOptions<'_>,
    mut render_math_badge: impl FnMut(&RichMathPiece) -> Option<AnyElement>,
) -> Vec<AnyElement> {
    let font_size = px(opts.font_size);
    let mut children: Vec<AnyElement> = Vec::new();
    for piece in pieces {
        match piece {
            Piece::Text { text, runs, pills, .. } => {
                for tok in rich::tokens_preserving_pills(&text, &pills) {
                    let shown = text[tok.clone()].to_string();
                    let runs = rich::slice_runs(&runs, tok.clone());
                    let pills = rich::slice_pills(&pills, tok);
                    let left = pill_left_reserve(&pills, font_size);
                    let right = pill_right_reserve(&pills, shown.len());
                    let text = PilledText::new(shown, runs, pills, opts.pill_radius);
                    children.push(div().h(px(opts.line_h)).pl(left).pr(right).child(text).into_any_element());
                }
            }
            Piece::Math { source, display, raw_range, layout, diagnostics, font_choice } => {
                let (laid, diagnostics) = resolve_math(&source, display, font_choice, layout, diagnostics);
                let hard_error = laid.as_ref().err().map(|e| SharedString::from(e.clone()));
                let badge = render_math_badge(&RichMathPiece { source: source.clone(), display, raw_range, diagnostics, hard_error });
                let math = math(source, display)
                    .font_choice(font_choice)
                    .font_size(px(opts.font_size * MATH_SCALE))
                    .color(opts.color)
                    .with_layout(laid);
                let slot = div().flex().items_center().child(math).children(badge);
                children.push(if display { slot.w_full().gap(px(6.)).py_1() } else { slot.gap(px(1.)).px(px(1.)) }.into_any_element());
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
