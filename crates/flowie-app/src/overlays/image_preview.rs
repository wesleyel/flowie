//! Full-screen image lightbox modal in `OverlayStack`.

use flowie_core::{markup, NodeId};
use gpui::{div, prelude::*, Context, Entity, EventEmitter, FocusHandle, Render, ScrollHandle, Window};

use crate::services::session::DocumentSession;
use flowie_ui::components::{ImagePreview, ImagePreviewIntent};
use flowie_ui::i18n::t;
use flowie_ui::ui::anim::EnterAnim;

#[derive(Clone, Debug)]
pub enum ImagePreviewEvent {
    Close,
}

pub struct ImagePreviewModal {
    session: Entity<DocumentSession>,
    pub node: Option<NodeId>,
    pub key: String,
    focus: FocusHandle,
    caption_scroll: ScrollHandle,
    pub(crate) entrance: EnterAnim,
}

impl EventEmitter<ImagePreviewEvent> for ImagePreviewModal {}

impl ImagePreviewModal {
    pub fn new(session: Entity<DocumentSession>, key: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self { session, node: None, key, focus, caption_scroll: ScrollHandle::new(), entrance: EnterAnim::start(cx) }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.focus, cx);
    }

    pub fn focus_handle(&self) -> gpui::FocusHandle {
        self.focus.clone()
    }

    fn on_intent(&mut self, intent: &ImagePreviewIntent, _: &mut Window, cx: &mut Context<Self>) {
        match *intent {
            ImagePreviewIntent::Close => cx.emit(ImagePreviewEvent::Close),
        }
    }
}

impl Render for ImagePreviewModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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

        let motion = self.entrance.sample(window, cx);
        ImagePreview::new(src, caption, t!("image.preview_hint")).paint_with_motion(
            &self.focus,
            &self.caption_scroll,
            motion,
            window,
            cx,
            cx.listener(Self::on_intent),
        )
    }
}
