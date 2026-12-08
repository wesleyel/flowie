//! Reference-count chip and the page footer (backlinks and ghost row).

use flowie_core::{NodeId, ROOT};
use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, MouseButton, Window};

use crate::commands::OverlayRequest;
use crate::i18n::t;
use crate::pages::{PageEvent, PAD_X};
use crate::ui::theme::ActiveTheme;

use super::backlinks::BacklinkListOpts;
use super::popover::PopoverKind;
use super::NodePage;

impl NodePage {
    pub(super) fn render_template_badge(&self, id: NodeId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let entry = self.session.read(cx).template_entry(id)?.clone();
        let theme = cx.theme();
        let label = if entry.abbr.is_empty() {
            t!("outline.template_badge").to_string()
        } else {
            format!("{} · /{}", t!("outline.template_badge"), entry.abbr)
        };
        let target_id = entry.id;
        Some(
            div()
                .id(("template-badge", id.as_usize()))
                .flex_none()
                .ml_2()
                .px(px(6.))
                .py(px(1.))
                .rounded_sm()
                .bg(theme.colors.code_bg)
                .text_color(theme.colors.muted)
                .text_size(theme.font_size.xs)
                .line_height(px(16.))
                .cursor_pointer()
                .hover(|s| s.bg(theme.colors.hover).text_color(theme.colors.text))
                .child(label)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(PageEvent::OpenOverlay(OverlayRequest::Templates(Some(target_id))));
                }))
                .into_any_element(),
        )
    }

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
        let fg = if open { theme.colors.link } else { theme.colors.muted };
        let badge = div()
            .id(("reference-count", src_id.as_usize()))
            .group("ref-count")
            .flex_none()
            .ml_2()
            .px_1()
            .rounded_sm()
            .flex()
            .items_center()
            .gap_1()
            .text_size(px(12.))
            .text_color(fg)
            .when(open, |d| d.bg(theme.colors.hover))
            .cursor_pointer()
            .hover(|s| s.bg(theme.colors.hover).text_color(theme.colors.link))
            .child(crate::ui::icons::icon("link", crate::ui::icons::SM, fg).group_hover("ref-count", |s| s.text_color(theme.colors.link)))
            .child(count.to_string());
        Some(self.popover_anchor(badge, kind, true, cx).into_any_element())
    }

    pub(super) fn render_footer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.compact_capture {
            return div()
                .id("footer")
                .w_full()
                .h(px(16.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        if !this.reading_mode {
                            this.append_child_and_edit(window, cx);
                        }
                    }),
                )
                .into_any_element();
        }
        let theme = cx.theme();
        let (target_src, links, mirrors) = {
            let s = self.session.read(cx);
            let src = s.ws.tree.source(self.zoom);
            if self.zoom != ROOT {
                (src, s.ws.tree.backlinks(src), s.ws.tree.mirrors_of(src))
            } else {
                (ROOT, Vec::new(), Vec::new())
            }
        };
        let col_w = self.content_width(window, cx);
        let path_w = (col_w - 2. * PAD_X - 16.).max(160.);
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
            section.extend(self.render_backlink_groups(
                &ids,
                BacklinkListOpts {
                    target: (!mirror).then_some(target_src),
                    mirror,
                    max_chars: 0,
                    path_width: path_w,
                    content_width: col_w,
                    popovers: true,
                    in_popover: false,
                },
                window,
                cx,
            ));
        }
        let typewriter = self.config.read(cx).config().typewriter_mode;
        let min_h = footer_min_height(f32::from(window.viewport_size().height), self.display.is_empty(), typewriter);
        let backlinks_block = (!section.is_empty()).then(|| {
            div().px(px(PAD_X)).child(
                div()
                    .mt_3()
                    .border_t_1()
                    .border_color(theme.colors.divider)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(section),
            )
        });
        div()
            .id("footer")
            .w_full()
            .min_h(px(min_h))
            .flex()
            .flex_col()
            .children(backlinks_block)
            .child(div().flex_1().min_h(px((min_h - 40.).max(200.))))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if !this.reading_mode {
                        this.append_child_and_edit(window, cx);
                    }
                }),
            )
            .into_any_element()
    }
}

pub(super) fn footer_min_height(viewport_h: f32, display_empty: bool, typewriter_mode: bool) -> f32 {
    let base = if display_empty { (viewport_h - 160.).max(240.) } else { 240. };
    if typewriter_mode {
        base.max((viewport_h * 0.55).max(240.))
    } else {
        base
    }
}
