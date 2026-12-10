//! Window-close confirmation dialog (Windows / Linux tray-vs-quit choice).

use gpui::{div, prelude::*, px, Context, EventEmitter, FocusHandle, Render, Window};

use flowie_ui::components::{Button, CheckboxRow, PageTitle, Scrim, Sheet};
use flowie_ui::i18n::t;
use flowie_ui::ui::styled::{v_flex, StyledExt};

#[derive(Clone, Debug)]
pub enum CloseDialogEvent {
    HideToTray { remember: bool },
    Quit { remember: bool },
    Cancel,
}

pub struct CloseDialog {
    pub remember: bool,
    focus: FocusHandle,
}

impl EventEmitter<CloseDialogEvent> for CloseDialog {}

impl CloseDialog {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self { remember: false, focus }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.focus, cx);
    }

    pub fn focus_handle(&self) -> gpui::FocusHandle {
        self.focus.clone()
    }
}

impl Render for CloseDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remember = self.remember;
        let remember_row =
            CheckboxRow::new("close-remember", remember, t!("close_dialog.remember")).on_click(cx.listener(|this, _, _, cx| {
                this.remember = !this.remember;
                cx.notify();
            }));

        let buttons = div()
            .flex()
            .justify_end()
            .gap_2()
            .child(Button::plain("close-cancel", t!("close_dialog.cancel")).on_click(cx.listener(|_, _, _, cx| {
                cx.emit(CloseDialogEvent::Cancel);
            })))
            .child(Button::secondary("close-quit", t!("close_dialog.quit")).on_click(cx.listener(move |this, _, _, cx| {
                cx.emit(CloseDialogEvent::Quit { remember: this.remember });
            })))
            .child(Button::primary("close-tray", t!("close_dialog.tray")).on_click(cx.listener(move |this, _, _, cx| {
                cx.emit(CloseDialogEvent::HideToTray { remember: this.remember });
            })));

        let _ = v_flex();
        Scrim::new()
            .track_focus(&self.focus)
            .items_center()
            .on_left_mouse_down(cx.listener(|_, _, _, cx| cx.emit(CloseDialogEvent::Cancel)))
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.modifiers.modified() {
                    return;
                }
                match ev.keystroke.key.as_str() {
                    "escape" => {
                        cx.stop_propagation();
                        cx.emit(CloseDialogEvent::Cancel);
                    }
                    "enter" => {
                        cx.stop_propagation();
                        cx.emit(CloseDialogEvent::HideToTray { remember: this.remember });
                    }
                    _ => {}
                }
            }))
            .child(
                Sheet::new("close-dialog-card")
                    .w(px(380.))
                    .max_w(gpui::relative(0.9))
                    .p_5()
                    .v_flex()
                    .gap_4()
                    .child(PageTitle::new(t!("close_dialog.title")).hint(Some(t!("close_dialog.detail").into())))
                    .child(remember_row)
                    .child(buttons),
            )
    }
}
