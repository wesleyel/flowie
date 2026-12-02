//! Outline row rendering: bullets, checkboxes, numbers, fold chevrons,
//! ghost rows, backlinks footer, collapsing page title, and path breadcrumbs.

use flowie_core::{markup, BlockKind, NodeId, ROOT};
use gpui::{
    div, prelude::*, px, radians, svg, AnyElement, App, Context, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, Render,
    SharedString, Transformation, Window,
};

use crate::commands::OverlayRequest;
use crate::components::{Checkbox, IconButton};
use crate::i18n::t;
use crate::pages::{
    bullet_dot, bullet_row_with, in_content_column, indent_guides, row_metrics_with, PageEvent, INDENT, NOTE_FONT_SIZE, NOTE_LINE_H, PAD_X,
};
use crate::ui::anim::{ease_in_out, ease_out, Channel};
use crate::ui::theme::{ActiveTheme, Theme};

use super::navigation::{SEARCH_CLOSED_W, SEARCH_OPEN_W};
use super::popover::PopoverKind;
use super::structure::DragNode;
use super::{BlockSel, NodePage, Target, HEAD};

const TITLE_COLLAPSE: f32 = 44.0;

struct DragPreview {
    label: SharedString,
    theme: Theme,
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded(px(crate::ui::theme::R_MD))
            .bg(self.theme.bg)
            .border_1()
            .border_color(self.theme.border)
            .shadow(self.theme.popover_shadow())
            .text_color(self.theme.text)
            .text_size(px(crate::pages::FONT_SIZE))
            .child(self.label.clone())
    }
}

impl NodePage {
    pub(crate) fn render_path(&self, id: NodeId, width: f32, popovers: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut levels = vec![ROOT];
        levels.extend(self.session.read(cx).ws.tree.ancestors(id));
        let color = cx.theme().muted;
        self.render_crumbs(&levels, "path-part", color, width, popovers, false, window, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_crumbs(
        &self,
        levels: &[NodeId],
        key: &'static str,
        color: gpui::Hsla,
        width: f32,
        popovers: bool,
        home_icon: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const MAX: f32 = 180.;
        const ICON_W: f32 = crate::ui::icons::SM + 8.;
        let home_icon = home_icon && levels.first() == Some(&ROOT);
        const SEP: f32 = 18.;
        const ELLIPSIS: f32 = 44.;
        let theme = cx.theme();
        let session = self.session.read(cx);
        let labels: Vec<String> = levels
            .iter()
            .map(|&l| {
                if l == ROOT {
                    self.root_title.as_deref().map(str::to_string).unwrap_or_else(|| session.crumb_label(l))
                } else {
                    session.crumb_label(l)
                }
            })
            .collect();
        let font = window.text_style().font();
        let widths: Vec<f32> = labels
            .iter()
            .map(|t| {
                let run =
                    gpui::TextRun { len: t.len(), font: font.clone(), color, background_color: None, underline: None, strikethrough: None };
                f32::from(window.text_system().shape_line(t.clone().into(), px(13.), &[run], None).width) + 8.
            })
            .collect();
        let mut widths = widths;
        if home_icon && !widths.is_empty() {
            widths[0] = ICON_W;
        }
        let width = width.max(80.);
        let full = widths.iter().sum::<f32>() + SEP * (levels.len().saturating_sub(1)) as f32;
        let fits = full <= width;
        let mut tail = 1;
        let mut used = widths[0];
        for ix in (1..levels.len()).rev() {
            if fits {
                tail = 1;
                break;
            }
            let reserve = if ix > 1 { ELLIPSIS } else { 0. };
            if ix == levels.len() - 1 || used + widths[ix].min(MAX) + SEP + reserve <= width {
                used += widths[ix].min(MAX) + SEP;
                tail = ix;
            } else {
                break;
            }
        }
        let mut slots: Vec<(Option<NodeId>, String, f32, Option<Vec<NodeId>>)> = vec![(Some(ROOT), labels[0].clone(), MAX, None)];
        if tail > 1 {
            slots.push((None, "…".into(), ELLIPSIS, Some(levels[1..tail].to_vec())));
        }
        let last_max = (width - 58. - if tail > 1 { ELLIPSIS } else { 0. }).clamp(24., MAX);
        for ix in tail..levels.len() {
            let max = if fits {
                widths[ix] + 1.
            } else if ix + 1 == levels.len() && levels.len() > 1 {
                last_max
            } else {
                MAX
            };
            let truncated = widths[ix] > max;
            slots.push((Some(levels[ix]), labels[ix].clone(), max, truncated.then(|| vec![levels[ix]])));
        }
        let count = slots.len();
        let children: Vec<AnyElement> = slots
            .into_iter()
            .enumerate()
            .map(|(ix, (target, label, max, hidden))| {
                let mut crumb = div()
                    .id((key, ix))
                    .min_w_0()
                    .max_w(px(max))
                    .rounded_sm()
                    .cursor_pointer()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .hover(|s| s.bg(theme.hover).text_color(theme.text));
                crumb = if ix == 0 && home_icon {
                    crumb.w(px(18.)).h(px(20.)).flex().items_center().justify_center().child(crate::ui::icons::icon(
                        "house",
                        crate::ui::icons::SM,
                        theme.muted,
                    ))
                } else {
                    crumb.px_1().child(label)
                };
                if let (true, Some(levels)) = (popovers, hidden) {
                    crumb = self.popover_anchor(crumb, PopoverKind::Path(levels), target.is_none(), cx);
                }
                if let Some(target) = target {
                    crumb = crumb.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(cx.listener(
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.zoom_to(target, window, cx);
                        },
                    ));
                }
                let level = div().min_w_0().flex().items_center().gap_1();
                if ix + 1 < count {
                    level
                        .flex_none()
                        .child(crumb)
                        .child(crate::ui::icons::icon("chevron-right", crate::ui::icons::SM, theme.faint))
                        .into_any_element()
                } else {
                    level.flex_1().child(crumb).into_any_element()
                }
            })
            .collect();
        div()
            .min_w_0()
            .w_full()
            .overflow_hidden()
            .flex()
            .items_center()
            .gap_1()
            .text_size(px(13.))
            .line_height(px(20.))
            .text_color(color)
            .children(children)
            .into_any_element()
    }

    pub(crate) fn render_outline_top_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let collapse = self.title_collapse(cx);
        self.title_collapsed = collapse;
        let ephemeral = self.ephemeral;
        let (has_references, starred, saved, sync_enabled, sync_status) = {
            let s = self.session.read(cx);
            let cfg = self.config.read(cx).config();
            let refs = (collapse > 0.).then(|| s.ws.tree.link_count(s.ws.tree.source(self.zoom))).filter(|&c| c > 0);
            let starred = !ephemeral && self.zoom != ROOT && s.ws.tree.is_starred(self.zoom);
            let saved = !ephemeral && !self.query.trim().is_empty() && s.saved_searches.iter().any(|q| q == self.query.trim());
            let sync_enabled = !ephemeral && cfg.sync.enabled;
            let sync_status = sync_enabled.then(|| s.sync_status(&cfg.sync));
            (refs, starred, saved, sync_enabled, sync_status)
        };
        let references = (collapse > 0.).then(|| self.render_reference_count(self.zoom, cx)).flatten();
        let search_open = self.search_openness(window, cx);
        let tool = |id: &'static str, icon: &'static str, color: gpui::Hsla| IconButton::tool(id, icon).color(color);

        let tools = div()
            .flex()
            .items_center()
            .gap_1()
            .children(references.map(|r| div().opacity(collapse).child(r)))
            .when(!ephemeral && self.zoom != ROOT, |d| {
                d.child(tool("star", "star", if starred { theme.star } else { theme.muted }).on_click(cx.listener(|this, _, _, cx| {
                    let z = this.zoom;
                    let shortcut = crate::commands::keymap::hint("jump", this.config.read(cx).config());
                    this.session.update(cx, |s, cx| {
                        let next = !s.ws.tree.is_starred(z);
                        s.set_starred(z, next, &shortcut, cx);
                    });
                })))
            })
            .when(!ephemeral && !self.query.trim().is_empty(), |d| {
                d.child(
                    tool("save-search", if saved { "bookmark-check" } else { "bookmark" }, if saved { theme.accent } else { theme.muted })
                        .on_click(cx.listener(|this, _, _, cx| this.save_search(cx))),
                )
            })
            .when_some(sync_status, |d, status| {
                let color = if status.tone == crate::services::sync::SyncTone::Problem { theme.danger } else { theme.muted };
                d.child(tool("sync", status.icon, color).on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(PageEvent::Navigate(crate::pages::PageRoute::Settings(crate::commands::SettingsTabId::Sync)));
                })))
            })
            .when(!ephemeral, |d| {
                d.child(tool("calendar", "calendar", theme.muted).on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(PageEvent::OpenOverlay(OverlayRequest::Calendar));
                })))
            })
            .when(search_open > 0., |d| d.child(div().w(px(6. * search_open))))
            .child(self.render_search(search_open, window, cx));

        let max_width = self.config.read(cx).config().content_width.max_px();
        let side_pad = crate::pages::header_side_pad(max_width, window);
        let left_pad = if self.root_title.is_none() { PAD_X } else { side_pad };
        let path_width = {
            const TOOL: f32 = 28.;
            const GAP: f32 = 4.;
            let mut widths = Vec::new();
            if !ephemeral {
                widths.push(TOOL);
            }
            if sync_enabled {
                widths.push(TOOL);
            }
            if !ephemeral && self.zoom != ROOT {
                widths.push(TOOL);
            }
            if !ephemeral && !self.query.trim().is_empty() {
                widths.push(TOOL);
            }
            if let Some(count) = has_references {
                widths.push(8. + 8. + crate::ui::icons::SM + 4. + 8. * count.to_string().len() as f32);
            }
            if search_open > 0. {
                widths.push(6. * search_open);
            }
            widths.push(SEARCH_CLOSED_W + (SEARCH_OPEN_W - SEARCH_CLOSED_W) * search_open);
            let tools_w: f32 = widths.iter().sum::<f32>() + GAP * widths.len().saturating_sub(1) as f32;
            self.content_width(window, cx) - left_pad - side_pad - 12. - tools_w
        };

        let bar = div()
            .flex()
            .items_center()
            .justify_between()
            .pl(px(left_pad))
            .pr(px(side_pad))
            .pt(px(10.))
            .pb(px(6.))
            .gap_3()
            .child(div().flex_1().min_w_0().child(self.render_header_path(collapse, path_width, window, cx)))
            .child(tools.flex_none())
            .into_any_element();
        in_content_column(max_width, bar)
    }

    pub(super) fn render_page_header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let max_width = self.config.read(cx).config().content_width.max_px();
        let side_pad = crate::pages::header_side_pad(max_width, window);
        let title = self.render_title(window, cx).or_else(|| {
            self.root_title
                .as_ref()
                .map(|t| div().px(px(side_pad)).child(crate::pages::render_auxiliary_title(t.clone())).into_any_element())
        });
        let empty_hint = (self.rows.is_empty() && !self.query.is_empty())
            .then(|| div().px(px(side_pad)).py_4().text_color(theme.muted).child(t!("outline.no_match", query = self.query)));
        div().children(title).children(empty_hint).into_any_element()
    }

    pub(super) fn title_collapse(&self, cx: &App) -> f32 {
        if self.zoom == ROOT {
            return 0.;
        }
        (self.scroll_px(cx) / TITLE_COLLAPSE).clamp(0., 1.)
    }

    pub(super) fn render_top_fade(&self, cx: &App) -> AnyElement {
        const FADE: f32 = 24.;
        let theme = cx.theme();
        let shown = (self.scroll_px(cx) / FADE).clamp(0., 1.);
        let mut clear = theme.bg;
        clear.a = 0.;
        div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(FADE))
            .opacity(shown)
            .bg(gpui::linear_gradient(180., gpui::linear_color_stop(theme.bg, 0.), gpui::linear_color_stop(clear, 1.)))
            .into_any_element()
    }

    pub(super) fn scroll_px(&self, cx: &App) -> f32 {
        let _ = cx;
        self.heights.scroll_top(&self.list, self.zoom).unwrap_or_else(|| f32::from(-self.list.scroll_px_offset_for_scrollbar().y).max(0.))
    }

    pub(super) fn watch_title_scroll(&mut self, cx: &mut Context<Self>) {
        let s = self.scroll_px(cx);
        if (s - self.title_scroll).abs() < 0.5 {
            return;
        }
        self.title_scroll = s;
        if self.zoom == ROOT || s <= 0. || s >= TITLE_COLLAPSE {
            self.title_settle = None;
            return;
        }
        self.title_settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(180)).await;
            this.update(cx, |this, cx| this.settle_title(cx)).ok();
        }));
    }

    fn settle_title(&mut self, cx: &mut Context<Self>) {
        self.title_settle = None;
        let s = self.scroll_px(cx);
        if self.zoom == ROOT || self.wheel.running() || s <= 0. || s >= TITLE_COLLAPSE {
            return;
        }
        let target = if s < TITLE_COLLAPSE / 2. { 0. } else { TITLE_COLLAPSE };
        if self.config.read(cx).config().smooth_scroll {
            self.wheel.push(px(target - s));
        } else {
            self.list.set_offset_from_scrollbar(gpui::point(gpui::Pixels::ZERO, px(-target)));
        }
        cx.notify();
    }

    fn render_header_path(&self, collapse: f32, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let color = cx.theme().text;
        let home_icon = self.root_title.is_none();
        let mut levels = vec![ROOT];
        levels.extend(self.session.read(cx).ws.tree.ancestors(self.zoom));
        let full = (collapse < 1.).then(|| self.render_crumbs(&levels, "path-part", color, width, true, home_icon, window, cx));
        let collapsed = (collapse > 0.).then(|| {
            levels.push(self.zoom);
            levels.extend(self.top_row_path(cx));
            self.render_crumbs(&levels, "title-path-part", color, width, true, home_icon, window, cx)
        });
        let overlap = full.is_some();
        div()
            .relative()
            .w_full()
            .min_w_0()
            .font_weight(FontWeight::MEDIUM)
            .children(full.map(|p| div().opacity(1. - collapse).child(p)))
            .children(collapsed.map(|p| {
                let layer = div().opacity(collapse).child(p);
                if overlap {
                    layer.absolute().top_0().left_0().right_0()
                } else {
                    layer
                }
            }))
            .into_any_element()
    }

    fn top_row_path(&self, cx: &App) -> Vec<NodeId> {
        let view = self.list.viewport_bounds();
        let first = self.list.logical_scroll_top().item_ix.saturating_sub(HEAD);
        let s = self.session.read(cx);
        let top_row = (first..self.display.len().min(first + 8))
            .find(|&ix| self.list.bounds_for_item(ix + HEAD).is_some_and(|b| b.bottom() > view.top()))
            .map(|ix| s.ws.tree.resolve(self.display[ix].row.id))
            .filter(|r| s.ws.tree.contains(*r));
        let Some(row) = top_row else { return Vec::new() };
        let chain = s.ws.tree.ancestors(row);
        match chain.iter().position(|&a| a == self.zoom) {
            Some(at) => chain[at + 1..].to_vec(),
            None => Vec::new(),
        }
    }

    fn render_title(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.zoom == ROOT {
            return None;
        }
        let id = self.zoom;
        let theme = cx.theme();
        let spacing = self.config.read(cx).config().line_spacing;
        let (kind, has_note) = {
            let s = self.session.read(cx);
            let kind = s.ws.tree.node(id).kind;
            let has_note =
                !s.ws.tree.node(s.ws.tree.source(id)).note.is_empty() || self.edit.as_ref().is_some_and(|e| e.target == Target::Note(id));
            (kind, has_note)
        };
        let (font_size, line_h, _) = row_metrics_with(kind, spacing);
        let note_line_h = spacing.scale_line_h(NOTE_LINE_H);
        let heading = matches!(kind, BlockKind::H1 | BlockKind::H2 | BlockKind::H3);
        let text = self.render_text(id, false, window, cx);
        let references = self.render_reference_count(id, cx);
        let note = has_note.then(|| self.render_text(id, true, window, cx));
        let max_width = self.config.read(cx).config().content_width.max_px();
        let side_pad = crate::pages::header_side_pad(max_width, window);
        Some(
            div()
                .px(px(side_pad))
                .pt_2()
                .pb_3()
                .child(
                    div()
                        .opacity(1.0 - self.title_collapsed)
                        .text_size(px(font_size))
                        .line_height(px(line_h))
                        .when(heading, |d| d.font_weight(FontWeight::BOLD))
                        .when(kind == BlockKind::Quote, |d| d.border_l_2().border_color(theme.quote_bar).pl(px(10.)))
                        .when(kind == BlockKind::Code, |d| d.bg(theme.code_bg).rounded_md().px_2().py(px(4.)))
                        .flex()
                        .items_start()
                        .child(div().flex_1().min_w_0().child(text))
                        .children(references),
                )
                .children(note.map(|n| div().pt_1().text_size(px(NOTE_FONT_SIZE)).line_height(px(note_line_h)).child(n)))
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
            .text_color(if open { theme.link } else { theme.muted })
            .when(open, |d| d.bg(theme.hover))
            .cursor_pointer()
            .hover(|s| s.bg(theme.hover).text_color(theme.link))
            .child(crate::ui::icons::icon("link", crate::ui::icons::SM, theme.muted))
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
                    .text_color(theme.muted)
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
                        .hover(|s| s.text_color(theme.link))
                        .child(crate::ui::icons::slot(if mirror { "copy" } else { "link" }, crate::ui::icons::SM, theme.faint))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(label)
                                .when(!note.is_empty(), |d| d.child(div().text_color(theme.muted).child(note)))
                                .child(div().text_color(theme.muted).child(path)),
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
        let base = div()
            .id(("bullet", id.as_usize()))
            .flex_none()
            .w(px(18.))
            .h(px(line_h))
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
            div().text_size(px(13.)).text_color(theme.muted).child(format!("{n}.")).into_any_element()
        } else if kind == BlockKind::Paragraph {
            div().size(px(5.)).rounded_full().bg(theme.faint).opacity(0.).group_hover("row", |s| s.opacity(1.)).into_any_element()
        } else {
            bullet_dot(theme, collapsed && has_kids, is_mirror, completed).into_any_element()
        };
        let base = if unread {
            self.popover_anchor(
                base.relative()
                    .child(div().absolute().top(px(line_h / 2. - 9.)).right(px(-3.)).size(px(7.)).rounded_full().bg(theme.accent)),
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
                            .child(div().size(px(6.)).rounded_full().bg(theme.faint)),
                    )
                    .child(div().pl(px(6.)).text_color(theme.muted).child(markup::plain_text(&node.text))),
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
        let depth = d.row.depth as f32;
        let editing_note = self.edit.as_ref().is_some_and(|e| e.target == Target::Note(id));
        let selected = self.is_block_selected(id);
        let editing_row = self.edit.as_ref().is_some_and(|e| matches!(e.target, Target::Text(n) | Target::Note(n) if n == id));
        let spacing = self.config.read(cx).config().line_spacing;
        let (font_size, line_h, top_pad) = row_metrics_with(kind, spacing);
        let bottom_pad = 3.0 + spacing.extra_row_pad();
        let note_line_h = spacing.scale_line_h(NOTE_LINE_H);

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

        let left = PAD_X + depth * INDENT;
        let text_el = self.render_text(id, false, window, cx);
        let note_el = (has_note || editing_note).then(|| self.render_text(id, true, window, cx));
        let marker = self.render_marker(id, line_h, cx);
        let references = self.render_reference_count(id, cx);
        let picture = self.render_row_image(id, cx);

        let drop_line = self.drop.filter(|t| t.node == id).map(|t| {
            let el = div().absolute().left(px(PAD_X + t.depth as f32 * INDENT)).right(px(PAD_X)).h(px(2.)).rounded_full().bg(theme.accent);
            if t.below {
                el.bottom(px(-1.))
            } else {
                el.top(px(-1.))
            }
        });

        let chevron = div()
            .id(("chevron", id.as_usize()))
            .absolute()
            .left(px(left - 20.))
            .top(px(top_pad))
            .w(px(18.))
            .h(px(line_h))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .opacity(0.)
            .when(has_kids, |d| d.group_hover("row", |s| s.opacity(1.)))
            .child(
                svg()
                    .path(crate::ui::icons::path("chevron-right"))
                    .size(px(10.))
                    .text_color(theme.muted)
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
            .text_size(px(font_size))
            .line_height(px(line_h))
            .when(matches!(kind, BlockKind::H1 | BlockKind::H2 | BlockKind::H3), |d| d.font_weight(FontWeight::BOLD))
            .when(kind == BlockKind::Quote, |d| d.border_l_2().border_color(theme.quote_bar).pl(px(10.)))
            .when(kind == BlockKind::Code, |d| d.bg(theme.code_bg).rounded_md().px_2().py(px(4.)))
            .children(picture)
            .child(div().flex().items_start().child(div().flex_1().min_w_0().child(text_el)).children(references))
            .children(note_el.map(|n| div().text_size(px(NOTE_FONT_SIZE)).line_height(px(note_line_h)).child(n)));

        let row = div()
            .id(("row", id.as_usize()))
            .group("row")
            .relative()
            .w_full()
            .children(indent_guides(d.row.depth, theme))
            .child(
                bullet_row_with(d.row.depth, top_pad, bottom_pad)
                    .when(selected, |d| d.bg(theme.row_selected))
                    .when(editing_row && !selected, |d| d.bg(theme.row_selected.opacity(0.45)))
                    .when_some(self.anims.t(id, Channel::Flash), |d, t| d.bg(theme.accent.opacity(0.18 * (1.0 - ease_in_out(t)))))
                    .child(chevron)
                    .child(marker)
                    .child(content),
            )
            .children(drop_line)
            .on_drop(cx.listener(move |this, paths: &gpui::ExternalPaths, _, cx| {
                let images: Vec<std::path::PathBuf> = paths.paths().iter().filter(|p| crate::image::is_image_path(p)).cloned().collect();
                let (parent, index) = {
                    let s = this.session.read(cx);
                    (s.ws.tree.parent(id), s.ws.tree.index_in_parent(id) + 1)
                };
                this.insert_image_files(&images, Some((parent, index)), cx);
            }))
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                if ev.pressed_button != Some(MouseButton::Left) {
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
