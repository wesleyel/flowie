//! Full-screen image lightbox modal in `OverlayStack`.

use flowie_core::{markup, NodeId};
use gpui::{div, img, prelude::*, px, Context, EventEmitter, FocusHandle, MouseButton, ObjectFit, Render, StyledImage, Window};

use crate::services::session::DocumentSession;
use flowie_ui::i18n::t;
use flowie_ui::ui::styled::v_flex;
use flowie_ui::ui::theme::ActiveTheme;

#[derive(Clone, Debug)]
pub enum ImagePreviewEvent {
    Close,
}

pub struct ImagePreviewModal {
    session: Entity<DocumentSession>,
    pub node: Option<NodeId>,
    pub key: String,
    focus: FocusHandle,
}

use gpui::Entity;

impl EventEmitter<ImagePreviewEvent> for ImagePreviewModal {}

impl ImagePreviewModal {
    pub fn new(session: Entity<DocumentSession>, key: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self { session, node: None, key, focus }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.focus, cx);
    }

    pub fn focus_handle(&self) -> gpui::FocusHandle {
        self.focus.clone()
    }
}

impl Render for ImagePreviewModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.session.read(cx);
        let Some(src) = s.image_source(&self.key) else {
            return div().into_any_element();
        };
        let caption = self
            .node
            .and_then(|id| {
                s.ws.tree.contains(id).then(|| {
                    let src = s.ws.tree.source(id);
                    markup::plain_text(&s.ws.tree.node(src).text)
                })
            })
            .unwrap_or_default();

        v_flex()
            .id("image-preview-modal")
            .track_focus(&self.focus)
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .gap_3()
            .p(px(32.))
            .bg(gpui::black().opacity(0.82))
            .occlude()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(ImagePreviewEvent::Close)))
            .on_key_down(cx.listener(|_, ev: &gpui::KeyDownEvent, _, cx| {
                if matches!(ev.keystroke.key.as_str(), "escape" | "space" | "enter") && !ev.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    cx.emit(ImagePreviewEvent::Close);
                }
            }))
            .child(div().flex_1().min_h_0().w_full().child(img(src).size_full().object_fit(ObjectFit::ScaleDown)))
            .when(!caption.is_empty(), |d| d.child(div().text_color(gpui::white()).text_size(px(14.)).child(caption)))
            .child(div().text_size(cx.theme().font_size.xs).text_color(gpui::white().opacity(0.5)).child(t!("image.preview_hint")))
            .into_any_element()
    }
}
