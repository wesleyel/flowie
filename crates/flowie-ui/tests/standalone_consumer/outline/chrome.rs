use std::ops::Range;

use gpui::{div, point, prelude::*, px, Context, Entity, Render, ScrollHandle, SharedString, TestAppContext, Window};

use flowie_ui::components::outline::backlinks::{
    outline_backlink_footer_header, outline_backlink_group, outline_backlink_row, render_backlink_snippet, BacklinkRowIntent,
    BacklinkRowProps, BacklinkSnippet, ReferenceGrid,
};
use flowie_ui::components::outline::footer::{
    footer_min_height, outline_reference_chip, outline_row_marks_strip, outline_row_template_badge, outline_title_template_badge,
    FooterSectionKind, FooterSectionView, OutlineFooter, OutlineFooterIntent, ReferenceChipProps, RowTemplateBadgeProps,
    TemplateBadgeIntent, TitleTemplateBadgeProps,
};
use flowie_ui::components::outline::header::{
    mounted_find, outline_compact_references_button, outline_empty_search_hint, outline_title_wrapper, outline_top_fade, top_fade_opacity,
    BreadcrumbBar, BreadcrumbIntent, HeaderTrack, HistoryTip, OutlineFindBar, OutlineFindIntent, OutlineHeaderIntent, OutlineTitleKind,
    OutlineTitleProps, OutlineTopBar,
};
use flowie_ui::components::outline::{
    outline_drop_indicator, outline_ghost_row, outline_query_pagination, outline_query_source_margin, title_inset, DragPreview, MarkLayout,
    QueryPaginationIntent, QueryPaginationProps, QuerySourceProps, QuerySourceTip, OUTLINE_MARKER_GAP, PAD_X,
};
use flowie_ui::components::page_chrome::{
    chrome_nav_cluster_width, render_chrome_nav_cluster, ChromeNavIntent, ChromeNavProps, TRAFFIC_RESERVE_MAC,
};
use flowie_ui::components::TextField;
use flowie_ui::config::LineSpacing;
use flowie_ui::ui::styled::v_flex;
use flowie_ui::ui::theme::ActiveTheme;

use crate::{click, click_all, click_and_draw, draw, init_default_theme, mount_view, win};

struct StandaloneOutlineHeaderConsumer {
    labels: Vec<SharedString>,
    overflow_open: Option<Range<usize>>,
    sidebar_open: bool,
    reading_mode: bool,
    starred: bool,
    saved: bool,
    find_open: bool,
    find_field: Entity<TextField>,
    scroll_px: f32,
    collapse: f32,
    ref_open: bool,
    fade_callback_hits: std::rc::Rc<std::cell::Cell<usize>>,
    header_intents: Vec<OutlineHeaderIntent>,
    nav_intents: Vec<ChromeNavIntent>,
    breadcrumb_intents: Vec<BreadcrumbIntent>,
    template_intents: Vec<TemplateBadgeIntent>,
    title_scroll: ScrollHandle,
}

impl StandaloneOutlineHeaderConsumer {
    fn new(cx: &mut Context<Self>) -> Self {
        let host = cx.weak_entity();
        let find_field = cx.new(|cx| {
            TextField::new(cx).with_placeholder("Find in page").with_embedded(true).on_change(move |_, _, cx| {
                let _ = host.update(cx, |_, cx| cx.notify());
            })
        });
        Self {
            labels: vec![
                "Home".into(),
                "Very Long Engineering Architecture Roadmap Quarter One".into(),
                "Deep Nested Subproject Milestone Planning Document".into(),
                "Current Focused Sprint Retrospective Document".into(),
            ],
            overflow_open: None,
            sidebar_open: false,
            reading_mode: true,
            starred: false,
            saved: false,
            find_open: false,
            find_field,
            scroll_px: 18.,
            collapse: 0.25,
            ref_open: false,
            fade_callback_hits: std::rc::Rc::new(std::cell::Cell::new(0)),
            header_intents: Vec::new(),
            nav_intents: Vec::new(),
            breadcrumb_intents: Vec::new(),
            template_intents: Vec::new(),
            title_scroll: ScrollHandle::new(),
        }
    }
}

impl Render for StandaloneOutlineHeaderConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let column = f32::from(window.viewport_size().width);
        let field_opacity = mounted_find(self.find_open, if self.find_open { 1. } else { 0. });
        let nav_tool_w = (28. * theme.ui_scale).round();
        let nav_gap = (2. * theme.ui_scale).round();
        let left_pad = if self.sidebar_open { 20. } else { TRAFFIC_RESERVE_MAC };
        let right_pad = 16.;
        let leading_w = if self.sidebar_open { 0. } else { chrome_nav_cluster_width(true, nav_tool_w, nav_gap) };
        let track = HeaderTrack::for_content_bar(
            column,
            theme.ui_scale,
            left_pad,
            right_pad,
            leading_w,
            2,
            self.reading_mode,
            2,
            field_opacity.is_some(),
            true,
        );
        let leading_nav = (!self.sidebar_open).then(|| {
            render_chrome_nav_cluster(
                ChromeNavProps {
                    show_sidebar_toggle: true,
                    sidebar_open: self.sidebar_open,
                    sidebar_badge_dot: !self.sidebar_open,
                    sidebar_label: "Sidebar".into(),
                    sidebar_tip: "Sidebar    Cmd+\\".into(),
                    can_back: true,
                    can_forward: true,
                    back_label: "Back".into(),
                    back_tip: "Back    Cmd+[".into(),
                    forward_label: "Forward".into(),
                    forward_tip: "Forward    Cmd+]".into(),
                    tool_w: nav_tool_w,
                    gap: nav_gap,
                },
                cx.listener(|this, intent: &ChromeNavIntent, _, cx| {
                    this.nav_intents.push(*intent);
                    if *intent == ChromeNavIntent::ToggleSidebar {
                        this.sidebar_open = !this.sidebar_open;
                    }
                    cx.notify();
                }),
            )
        });
        let path = BreadcrumbBar {
            labels: &self.labels,
            key: "outline-path",
            scope: 0,
            color: theme.colors.muted,
            text_size: theme.font_size.body,
            width: track.path,
            primary: true,
            home_icon: false,
            interactive: true,
            overflow_open: self.overflow_open.clone(),
        }
        .paint(
            None,
            window,
            cx,
            cx.listener(|this, intent: &BreadcrumbIntent, _, cx| {
                this.breadcrumb_intents.push(intent.clone());
                match intent {
                    BreadcrumbIntent::ToggleOverflow(range) => {
                        this.overflow_open = if this.overflow_open.as_ref() == Some(range) { None } else { Some(range.clone()) };
                    }
                    BreadcrumbIntent::Select(_) | BreadcrumbIntent::CloseOverflow => {
                        this.overflow_open = None;
                    }
                }
                cx.notify();
            }),
        );
        let find_focus = self.find_field.read(cx).focus_handle().clone();
        let find_active = find_focus.is_focused(window);
        let find_control = field_opacity.map(|_| {
            OutlineFindBar { opacity: field_opacity, width: track.field, active: find_active }.paint(
                Some((self.find_field.clone().into_any_element(), find_focus)),
                cx,
                cx.listener(|this, intent: &OutlineFindIntent, window, cx| {
                    if *intent == OutlineFindIntent::Open {
                        this.find_open = true;
                        this.find_field.update(cx, |f, cx| f.focus(window, cx));
                    }
                    cx.notify();
                }),
            )
        });
        let compact_ref = outline_compact_references_button(track.tool, &theme).into_any_element();
        let query_non_empty = !self.find_field.read(cx).text().trim().is_empty();
        let top_bar = OutlineTopBar {
            track,
            max_width: None,
            left_pad,
            right_pad,
            show_sidebar_toggle: false,
            sidebar_open: self.sidebar_open,
            sidebar_badge_dot: !self.sidebar_open,
            reading_mode: self.reading_mode,
            reading_mode_label: "Reading",
            show_star: true,
            star_enabled: true,
            starred: self.starred,
            star_tip: "Star    Cmd+Shift+S".into(),
            sync_button: None,
            show_calendar: true,
            calendar_tip: "Calendar    Cmd+Shift+D".into(),
            calendar_bounds: None,
            show_save_slot: field_opacity.is_some(),
            show_save_button: query_non_empty,
            saved: self.saved,
        }
        .paint_with_nav(
            leading_nav,
            path,
            Some(compact_ref),
            find_control,
            cx,
            cx.listener(|this, intent: &OutlineHeaderIntent, _, cx| {
                this.header_intents.push(*intent);
                match intent {
                    OutlineHeaderIntent::ToggleSidebar => this.sidebar_open = !this.sidebar_open,
                    OutlineHeaderIntent::ExitReadingMode => this.reading_mode = false,
                    OutlineHeaderIntent::ToggleStar => this.starred = !this.starred,
                    OutlineHeaderIntent::ToggleSaveSearch => this.saved = !this.saved,
                    OutlineHeaderIntent::OpenSyncSettings | OutlineHeaderIntent::OpenCalendar => {}
                }
                cx.notify();
            }),
        );

        let inset = title_inset(column, &theme.content);
        let template_badge = outline_title_template_badge(
            &theme,
            TitleTemplateBadgeProps { id: ("title-tpl", 1usize).into(), label: "Template · /plan".into() },
            cx.listener(|this, intent: &TemplateBadgeIntent, _, cx| {
                this.template_intents.push(*intent);
                cx.notify();
            }),
        );
        let ref_chip = outline_reference_chip(
            &theme,
            ReferenceChipProps { id: ("title-refs", 1usize).into(), count: 4, open: self.ref_open, layout: None },
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.ref_open = !this.ref_open;
            cx.notify();
        }))
        .into_any_element();
        let title_el = outline_title_wrapper(
            &theme,
            OutlineTitleProps {
                kind: OutlineTitleKind::Standard,
                inset,
                collapse: self.collapse,
                note_line_h: theme.content.note.line_height,
            },
            div().child("Sprint Retrospective").into_any_element(),
            Some(template_badge),
            Some(ref_chip),
            Some(div().child("Quarterly goals and open questions").into_any_element()),
        );
        let empty_hint = outline_empty_search_hint(&theme, inset, "No matches for \"missing\"");
        let hits = std::rc::Rc::clone(&self.fade_callback_hits);
        let fade = outline_top_fade(theme.colors.bg, top_fade_opacity(self.scroll_px), move |_, _, _| {
            hits.set(hits.get() + 1);
            Some(12.)
        });
        let tip_preview = cx.new(|_| HistoryTip("Back    Cmd+[".into()));

        v_flex().size_full().bg(theme.colors.bg).child(top_bar).child(
            div()
                .relative()
                .flex_1()
                .w_full()
                .child(
                    v_flex()
                        .id("header-consumer-body")
                        .overflow_y_scroll()
                        .track_scroll(&self.title_scroll)
                        .child(title_el)
                        .child(empty_hint)
                        .child(tip_preview),
                )
                .child(fade),
        )
    }
}

#[gpui::test]
fn outline_header_consumer_handles_breadcrumbs_overflow_history_find_and_title(cx: &mut TestAppContext) {
    init_default_theme(cx);

    let (view, cx) = mount_view(cx, win(960., 520.), |_, cx| StandaloneOutlineHeaderConsumer::new(cx));

    // Unified 38px chrome bar at width=960, scale=1:
    // Initially sidebar_open=false -> left_pad=76, leading_nav=[76..164], right_pad=16.
    // Right-edge tools: star [884..912] (mid 898), calendar [916..944] (mid 930) — NO search button!
    let bar_y = px(19.);
    click_all(
        cx,
        &[
            point(px(120.), bar_y), // page-back in collapsed leading_nav
            point(px(150.), bar_y), // page-forward in collapsed leading_nav
            point(px(898.), bar_y), // star
            point(px(930.), bar_y), // calendar (rightmost slot — no search button!)
            point(px(90.), bar_y),  // sidebar-toggle -> flips sidebar_open=true (drops leading_nav, left_pad=20)
        ],
    );
    draw(cx);

    // 2. With sidebar_open=true, left_pad=20: "Home" text crumb (~45px at 20..65) + chevron (12px at 65..77)
    // + collapsed ellipsis `…` (24px at 77..101). Click `…` to open overflow dropdown, then pick row 0.
    click_and_draw(cx, point(px(89.), bar_y));
    view.read_with(cx, |v, _| assert_eq!(v.overflow_open, Some(1..2)));

    click(cx, point(px(110.), px(52.)));
    view.read_with(cx, |v, _| assert_eq!(v.overflow_open, None));

    // 3. Open find via keyboard/command (Cmd+F), type a query, and click Save search at the right edge [916..944].
    view.update_in(cx, |v, window, cx| {
        v.find_open = true;
        v.find_field.update(cx, |f, cx| f.focus(window, cx));
        cx.notify();
    });
    draw(cx);
    cx.simulate_keystrokes("p l a n");
    cx.run_until_parked();
    draw(cx);
    click(cx, point(px(930.), bar_y));

    view.read_with(cx, |v, cx| {
        assert!(v.sidebar_open);
        assert!(v.starred);
        assert!(v.saved);
        assert!(v.find_open);
        assert_eq!(v.find_field.read(cx).text(), "plan");
        assert!(v.fade_callback_hits.get() > 0, "top fade canvas must paint when scrolled");
        assert_eq!(v.nav_intents, vec![ChromeNavIntent::GoBack, ChromeNavIntent::GoForward, ChromeNavIntent::ToggleSidebar]);
        assert_eq!(v.breadcrumb_intents, vec![BreadcrumbIntent::ToggleOverflow(1..2), BreadcrumbIntent::Select(1)]);
        assert_eq!(
            v.header_intents,
            vec![OutlineHeaderIntent::ToggleStar, OutlineHeaderIntent::OpenCalendar, OutlineHeaderIntent::ToggleSaveSearch]
        );
    });
}

struct StandaloneOutlineFooterRowsConsumer {
    scroll: ScrollHandle,
    backlink_expanded: bool,
    backlink_text_expanded: bool,
    query_page: usize,
    ref_open: bool,
    template_intents: Vec<TemplateBadgeIntent>,
    backlink_intents: Vec<BacklinkRowIntent>,
    footer_intents: Vec<OutlineFooterIntent>,
    pagination_intents: Vec<QueryPaginationIntent>,
    compact_capture: bool,
}

impl StandaloneOutlineFooterRowsConsumer {
    fn new(compact_capture: bool) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            backlink_expanded: false,
            backlink_text_expanded: false,
            query_page: 0,
            ref_open: false,
            template_intents: Vec::new(),
            backlink_intents: Vec::new(),
            footer_intents: Vec::new(),
            pagination_intents: Vec::new(),
            compact_capture,
        }
    }
}

impl Render for StandaloneOutlineFooterRowsConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let col_w = f32::from(window.viewport_size().width);
        let inset = title_inset(col_w, &theme.content);
        if self.compact_capture {
            return OutlineFooter { sections: Vec::new(), inset: 0., min_height: 16., compact_capture: true }.paint(
                &theme,
                cx.listener(|this, intent: &OutlineFooterIntent, _, cx| {
                    this.footer_intents.push(*intent);
                    cx.notify();
                }),
            );
        }

        // Band 0: Row margin marks (template badge + reference chip).
        let mark_layout = MarkLayout::measure(true, 12, 480., &theme, theme.content.body.line_height, false);
        let tpl = outline_row_template_badge(
            &theme,
            RowTemplateBadgeProps {
                id: ("consumer-row-tpl", 1usize).into(),
                title: "Template".into(),
                abbr: Some("daily".into()),
                width: mark_layout.template,
                line_h: mark_layout.line,
            },
            cx.listener(|this, intent: &TemplateBadgeIntent, _, cx| {
                this.template_intents.push(*intent);
                cx.notify();
            }),
        );
        let chip = outline_reference_chip(
            &theme,
            ReferenceChipProps { id: ("consumer-ref-chip", 1usize).into(), count: 12, open: self.ref_open, layout: Some(mark_layout) },
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.ref_open = !this.ref_open;
            cx.notify();
        }))
        .into_any_element();
        let marks_band =
            div().w_full().h(px(32.)).flex().items_center().child(outline_row_marks_strip(&theme, mark_layout, Some(tpl), Some(chip)));

        // Band 1: Inline query pagination bar + query source margin + DragPreview + ghost row + drop indicator.
        let pagination = outline_query_pagination(
            &theme,
            QueryPaginationProps {
                id_salt: 7,
                page: self.query_page,
                page_count: 3,
                range_label: format!("{}-{} of 55", self.query_page * 20 + 1, (self.query_page * 20 + 20).min(55)).into(),
                prev_label: "Prev",
                next_label: "Next",
                show_all_label: "Show all",
                width: 480.,
                line_h: 20.,
                row_pad: 2.,
            },
            cx.listener(|this, intent: &QueryPaginationIntent, _, cx| {
                this.pagination_intents.push(*intent);
                match intent {
                    QueryPaginationIntent::Prev => this.query_page = this.query_page.saturating_sub(1),
                    QueryPaginationIntent::Next => this.query_page = (this.query_page + 1).min(2),
                    QueryPaginationIntent::ShowAll => {}
                }
                cx.notify();
            }),
        );
        let source_margin = outline_query_source_margin(
            theme,
            QuerySourceProps { owner_id: 99, label: "Engineering › Roadmap".into(), continued: false, line_h: 20. },
        );
        let drag_preview = cx.new(|_| DragPreview { label: "Dragged task".into(), count: 3, theme });
        let source_tip = cx.new(|_| QuerySourceTip { label: "Engineering › Roadmap".into(), width: 200. });
        let ghost = outline_ghost_row(&theme, PAD_X, 22., 3., 28., 0.5, "Leaving bullet".into());
        let drop_row = div().relative().w_full().h(px(24.)).child(outline_drop_indicator(&theme, PAD_X, true));

        // Band 2: OutlineFooter with Links & Mirrors sections, backlink row (expandable + overflowing), and popover snippet row.
        let child_rows = if self.backlink_expanded {
            vec![outline_backlink_row(
                theme,
                BacklinkRowProps {
                    id_salt: 102,
                    depth: 1,
                    content_width: col_w,
                    in_popover: false,
                    can_expand: false,
                    is_expanded: false,
                    folded_kids: false,
                    is_mirror: false,
                    completed: false,
                    overflows: false,
                    is_text_expanded: false,
                    spacing: LineSpacing::Normal,
                    expand_label: "Expand",
                    collapse_label: "Collapse",
                    show_more_label: "Show more",
                    show_less_label: "Show less",
                },
                div().child("Nested backlink child").into_any_element(),
                Vec::new(),
                |_, _, _| {},
            )]
        } else {
            Vec::new()
        };
        let backlink_row = outline_backlink_row(
            theme,
            BacklinkRowProps {
                id_salt: 101,
                depth: 0,
                content_width: col_w,
                in_popover: false,
                can_expand: true,
                is_expanded: self.backlink_expanded,
                folded_kids: !self.backlink_expanded,
                is_mirror: false,
                completed: false,
                overflows: true,
                is_text_expanded: self.backlink_text_expanded,
                spacing: LineSpacing::Normal,
                expand_label: "Expand",
                collapse_label: "Collapse",
                show_more_label: "Show more",
                show_less_label: "Show less",
            },
            div().child("Linked note mentioning Sprint Retrospective").into_any_element(),
            child_rows,
            cx.listener(|this, intent: &BacklinkRowIntent, _, cx| {
                this.backlink_intents.push(*intent);
                match intent {
                    BacklinkRowIntent::ToggleExpand => this.backlink_expanded = !this.backlink_expanded,
                    BacklinkRowIntent::ToggleTextExpand => this.backlink_text_expanded = !this.backlink_text_expanded,
                    BacklinkRowIntent::ZoomTo | BacklinkRowIntent::Locate => {}
                }
                cx.notify();
            }),
        );
        let popover_snippet = render_backlink_snippet(
            BacklinkSnippet { text: "See Sprint Retrospective for details".into(), highlight: Some(4..24) },
            "Untitled",
            theme,
            window,
        );
        let popover_row = outline_backlink_row(
            theme,
            BacklinkRowProps {
                id_salt: 201,
                depth: 0,
                content_width: 320.,
                in_popover: true,
                can_expand: false,
                is_expanded: false,
                folded_kids: false,
                is_mirror: true,
                completed: false,
                overflows: false,
                is_text_expanded: false,
                spacing: LineSpacing::Normal,
                expand_label: "Expand",
                collapse_label: "Collapse",
                show_more_label: "Show more",
                show_less_label: "Show less",
            },
            popover_snippet,
            Vec::new(),
            |_, _, _| {},
        );
        let group = outline_backlink_group(
            outline_backlink_footer_header(inset, div().child("Projects › Q4").into_any_element()),
            vec![backlink_row],
        );
        let min_h = footer_min_height(f32::from(window.viewport_size().height), false, false);
        let footer = OutlineFooter {
            sections: vec![
                FooterSectionView {
                    kind: FooterSectionKind::Links,
                    title: "Linked from".into(),
                    total_count: 60,
                    show_more_label: Some("Show 10 more".into()),
                    groups: vec![group],
                },
                FooterSectionView {
                    kind: FooterSectionKind::Mirrors,
                    title: "Mirrored in".into(),
                    total_count: 55,
                    show_more_label: Some("Show 5 more".into()),
                    groups: vec![popover_row],
                },
            ],
            inset,
            min_height: min_h,
            compact_capture: false,
        }
        .paint(
            &theme,
            cx.listener(|this, intent: &OutlineFooterIntent, _, cx| {
                this.footer_intents.push(*intent);
                cx.notify();
            }),
        );

        v_flex()
            .id("footer-rows-consumer")
            .size_full()
            .bg(theme.colors.bg)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(marks_band)
            .child(pagination)
            .child(source_margin)
            .child(drag_preview)
            .child(source_tip)
            .child(ghost)
            .child(drop_row)
            .child(footer)
            .into_any_element()
    }
}

#[gpui::test]
fn outline_footer_backlinks_and_query_rows_consumer_emits_typed_intents(cx: &mut TestAppContext) {
    let theme = init_default_theme(cx);

    let (view, cx) = mount_view(cx, win(640., 760.), |_, _| StandaloneOutlineFooterRowsConsumer::new(false));

    // 1. Click row template badge and reference chip in Band 0.
    let (marks_b, pag_b, footer_b) = view.read_with(cx, |v, _| {
        (
            v.scroll.bounds_for_item(0).expect("marks band"),
            v.scroll.bounds_for_item(1).expect("pagination band"),
            v.scroll.bounds_for_item(7).expect("footer band"),
        )
    });
    let tpl_pt = point(marks_b.left() + px(40.), marks_b.center().y);
    let ref_pt = point(marks_b.left() + px(170.), marks_b.center().y);
    click_all(cx, &[tpl_pt, ref_pt]);

    // 2. Inline query pagination: Next -> page 1 -> Prev -> page 0 -> Show all.
    let pag_y = pag_b.center().y;
    // At width=480, scale=1: "Prev" (~32px), range (~64px), "Next" (~32px), "·", "Show all".
    click_and_draw(cx, point(pag_b.left() + px(112.), pag_y));
    view.read_with(cx, |v, _| assert_eq!(v.query_page, 1));

    click_and_draw(cx, point(pag_b.left() + px(16.), pag_y));
    view.read_with(cx, |v, _| assert_eq!(v.query_page, 0));

    click(cx, point(pag_b.left() + px(176.), pag_y));

    // 3. Backlink row interactions inside footer: chevron expand, bullet dot zoom, text locate, Show more text.
    // Inside footer: mt_3(12) + divider(1) + section header(pt_4(16)+line(20)+pb_1(4)=40)
    // + group(pt_2(8)+header(20)+gap(2)=30) = ~83px; row padding top 3px + half line_h(10) = ~96px.
    let grid = ReferenceGrid::at(640., &theme.content, 0);
    let backlink_y = footer_b.top() + px(96.);
    let chevron_pt = point(px(grid.outline.left(0) - PAD_X + 9.), backlink_y);
    let dot_pt = point(px(grid.outline.left(0) + grid.marker * 0.5), backlink_y);
    let text_x = px(grid.outline.left(0) + grid.marker + OUTLINE_MARKER_GAP + 40.);
    let text_pt = point(text_x, backlink_y);
    let show_more_text_pt = point(text_x, backlink_y + px(22.));
    click_all(cx, &[chevron_pt, dot_pt, text_pt, show_more_text_pt]);
    draw(cx);

    // 4. Footer "Show 10 more" button (below expanded backlink row + 1 nested child row) and trailing AppendAndEdit.
    click(cx, point(px(title_inset(640., &theme.content) + 30.), backlink_y + px(80.)));
    click(cx, point(px(120.), footer_b.bottom() - px(20.)));

    view.read_with(cx, |v, _| {
        assert_eq!(v.template_intents, vec![TemplateBadgeIntent::Open]);
        assert!(v.ref_open, "clicking reference chip must toggle open state");
        assert_eq!(v.pagination_intents, vec![QueryPaginationIntent::Next, QueryPaginationIntent::Prev, QueryPaginationIntent::ShowAll]);
        assert!(v.backlink_expanded, "clicking backlink chevron must expand children");
        assert!(v.backlink_text_expanded, "clicking Show more must expand backlink text");
        assert!(v.backlink_intents.contains(&BacklinkRowIntent::ToggleExpand));
        assert!(v.backlink_intents.contains(&BacklinkRowIntent::ZoomTo));
        assert!(v.backlink_intents.contains(&BacklinkRowIntent::Locate));
        assert!(v.backlink_intents.contains(&BacklinkRowIntent::ToggleTextExpand));
        assert_eq!(v.footer_intents, vec![OutlineFooterIntent::ShowMore(FooterSectionKind::Links), OutlineFooterIntent::AppendAndEdit]);
    });

    // 5. Compact capture footer emits AppendAndEdit on click.
    let (compact_view, compact_cx) = mount_view(cx, win(400., 60.), |_, _| StandaloneOutlineFooterRowsConsumer::new(true));
    click(compact_cx, point(px(40.), px(8.)));
    compact_view.read_with(compact_cx, |v, _| {
        assert_eq!(v.footer_intents, vec![OutlineFooterIntent::AppendAndEdit]);
    });
}
