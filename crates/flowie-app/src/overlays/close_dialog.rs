//! Window-close confirmation dialog (Windows / Linux tray-vs-quit choice).

use gpui::{div, prelude::*, px, Context, EventEmitter, FocusHandle, MouseButton, Render, Window};

use crate::i18n::t;
use crate::ui::button::{button, Variant};
use crate::ui::theme::active_theme;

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
        let theme = active_theme(cx);
        let remember = self.remember;
        let remember_row = div()
            .id("close-remember")
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .child(crate::ui::controls::checkbox(theme, remember))
            .child(div().text_size(px(13.)).text_color(theme.text).child(t!("close_dialog.remember")))
            .on_click(cx.listener(|this, _, _, cx| {
                this.remember = !this.remember;
                cx.notify();
            }));

        let buttons = div()
            .flex()
            .justify_end()
            .gap_2()
            .child(
                button(theme, "close-cancel", Variant::Plain)
                    .child(t!("close_dialog.cancel"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(CloseDialogEvent::Cancel))),
            )
            .child(
                button(theme, "close-quit", Variant::Secondary)
                    .child(t!("close_dialog.quit"))
                    .on_click(cx.listener(move |this, _, _, cx| cx.emit(CloseDialogEvent::Quit { remember: this.remember }))),
            )
            .child(button(theme, "close-tray", Variant::Primary).child(t!("close_dialog.tray")).on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.emit(CloseDialogEvent::HideToTray { remember: this.remember });
                },
            )));

        crate::ui::surface::scrim(theme)
            .track_focus(&self.focus)
            .items_center()
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(CloseDialogEvent::Cancel)))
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
                crate::ui::surface::sheet(theme, "close-dialog-card")
                    .w(px(380.))
                    .max_w(gpui::relative(0.9))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(crate::ui::text::page_title(theme, t!("close_dialog.title"), Some(t!("close_dialog.detail").into())))
                    .child(remember_row)
                    .child(buttons),
            )
    }
}
