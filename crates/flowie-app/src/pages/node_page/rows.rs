//! Outline row rendering: bullets, checkboxes, numbers, fold chevrons, and ghost rows.

use flowie_core::{markup, BlockKind, NodeId, ROOT};
use gpui::{
    div, prelude::*, px, radians, svg, AnyElement, App, Context, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, Render,
    SharedString, Transformation, Window,
};

use crate::components::Checkbox;
use crate::pages::{
    bullet_dot, bullet_row_with_metrics, indent_guides_with_metrics, indent_metrics, is_compact, is_touch_ui, row_metrics_with, INDENT,
    PAD_X,
};
use crate::ui::anim::{ease_in_out, ease_out, Channel};
use crate::ui::theme::{ActiveTheme, Theme};

use super::popover::PopoverKind;
use super::structure::DragNode;
use super::{BlockSel, NodePage, Target, HEAD};

struct DragPreview {
    label: SharedString,
    theme: Theme,
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded(self.theme.radius.md)
            .bg(self.theme.colors.bg)
            .border_1()
            .border_color(self.theme.colors.border)
            .shadow(self.theme.popover_shadow())
            .text_color(self.theme.colors.text)
            .text_size(px(self.theme.content.body.size))
            .child(self.label.clone())
    }
}

impl NodePage {
    fn render_marker(&mut self, id: NodeId, line_h: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (kind, is_mirror, completed, has_kids, collapsed, label, number, unread) = {
            let s = self.session.read(cx);
            let node = s.ws.tree.node(id);
            let src_id = s.ws.tree.source(id);
            let src = s.ws.tree.node(src_id);
            let number = if node.kind == BlockKind::Numbered {
                let parent = s.ws.tree.parent(id);
                let sibs = s.ws.tree.children(parent);
                let ix = sibs.iter().position(|x| *x == id).unwrap_or(0);
                let mut n = 1;
                for prev in sibs[..ix].iter().rev() {
                    if s.ws.tree.node(*prev).kind == BlockKind::Numbered {
                        n += 1;
                    } else {
                        break;
                    }
                }
                Some(n)
            } else {
                None
            };
            (
                node.kind,
                node.mirror != ROOT,
                src.completed,
                s.ws.tree.has_children(src_id),
                node.collapsed,
                markup::plain_text(&src.text).chars().take(60).collect::<String>(),
                number,
                s.unread(id).is_some(),
            )
        };
        let touch = is_touch_ui(cx);
        let base = div()
            .id(("bullet", id.as_usize()))
            .flex_none()
            .w(px(if touch { 24. } else { 18. }))
            .h(px(if touch { line_h.max(30.) } else { line_h }))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer();
        if kind == BlockKind::Todo {
            return base
                .child(Checkbox::new(completed))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_checkbox(id, cx)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_bullet_menu(id, ev.position, cx);
                    }),
                )
                .on_drag(DragNode { id, label }, move |drag, _, _, cx| cx.new(|_| DragPreview { label: drag.label.clone().into(), theme }))
                .into_any_element();
        }
        let inner = if let Some(n) = number {
            div().text_size(px(13.)).text_color(theme.colors.muted).child(format!("{n}.")).into_any_element()
        } else if kind == BlockKind::Paragraph {
            div().size(px(5.)).rounded_full().bg(theme.colors.faint).opacity(0.).group_hover("row", |s| s.opacity(1.)).into_any_element()
        } else {
            bullet_dot(theme, collapsed && has_kids, is_mirror, completed).into_any_element()
        };
        let base = if unread {
            self.popover_anchor(
                base.relative()
                    .child(div().absolute().top(px(line_h / 2. - 9.)).right(px(-3.)).size(px(7.)).rounded_full().bg(theme.colors.accent)),
                PopoverKind::Import(id),
                false,
                cx,
            )
        } else {
            base
        };
        base.child(inner)
            .on_click(cx.listener(move |this, _, window, cx| this.zoom_to(id, window, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_bullet_menu(id, ev.position, cx);
                }),
            )
            .on_drag(DragNode { id, label }, move |drag, _, _, cx| cx.new(|_| DragPreview { label: drag.label.clone().into(), theme }))
            .into_any_element()
    }

    fn render_ghost(&self, ix: usize, cx: &App) -> AnyElement {
        let d = self.display[ix];
        let real = self.session.read(cx).ws.tree.resolve(d.row.id);
        let Some(node) = self.ghosts.get(&real) else { return div().into_any_element() };
        let theme = cx.theme();
        let spacing = self.config.read(cx).config().line_spacing;
        let p = 1.0 - ease_out(self.anims.t(d.row.id, Channel::Leave).unwrap_or(1.0));
        let left = PAD_X + d.row.depth as f32 * INDENT;
        let line_h = spacing.line_h();
        let pad_v = 3.0 + spacing.extra_row_pad();
        let est_h = line_h * (1.0 + (node.text.len() as f32 / 90.0).floor()) + 2.0 * pad_v;
        div()
            .w_full()
            .opacity(p)
            .max_h(px(est_h * p))
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_start()
                    .pl(px(left))
                    .pr(px(PAD_X))
                    .py(px(pad_v))
                    .child(
                        div()
                            .w(px(18.))
                            .h(px(line_h))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().size(px(6.)).rounded_full().bg(theme.colors.faint)),
                    )
                    .child(div().pl(px(6.)).text_color(theme.colors.muted).child(markup::plain_text(&node.text))),
            )
            .into_any_element()
    }

    pub(super) fn render_row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(ix) = ix.checked_sub(HEAD) else { return self.render_page_header(window, cx) };
        if ix >= self.display.len() {
            return self.render_footer(window, cx);
        }
        let d = self.display[ix];
        let id = d.row.id;
        let Some((kind, collapsed, has_kids, completed, has_note, text_len)) = ({
            let s = self.session.read(cx);
            s.ws.tree.get(id).map(|node| {
                let src_id = s.ws.tree.source(id);
                let has_kids = s.ws.tree.has_children(src_id);
                let src = s.ws.tree.node(src_id);
                (node.kind, node.collapsed, has_kids, src.completed, !src.note.is_empty(), src.text.len())
            })
        }) else {
            return self.render_ghost(ix, cx);
        };

        let theme = cx.theme();
        let compact = is_compact(window);
        let touch = is_touch_ui(cx);
        let (pad_x, indent, max_depth) = indent_metrics(f32::from(window.viewport_size().width), compact);
        let shown_depth = d.row.depth.min(max_depth);
        let depth = shown_depth as f32;
        let editing_note = self.edit.as_ref().is_some_and(|e| e.target == Target::Note(id));
        let selected = self.is_block_selected(id);
        let editing_row = self.edit.as_ref().is_some_and(|e| matches!(e.target, Target::Text(n) | Target::Note(n) if n == id));
        let spacing = self.config.read(cx).config().line_spacing;
        let (font_size, line_h, top_pad) = row_metrics_with(kind, spacing, &theme.content);
        let bottom_pad = (if touch { 5.0 } else { 3.0 }) + spacing.extra_row_pad();
        let note_line_h = spacing.scale_line_h(theme.content.note.line_height);

        let mut p = 1.0;
        if d.leaving {
            p = 1.0 - ease_out(self.anims.t(id, Channel::Leave).unwrap_or(1.0));
        } else if let Some(t) = self.anims.t(id, Channel::Enter) {
            p = ease_out(t);
        }
        let est_lines = 1.0 + (text_len as f32 / 90.0).floor();
        let image_h = self.row_image(id, cx).map_or(0., |(_, info)| crate::image::image_box(info).1 + 6.);
        let est_h = line_h * est_lines + top_pad + bottom_pad + if has_note { note_line_h } else { 0.0 } + image_h;

        let done_p = self.anims.t(id, Channel::Complete).map(ease_out).unwrap_or(1.0);
        let text_opacity = if completed { 1.0 - 0.45 * done_p } else { 0.55 + 0.45 * done_p };
        let fold_p = self.anims.t(id, Channel::Fold).map(ease_in_out).unwrap_or(1.0);
        let angle = if collapsed { 90.0 * (1.0 - fold_p) } else { 90.0 * fold_p };

        let left = pad_x + depth * indent;
        let text_el = self.render_text(id, false, window, cx);
        let note_el = (has_note || editing_note).then(|| self.render_text(id, true, window, cx));
        let marker = self.render_marker(id, line_h, cx);
        let references = self.render_reference_count(id, cx);
        let picture = self.render_row_image(id, cx);

        let drop_line = self.drop.filter(|t| t.node == id).map(|t| {
            let el = div()
                .absolute()
                .left(px(pad_x + t.depth.min(max_depth) as f32 * indent))
                .right(px(pad_x))
                .h(px(2.))
                .rounded_full()
                .bg(theme.colors.accent);
            if t.below {
                el.bottom(px(-1.))
            } else {
                el.top(px(-1.))
            }
        });

        let chevron = div()
            .id(("chevron", id.as_usize()))
            .absolute()
            .left(px(left - if touch { 18. } else { 20. }))
            .top(px(top_pad))
            .w(px(if touch { 22. } else { 18. }))
            .h(px(if touch { line_h.max(30.) } else { line_h }))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .opacity(if touch && has_kids { 1. } else { 0. })
            .when(has_kids && !touch, |d| d.group_hover("row", |s| s.opacity(1.)))
            .child(
                svg()
                    .path(crate::ui::icons::path("chevron-right"))
                    .size(px(if touch { 12. } else { 10. }))
                    .text_color(theme.colors.muted)
                    .with_transformation(Transformation::rotate(radians(angle.to_radians()))),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_fold(id, cx);
                }),
            );

        let content = div()
            .flex_1()
            .min_w_0()
            .pl(px(6.))
            .opacity(text_opacity)
            .flex()
            .flex_col()
            .font_family(theme.fonts.content)
            .text_size(px(font_size))
            .line_height(px(line_h))
            .when(matches!(kind, BlockKind::H1 | BlockKind::H2 | BlockKind::H3), |d| d.font_weight(FontWeight::BOLD))
            .when(kind == BlockKind::Quote, |d| d.border_l_2().border_color(theme.colors.quote_bar).pl(px(10.)))
            .when(kind == BlockKind::Code, |d| d.bg(theme.colors.code_bg).rounded_md().px_2().py(px(4.)))
            .children(picture)
            .child(div().flex().items_start().child(div().flex_1().min_w_0().child(text_el)).children(references))
            .children(note_el.map(|n| div().text_size(px(theme.content.note.size)).line_height(px(note_line_h)).child(n)));

        let row = div()
            .id(("row", id.as_usize()))
            .group("row")
            .relative()
            .w_full()
            .children(indent_guides_with_metrics(d.row.depth, pad_x, indent, max_depth, theme))
            .child(
                bullet_row_with_metrics(d.row.depth, pad_x, indent, max_depth, top_pad, bottom_pad)
                    .when(selected, |d| d.bg(theme.colors.row_selected))
                    .when(editing_row && !selected, |d| d.bg(theme.colors.row_selected.opacity(0.45)))
                    .when_some(self.anims.t(id, Channel::Flash), |d, t| d.bg(theme.colors.accent.opacity(0.18 * (1.0 - ease_in_out(t)))))
                    .child(chevron)
                    .child(marker)
                    .child(content),
            )
            .children(drop_line)
            .when(touch, |d| {
                let page = cx.entity().downgrade();
                d.child(
                    div().absolute().inset_0().child(
                        gpui::canvas(
                            |_, _, _| {},
                            move |bounds, (), window, _cx| {
                                let page = page.clone();
                                window.on_mouse_event(move |ev: &gpui::LongPressEvent, phase, window, cx| {
                                    if phase.bubble()
                                        && ev.phase == gpui::TouchPhase::Started
                                        && !window.default_prevented()
                                        && bounds.contains(&ev.position)
                                    {
                                        window.prevent_default();
                                        cx.stop_propagation();
                                        let pos = ev.position;
                                        let _ = page.update(cx, |this, cx| {
                                            this.open_bullet_menu(id, pos, cx);
                                        });
                                    }
                                });
                            },
                        )
                        .size_full(),
                    ),
                )
            })
            .on_drop(cx.listener(move |this, paths: &gpui::ExternalPaths, _, cx| {
                let images: Vec<std::path::PathBuf> = paths.paths().iter().filter(|p| crate::image::is_image_path(p)).cloned().collect();
                let (parent, index) = {
                    let s = this.session.read(cx);
                    (s.ws.tree.parent(id), s.ws.tree.index_in_parent(id) + 1)
                };
                this.insert_image_files(&images, Some((parent, index)), cx);
            }))
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                if touch || ev.pressed_button != Some(MouseButton::Left) {
                    return;
                }
                if let Some(e) = this.edit.as_ref() {
                    if e.selecting_with_mouse {
                        if let Target::Text(from) = e.target {
                            if from != id && from != this.zoom && this.row_index(from).is_some() {
                                this.set_block_only(Some(BlockSel { anchor: from, head: id }), cx);
                                this.mouse_block = true;
                                cx.notify();
                            }
                        }
                    }
                } else if this.mouse_block {
                    if let Some(b) = this.block.as_mut() {
                        if b.head != id {
                            b.head = id;
                            cx.notify();
                        }
                    }
                }
            }))
            .on_drag_move(cx.listener(move |this, ev: &gpui::DragMoveEvent<DragNode>, _, cx| {
                if ev.bounds.contains(&ev.event.position) {
                    let dragged = ev.drag(cx).id;
                    this.update_drop(id, ev.bounds, ev.event.position, dragged, cx);
                }
            }));

        let row = if p < 1.0 { row.opacity(p).max_h(px(est_h * p)).overflow_hidden() } else { row };
        row.into_any_element()
    }
}
