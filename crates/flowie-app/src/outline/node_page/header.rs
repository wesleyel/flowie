//! Page header: path breadcrumbs, outline top bar, collapsing page title, and top fade.

use flowie_core::{BlockKind, NodeId, ROOT};
use gpui::{div, prelude::*, px, AnyElement, App, Context, Entity, FontWeight, MouseButton, Window};

use crate::page::{in_content_column, render_auxiliary_title, PageEvent, PageRoute, PAD_X};
use crate::services::session::DocumentSession;
use flowie_ui::command_schema::{OverlayRequest, SettingsTabId};
use flowie_ui::components::IconButton;
use flowie_ui::i18n::t;
use flowie_ui::ui::icons::{Icon, SM};
use flowie_ui::ui::theme::ActiveTheme;

use super::navigation::{SEARCH_CLOSED_W, SEARCH_OPEN_W};
use super::popover::PopoverKind;
use super::{NodePage, Target, HEAD};

const TITLE_COLLAPSE: f32 = 44.0;

impl NodePage {
    #[allow(dead_code)]
    pub(crate) fn render_path(&self, id: NodeId, width: f32, popovers: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.render_path_for_session(&self.session, id, width, popovers, window, cx)
    }

    pub(super) fn render_path_for_session(
        &self,
        session: &Entity<DocumentSession>,
        id: NodeId,
        width: f32,
        popovers: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut levels = vec![ROOT];
        levels.extend(session.read(cx).ws.tree.ancestors(id));
        let color = cx.theme().colors.muted;
        self.render_crumbs_sized(session, &levels, "path-part", id.as_usize(), color, px(13.), width, popovers, false, window, cx)
    }

    pub(crate) fn render_parent_path(
        &self,
        parent: NodeId,
        width: f32,
        popovers: bool,
        text_size: gpui::Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut levels = vec![ROOT];
        if parent != ROOT {
            let s = self.session.read(cx);
            levels.extend(s.ws.tree.ancestors(parent));
            levels.push(parent);
        }
        let color = cx.theme().colors.muted;
        self.render_crumbs_sized(
            &self.session,
            &levels,
            "backlink-path",
            parent.as_usize(),
            color,
            text_size,
            width,
            popovers,
            false,
            window,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_crumbs(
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
        self.render_crumbs_sized(&self.session, levels, key, 0, color, px(13.), width, popovers, home_icon, window, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_crumbs_sized(
        &self,
        session_entity: &Entity<DocumentSession>,
        levels: &[NodeId],
        key: &'static str,
        scope: usize,
        color: gpui::Hsla,
        text_size: gpui::Pixels,
        width: f32,
        popovers: bool,
        home_icon: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const MAX: f32 = 260.;
        let home_icon = home_icon && levels.first() == Some(&ROOT);
        const SEP: f32 = 18.;
        const ELLIPSIS: f32 = 44.;
        let theme = cx.theme();
        let icon_w = SM * theme.ui_scale + 8.;
        let use_root_title = session_entity.entity_id() == self.session.entity_id();
        let session = session_entity.read(cx);
        let labels: Vec<String> = levels
            .iter()
            .map(|&l| {
                if l == ROOT && use_root_title {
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
                f32::from(window.text_system().shape_line(t.clone().into(), text_size, &[run], None).width) + 8.
            })
            .collect();
        let mut widths = widths;
        if home_icon && !widths.is_empty() {
            widths[0] = icon_w;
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
        let (home_max, tail_maxs) = if fits {
            (widths[0] + 1., (tail..levels.len()).map(|ix| widths[ix] + 1.).collect())
        } else {
            distribute_crumb_max_widths(&widths, tail, width, SEP, ELLIPSIS, home_icon, icon_w, MAX)
        };
        let mut slots: Vec<(Option<NodeId>, String, f32, Option<Vec<NodeId>>)> =
            vec![(Some(levels[0]), labels[0].clone(), home_max, (!home_icon && widths[0] > home_max + 0.5).then(|| vec![levels[0]]))];
        if tail > 1 {
            slots.push((None, "…".into(), ELLIPSIS, Some(levels[1..tail].to_vec())));
        }
        for (offset, ix) in (tail..levels.len()).enumerate() {
            let max = tail_maxs[offset];
            let truncated = widths[ix] > max + 0.5;
            slots.push((Some(levels[ix]), labels[ix].clone(), max, truncated.then(|| vec![levels[ix]])));
        }
        let count = slots.len();
        let children: Vec<AnyElement> = slots
            .into_iter()
            .enumerate()
            .map(|(ix, (target, label, max, hidden))| {
                let mut crumb = div()
                    .id((key, scope.wrapping_mul(31).wrapping_add(ix)))
                    .min_w_0()
                    .max_w(px(max))
                    .rounded_sm()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .when(!self.compact_capture, |d| d.cursor_pointer().hover(|s| s.bg(theme.colors.hover).text_color(theme.colors.text)));
                crumb = if ix == 0 && home_icon {
                    crumb
                        .w(px((18. * theme.ui_scale).round()))
                        .h(px((20. * theme.ui_scale).round()))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new("house").size(SM))
                } else {
                    crumb.px_1().child(label)
                };
                if let (true, Some(levels)) = (popovers, hidden) {
                    crumb = self.popover_anchor(crumb, PopoverKind::Path(levels), target.is_none(), cx);
                }
                if let Some(target) = target {
                    if !self.compact_capture {
                        crumb = crumb.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(cx.listener(
                            move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.zoom_to_crumb(target, window, cx);
                            },
                        ));
                    }
                }
                let level = div().min_w_0().flex().items_center().gap_1();
                if ix + 1 < count {
                    level
                        .flex_none()
                        .child(crumb)
                        .child(flowie_ui::ui::icons::icon("chevron-right", flowie_ui::ui::icons::SM, theme.colors.faint))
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
            .text_size(text_size)
            .line_height(px(20.))
            .text_color(color)
            .children(children)
            .into_any_element()
    }

    pub fn render_outline_top_bar(&mut self, can_back: bool, can_forward: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let collapse = self.title_collapse(cx);
        self.title_collapsed = collapse;
        let ephemeral = self.ephemeral;
        let (has_references, starred, saved, sync_enabled, sync_status) = {
            let s = self.session.read(cx);
            let cfg = self.config.read(cx).config();
            let refs = (collapse > 0.).then(|| s.ws.tree.link_count(s.ws.tree.source(self.model.zoom))).filter(|&c| c > 0);
            let starred = !ephemeral && self.model.zoom != ROOT && s.ws.tree.is_starred(self.model.zoom);
            let saved = !ephemeral && !self.model.query.trim().is_empty() && s.saved_searches.iter().any(|q| q == self.model.query.trim());
            let sync_enabled = !ephemeral && cfg.sync.enabled;
            let sync_status = sync_enabled.then(|| s.sync_status(&cfg.sync));
            (refs, starred, saved, sync_enabled, sync_status)
        };
        let references = (collapse > 0.).then(|| self.render_reference_count(self.model.zoom, cx)).flatten();
        let reading_pill = self.reading_mode.then(|| {
            div()
                .id("reading-mode-pill")
                .group("reading-mode-pill")
                .flex_none()
                .h(px((22. * theme.ui_scale).round()))
                .px_2()
                .rounded_full()
                .bg(theme.colors.hover)
                .border_1()
                .border_color(theme.colors.border)
                .flex()
                .items_center()
                .gap_1()
                .text_size(theme.font_size.caption)
                .text_color(theme.colors.muted)
                .cursor_pointer()
                .hover(|s| s.text_color(theme.colors.text).bg(theme.colors.row_selected))
                .child(
                    flowie_ui::ui::icons::icon("book-open", SM * theme.ui_scale, theme.colors.muted)
                        .group_hover("reading-mode-pill", |s| s.text_color(theme.colors.text)),
                )
                .child(t!("outline.reading_mode_badge"))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_reading_mode(false, cx);
                }))
        });
        let search_open = self.search_openness(window, cx);
        let tool = |id: &'static str, icon: &'static str, color: gpui::Hsla| IconButton::tool(id, icon).color(color);

        let tools = div()
            .flex()
            .items_center()
            .gap_1()
            .children(reading_pill)
            .children(references.map(|r| div().opacity(collapse).child(r)))
            .when(!ephemeral && self.model.zoom != ROOT, |d| {
                d.child(tool("star", "star", if starred { theme.colors.star } else { theme.colors.muted }).on_click(cx.listener(
                    |this, _, _, cx| {
                        let z = this.model.zoom;
                        let shortcut = crate::actions::keymap::shortcut_text("jump", this.config.read(cx).config()).unwrap_or_default();
                        this.session.update(cx, |s, cx| {
                            let next = !s.ws.tree.is_starred(z);
                            s.set_starred(z, next, &shortcut, cx);
                        });
                    },
                )))
            })
            .when(!ephemeral && !self.model.query.trim().is_empty(), |d| {
                d.child(
                    tool(
                        "save-search",
                        if saved { "bookmark-check" } else { "bookmark" },
                        if saved { theme.colors.accent } else { theme.colors.muted },
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.save_search(cx))),
                )
            })
            .when_some(sync_status, |d, status| {
                let color = if status.tone == crate::services::sync::SyncTone::Problem { theme.colors.danger } else { theme.colors.muted };
                d.child(tool("sync", status.icon, color).on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(PageEvent::Navigate(PageRoute::Settings(SettingsTabId::Sync)));
                })))
            })
            .when(!ephemeral, |d| {
                d.child(tool("calendar", "calendar", theme.colors.muted).on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(PageEvent::OpenOverlay(OverlayRequest::Calendar));
                })))
            })
            .when(search_open > 0., |d| d.child(div().w(px(6. * search_open))))
            .child(self.render_search(search_open, window, cx));

        let sidebar_open = !ephemeral && self.config.read(cx).config().sidebar_open;
        let sidebar_toggle = (!ephemeral).then(|| {
            IconButton::tool("sidebar-toggle", "panel-left").active(sidebar_open).on_click(cx.listener(|this, _, _, cx| {
                this.config.update(cx, |store, cx| {
                    store.toggle_sidebar(cx);
                });
            }))
        });
        let history_nav = (!ephemeral).then(|| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .child(Self::nav_button("page-home", "house", true, cx, |this, window, cx| {
                    this.zoom_to_crumb(ROOT, window, cx);
                }))
                .child(Self::nav_button("page-back", "arrow-left", can_back, cx, |_, _, cx| {
                    cx.emit(PageEvent::GoBack);
                }))
                .child(Self::nav_button("page-forward", "arrow-right", can_forward, cx, |_, _, cx| {
                    cx.emit(PageEvent::GoForward);
                }))
        });

        let max_width = self.config.read(cx).config().content_width.max_px();
        let path_width = {
            let k = theme.ui_scale;
            let tool_w = 28. * k;
            let gap = 4. * k;
            let mut widths = Vec::new();
            if !ephemeral {
                widths.push(tool_w);
            }
            if sync_enabled {
                widths.push(tool_w);
            }
            if !ephemeral && self.model.zoom != ROOT {
                widths.push(tool_w);
            }
            if !ephemeral && !self.model.query.trim().is_empty() {
                widths.push(tool_w);
            }
            if self.reading_mode {
                widths.push(108. * k);
            }
            if let Some(count) = has_references {
                widths.push(8. + 8. + SM + 4. + 8. * count.to_string().len() as f32);
            }
            if search_open > 0. {
                widths.push(6. * search_open);
            }
            let closed_w = SEARCH_CLOSED_W * k;
            widths.push(closed_w + (SEARCH_OPEN_W - closed_w) * search_open);
            let tools_w: f32 = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
            let nav_w = 3. * 18. * k + 2. * gap;
            let left_tool_w = if !ephemeral { tool_w + gap + nav_w + gap } else { 0. };
            self.content_width(window, cx) - 2. * PAD_X - 12. * k - tools_w - left_tool_w
        };

        let bar = div()
            .flex()
            .items_center()
            .justify_between()
            .px(px(PAD_X))
            .pt(px(10.))
            .pb(px(6.))
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(sidebar_toggle)
                    .children(history_nav)
                    .child(div().flex_1().min_w_0().child(self.render_header_path(collapse, path_width, window, cx))),
            )
            .child(tools.flex_none())
            .into_any_element();
        in_content_column(max_width, bar)
    }

    fn nav_button(
        id: &'static str,
        icon_name: &'static str,
        enabled: bool,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let theme = cx.theme();
        let scale = theme.ui_scale;
        let color = if enabled { theme.colors.muted } else { theme.colors.faint };
        let hover_bg = theme.colors.hover;
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .flex_none()
            .w(px((18. * scale).round()))
            .h(px((20. * scale).round()))
            .rounded_sm()
            .flex()
            .items_center()
            .justify_center()
            .text_color(color)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(enabled, |d| {
                d.cursor_pointer().hover(|s| s.bg(hover_bg)).on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    on_click(this, window, cx);
                }))
            })
            .child(Icon::new(icon_name).size(SM).color(color))
            .into_any_element()
    }

    pub(super) fn render_page_header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.compact_capture {
            return div().w_full().h(px(6.)).into_any_element();
        }
        let theme = cx.theme();
        let title = self
            .render_title(window, cx)
            .or_else(|| {
                self.root_title.as_ref().map(|t| div().px(px(PAD_X)).child(render_auxiliary_title(t.clone(), &theme)).into_any_element())
            })
            .or_else(|| Some(div().h(px(8.)).into_any_element()));
        let empty_hint = (self.model.rows.is_empty() && !self.model.query.is_empty())
            .then(|| div().px(px(PAD_X)).py_4().text_color(theme.colors.muted).child(t!("outline.no_match", query = self.model.query)));
        div().children(title).children(empty_hint).into_any_element()
    }

    pub(super) fn title_collapse(&self, cx: &App) -> f32 {
        if self.model.zoom == ROOT {
            return 0.;
        }
        (self.scroll_px(cx) / TITLE_COLLAPSE).clamp(0., 1.)
    }

    pub(super) fn render_top_fade(&self, cx: &App) -> AnyElement {
        if self.compact_capture {
            return div().into_any_element();
        }
        const FADE: f32 = 24.;
        let theme = cx.theme();
        let shown = (self.scroll_px(cx) / FADE).clamp(0., 1.);
        let mut clear = theme.colors.bg;
        clear.a = 0.;
        div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(FADE))
            .opacity(shown)
            .bg(gpui::linear_gradient(180., gpui::linear_color_stop(theme.colors.bg, 0.), gpui::linear_color_stop(clear, 1.)))
            .into_any_element()
    }

    pub(super) fn scroll_px(&self, cx: &App) -> f32 {
        let _ = cx;
        self.heights
            .scroll_top(&self.list, self.model.zoom)
            .unwrap_or_else(|| f32::from(-self.list.scroll_px_offset_for_scrollbar().y).max(0.))
    }

    pub(super) fn watch_title_scroll(&mut self, cx: &mut Context<Self>) {
        let s = self.scroll_px(cx);
        if self.title_settle_suppressed.get() {
            self.title_scroll = s;
            self.restored_top = Some(self.list.logical_scroll_top());
            return;
        }
        if self.restored_top == Some(self.list.logical_scroll_top()) {
            self.title_scroll = s;
            return;
        }
        self.restored_top = None;
        if (s - self.title_scroll).abs() < 0.5 {
            return;
        }
        self.title_scroll = s;
        if self.model.zoom == ROOT || s <= 0. || s >= TITLE_COLLAPSE {
            self.title_settle = None;
            return;
        }
        self.title_settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(180)).await;
            this.update(cx, |this, cx| this.settle_title(cx)).ok();
        }));
    }

    pub(super) fn settle_title(&mut self, cx: &mut Context<Self>) {
        self.title_settle = None;
        let s = self.scroll_px(cx);
        if self.model.zoom == ROOT || self.wheel.running() || s <= 0. || s >= TITLE_COLLAPSE {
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

    pub(super) fn render_header_path(&self, collapse: f32, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let color = cx.theme().colors.text;
        let home_in_toolbar = !self.ephemeral;
        let home_icon = !home_in_toolbar && self.root_title.is_none();
        let mut levels = if home_in_toolbar { Vec::new() } else { vec![ROOT] };
        levels.extend(self.session.read(cx).ws.tree.ancestors(self.model.zoom));
        let full = (collapse < 1. && !levels.is_empty())
            .then(|| self.render_crumbs(&levels, "path-part", color, width, true, home_icon, window, cx));
        let collapsed = (collapse > 0.).then(|| {
            levels.push(self.model.zoom);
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

    pub(super) fn top_row_path(&self, cx: &App) -> Vec<NodeId> {
        let view = self.list.viewport_bounds();
        let first = self.list.logical_scroll_top().item_ix.saturating_sub(HEAD);
        let s = self.session.read(cx);
        let top_row = (first..self.model.display.len().min(first + 8))
            .find(|&ix| self.list.bounds_for_item(ix + HEAD).is_some_and(|b| b.bottom() > view.top()))
            .map(|ix| s.ws.tree.resolve(self.model.display[ix].row.id))
            .filter(|r| s.ws.tree.contains(*r));
        let Some(row) = top_row else { return Vec::new() };
        let chain = s.ws.tree.ancestors(row);
        match chain.iter().position(|&a| a == self.model.zoom) {
            Some(at) => chain[at + 1..].to_vec(),
            None => Vec::new(),
        }
    }

    pub(super) fn render_title(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.model.zoom == ROOT {
            return None;
        }
        let id = self.model.zoom;
        let theme = cx.theme();
        let spacing = self.config.read(cx).config().line_spacing;
        let (kind, has_note) = {
            let s = self.session.read(cx);
            let kind = s.ws.tree.kind(id);
            let has_note =
                !s.ws.tree.node(s.ws.tree.source(id)).note.is_empty() || self.edit.as_ref().is_some_and(|e| e.target == Target::Note(id));
            (kind, has_note)
        };
        let (font_family, font_size, line_h) = if kind == BlockKind::Code {
            (theme.fonts.mono, (theme.content.title.size * 0.82).round(), theme.content.title.line_height)
        } else {
            (theme.fonts.content, theme.content.title.size, theme.content.title.line_height)
        };
        let note_line_h = spacing.scale_line_h(theme.content.note.line_height);
        let text = self.render_text(id, false, window, cx);
        let template_badge = self.render_template_badge(id, cx);
        let references = self.render_reference_count(id, cx);
        let note = has_note.then(|| self.render_text(id, true, window, cx));
        Some(
            div()
                .px(px(PAD_X))
                .pt_2()
                .pb_3()
                .child(
                    div()
                        .opacity(1.0 - self.title_collapsed)
                        .font_family(font_family)
                        .text_size(px(font_size))
                        .line_height(px(line_h))
                        .when(kind != BlockKind::Code, |d| d.font_weight(FontWeight::BOLD))
                        .when(kind == BlockKind::Quote, |d| d.border_l_2().border_color(theme.colors.quote_bar).pl(px(10.)))
                        .when(kind == BlockKind::Code, |d| d.bg(theme.colors.code_bg).rounded_md().px_2().py(px(4.)))
                        .flex()
                        .items_start()
                        .child(div().flex_1().min_w_0().child(text))
                        .children(template_badge)
                        .children(references),
                )
                .children(note.map(|n| {
                    div()
                        .opacity(1.0 - self.title_collapsed)
                        .pt_1()
                        .text_size(px(theme.content.note.size))
                        .line_height(px(note_line_h))
                        .child(n)
                }))
                .into_any_element(),
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn distribute_crumb_max_widths(
    widths: &[f32],
    tail: usize,
    avail_width: f32,
    sep: f32,
    ellipsis: f32,
    home_icon: bool,
    icon_w: f32,
    max_cap: f32,
) -> (f32, Vec<f32>) {
    let mut home_max = if home_icon { icon_w } else { widths[0].min(max_cap) };
    let tail_count = levels_tail_count(widths.len(), tail);
    let sep_count = tail_count + usize::from(tail > 1);
    let overhead = home_max + if tail > 1 { ellipsis } else { 0. } + sep_count as f32 * sep;
    let tail_budget = (avail_width - overhead).max(24.);

    let mut allocs: Vec<f32> = (tail..widths.len()).map(|ix| widths[ix].min(max_cap)).collect();
    let sum: f32 = allocs.iter().sum();
    if let Some(last) = allocs.last_mut() {
        if sum > tail_budget {
            *last = (*last - (sum - tail_budget)).max(48.);
        }
    }
    let mut slack = (tail_budget - allocs.iter().sum::<f32>()).max(0.);
    for (k, alloc) in allocs.iter_mut().enumerate().rev() {
        if slack <= 0. {
            break;
        }
        let need = (widths[tail + k] + 1. - *alloc).max(0.);
        let add = need.min(slack);
        *alloc += add;
        slack -= add;
    }
    if !home_icon && slack > 0. {
        let add = ((widths[0] + 1.) - home_max).max(0.).min(slack);
        home_max += add;
    }
    (home_max, allocs)
}

fn levels_tail_count(len: usize, tail: usize) -> usize {
    len.saturating_sub(tail)
}

#[cfg(test)]
mod tests {
    use super::distribute_crumb_max_widths;

    #[test]
    fn breadcrumb_slack_distributes_before_truncating_parent_segments() {
        let widths = [44., 120., 80., 290., 76., 150.];
        // Plenty of remaining space: 290px parent crumb fits unclipped alongside slack for home.
        let (home_max, allocs) = distribute_crumb_max_widths(&widths, 3, 700., 18., 44., false, 26., 260.);
        assert_eq!(home_max, 45.);
        assert!(allocs[0] >= 290.9, "290px parent should use remaining slack rather than truncating at 180px: {allocs:?}");
        assert!(allocs[1] >= 77.);
        assert!(allocs[2] >= 151.);

        // Tighter bar: home keeps 44px without overflow while slack still expands parent past 260px.
        let (home_tight, tight_allocs) = distribute_crumb_max_widths(&widths, 3, 660., 18., 44., false, 26., 260.);
        assert_eq!(home_tight, 44.);
        assert!(tight_allocs[0] >= 272.);
    }
}
