//! Reference-count chip and the page footer (backlinks and ghost row).

use flowie_core::{NodeId, ROOT};
use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, MouseButton, Window};

use crate::i18n::t;
use crate::ui::theme::ActiveTheme;

use super::popover::PopoverKind;
use super::NodePage;

impl NodePage {
    pub(super) fn render_reference_count(&self, id: NodeId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (src_id, count) = {
            let s = self.session.read(cx);
            let src = s.ws.tree.source(id);
            (src, s.ws.tree.link_count(src))
        };
        if count == 0 {
            return None;
        }
        let theme = cx.theme();
        let kind = PopoverKind::References(src_id);
        let open = self.popover.is_open(&kind);
        let badge = div()
            .id(("reference-count", src_id.as_usize()))
            .flex_none()
            .ml_2()
            .px_1()
            .rounded_sm()
            .flex()
            .items_center()
            .gap_1()
            .text_size(px(12.))
            .text_color(if open { theme.colors.link } else { theme.colors.muted })
            .when(open, |d| d.bg(theme.colors.hover))
            .cursor_pointer()
            .hover(|s| s.bg(theme.colors.hover).text_color(theme.colors.link))
            .child(crate::ui::icons::icon("link", crate::ui::icons::SM, theme.colors.muted))
            .child(count.to_string());
        Some(self.popover_anchor(badge, kind, true, cx).into_any_element())
    }

    pub(super) fn render_footer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (links, mirrors) = {
            let s = self.session.read(cx);
            let src = s.ws.tree.source(self.zoom);
            if self.zoom != ROOT {
                (s.ws.tree.backlinks(src), s.ws.tree.mirrors_of(src))
            } else {
                Default::default()
            }
        };
        let path_w = self.content_width(window, cx) - 156.;
        let mut section = Vec::new();
        for (mirror, title, ids) in [(false, t!("outline.linked_from"), links), (true, t!("outline.mirrored_in"), mirrors)] {
            if ids.is_empty() {
                continue;
            }
            section.push(
                div()
                    .pt_4()
                    .pb_1()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.colors.muted)
                    .child(format!("{title} · {}", ids.len()))
                    .into_any_element(),
            );
            for id in ids {
                let (label, note, target) = {
                    let s = self.session.read(cx);
                    let (label, note) = s.plain_text_and_note(id);
                    let target = if mirror { s.ws.tree.parent(id) } else { id };
                    (label, note, target)
                };
                let path = self.render_path(id, path_w, true, window, cx);
                section.push(
                    div()
                        .id(("backlink", id.as_usize()))
                        .flex()
                        .items_start()
                        .gap_2()
                        .py_2()
                        .w_full()
                        .cursor_pointer()
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .hover(|s| s.text_color(theme.colors.link))
                        .child(crate::ui::icons::slot(if mirror { "copy" } else { "link" }, crate::ui::icons::SM, theme.colors.faint))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(label)
                                .when(!note.is_empty(), |d| d.child(div().text_color(theme.colors.muted).child(note)))
                                .child(div().text_color(theme.colors.muted).child(path)),
                        )
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| this.zoom_to(target, window, cx)))
                        .into_any_element(),
                );
            }
        }
        let max_width = self.config.read(cx).config().content_width.max_px();
        let side_pad = crate::pages::header_side_pad(max_width, window);
        let min_h = if self.display.is_empty() { (f32::from(window.viewport_size().height) - 160.).max(240.) } else { 240. };
        div()
            .id("footer")
            .w_full()
            .min_h(px(min_h))
            .flex()
            .flex_col()
            .child(div().px(px(side_pad)).children(section))
            .child(div().flex_1().min_h(px((min_h - 40.).max(200.))))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.append_child_and_edit(window, cx);
                }),
            )
            .into_any_element()
    }
}
