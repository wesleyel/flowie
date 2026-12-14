//! Full-width status/error banner and the shared reading measure for notices.

use gpui::{div, prelude::*, px, relative, AnyElement, App, IntoElement, Pixels, ScrollHandle, SharedString, Size, Window};

use crate::ui::scrollbar::ScrollArea;
use crate::ui::styled::{h_flex, v_flex};
use crate::ui::theme::{ActiveTheme, Theme};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BannerTone {
    Danger,
    Accent,
}

/// Full-width alert banner pinned beneath the menu bar (load/save errors, updates, etc.).
#[derive(IntoElement)]
pub struct Banner {
    message: SharedString,
    tone: BannerTone,
    action: Option<AnyElement>,
}

impl Banner {
    pub fn danger(message: impl Into<SharedString>) -> Self {
        Self { message: message.into(), tone: BannerTone::Danger, action: None }
    }

    pub fn accent(message: impl Into<SharedString>) -> Self {
        Self { message: message.into(), tone: BannerTone::Accent, action: None }
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }
}

/// The shell can show load, save and update notices together. Give each a
/// bounded number of *whole* lines, with actions outside the scrolling copy.
pub(super) struct NoticeLayout {
    pub edge: Pixels,
    pub pad: Pixels,
    line: Pixels,
    gap: Pixels,
    stacked: bool,
    height: Pixels,
}

impl NoticeLayout {
    pub fn measure(view: Size<Pixels>, theme: Theme) -> Self {
        let k = theme.ui_scale;
        let compact = view.width < px(420.) || view.height < px(360.);
        Self {
            edge: if compact { px(8.) } else { px((16. * k).round()) },
            pad: px((if view.height < px(360.) { 3. * k } else { 6. * k }).round()),
            line: px((18. * k).round()),
            gap: px((5. * k).round()),
            stacked: view.width < px(440. * k),
            height: view.height,
        }
    }

    fn lines(&self, budget: Pixels, max: f32) -> Pixels {
        self.line * ((budget - self.pad * 2.) / self.line).floor().clamp(1., max)
    }

    fn banner_limit(&self, buttons: Pixels) -> Pixels {
        self.lines(self.height * 0.23 - px(1.) - buttons, 5.)
    }

    pub fn toast_limit(&self) -> Pixels {
        self.lines(self.height * 0.45 - px(2.), 12.)
    }

    pub fn message(&self, role: &'static str, message: SharedString, limit: Pixels, window: &mut Window) -> ScrollArea {
        // Keep a scrolled error in place across shell redraws. A replacement
        // starts at its first line. Never use potentially private text as an id.
        let scroll = window.with_global_id(role.into(), |id, window| {
            window.with_element_state(id, |old: Option<(SharedString, ScrollHandle)>, _| {
                let handle = old.filter(|(text, _)| text == &message).map(|(_, handle)| handle).unwrap_or_default();
                (handle.clone(), (message.clone(), handle))
            })
        });
        let copy = div()
            .id((role, 0usize))
            .min_w_0()
            .max_h(limit)
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .pr(px(14.)) // room for the overlay thumb, even over the last characters of a path
            .whitespace_normal()
            .line_height(self.line)
            .child(message);
        ScrollArea::new((role, 1usize), &scroll, copy).min_w_0()
    }
}

impl RenderOnce for Banner {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let layout = NoticeLayout::measure(window.viewport_size(), theme);
        let (ink, role) = match (self.tone, self.action.is_some()) {
            (BannerTone::Danger, false) => (theme.colors.danger, "error-notice"),
            (BannerTone::Danger, true) => (theme.colors.danger, "error-with-action"),
            (BannerTone::Accent, false) => (theme.colors.accent, "status-notice"),
            (BannerTone::Accent, true) => (theme.colors.accent, "status-with-action"),
        };
        let stacked = self.action.is_some() && layout.stacked;
        let buttons = if stacked { theme.control.button() + layout.gap } else { px(0.) };
        let copy = layout.message(role, self.message, layout.banner_limit(buttons), window);
        let mark = div()
            .flex_none()
            .w(px(2.5 * theme.ui_scale))
            .h(theme.font_size.body)
            .mt((layout.line - theme.font_size.body) * 0.5)
            .rounded_full()
            .bg(ink);
        let message = h_flex()
            .items_start()
            .min_w_0()
            .gap(px(8. * theme.ui_scale))
            .when(stacked, |d| d.w_full())
            .when(!stacked, |d| d.flex_1())
            .child(mark)
            .child(copy.flex_1());

        let row = if stacked { v_flex().items_end().gap(layout.gap) } else { h_flex() };
        row.id(role)
            .flex_none()
            .w_full()
            .min_w_0()
            .px(layout.edge)
            .py(layout.pad)
            .bg(ink.opacity(if self.tone == BannerTone::Danger { 0.075 } else { 0.05 }))
            .border_b_1()
            .border_color(theme.colors.divider)
            .text_size(theme.font_size.sub)
            .text_color(theme.colors.text)
            .child(message)
            .when_some(self.action, |d, action| {
                // A supplied action can itself be a row of nonshrinking buttons.
                // Even if a custom font makes it wider than the window, keep its start reachable.
                d.child(
                    h_flex()
                        .id("notice-actions")
                        .flex_none()
                        .max_w(relative(if stacked { 1. } else { 0.55 }))
                        .overflow_x_scroll()
                        .child(h_flex().flex_none().child(action)),
                )
            })
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use gpui::{size, Context, TestAppContext};

    use super::*;
    use crate::components::{Button, Toast};
    use crate::ui::theme::{set_active_theme, ThemeOptions, ThemeRegistry};

    #[test]
    fn notice_budgets_keep_the_editor_and_full_lines_on_short_windows() {
        for ui_size in [11, 13, 18] {
            let theme = ThemeRegistry::builtin().resolve(&ThemeOptions { ui_size, ..Default::default() });
            for (w, h) in [(320., 240.), (320., 640.), (390., 844.), (640., 320.), (1280., 800.)] {
                let frame = NoticeLayout::measure(size(px(w), px(h)), theme);
                let actions = if frame.stacked { frame.gap + theme.control.button() } else { px(0.) };
                let plain = frame.banner_limit(px(0.));
                let with_actions = frame.banner_limit(actions);
                for limit in [plain, with_actions, frame.toast_limit()] {
                    assert!(limit >= frame.line && (limit / frame.line).fract() == 0.);
                }
                let controls = (with_actions + actions).max(theme.control.button());
                let chrome = frame.pad * 2. + px(1.);
                assert!(plain + controls * 2. + chrome * 3. < px(h));
                assert!(frame.toast_limit() + chrome + px(1.) + frame.edge < px(h));
                if w <= 390. && ui_size >= 13 {
                    assert!(frame.stacked);
                }
            }
        }
    }

    // Exercise the real GPUI boxes without a shell, document, updater or click handlers.
    struct Notices {
        root: ScrollHandle,
        actions: ScrollHandle,
        theme: Theme,
        message: SharedString,
    }

    impl Render for Notices {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            set_active_theme(self.theme, cx);
            window.set_rem_size(self.theme.rem_size());
            let buttons = h_flex()
                .id("probe-buttons")
                .track_scroll(&self.actions)
                .gap_2()
                .child(Button::secondary("probe-view", "View & Update"))
                .child(Button::plain("probe-dismiss", "Dismiss"));
            v_flex()
                .id("probe-notices")
                .track_scroll(&self.root)
                .relative()
                .size_full()
                .font_family(self.theme.fonts.ui)
                .child(Banner::danger(self.message.clone()))
                .child(Banner::accent(self.message.clone()).action(buttons))
                .child(Toast::new(self.message.clone()).opacity(0.85))
        }
    }

    #[gpui::test]
    fn notice_boxes_wrap_long_tokens_keep_both_actions_and_shrink_for_short_copy(cx: &mut TestAppContext) {
        let root = ScrollHandle::new();
        let actions = ScrollHandle::new();
        let theme = ThemeRegistry::builtin().resolve(&ThemeOptions { ui_size: 18, dark: true, ..Default::default() });
        let (probe, cx) =
            cx.add_window_view(|_, _| Notices { root: root.clone(), actions: actions.clone(), theme, message: "Paper".repeat(80).into() });
        for (w, h) in [(320., 640.), (390., 844.), (640., 320.), (1280., 800.)] {
            let size = size(px(w), px(h));
            let frame = NoticeLayout::measure(size, theme);
            cx.simulate_resize(size);
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let plain = root.bounds_for_item(0).unwrap();
            let banner = root.bounds_for_item(1).unwrap();
            let toast = root.bounds_for_item(2).unwrap();
            let view = actions.bounds_for_item(0).unwrap();
            let dismiss = actions.bounds_for_item(1).unwrap();
            assert_eq!(plain.size.width, size.width);
            assert!(plain.size.height >= frame.line * 2.);
            assert!(plain.bottom() <= banner.top() && banner.bottom() < size.height);
            assert!(view.left() >= frame.edge && view.right() <= dismiss.left());
            assert!(dismiss.right() <= size.width - frame.edge);
            assert!(view.top() >= banner.top() && dismiss.bottom() <= banner.bottom());
            if frame.stacked {
                assert!(view.top() >= banner.top() + frame.line);
            }
            assert!(toast.size.height >= frame.line * 2. && toast.top() > px(0.));
            assert!(toast.left() >= frame.edge && toast.right() == size.width - frame.edge);
            assert_eq!(toast.bottom(), size.height - frame.edge);
        }
        probe.update(cx, |p, cx| {
            p.message = "Done".into();
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let short = root.bounds_for_item(2).unwrap();
        assert!(short.size.width > px(0.) && short.size.width < theme.font_size.body * 10.);
    }
}
