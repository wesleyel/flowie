//! Full-screen image lightbox modal component.
//!
//! Callers project an `ImageSource` (or pre-configured `gpui::Img`), plain-text
//! caption, and localized dismiss hint, receiving [`ImagePreviewIntent::Close`]
//! on pointer or keyboard dismissal.

use std::rc::Rc;

use gpui::{
    div, hsla, img, prelude::*, px, AnyElement, App, FocusHandle, Hsla, ImageSource, Img, KeyDownEvent, MouseButton, ObjectFit, Pixels,
    ScrollHandle, SharedString, Size, StyledImage, Window,
};

use crate::ui::anim::{apply_enter_motion, MotionAxis, MotionFrame};
use crate::ui::scrollbar::scrollbar;
use crate::ui::styled::{v_flex, StyledExt};
use crate::ui::theme::{ActiveTheme, Theme};

pub const PREVIEW_FIT: ObjectFit = ObjectFit::ScaleDown;

/// The picture gets all unused space. Only the caption scrolls; its maximum
/// height is a whole number of lines, not a percentage that cuts through type.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviewFrame {
    pub side: Pixels,
    pub edge: Pixels,
    pub gap: Pixels,
    pub line: Pixels,
    pub caption_limit: Pixels,
    pub hint: Pixels,
}

impl PreviewFrame {
    pub fn measure(view: Size<Pixels>, scale: f32) -> Self {
        let w = f32::from(view.width);
        let h = f32::from(view.height);
        let short = h < 420.;
        let side = if w < 480. || short { 8. } else { (w / 48.).round().clamp(12., 28.) };
        let edge = (h / 52.).floor().clamp(6., 20.);
        let gap = if short { 4. } else { (6. * scale).round() };
        let hint = if h < 224. { 0. } else { (15. * scale).round() };
        let line = (19. * scale).round();
        let budget = h * 0.28 - 2. * (edge + gap) - hint;
        let rows = (budget / line).floor().clamp(1., 4.);
        Self { side: px(side), edge: px(edge), gap: px(gap), line: px(line), caption_limit: px(rows * line), hint: px(hint) }
    }
}

/// An opaque, low-chroma matte keeps the document and its selection from
/// showing through. Take the warm/cool bias from the theme, never its accent.
pub fn preview_tones(theme: Theme) -> (Hsla, Hsla) {
    let (ink, paper) = if theme.dark { (theme.colors.bg, theme.colors.text) } else { (theme.colors.text, theme.colors.bg) };
    let matte = hsla(ink.h, ink.s.min(0.08), ink.l.clamp(0.075, 0.12), 1.);
    let caption = hsla(paper.h, paper.s.min(0.12), paper.l.clamp(0.9, 0.96), 1.);
    (matte, caption)
}

// Resolve both percentages against the *final* slot, after the caption and
// hint take their lines. In normal flow GPUI's intrinsic image ratio can
// otherwise grow the child taller than its clip before ScaleDown sees it.
pub fn preview_stage(image: Img) -> gpui::Div {
    div().relative().flex_1().min_h_0().w_full().overflow_hidden().child(image.absolute().inset_0().size_full().object_fit(PREVIEW_FIT))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImagePreviewIntent {
    Close,
}

pub struct ImagePreview {
    pub image: Img,
    pub caption: SharedString,
    pub hint: SharedString,
}

impl ImagePreview {
    pub fn new(source: impl Into<ImageSource>, caption: impl Into<SharedString>, hint: impl Into<SharedString>) -> Self {
        Self { image: img(source.into()), caption: caption.into(), hint: hint.into() }
    }

    pub fn paint(
        self,
        focus: &FocusHandle,
        caption_scroll: &ScrollHandle,
        window: &Window,
        cx: &App,
        on_intent: impl Fn(&ImagePreviewIntent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.paint_with_motion(focus, caption_scroll, MotionFrame::SETTLED, window, cx, on_intent)
    }

    pub fn paint_with_motion(
        self,
        focus: &FocusHandle,
        caption_scroll: &ScrollHandle,
        motion: MotionFrame,
        window: &Window,
        cx: &App,
        on_intent: impl Fn(&ImagePreviewIntent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let theme = cx.theme();
        let frame = PreviewFrame::measure(window.viewport_size(), theme.ui_scale);
        let (matte, ink) = preview_tones(theme);
        let emit = Rc::new(on_intent);
        let on_click = emit.clone();
        let on_key = emit;

        v_flex()
            .id("image-preview-modal")
            .track_focus(focus)
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .gap(frame.gap)
            .px(frame.side)
            .py(frame.edge)
            .bg(if motion.is_settled() { matte } else { matte.opacity(motion.scrim_factor()) })
            .occlude()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| on_click(&ImagePreviewIntent::Close, window, cx))
            .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                if matches!(ev.keystroke.key.as_str(), "escape" | "space" | "enter") && !ev.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    on_key(&ImagePreviewIntent::Close, window, cx);
                }
            })
            .child(apply_enter_motion(preview_stage(self.image), motion, MotionAxis::YUp))
            .when(!self.caption.trim().is_empty(), |d| {
                let text = div()
                    .id("image-caption")
                    .w_full()
                    .max_h(frame.caption_limit)
                    .overflow_y_scroll()
                    .track_scroll(caption_scroll)
                    .px_2()
                    .text_size(theme.font_size.body)
                    .line_height(frame.line)
                    .text_color(ink)
                    .text_center()
                    .child(div().w_full().min_w_0().child(self.caption));
                d.child(div().relative().flex_none().w_full().max_w(theme.font_size.body * 48.).child(text).child(scrollbar(
                    "image-caption-bar",
                    caption_scroll,
                    Theme { dark: true, ..theme },
                )))
            })
            .when(frame.hint > px(0.), |d| {
                d.child(
                    div()
                        .flex_none()
                        .max_w_full()
                        .truncate_line()
                        .text_size(theme.font_size.xs)
                        .line_height(frame.hint)
                        .text_color(ink.opacity(0.67))
                        .child(self.hint),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{point, size, Bounds, Context, DevicePixels, Render, TestAppContext};

    use super::*;
    use crate::ui::theme::set_active_theme;

    fn stage(w: f32, h: f32, scale: f32, lines: usize) -> Bounds<Pixels> {
        let view = size(px(w), px(h));
        let f = PreviewFrame::measure(view, scale);
        let caption = (f.line * lines as f32).min(f.caption_limit);
        let gaps = usize::from(lines > 0) + usize::from(f.hint > px(0.));
        let width = view.width - f.side * 2.;
        let height = view.height - f.edge * 2. - f.hint - caption - f.gap * gaps as f32;
        Bounds::new(point(f.side, f.edge), size(width, height))
    }

    #[test]
    fn long_captions_keep_a_whole_line_and_leave_the_picture_room() {
        for (w, h) in [(320., 640.), (390., 844.), (640., 320.), (480., 240.), (320., 180.), (1280., 800.)] {
            for scale in [11. / 13., 1., 18. / 13.] {
                let f = PreviewFrame::measure(size(px(w), px(h)), scale);
                let limit = f.caption_limit / f.line;
                assert!((1.0..=4.0).contains(&limit) && limit.fract() == 0.);
                let long = stage(w, h, scale, 150);
                assert_eq!(long, stage(w, h, scale, limit as usize));
                assert!(long.size.height >= px(h * 0.70));
                assert!(stage(w, h, scale, 0).size.height > stage(w, h, scale, 1).size.height);
            }
        }
    }

    #[test]
    fn synthetic_landscape_portrait_and_stamp_scale_down_without_cropping() {
        let portrait_window = stage(320., 640., 18. / 13., 20);
        let wide = PREVIEW_FIT.get_bounds(portrait_window, size(DevicePixels(640), DevicePixels(480)));
        assert_eq!(wide.origin.x, px(8.));
        assert_eq!(wide.size, size(px(304.), px(228.)));
        let landscape_window = stage(640., 320., 18. / 13., 20);
        let tall = PREVIEW_FIT.get_bounds(landscape_window, size(DevicePixels(480), DevicePixels(960)));
        assert_eq!(tall.size.height, landscape_window.size.height);
        assert_eq!(tall.size.width * 2., tall.size.height);
        let stamp = PREVIEW_FIT.get_bounds(portrait_window, size(DevicePixels(32), DevicePixels(24)));
        assert_eq!(stamp.size, size(px(32.), px(24.)));
    }

    #[gpui::test]
    fn preview_image_element_matches_the_allocated_slot_before_scaling(cx: &mut TestAppContext) {
        struct Probe(ScrollHandle);
        impl Render for Probe {
            fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let f = PreviewFrame::measure(window.viewport_size(), 18. / 13.);
                let source = ImageSource::Custom(Arc::new(|_, _| None));
                let image = img(source).aspect_ratio(4. / 3.);
                v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap(f.gap)
                    .px(f.side)
                    .py(f.edge)
                    .child(preview_stage(image).id("probe-stage").track_scroll(&self.0))
                    .child(div().flex_none().h(f.caption_limit))
                    .child(div().flex_none().h(f.hint))
            }
        }

        let slot = ScrollHandle::new();
        let (_, cx) = cx.add_window_view(|_, _| Probe(slot.clone()));
        for (w, h) in [(640., 320.), (320., 640.)] {
            cx.simulate_resize(size(px(w), px(h)));
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let bounds = slot.bounds_for_item(0).expect("image element laid out");
            assert_eq!(slot.bounds(), stage(w, h, 18. / 13., 20));
            assert_eq!(bounds, slot.bounds(), "do not clip a larger in-flow image");
            let fitted = PREVIEW_FIT.get_bounds(bounds, size(DevicePixels(640), DevicePixels(480)));
            assert!(fitted.left() >= bounds.left() && fitted.right() <= bounds.right());
            assert!(fitted.top() >= bounds.top() && fitted.bottom() <= bounds.bottom());
            assert!((fitted.size.width / fitted.size.height - 4. / 3.).abs() < 0.001);
        }
    }

    #[test]
    fn both_appearances_use_an_opaque_neutral_matte() {
        for theme in [Theme::light(), Theme::dark()] {
            let (matte, caption) = preview_tones(theme);
            assert_eq!(matte.a, 1.);
            assert!(matte.s <= 0.08 && matte.l <= 0.12);
            assert!(caption.l >= 0.9);
        }
    }

    struct StandalonePreviewHost {
        focus: FocusHandle,
        caption_scroll: ScrollHandle,
        intents: Vec<ImagePreviewIntent>,
    }

    impl StandalonePreviewHost {
        fn on_intent(&mut self, intent: &ImagePreviewIntent, _: &mut Window, cx: &mut Context<Self>) {
            self.intents.push(*intent);
            cx.notify();
        }
    }

    impl Render for StandalonePreviewHost {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let source = ImageSource::Custom(Arc::new(|_, _| None));
            let caption = SharedString::from(["Architecture", "diagram"].join(" "));
            div().relative().size_full().child(ImagePreview::new(source, caption, "Esc").paint(
                &self.focus,
                &self.caption_scroll,
                window,
                cx,
                cx.listener(Self::on_intent),
            ))
        }
    }

    #[gpui::test]
    fn standalone_image_preview_renders_caption_and_emits_close_on_click_and_keys(cx: &mut TestAppContext) {
        cx.update(|app| set_active_theme(Theme::light(), app));
        let (view, cx) = cx.add_window_view(|window, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            StandalonePreviewHost { focus, caption_scroll: ScrollHandle::new(), intents: Vec::new() }
        });
        cx.simulate_resize(size(px(800.), px(600.)));
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let caption_bounds = view.read_with(cx, |v, _| v.caption_scroll.bounds());
        assert!(caption_bounds.size.height > px(0.), "caption scroll container laid out");

        cx.simulate_mouse_down(point(px(400.), px(300.)), MouseButton::Left, Default::default());
        cx.simulate_mouse_up(point(px(400.), px(300.)), MouseButton::Left, Default::default());
        cx.run_until_parked();

        cx.update(|window, cx| {
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
        });
        cx.simulate_keystrokes("escape space enter");
        cx.run_until_parked();

        view.read_with(cx, |v, _| {
            assert_eq!(
                v.intents,
                vec![ImagePreviewIntent::Close, ImagePreviewIntent::Close, ImagePreviewIntent::Close, ImagePreviewIntent::Close]
            );
        });
    }
}
