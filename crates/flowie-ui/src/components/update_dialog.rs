//! Modal software-update sheet with progress/error status and an arbitrary
//! release-notes `AnyElement` slot.

use std::rc::Rc;

use gpui::{div, prelude::*, px, AnyElement, App, FocusHandle, KeyDownEvent, Pixels, ScrollHandle, SharedString, Window};

use super::confirm_dialog::{ConfirmLayout, Confirmation, CONFIRM_GAP};
use super::{Badge, Button, PageTitle, Scrim};
use crate::ui::anim::MotionFrame;
use crate::ui::styled::{h_flex, v_flex, StyledExt};
use crate::ui::theme::ActiveTheme;

/// Keep space outside the independently scrollable notes page so the user
/// can still reach the outer document on a short display.
pub fn notes_height(limit: Pixels, scale: f32, has_status: bool) -> Pixels {
    let fraction = if has_status { 0.44 } else { 0.58 };
    px((f32::from(limit) * fraction).floor().min((320. * scale).round()))
}

pub fn download_fraction(downloaded: u64, total: Option<u64>) -> Option<f32> {
    total.filter(|t| *t > 0).map(|t| (downloaded as f32 / t as f32).clamp(0.0, 1.0))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateDialogIntent {
    Primary,
    Skip,
    Close,
    OpenNotes,
    OpenDownload,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UpdateStatus {
    Progress { label: SharedString, fraction: Option<f32> },
    Failed { message: SharedString, download_label: SharedString },
    Unavailable { message: SharedString },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdatePrimaryKind {
    Install,
    OpenAppStore,
    OpenDownload,
}

/// Plain projection props for the update modal; release notes arrive as an
/// `Option<AnyElement>` slot (`None` renders `empty_notes_label`).
pub struct UpdateDialogProps {
    pub title: SharedString,
    pub candidate_badge: Option<SharedString>,
    pub subtitle: SharedString,
    pub open_notes_label: SharedString,
    pub status: Option<UpdateStatus>,
    pub notes: Option<AnyElement>,
    pub empty_notes_label: SharedString,
    pub skip_label: SharedString,
    pub later_label: SharedString,
    pub primary_label: SharedString,
    pub primary_kind: UpdatePrimaryKind,
    pub busy: bool,
    pub installing: bool,
}

impl UpdateDialogProps {
    pub fn paint(
        self,
        focus: &FocusHandle,
        scroll: &ScrollHandle,
        window: &Window,
        cx: &App,
        on_intent: impl Fn(&UpdateDialogIntent, &mut Window, &mut App) + 'static,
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
        on_intent: impl Fn(&UpdateDialogIntent, &mut Window, &mut App) + 'static,
    ) -> Scrim {
        let theme = cx.theme();
        let layout = ConfirmLayout::measure(window.viewport_size(), theme.ui_scale, Confirmation::Update);
        let emit = Rc::new(on_intent);

        let title_row = h_flex()
            .flex_wrap()
            .gap(px(8.))
            .child(PageTitle::new(self.title).min_w_0())
            .when_some(self.candidate_badge, |row, badge| row.child(Badge::new(badge)));

        let on_notes = emit.clone();
        let links_row = h_flex()
            .flex_wrap()
            .justify_between()
            .gap(px(6.))
            .child(div().min_w_0().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(self.subtitle))
            .child(
                Button::plain("update-open-notes", self.open_notes_label)
                    .h(layout.button)
                    .px(px(4.))
                    .text_size(theme.font_size.caption)
                    .text_color(theme.colors.link)
                    .on_click(move |_, window, cx| on_notes(&UpdateDialogIntent::OpenNotes, window, cx)),
            );

        let status_block = match self.status {
            Some(UpdateStatus::Progress { label, fraction }) => {
                let pct = fraction.unwrap_or(0.0);
                Some(
                    v_flex()
                        .gap_1p5()
                        .child(div().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(label))
                        .child(
                            div()
                                .w_full()
                                .h(px(6.))
                                .rounded_full()
                                .bg(theme.colors.divider)
                                .overflow_hidden()
                                .child(div().h_full().w(gpui::relative(pct)).bg(theme.colors.accent)),
                        )
                        .into_any_element(),
                )
            }
            Some(UpdateStatus::Failed { message, download_label }) => {
                let on_dl = emit.clone();
                Some(
                    v_flex()
                        .gap_1p5()
                        .child(div().text_size(theme.font_size.caption).text_color(theme.colors.danger).child(message))
                        .child(
                            h_flex().child(
                                Button::secondary("update-download-fallback", download_label)
                                    .h(layout.button)
                                    .px(px(8.))
                                    .on_click(move |_, window, cx| on_dl(&UpdateDialogIntent::OpenDownload, window, cx)),
                            ),
                        )
                        .into_any_element(),
                )
            }
            Some(UpdateStatus::Unavailable { message }) => {
                Some(div().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(message).into_any_element())
            }
            None => None,
        };

        let has_status = status_block.is_some();
        let notes = div().w_full().divider_t(&theme).pt(px(8.)).child(match self.notes {
            Some(slot) => div()
                .w_full()
                .h(notes_height(layout.body_limit, theme.ui_scale, has_status))
                .overflow_hidden()
                .child(slot)
                .into_any_element(),
            None => div().text_size(theme.font_size.sub).text_color(theme.colors.muted).child(self.empty_notes_label).into_any_element(),
        });

        let body =
            v_flex().gap(px(10.)).child(title_row).when_some(status_block, |d, status| d.child(status)).child(links_row).child(notes);

        let primary_id = match self.primary_kind {
            UpdatePrimaryKind::OpenAppStore => "update-open-store",
            UpdatePrimaryKind::Install => "update-install",
            UpdatePrimaryKind::OpenDownload => "update-open-dl",
        };
        let primary_disabled = self.primary_kind == UpdatePrimaryKind::Install && self.busy;
        let on_primary = emit.clone();
        let primary_btn = Button::primary(primary_id, self.primary_label)
            .disabled(primary_disabled)
            .on_click(move |_, window, cx| on_primary(&UpdateDialogIntent::Primary, window, cx));

        let on_skip = emit.clone();
        let skip = Button::plain("update-skip", self.skip_label)
            .disabled(self.busy)
            .on_click(move |_, window, cx| on_skip(&UpdateDialogIntent::Skip, window, cx));

        let on_later = emit.clone();
        let later = Button::plain("update-later", self.later_label)
            .disabled(self.installing)
            .on_click(move |_, window, cx| on_later(&UpdateDialogIntent::Close, window, cx));

        let buttons = layout.actions(skip, later, primary_btn, &theme);

        let installing = self.installing;
        let on_scrim = emit.clone();
        let on_key = emit;
        Scrim::new()
            .motion(motion)
            .p(px(CONFIRM_GAP))
            .track_focus(focus)
            .items_center()
            .on_left_mouse_down(move |_, window, cx| {
                if !installing {
                    on_scrim(&UpdateDialogIntent::Close, window, cx);
                }
            })
            .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                if !ev.keystroke.modifiers.modified() && ev.keystroke.key.as_str() == "escape" && !installing {
                    cx.stop_propagation();
                    on_key(&UpdateDialogIntent::Close, window, cx);
                }
            })
            .child(layout.sheet("update-dialog-card", scroll, body, buttons).motion(motion))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, size, Context, MouseButton, Render, TestAppContext};

    use super::*;
    use crate::ui::theme::{set_active_theme, Theme, DEFAULT_UI_SIZE, UI_SIZES};

    #[test]
    fn progress_does_not_invent_a_total_or_overrun_the_bar() {
        assert_eq!(download_fraction(5, None), None);
        assert_eq!(download_fraction(5, Some(0)), None);
        assert_eq!(download_fraction(5, Some(20)), Some(0.25));
        assert_eq!(download_fraction(25, Some(20)), Some(1.));
    }

    #[test]
    fn notes_leave_room_for_status_at_both_narrow_orientations() {
        let scale = f32::from(*UI_SIZES.end()) / DEFAULT_UI_SIZE;
        for (w, h) in [(320., 640.), (390., 320.), (640., 320.), (1280., 800.)] {
            let layout = ConfirmLayout::measure(size(px(w), px(h)), scale, Confirmation::Update);
            let idle = notes_height(layout.body_limit, scale, false);
            let progress = notes_height(layout.body_limit, scale, true);
            assert!(progress > px(0.) && progress < idle);
            assert!(idle < layout.body_limit);
            assert!(layout.body_limit - progress >= layout.button * 2.);
        }
        assert_eq!(notes_height(px(0.), scale, true), px(0.));
    }

    struct StandaloneUpdateHost {
        status: Option<UpdateStatus>,
        busy: bool,
        installing: bool,
        focus: FocusHandle,
        scroll: ScrollHandle,
        notes_probe: ScrollHandle,
        intents: Vec<UpdateDialogIntent>,
    }

    impl StandaloneUpdateHost {
        fn on_intent(&mut self, intent: &UpdateDialogIntent, _: &mut Window, cx: &mut Context<Self>) {
            self.intents.push(*intent);
            cx.notify();
        }
    }

    impl Render for StandaloneUpdateHost {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let slot_text = SharedString::from("v2.1.0-rc.1");
            let slot = div().id("custom-notes-slot").size_full().track_scroll(&self.notes_probe).child(slot_text).into_any_element();
            div().size_full().child(
                UpdateDialogProps {
                    title: "v2.1.0".into(),
                    candidate_badge: Some("RC".into()),
                    subtitle: "v2.0.0".into(),
                    open_notes_label: "Changelog".into(),
                    status: self.status.clone(),
                    notes: Some(slot),
                    empty_notes_label: "Empty".into(),
                    skip_label: "Skip".into(),
                    later_label: "Later".into(),
                    primary_label: "Install".into(),
                    primary_kind: UpdatePrimaryKind::Install,
                    busy: self.busy,
                    installing: self.installing,
                }
                .paint(&self.focus, &self.scroll, window, cx, cx.listener(Self::on_intent)),
            )
        }
    }

    #[gpui::test]
    fn standalone_update_dialog_renders_notes_slot_and_routes_intents_and_installing_locks(cx: &mut TestAppContext) {
        cx.update(|app| set_active_theme(Theme::light(), app));
        let (view, cx) = cx.add_window_view(|window, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            StandaloneUpdateHost {
                status: Some(UpdateStatus::Failed { message: "Network".into(), download_label: "Download".into() }),
                busy: false,
                installing: false,
                focus,
                scroll: ScrollHandle::new(),
                notes_probe: ScrollHandle::new(),
                intents: Vec::new(),
            }
        });
        cx.simulate_resize(size(px(960.), px(720.)));
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let (body_bounds, slot_bounds) = view.read_with(cx, |v, _| (v.scroll.bounds(), v.notes_probe.bounds()));
        assert!(slot_bounds.size.height > px(0.), "custom AnyElement notes slot must be laid out");

        // Click fallback download button (above links_row and notes slot) and open-notes link button.
        let links_y = slot_bounds.top() - px(8. + 1. + 10. + 15.);
        let open_notes_pt = point(slot_bounds.right() - px(16.), links_y);
        cx.simulate_click(open_notes_pt, Default::default());
        cx.run_until_parked();

        let fallback_y = links_y - px(25. + 10.);
        let fallback_pt = point(slot_bounds.left() + px(24.), fallback_y);
        cx.simulate_click(fallback_pt, Default::default());
        cx.run_until_parked();

        // Click footer Skip, Primary (Install), Later (Close).
        let action_y = body_bounds.bottom() + px(CONFIRM_GAP + 1. + CONFIRM_GAP + 15.);
        let skip_pt = point(body_bounds.left() + px(18.), action_y);
        let primary_pt = point(body_bounds.right() - px(18.), action_y);
        let later_pt = point(primary_pt.x - px(74.), action_y);
        for pt in [skip_pt, primary_pt, later_pt] {
            cx.simulate_click(pt, Default::default());
            cx.run_until_parked();
        }

        // While installing, Escape, scrim click, and disabled buttons must not emit intents.
        view.update(cx, |v, cx| {
            v.status = Some(UpdateStatus::Progress { label: "100%".into(), fraction: Some(1.0) });
            v.busy = true;
            v.installing = true;
            cx.notify();
        });
        cx.update(|window, cx| {
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
            window.draw(cx).clear(cx);
        });
        let count_before = view.read_with(cx, |v, _| v.intents.len());
        cx.simulate_keystrokes("escape");
        cx.simulate_mouse_down(point(px(10.), px(10.)), MouseButton::Left, Default::default());
        cx.simulate_mouse_up(point(px(10.), px(10.)), MouseButton::Left, Default::default());
        for pt in [skip_pt, primary_pt, later_pt] {
            cx.simulate_click(pt, Default::default());
        }
        cx.run_until_parked();

        view.read_with(cx, |v, _| {
            assert_eq!(v.intents.len(), count_before, "installing state must lock dismiss and action buttons");
            assert_eq!(
                v.intents,
                vec![
                    UpdateDialogIntent::OpenNotes,
                    UpdateDialogIntent::OpenDownload,
                    UpdateDialogIntent::Skip,
                    UpdateDialogIntent::Primary,
                    UpdateDialogIntent::Close,
                ]
            );
        });
    }
}
