//! Window-close confirmation dialog (Windows / Linux tray-vs-quit choice).

use gpui::{prelude::*, Context, EventEmitter, FocusHandle, Render, ScrollHandle, Window};

use flowie_ui::components::{ConfirmDialog, ConfirmDialogIntent};
use flowie_ui::i18n::t;
use flowie_ui::ui::anim::EnterAnim;

#[derive(Clone, Debug)]
pub enum CloseDialogEvent {
    HideToTray { remember: bool },
    Quit { remember: bool },
    Cancel,
}

pub struct CloseDialog {
    pub remember: bool,
    focus: FocusHandle,
    scroll: ScrollHandle,
    pub(crate) entrance: EnterAnim,
}

impl EventEmitter<CloseDialogEvent> for CloseDialog {}

impl CloseDialog {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self { remember: false, focus, scroll: ScrollHandle::new(), entrance: EnterAnim::start(cx) }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.focus, cx);
    }

    pub fn focus_handle(&self) -> gpui::FocusHandle {
        self.focus.clone()
    }

    fn on_intent(&mut self, intent: &ConfirmDialogIntent, _: &mut Window, cx: &mut Context<Self>) {
        match *intent {
            ConfirmDialogIntent::ToggleRemember => {
                self.remember = !self.remember;
                cx.notify();
            }
            ConfirmDialogIntent::Primary => cx.emit(CloseDialogEvent::HideToTray { remember: self.remember }),
            ConfirmDialogIntent::Destructive => cx.emit(CloseDialogEvent::Quit { remember: self.remember }),
            ConfirmDialogIntent::Cancel => cx.emit(CloseDialogEvent::Cancel),
        }
    }
}

impl Render for CloseDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let motion = self.entrance.sample(window, cx);
        ConfirmDialog {
            id: "close-dialog-card",
            title: t!("close_dialog.title").into(),
            detail: t!("close_dialog.detail").into(),
            remember: Some((self.remember, t!("close_dialog.remember").into())),
            cancel_label: t!("close_dialog.cancel").into(),
            destructive_label: t!("close_dialog.quit").into(),
            primary_label: t!("close_dialog.tray").into(),
        }
        .paint_with_motion(&self.focus, &self.scroll, motion, window, cx, cx.listener(Self::on_intent))
    }
}
