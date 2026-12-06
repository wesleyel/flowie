//! Reference-count chip and the page footer (backlinks and ghost row).

use flowie_core::{NodeId, ROOT};
use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, MouseButton, Window};

use crate::i18n::t;
use crate::ui::theme::ActiveTheme;

use super::backlinks::{BacklinkListOpts, FOOTER_SNIPPET_CHARS};
use super::popover::PopoverKind;
use super::NodePage;

impl NodePage {
    pub(super) fn render_template_badge(&self, id: NodeId, cx: &gpui::App) -> Option<AnyElement> {
        if !self.session.read(cx).is_template(id) {
            return None;
        }
        let theme = cx.theme();
        Some(
            div()
                .flex_none()
                .ml_2()
                .px(px(6.))
                .py(px(1.))
                .rounded_sm()
                .bg(theme.colors.code_bg)
                .text_color(theme.colors.muted)
                .text_size(theme.font_size.xs)
                .line_height(px(16.))
                .child(t!("outline.template_badge"))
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
        let (target_src, links, mirrors) = {
            let s = self.session.read(cx);
            let src = s.ws.tree.source(self.zoom);
            if self.zoom != ROOT {
                (src, s.ws.tree.backlinks(src), s.ws.tree.mirrors_of(src))
            } else {
                (ROOT, Vec::new(), Vec::new())
            }
        };
        let path_w = self.content_width(window, cx) - 120.;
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
                    max_chars: FOOTER_SNIPPET_CHARS,
                    path_width: path_w,
                    popovers: true,
                    in_popover: false,
                },
                window,
                cx,
            ));
        }
        let (max_width, typewriter) = {
            let cfg = self.config.read(cx).config();
            (cfg.content_width.max_px(), cfg.typewriter_mode)
        };
        let side_pad = crate::pages::header_side_pad_for(max_width, self.pane_width(window, cx));
        let min_h = footer_min_height(f32::from(window.viewport_size().height), self.display.is_empty(), typewriter);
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
