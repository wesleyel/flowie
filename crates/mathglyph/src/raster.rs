//! Paint-only geometry for horizontal math rules, independent of layout and renderer.

/// Vertical extent of a horizontal rule in logical coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RuleRasterSpan {
    pub top: f64,
    pub height: f64,
}

/// Resolve a positive horizontal rule to paint coordinates on a device-pixel grid.
///
/// `center` is the rule's absolute center in the current raster target, `thickness`
/// its logical height, and `scale` the actual device-pixel scale of that target.
/// Rules at or below one physical pixel cover exactly one pixel row, centered as
/// closely as possible (ties toward increasing coordinates). Thicker rules
/// retain their mathematical thickness and center. The formula's layout, baseline,
/// glyph positions, and horizontal rule extent are not changed.
///
/// Use only for semantic horizontal rules, never arbitrary rectangles (for example
/// colorbox backgrounds or the radical bar that must join its surd glyph).
/// Returns `None` for zero, negative or non-finite paint geometry.
pub fn rule_raster_span(center: f64, thickness: f64, scale: f64) -> Option<RuleRasterSpan> {
    if !center.is_finite() || !thickness.is_finite() || thickness <= 0.0 || !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let physical_center = center * scale;
    let physical_height = thickness * scale;
    if !physical_center.is_finite() || !physical_height.is_finite() {
        return None;
    }
    let span = if physical_height <= 1.0 {
        RuleRasterSpan { top: physical_center.floor() / scale, height: 1.0 / scale }
    } else {
        RuleRasterSpan { top: center - thickness / 2.0, height: thickness }
    };
    (span.top.is_finite() && span.height.is_finite() && (span.top + span.height).is_finite()).then_some(span)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{layout, DisplayItem};

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn thin_rules_cover_one_physical_row_at_fractional_origins_and_dprs() {
        for scale in [1.0, 1.25, 1.5, 2.0, 3.0] {
            for cy in [-10.8, -1.0, -0.000_001, 0.0, 0.000_001, 0.5, 1.0, 27.625] {
                for height in [0.03, 0.5, 1.0] {
                    let span = rule_raster_span(cy / scale, height / scale, scale).unwrap();
                    near(span.top * scale, (span.top * scale).round());
                    near(span.height * scale, 1.0);
                    let displacement = (span.top + span.height / 2.0) * scale - cy;
                    assert!(displacement.abs() <= 0.5 + 1e-9, "{displacement} at {scale}x");
                }
            }
        }
    }

    #[test]
    fn thicker_rules_and_invalid_inputs() {
        for scale in [1.0, 1.25, 1.5, 2.0, 3.0] {
            let span = rule_raster_span(2.125, 1.3 / scale, scale).unwrap();
            near(span.height, 1.3 / scale);
            near(span.top + span.height / 2.0, 2.125);
        }
        for (center, thickness, scale) in [
            (f64::NAN, 1.0, 1.0),
            (1.0, f64::INFINITY, 1.0),
            (1.0, 0.0, 1.0),
            (1.0, -1.0, 1.0),
            (1.0, 1.0, 0.0),
            (1.0, 1.0, -1.0),
            (1.0, 1.0, f64::NAN),
            (f64::MAX, 1.0, 2.0),
        ] {
            assert_eq!(rule_raster_span(center, thickness, scale), None);
        }
    }

    #[test]
    fn actual_formula_rules_snap_without_relayout() {
        // The same KaTeX display list is shared by reading, editing and preview.
        for source in [r"\frac{a}{b}", r"x^{\frac{a}{b}}", r"\overline{x} + \underline{x}", r"\rule{1em}{0.04em}"] {
            let laid = layout(source, false).unwrap();
            let before = (laid.width, laid.height, laid.depth);
            let mut rules = 0;
            for item in laid.items() {
                if let DisplayItem::Line { y, thickness, .. } = item {
                    rules += 1;
                    for fs in [12.0, 15.0, 18.0] {
                        for scale in [1.0, 1.25, 2.0, 3.0] {
                            let center = *y * fs + 0.375;
                            let height = *thickness * fs;
                            let span = rule_raster_span(center, height, scale).unwrap();
                            if height * scale <= 1.0 {
                                near(span.height * scale, 1.0);
                                near(span.top * scale, (span.top * scale).round());
                            } else {
                                near(span.height, height);
                                near(span.top + height / 2.0, center);
                            }
                        }
                    }
                }
            }
            assert!(rules > 0, "missing semantic rule in {source}");
            assert_eq!((laid.width, laid.height, laid.depth), before);
            assert!(std::sync::Arc::ptr_eq(&laid, &layout(source, false).unwrap()));
        }
    }
}
