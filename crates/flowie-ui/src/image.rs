//! Image display utilities: extension detection, display box/frame sizing,
//! and row thumbnail presentation.
//!
//! Display-only: tree slot placement, node insertion, blob persistence, and
//! preview/clipboard domain actions live in `flowie-app`.

use std::path::Path;

use gpui::{div, img, prelude::*, px, Div, ElementId, ImageSource, ObjectFit, SharedString, Stateful, StyledImage};

use crate::ui::theme::{Radii, Theme};

/// Widest and tallest an image shows in a row, in points.
pub const MAX_W: f32 = 560.;
pub const MAX_H: f32 = 360.;

/// Fallback display size `(width, height)` in points when intrinsic pixel
/// dimensions are unknown.
pub const DEFAULT_BOX: (f32, f32) = (240., 160.);

/// Total horizontal/vertical frame inset (`1 px` border + `1 px` padding per side).
pub const FRAME_INSET: f32 = 4.;

/// Files whose extension says image.
pub fn is_image_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["png", "jpg", "jpeg", "gif", "webp", "svg"].contains(&e.to_ascii_lowercase().as_str()))
}

/// Display size `(width, height)` in points for an image with optional
/// intrinsic pixel dimensions, clamped proportionally to `MAX_W × MAX_H`
/// without upscaling.
pub fn image_box(dimensions: Option<(u32, u32)>) -> (f32, f32) {
    let Some((w, h)) = dimensions.filter(|&(w, h)| w > 0 && h > 0) else {
        return DEFAULT_BOX;
    };
    let (w, h) = (w as f32, h as f32);
    let scale = (MAX_W / w).min(MAX_H / h).min(1.);
    ((w * scale).round().max(1.), (h * scale).round().max(1.))
}

/// Framed thumbnail size `(width, height)` in points including `FRAME_INSET`,
/// scaled down proportionally when `available_width` is narrower than the
/// unclamped box.
pub fn fit_image_frame(dimensions: Option<(u32, u32)>, available_width: Option<f32>) -> (f32, f32) {
    let (base_w, base_h) = image_box(dimensions);
    let Some(avail_w) = available_width else {
        return (base_w + FRAME_INSET, base_h + FRAME_INSET);
    };
    let max_inner_w = (avail_w - FRAME_INSET).max(1.);
    let scale = (max_inner_w / base_w.max(1.)).min(1.);
    let inner_w = (base_w * scale).round().max(1.);
    let inner_h = (base_h * scale).round().max(1.);
    (inner_w + FRAME_INSET, inner_h + FRAME_INSET)
}

/// Visual thumbnail frame for an image row, including missing-image fallback
/// and loading placeholder. Callers attach pointer or preview handlers on top.
pub fn image_frame(
    id: impl Into<ElementId>,
    source: impl Into<ImageSource>,
    frame_size: (f32, f32),
    missing_label: impl Into<SharedString>,
    theme: &Theme,
) -> Stateful<Div> {
    let (w, h) = frame_size;
    let inner_radius = Radii::inner(theme.radius.md);
    let code_bg = theme.colors.code_bg;
    let muted = theme.colors.muted;
    let missing = missing_label.into();
    div()
        .id(id)
        .mt(px(2.))
        .mb(px(4.))
        .w(px(w))
        .h(px(h))
        .max_w_full()
        .p(px(1.))
        .border_1()
        .border_color(theme.colors.divider)
        .bg(theme.colors.input_bg)
        .rounded(theme.radius.md)
        .overflow_hidden()
        .cursor_pointer()
        .child(
            img(source)
                .size_full()
                .rounded(inner_radius)
                .object_fit(ObjectFit::Contain)
                .with_fallback(move || {
                    div()
                        .size_full()
                        .rounded(inner_radius)
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(code_bg)
                        .text_color(muted)
                        .text_size(px(12.))
                        .child(missing.clone())
                        .into_any_element()
                })
                .with_loading(move || div().size_full().rounded(inner_radius).bg(code_bg).into_any_element()),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_supported_image_extensions_case_insensitively() {
        for path in ["a.png", "b.JPG", "c.jpeg", "d.Gif", "e.webp", "f.SVG"] {
            assert!(is_image_path(Path::new(path)), "expected image path: {path}");
        }
        for path in ["note.md", "archive.flowie", "no_extension", "photo.bmp"] {
            assert!(!is_image_path(Path::new(path)), "expected non-image path: {path}");
        }
    }

    #[test]
    fn image_box_clamps_proportionally_without_upscaling() {
        assert_eq!(image_box(None), DEFAULT_BOX);
        assert_eq!(image_box(Some((0, 400))), DEFAULT_BOX);
        assert_eq!(image_box(Some((400, 0))), DEFAULT_BOX);
        assert_eq!(image_box(Some((300, 200))), (300., 200.));
        assert_eq!(image_box(Some((1120, 560))), (560., 280.));
        assert_eq!(image_box(Some((360, 720))), (180., 360.));
    }

    #[test]
    fn fit_image_frame_scales_down_only_when_column_is_narrower() {
        assert_eq!(fit_image_frame(Some((1120, 560)), None), (564., 284.));
        assert_eq!(fit_image_frame(Some((1120, 560)), Some(800.)), (564., 284.));
        assert_eq!(fit_image_frame(Some((1120, 560)), Some(304.)), (304., 154.));
        assert_eq!(fit_image_frame(None, Some(124.)), (124., 84.));
    }
}
