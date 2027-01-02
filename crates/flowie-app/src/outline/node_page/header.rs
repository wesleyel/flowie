//! Page header: path breadcrumbs, outline top bar, collapsing page title, and top fade.

use flowie_core::{BlockKind, NodeId, ROOT};
use gpui::{div, prelude::*, px, AnyElement, App, Context, Entity, SharedString, Window};

use crate::command_schema::SettingsTabId;
use crate::page::{build_chrome_nav_props, OverlayRequest, PageEvent, PageRoute};
use crate::services::session::DocumentSession;
use flowie_ui::components::outline::header::{
    fade_above_line, mounted_find, outline_compact_references_button, outline_page_header, outline_references_slot, outline_title_wrapper,
    outline_top_fade, title_collapse_ratio, title_fade_start, top_fade_opacity, BreadcrumbBar, BreadcrumbIntent, BreadcrumbSlot,
    HeaderTrack, OutlineHeaderIntent, OutlineTitleKind, OutlineTitleProps, OutlineTopBar, TITLE_COLLAPSE,
};
use flowie_ui::components::page_chrome::{
    chrome_nav_cluster_width, content_bar_padding, render_chrome_nav_cluster, traffic_reserve, ChromeNavIntent,
};
use flowie_ui::config::sidebar_drawer_width;
use flowie_ui::i18n::t;
use flowie_ui::ui::theme::ActiveTheme;

use super::popover::PopoverKind;
use super::{NodePage, Target, HEAD};

impl NodePage {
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
            None,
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
        history: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_crumbs_sized(
            &self.session,
            levels,
            key,
            0,
            color,
            cx.theme().font_size.body,
            width,
            popovers,
            home_icon,
            history,
            window,
            cx,
        )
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
        history: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if levels.is_empty() || width <= 0. {
            return div().into_any_element();
        }
        let home_icon = home_icon && levels[0] == ROOT;
        let primary = matches!(key, "outline-path" | "title-path-part");
        let use_root_title = session_entity.entity_id() == self.session.entity_id();
        let labels: Vec<SharedString> = {
            let session = session_entity.read(cx);
            levels
                .iter()
                .map(|&id| {
                    if id == ROOT && use_root_title {
                        self.root_title.as_deref().map(str::to_string).unwrap_or_else(|| session.crumb_label(id)).into()
                    } else {
                        session.crumb_label(id).into()
                    }
                })
                .collect()
        };
        let theme = cx.theme();
        let levels_owned = levels.to_vec();
        BreadcrumbBar {
            labels: &labels,
            key,
            scope,
            color,
            text_size,
            width,
            primary,
            home_icon,
            interactive: !self.compact_capture,
            overflow_open: None,
        }
        .paint_with_decorator(
            history,
            window,
            &theme,
            cx.listener(move |this, intent: &BreadcrumbIntent, window, cx| {
                if let BreadcrumbIntent::Select(i) = *intent {
                    if let Some(&target) = levels_owned.get(i) {
                        this.zoom_to_crumb(target, window, cx);
                    }
                }
            }),
            |crumb, slot| {
                if !popovers {
                    return crumb;
                }
                match slot {
                    BreadcrumbSlot::Level { index, truncated: true } => {
                        self.popover_anchor(crumb, PopoverKind::Path(vec![levels[index]]), false, cx)
                    }
                    BreadcrumbSlot::Earlier(range) => self.popover_anchor(crumb, PopoverKind::Path(levels[range].to_vec()), true, cx),
                    BreadcrumbSlot::Level { truncated: false, .. } => crumb,
                }
            },
        )
    }

    /// Auxiliary readers (e.g. What's New) retain the unified chrome bar without sidebar controls.
    pub fn render_outline_top_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.render_outline_top_bar_with_history(None, window, cx)
    }

    pub(crate) fn render_outline_top_bar_with_history(
        &mut self,
        history: Option<(bool, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let collapse = self.title_collapse(cx);
        self.title_collapsed = collapse;
        let ephemeral = self.ephemeral;
        let has_host_sidebar = !ephemeral || self.shares_host_sidebar;
        let win_w = f32::from(window.viewport_size().width);
        let in_drawer_mode = sidebar_drawer_width(theme.ui_scale, win_w).is_some();

        let title_refs = if collapse >= 0.5 { self.title_references(cx) } else { None };
        let (starred, saved, sync_enabled, sync_status, sidebar_open, star_tip, calendar_tip, mut nav_props) = {
            let s = self.session.read(cx);
            let cfg = self.config.read(cx).config();
            let starred = !ephemeral && self.model.zoom != ROOT && s.ws.tree.is_starred(self.model.zoom);
            let saved = !ephemeral && !self.model.query.trim().is_empty() && s.saved_searches.iter().any(|q| q == self.model.query.trim());
            let sync_enabled = !ephemeral && cfg.sync.enabled;
            let sync_status = sync_enabled.then(|| s.sync_status(&cfg.sync));
            let sidebar_open = has_host_sidebar && cfg.sidebar_open;
            let tip = |key: &'static str, label: &'static str| -> SharedString {
                crate::actions::keymap::shortcut_text(key, cfg)
                    .map_or_else(|| label.to_string(), |keys| format!("{label}    {keys}"))
                    .into()
            };
            let star_tip = tip("star", t!("shortcut.star"));
            let calendar_tip = tip("calendar", t!("shortcut.calendar"));
            let (can_back, can_forward) = history.unwrap_or((false, false));
            let nav_props = build_chrome_nav_props(cfg, has_host_sidebar, sidebar_open, can_back, can_forward, theme.ui_scale);
            (starred, saved, sync_enabled, sync_status, sidebar_open, star_tip, calendar_tip, nav_props)
        };

        let desktop_sidebar_visible = sidebar_open && !in_drawer_mode;
        let sidebar_badge_dot = self.show_sidebar_update_dot(desktop_sidebar_visible, cx);
        nav_props.sidebar_badge_dot = sidebar_badge_dot;
        let vis_w = self.sidebar_visual_width.unwrap_or(0.0);
        let traffic_pad = traffic_reserve(window, theme.ui_scale);
        let show_leading_nav = !self.compact_capture && !desktop_sidebar_visible && (has_host_sidebar || history.is_some());
        let column = self.sidebar_visual_width.map_or_else(|| self.pane_width(window, cx), |w| (win_w - w).max(160.));
        let (base_left_pad, right_pad) = content_bar_padding(column, desktop_sidebar_visible, window, &theme);
        let gutter = theme.content_gutter_for(column);
        let left_pad = if self.sidebar_visual_width.is_some() { (traffic_pad - vis_w).max(gutter) } else { base_left_pad };
        let leading_nav_opacity =
            if self.sidebar_visual_width.is_some() { (1.0 - vis_w / traffic_pad.max(1.0)).clamp(0.0, 1.0) } else { 1.0 };
        let leading_nav_width =
            if show_leading_nav { chrome_nav_cluster_width(nav_props.show_sidebar_toggle, nav_props.tool_w, nav_props.gap) } else { 0.0 };

        let opacity = self.search_openness(window, cx);
        let field = mounted_find(self.search_open, opacity);
        let show_star = !ephemeral;
        let star_enabled = !ephemeral && self.model.zoom != ROOT;
        let show_calendar = !ephemeral;
        let actions = usize::from(show_star) + usize::from(sync_enabled) + usize::from(show_calendar);
        let track = HeaderTrack::for_content_bar(
            column,
            theme.ui_scale,
            left_pad,
            right_pad,
            leading_nav_width,
            actions,
            self.reading_mode,
            title_refs.map_or(0, |(_, count)| count.to_string().len()),
            field.is_some(),
            false,
        );

        #[cfg(test)]
        {
            self.footer_shown.bar = (title_refs.map(|(_, n)| n), track.references > track.tool);
        }

        let leading_nav = show_leading_nav.then(|| {
            let cluster = render_chrome_nav_cluster(
                nav_props,
                cx.listener(|this, intent: &ChromeNavIntent, _, cx| match intent {
                    ChromeNavIntent::ToggleSidebar => {
                        this.config.update(cx, |store, cx| store.toggle_sidebar(cx));
                    }
                    ChromeNavIntent::GoBack => cx.emit(PageEvent::GoBack),
                    ChromeNavIntent::GoForward => cx.emit(PageEvent::GoForward),
                }),
            );
            if leading_nav_opacity < 1.0 {
                div().opacity(leading_nav_opacity).child(cluster).into_any_element()
            } else {
                cluster
            }
        });

        let references = title_refs.map(|(id, count)| {
            if track.references > track.tool {
                let badge = self.reference_badge(id, count, None, cx);
                outline_references_slot(track.references, &theme, Some(badge))
            } else {
                let button = outline_compact_references_button(track.references, &theme);
                self.popover_anchor(button, PopoverKind::References(id), true, cx).into_any_element()
            }
        });

        let path = self.render_header_path(collapse, track.path, None, window, cx);
        let find_control = field.is_some().then(|| self.render_search(field, track.field, window, cx));
        let sync_button = sync_status.map(|status| (status.icon, status.tone == crate::services::sync::SyncTone::Problem));

        OutlineTopBar {
            track,
            max_width: None,
            left_pad,
            right_pad,
            show_sidebar_toggle: false,
            sidebar_open,
            sidebar_badge_dot,
            reading_mode: self.reading_mode,
            reading_mode_label: t!("outline.reading_mode_badge"),
            show_star,
            star_enabled,
            starred,
            star_tip,
            sync_button,
            show_calendar,
            calendar_tip,
            calendar_bounds: Some(self.calendar_button_bounds.clone()),
            show_save_slot: false,
            show_save_button: false,
            saved,
        }
        .paint_with_nav(
            leading_nav,
            path,
            references,
            find_control,
            cx,
            cx.listener(|this, intent: &OutlineHeaderIntent, _, cx| match intent {
                OutlineHeaderIntent::ToggleSidebar => {
                    this.config.update(cx, |store, cx| store.toggle_sidebar(cx));
                }
                OutlineHeaderIntent::ExitReadingMode => {
                    this.set_reading_mode(false, cx);
                }
                OutlineHeaderIntent::ToggleStar => {
                    let z = this.model.zoom;
                    if z == ROOT {
                        return;
                    }
                    let shortcut = crate::actions::keymap::shortcut_text("jump", this.config.read(cx).config()).unwrap_or_default();
                    this.session.update(cx, |s, cx| {
                        let next = !s.ws.tree.is_starred(z);
                        s.set_starred(z, next, &shortcut, cx);
                    });
                }
                OutlineHeaderIntent::OpenSyncSettings => {
                    cx.emit(PageEvent::Navigate(PageRoute::Settings(SettingsTabId::Sync)));
                }
                OutlineHeaderIntent::OpenCalendar => {
                    cx.emit(PageEvent::OpenOverlay(OverlayRequest::Calendar));
                }
                OutlineHeaderIntent::ToggleSaveSearch => {
                    this.save_search(cx);
                }
            }),
        )
    }

    pub(super) fn render_page_header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.compact_capture {
            return outline_page_header(&cx.theme(), 0., true, None, None, None);
        }
        let theme = cx.theme();
        let inset = crate::page::title_inset(self.content_width(window, cx), &theme.content);
        let title = if self.show_first_capture && self.model.zoom == ROOT && self.model.query.is_empty() && !self.reading_mode {
            Some(
                div()
                    .pl(px(inset))
                    .child(
                        div()
                            .id("first-capture")
                            .role(gpui::Role::Button)
                            .cursor_pointer()
                            .rounded_md()
                            .px_3()
                            .py_2()
                            .bg(theme.colors.hover)
                            .text_color(theme.colors.accent)
                            .child(t!("outline.first_capture"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_first_capture = false;
                                cx.emit(PageEvent::Dispatch(crate::command_schema::BindingTarget::simple("app.quick_capture")));
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            )
        } else {
            self.render_title(window, cx)
        };
        let auxiliary_title = title.is_none().then(|| self.root_title.clone()).flatten();
        let empty_hint =
            (self.model.rows.is_empty() && !self.model.query.is_empty()).then(|| t!("outline.no_match", query = self.model.query).into());
        outline_page_header(&theme, inset, false, title, auxiliary_title, empty_hint)
    }

    pub(super) fn title_collapse(&self, cx: &App) -> f32 {
        if self.model.zoom == ROOT {
            return 0.;
        }
        title_collapse_ratio(self.scroll_px(cx), self.title_fade_start(cx))
    }

    fn title_fade_start(&self, cx: &App) -> f32 {
        let header_h = self.heights.item_span(0).map_or(0., |(_, height)| height);
        title_fade_start(header_h, cx.theme().content.title.line_height)
    }

    fn fade_height(&self, strip: gpui::Bounds<gpui::Pixels>, window: &Window, cx: &App) -> Option<f32> {
        let edit = self.edit.as_ref()?;
        let layout = edit.layout.as_ref()?;
        // Offscreen editors keep their last layout for keyboard input.
        if !edit.sel.is_empty()
            || !layout.bounds().intersects(&strip)
            || !self.focus.is_focused(window)
            || !self.row_on_screen(edit.target.node())
        {
            return None;
        }
        let (point, height) = layout.position_for_raw(edit.caret(), &self.edit_map(cx))?;
        Some(fade_above_line(f32::from(point.y - strip.top()), f32::from(height)))
    }

    pub(super) fn render_top_fade(&self, cx: &Context<Self>) -> AnyElement {
        if self.compact_capture {
            return div().into_any_element();
        }
        let bg = cx.theme().colors.bg;
        let shown = top_fade_opacity(self.scroll_px(cx));
        let page = cx.entity();
        // The list paints first. Use this frame's caret, including a line
        // just brought back by typing, without moving the viewport or IME.
        outline_top_fade(bg, shown, move |strip, window, cx| page.read(cx).fade_height(strip, window, cx))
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
        if self.model.zoom == ROOT || !self.title_half_faded(s, cx) {
            self.title_settle = None;
            return;
        }
        self.title_settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(180)).await;
            this.update(cx, |this, cx| this.settle_title(cx)).ok();
        }));
    }

    /// Whether scroll offset `s` leaves the title between opaque and gone.
    fn title_half_faded(&self, s: f32, cx: &App) -> bool {
        let start = self.title_fade_start(cx);
        s > start && s < start + TITLE_COLLAPSE
    }

    pub(super) fn settle_title(&mut self, cx: &mut Context<Self>) {
        self.title_settle = None;
        let s = self.scroll_px(cx);
        if self.model.zoom == ROOT || !self.title_half_faded(s, cx) {
            return;
        }
        // Defer snapping while trackpad inertia tail, wheel animation, or drag auto-scroll
        // is still active so 0..44px title settling never fights live user scrolling.
        if self.wheel.running() || self.is_scroll_active() || cx.has_active_drag() {
            self.title_settle = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(180)).await;
                this.update(cx, |this, cx| this.settle_title(cx)).ok();
            }));
            return;
        }
        let start = self.title_fade_start(cx);
        let target = if s < start + TITLE_COLLAPSE / 2. { start } else { start + TITLE_COLLAPSE };
        if self.config.read(cx).config().smooth_scroll && !flowie_ui::platform::prefers_reduced_motion(cx) {
            self.wheel.push_with(px(target - s), flowie_ui::ui::anim::SCROLL_MOTION.jump);
        } else if !self.heights.scroll_to_px(&self.list, target) {
            self.list.set_offset_from_scrollbar(gpui::point(gpui::Pixels::ZERO, px(-target)));
        }
        cx.notify();
    }

    pub(super) fn render_header_path(
        &self,
        collapse: f32,
        width: f32,
        history: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let mut levels = vec![ROOT];
        levels.extend(self.session.read(cx).ws.tree.ancestors(self.model.zoom));
        if self.model.zoom != ROOT {
            levels.push(self.model.zoom);
        }
        // Only one hit list, including midway through the heading fade. An
        // invisible second path must never intercept a click on the first.
        let compact = collapse >= 0.5;
        if compact && self.model.zoom != ROOT {
            levels.extend(self.top_row_path(cx));
        }
        let key = if compact { "title-path-part" } else { "outline-path" };
        self.render_crumbs(&levels, key, theme.colors.muted, width, true, false, history, window, cx)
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
        let title_kind = match kind {
            BlockKind::Code => OutlineTitleKind::Code,
            BlockKind::Quote => OutlineTitleKind::Quote,
            _ => OutlineTitleKind::Standard,
        };
        let note_line_h = spacing.scale_line_h(theme.content.note.line_height);
        let inset = crate::page::title_inset(self.content_width(window, cx), &theme.content);
        let text = self.render_text(id, false, window, cx);
        let template_badge = self.render_template_badge(id, cx);
        let references = self.title_references(cx).map(|(src, count)| self.reference_badge(src, count, None, cx));
        let note = has_note.then(|| self.render_text(id, true, window, cx));
        Some(outline_title_wrapper(
            &theme,
            OutlineTitleProps { kind: title_kind, inset, collapse: self.title_collapsed, note_line_h },
            text,
            template_badge,
            references,
            note,
        ))
    }
}

#[cfg(test)]
mod tests {
    use flowie_ui::components::outline::header::{mounted_find, HeaderTrack};

    #[cfg(not(target_family = "wasm"))]
    #[gpui::test]
    fn find_accepts_typing_before_the_first_visible_frame(cx: &mut gpui::TestAppContext) {
        use crate::config::AppConfig;
        use crate::services::config_store::ConfigStore;
        use flowie_core::{Tree, ROOT};
        use flowie_doc::Workspace;
        use gpui::{prelude::*, Context, Entity, Render, Window};

        use super::{DocumentSession, NodePage, Target};

        // Pin the fade to its exact starting value, without depending on a
        // particular clock resolution, scheduler or delay between keystrokes.
        struct FirstFrame(Entity<NodePage>);
        impl Render for FirstFrame {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                self.0.update(cx, |page, cx| {
                    page.search_openness(window, cx);
                    let field = mounted_find(page.search_open, 0.);
                    let track = HeaderTrack::new(320., 1., 2, false, 0, field.is_some(), true);
                    page.render_search(field, track.field, window, cx)
                })
            }
        }

        assert_eq!(mounted_find(false, 0.), None);
        assert_eq!(mounted_find(false, 0.5), Some(0.5));
        let mut tree = Tree::new();
        tree.create_at(ROOT, 0, "first");
        let second = tree.create_at(ROOT, 1, "second");
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let page = cx.new(|cx| NodePage::new(session, config, ROOT, Default::default(), cx));
        let (_, cx) = cx.add_window_view(|_, _| FirstFrame(page.clone()));
        page.update_in(cx, |p, window, cx| {
            p.start_edit(Target::Text(second), 6, window, cx);
            p.move_caret(3, true, cx);
            p.find(window, cx);
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_keystrokes("s e c o n d");
        page.read_with(cx, |p, cx| {
            assert_eq!(p.search_field.read(cx).text(), "second");
            assert_eq!(p.model.query, "second");
            assert_eq!(p.model.rows.len(), 1);
            assert_eq!(p.model.rows[0].id, second);
            let edit = p.edit.as_ref().unwrap();
            assert!(edit.reversed && edit.sel == (3..6));
            assert_eq!(p.edit_text(cx), "second");
        });
    }
}
