//! Modal confirmation layout and window-close confirmation sheet.
//!
//! Pure GPUI presentation: callers supply localized copy and current state, and
//! handle [`ConfirmDialogIntent`] callbacks without coupling the view to config
//! persistence or application shutdown logic.

use std::rc::Rc;

use gpui::{div, prelude::*, px, App, FocusHandle, KeyDownEvent, Pixels, ScrollHandle, SharedString, Size, Window};

use super::{Button, CheckboxRow, PageTitle, Scrim, ScrollArea, Sheet};
use crate::ui::anim::MotionFrame;
use crate::ui::styled::{h_flex, v_flex, StyledExt};
use crate::ui::theme::{ActiveTheme, Theme};

pub const CONFIRM_GAP: f32 = 8.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirmation {
    Close,
    Update,
}

/// Budget the actual buttons before sizing the scrollable document. Leave
/// clearance for native window decorations, including the Linux client frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConfirmLayout {
    pub width: Pixels,
    pub inset: Pixels,
    pub body_limit: Pixels,
    pub button: Pixels,
    pub split: bool,
}

impl ConfirmLayout {
    pub fn measure(view: Size<Pixels>, scale: f32, kind: Confirmation) -> Self {
        let w = f32::from(view.width);
        let h = f32::from(view.height);
        let (preferred, action_width) = match kind {
            Confirmation::Close => ((408. * scale).round().clamp(360., 520.), 264.),
            Confirmation::Update => ((608. * scale).round().clamp(512., 740.), 372.),
        };
        let width = preferred.min((w - 2. * CONFIRM_GAP).max(0.));
        let small = w < 640. || h < 420.;
        let inset = if small { 12. } else { 20. };
        let button = (28. * scale).round().max(if small { 40. } else { 30. });
        let split = width - 2. * inset - 2. < action_width * scale + 24.;
        let buttons = if split { 2. * button + CONFIRM_GAP } else { button };
        // 20px top and bottom, two sheet strokes, a divider and its two gaps.
        let overhead = 40. + 2. * inset + 3. + 2. * CONFIRM_GAP + buttons;
        Self { width: px(width), inset: px(inset), body_limit: px((h - overhead).max(0.)), button: px(button), split }
    }

    pub fn actions(self, first: Button, second: Button, primary: Button, theme: &Theme) -> gpui::Div {
        let fit = |b: Button| b.h(self.button).when(self.split, |b| b.px(px(8.)));
        let secondary = h_flex().gap(px(CONFIRM_GAP)).child(fit(first)).child(div().flex_1()).child(fit(second));
        let row = if self.split {
            v_flex().child(secondary).child(fit(primary).w_full())
        } else {
            h_flex().child(secondary.flex_1()).child(fit(primary))
        };
        row.flex_none().gap(px(CONFIRM_GAP)).divider_t(theme).pt(px(CONFIRM_GAP))
    }

    pub fn sheet(self, id: &'static str, scroll: &ScrollHandle, body: gpui::Div, actions: gpui::Div) -> Sheet {
        let content = v_flex()
            .id("confirmation-body")
            .track_scroll(scroll)
            .max_h(self.body_limit)
            .overflow_y_scroll()
            .pr(px(6.))
            .child(body.flex_none());
        Sheet::new(id)
            .w(self.width)
            .max_w(gpui::relative(1.))
            .max_h(gpui::relative(1.))
            .v_flex()
            .p(self.inset)
            .gap(px(CONFIRM_GAP))
            .child(ScrollArea::new("confirmation-scroll", scroll, content).min_h_0().min_w_0())
            .child(actions)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmDialogIntent {
    ToggleRemember,
    Primary,
    Destructive,
    Cancel,
}

/// Plain projection props for a 3-action confirmation dialog with an optional
/// "remember my choice" checkbox row.
pub struct ConfirmDialog {
    pub id: &'static str,
    pub title: SharedString,
    pub detail: SharedString,
    pub remember: Option<(bool, SharedString)>,
    pub cancel_label: SharedString,
    pub destructive_label: SharedString,
    pub primary_label: SharedString,
}

impl ConfirmDialog {
    pub fn paint(
        self,
        focus: &FocusHandle,
        scroll: &ScrollHandle,
        window: &Window,
        cx: &App,
        on_intent: impl Fn(&ConfirmDialogIntent, &mut Window, &mut App) + 'static,
    ) -> Scrim {
        self.paint_with_motion(focus, scroll, MotionFrame::SETTLED, window, cx, on_intent)
    }

    pub fn paint_with_motion(
        self,
        focus: &FocusHandle,
        scroll: &ScrollHandle,
        motion: MotionFrame,
        window: &Window,
        cx: &App,
        on_intent: impl Fn(&ConfirmDialogIntent, &mut Window, &mut App) + 'static,
    ) -> Scrim {
        let theme = cx.theme();
        let layout = ConfirmLayout::measure(window.viewport_size(), theme.ui_scale, Confirmation::Close);
        let emit = Rc::new(on_intent);

        let remember_row = self.remember.map(|(checked, label)| {
            let toggle = emit.clone();
            CheckboxRow::new("close-remember", checked, label)
                .on_click(move |_, window, cx| toggle(&ConfirmDialogIntent::ToggleRemember, window, cx))
        });

        let on_cancel = emit.clone();
        let cancel = Button::plain("close-cancel", self.cancel_label)
            .on_click(move |_, window, cx| on_cancel(&ConfirmDialogIntent::Cancel, window, cx));

        let on_destructive = emit.clone();
        let destructive = Button::destructive("close-quit", self.destructive_label)
            .on_click(move |_, window, cx| on_destructive(&ConfirmDialogIntent::Destructive, window, cx));

        let on_primary = emit.clone();
        let primary = Button::primary("close-tray", self.primary_label)
            .on_click(move |_, window, cx| on_primary(&ConfirmDialogIntent::Primary, window, cx));

        let body = v_flex()
            .gap(px(12.))
            .child(PageTitle::new(self.title))
            .child(div().line_height(px((20. * theme.ui_scale).round())).child(self.detail))
            .when_some(remember_row, |d, row| d.child(v_flex().min_h(layout.button).justify_center().child(row)));
        let actions = layout.actions(cancel, destructive, primary, &theme);

        let on_scrim = emit.clone();
        let on_key = emit;
        Scrim::new()
            .motion(motion)
            .p(px(CONFIRM_GAP))
            .track_focus(focus)
            .items_center()
            .on_left_mouse_down(move |_, window, cx| on_scrim(&ConfirmDialogIntent::Cancel, window, cx))
            .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.modifiers.modified() {
                    return;
                }
                match ev.keystroke.key.as_str() {
                    "escape" => {
                        cx.stop_propagation();
                        on_key(&ConfirmDialogIntent::Cancel, window, cx);
                    }
                    "enter" => {
                        cx.stop_propagation();
                        on_key(&ConfirmDialogIntent::Primary, window, cx);
                    }
                    _ => {}
                }
            })
            .child(layout.sheet(self.id, scroll, body, actions).motion(motion))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, size, Context, MouseButton, Render, TestAppContext};

    use super::*;
    use crate::ui::theme::{set_active_theme, Theme, DEFAULT_UI_SIZE, UI_SIZES};

    #[test]
    fn confirmation_actions_are_not_part_of_the_scroll_budget() {
        for (width, height) in [(320., 640.), (390., 320.), (640., 320.), (1280., 800.)] {
            for ui in UI_SIZES {
                for kind in [Confirmation::Close, Confirmation::Update] {
                    let layout = ConfirmLayout::measure(size(px(width), px(height)), f32::from(ui) / DEFAULT_UI_SIZE, kind);
                    let actions = if layout.split { layout.button * 2. + px(CONFIRM_GAP) } else { layout.button };
                    let chrome = layout.inset * 2. + px(3. + 2. * CONFIRM_GAP);
                    assert!(layout.width <= px(width - 16.));
                    assert!(layout.body_limit >= px(140.));
                    assert!(layout.body_limit + chrome + actions <= px(height - 40.));
                    if width < 640. && ui == *UI_SIZES.end() {
                        assert!(layout.split);
                        assert!(layout.button >= px(40.));
                    }
                    if width >= 640. {
                        assert!(!layout.split);
                    }
                }
            }
        }
    }

    struct StandaloneConfirmHost {
        remember: bool,
        focus: FocusHandle,
        scroll: ScrollHandle,
        intents: Vec<ConfirmDialogIntent>,
    }

    impl StandaloneConfirmHost {
        fn on_intent(&mut self, intent: &ConfirmDialogIntent, _: &mut Window, cx: &mut Context<Self>) {
            self.intents.push(*intent);
            if *intent == ConfirmDialogIntent::ToggleRemember {
                self.remember = !self.remember;
            }
            cx.notify();
        }
    }

    impl Render for StandaloneConfirmHost {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let remember_text = SharedString::from(["Remember", "choice"].join(" "));
            let detail_text = SharedString::from(["Minimize", "or", "exit"].join(" "));
            div().size_full().child(
                ConfirmDialog {
                    id: "close-dialog-card",
                    title: "Close".into(),
                    detail: detail_text,
                    remember: Some((self.remember, remember_text)),
                    cancel_label: "Cancel".into(),
                    destructive_label: "Quit".into(),
                    primary_label: "Hide".into(),
                }
                .paint(&self.focus, &self.scroll, window, cx, cx.listener(Self::on_intent)),
            )
        }
    }

    #[gpui::test]
    fn standalone_confirm_dialog_emits_checkbox_keyboard_and_button_intents(cx: &mut TestAppContext) {
        cx.update(|app| set_active_theme(Theme::light(), app));
        let (view, cx) = cx.add_window_view(|window, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            StandaloneConfirmHost { remember: false, focus, scroll: ScrollHandle::new(), intents: Vec::new() }
        });
        cx.simulate_resize(size(px(800.), px(600.)));
        cx.update(|window, cx| window.draw(cx).clear(cx));

        // Toggle remember checkbox inside the body scroll region.
        let body_bounds = view.read_with(cx, |v, _| v.scroll.bounds());
        let checkbox_pt = point(body_bounds.left() + px(24.), body_bounds.bottom() - px(10.));
        cx.simulate_click(checkbox_pt, Default::default());
        cx.run_until_parked();
        view.read_with(cx, |v, _| {
            assert!(v.remember);
            assert_eq!(v.intents, vec![ConfirmDialogIntent::ToggleRemember]);
        });

        // Footer button row sits directly below the body + 8px gap + 1px divider + 8px padding.
        let action_y = body_bounds.bottom() + px(CONFIRM_GAP + 1. + CONFIRM_GAP + 15.);
        let cancel_pt = point(body_bounds.left() + px(20.), action_y);
        cx.simulate_click(cancel_pt, Default::default());
        cx.run_until_parked();

        let primary_pt = point(body_bounds.right() - px(12.), action_y);
        cx.simulate_click(primary_pt, Default::default());
        cx.run_until_parked();

        let destructive_pt = point(primary_pt.x - px(70.), action_y);
        cx.simulate_click(destructive_pt, Default::default());
        cx.run_until_parked();

        // Keyboard Enter -> Primary, Escape -> Cancel, Scrim outside click -> Cancel.
        cx.update(|window, cx| {
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
        });
        cx.simulate_keystrokes("enter escape");
        cx.run_until_parked();

        cx.simulate_mouse_down(point(px(12.), px(12.)), MouseButton::Left, Default::default());
        cx.simulate_mouse_up(point(px(12.), px(12.)), MouseButton::Left, Default::default());
        cx.run_until_parked();

        view.read_with(cx, |v, _| {
            assert_eq!(
                v.intents,
                vec![
                    ConfirmDialogIntent::ToggleRemember,
                    ConfirmDialogIntent::Cancel,
                    ConfirmDialogIntent::Primary,
                    ConfirmDialogIntent::Destructive,
                    ConfirmDialogIntent::Primary,
                    ConfirmDialogIntent::Cancel,
                    ConfirmDialogIntent::Cancel,
                ]
            );
        });
    }
}
