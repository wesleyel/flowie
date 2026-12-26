use std::path::Path;
use std::sync::Arc;

use gpui::{
    div, point, prelude::*, px, size, Bounds, Context, FocusHandle, ImageSource, Modifiers, MouseMoveEvent, Render, ScrollHandle,
    TestAppContext, Window,
};

use flowie_ui::components::menu::reading::{
    MenuCursor, ReadingCell, ReadingItem, ReadingMenu, ReadingMenuDock, ReadingMenuIntent, StripCellTone,
};
use flowie_ui::components::page_chrome::{
    chrome_height, header_side_pad, in_content_column, render_auxiliary_header, render_auxiliary_title, render_sidebar_top_bar,
    AuxiliaryHeaderIntent, AuxiliaryHeaderProps, ChromeNavIntent, ChromeNavProps, HEADER_H, TRAFFIC_RESERVE_MAC,
};
use flowie_ui::components::quick_capture::{
    CaptureLayout, DestinationRow, QuickCaptureCopy, QuickCaptureIntent, QuickCaptureSheet, PANEL_H, PANEL_W,
};
use flowie_ui::components::sidebar::{DrawerIntent, SidebarDrawer};
use flowie_ui::components::VisualIcon;
use flowie_ui::image::{fit_image_frame, image_box, image_frame, is_image_path};
use flowie_ui::ui::styled::v_flex;
use flowie_ui::ui::theme::{ActiveTheme, Theme, ThemeOptions};

use crate::{click, click_and_draw, init_default_theme, init_theme, mount_view, win};

struct StandaloneImageConsumer {
    frame_size: (f32, f32),
    scroll: ScrollHandle,
    clicks: usize,
}

impl Render for StandaloneImageConsumer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let source = ImageSource::Custom(Arc::new(|_, _| None));
        let frame = image_frame("standalone-image-frame", source, self.frame_size, "Image unavailable", &theme).on_click(cx.listener(
            |this, _, _, cx| {
                this.clicks += 1;
                cx.notify();
            },
        ));
        v_flex().id("standalone-image-host").size_full().track_scroll(&self.scroll).child(frame)
    }
}

#[gpui::test]
fn image_display_helpers_and_frame_render_without_tree(cx: &mut TestAppContext) {
    assert!(is_image_path(Path::new("diagram.PNG")));
    assert!(!is_image_path(Path::new("notes.md")));
    assert_eq!(image_box(Some((1120, 560))), (560., 280.));
    let frame_size = fit_image_frame(Some((1120, 560)), Some(304.));
    assert_eq!(frame_size, (304., 154.));

    for dark in [false, true] {
        init_theme(cx, ThemeOptions { dark, ..Default::default() });

        let (view, vcx) =
            mount_view(cx, win(480., 320.), |_, _| StandaloneImageConsumer { frame_size, scroll: ScrollHandle::new(), clicks: 0 });

        let bounds = view.read_with(vcx, |v, _| v.scroll.bounds_for_item(0).expect("image frame laid out"));
        assert_eq!(bounds.size.width, px(304.));
        assert_eq!(bounds.size.height, px(154.));

        click(vcx, bounds.center());
        view.read_with(vcx, |v, _| assert_eq!(v.clicks, 1));
    }
}

struct StandalonePageChromeConsumer {
    max_width: Option<f32>,
    intents: Vec<AuxiliaryHeaderIntent>,
}

impl Render for StandalonePageChromeConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let pad = header_side_pad(self.max_width, window);
        let header = render_auxiliary_header(
            AuxiliaryHeaderProps {
                title: "Trash".into(),
                home_label: "Home".into(),
                can_back: true,
                can_forward: true,
                back_label: "Back".into(),
                back_tip: "Back    Cmd+[".into(),
                forward_label: "Forward".into(),
                forward_tip: "Forward    Cmd+]".into(),
                left_pad: TRAFFIC_RESERVE_MAC,
                right_pad: 16.,
                max_width: self.max_width,
            },
            cx,
            cx.listener(|this, intent: &AuxiliaryHeaderIntent, _, cx| {
                this.intents.push(*intent);
                cx.notify();
            }),
        );
        let body = in_content_column(
            self.max_width,
            theme.content_gutter_for(f32::from(window.viewport_size().width)),
            v_flex().w_full().px(px(pad)).child(render_auxiliary_title("Deleted items", &theme)).into_any_element(),
        );
        v_flex().size_full().child(header).child(body)
    }
}

#[gpui::test]
fn page_chrome_consumer_renders_header_and_emits_go_back_intent(cx: &mut TestAppContext) {
    init_default_theme(cx);

    let (view, vcx) = mount_view(cx, win(800., 480.), |_, _| StandalonePageChromeConsumer { max_width: Some(680.), intents: Vec::new() });

    let mid_y = px(HEADER_H * 0.5);
    // Back [76..104], Forward [106..134], and Home crumb [140..186] inside the unified 38px chrome bar.
    click(vcx, point(px(90.), mid_y));
    click(vcx, point(px(120.), mid_y));
    click(vcx, point(px(160.), mid_y));

    view.read_with(vcx, |v, _| {
        assert_eq!(v.intents, vec![AuxiliaryHeaderIntent::GoBack, AuxiliaryHeaderIntent::GoForward, AuxiliaryHeaderIntent::GoHome]);
    });

    // Also verify SidebarTopBar dispatches ToggleSidebar, GoBack, and GoForward.
    struct StandaloneSidebarTopBar {
        intents: Vec<ChromeNavIntent>,
    }
    impl Render for StandaloneSidebarTopBar {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let k = cx.theme().ui_scale;
            render_sidebar_top_bar(
                240.,
                TRAFFIC_RESERVE_MAC,
                ChromeNavProps {
                    show_sidebar_toggle: true,
                    sidebar_open: true,
                    sidebar_badge_dot: false,
                    sidebar_label: "Sidebar".into(),
                    sidebar_tip: "Sidebar    Cmd+\\".into(),
                    can_back: true,
                    can_forward: true,
                    back_label: "Back".into(),
                    back_tip: "Back    Cmd+[".into(),
                    forward_label: "Forward".into(),
                    forward_tip: "Forward    Cmd+]".into(),
                    tool_w: (28. * k).round(),
                    gap: 2.,
                },
                cx,
                cx.listener(|this, intent: &ChromeNavIntent, _, cx| {
                    this.intents.push(*intent);
                    cx.notify();
                }),
            )
        }
    }
    let (sb_view, sb_cx) = mount_view(cx, win(240., chrome_height(1.)), |_, _| StandaloneSidebarTopBar { intents: Vec::new() });
    click(sb_cx, point(px(90.), mid_y));
    click(sb_cx, point(px(120.), mid_y));
    click(sb_cx, point(px(150.), mid_y));
    sb_view.read_with(sb_cx, |v, _| {
        assert_eq!(v.intents, vec![ChromeNavIntent::ToggleSidebar, ChromeNavIntent::GoBack, ChromeNavIntent::GoForward]);
    });
}

struct StandaloneSidebarDrawerConsumer {
    theme: Theme,
    drawer_width: f32,
    open: bool,
    focus: FocusHandle,
    intents: Vec<DrawerIntent>,
}

impl Render for StandaloneSidebarDrawerConsumer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().relative().size_full();
        if self.open {
            let panel = div().w(px(self.drawer_width)).h_full().bg(self.theme.colors.input_bg).into_any_element();
            root = root.child(SidebarDrawer::new(self.theme).wrap(
                panel,
                &self.focus,
                cx.listener(|this, intent: &DrawerIntent, _, cx| {
                    this.intents.push(*intent);
                    if *intent == DrawerIntent::Dismiss {
                        this.open = false;
                    }
                    cx.notify();
                }),
            ));
        }
        root
    }
}

#[gpui::test]
fn sidebar_drawer_consumer_dismisses_on_close_tab_click(cx: &mut TestAppContext) {
    let theme = init_default_theme(cx);

    let (view, cx) = mount_view(cx, win(360., 640.), |_, cx| StandaloneSidebarDrawerConsumer {
        theme,
        drawer_width: 240.,
        open: true,
        focus: cx.focus_handle(),
        intents: Vec::new(),
    });

    // Clicking inside the sidebar panel must not dismiss the drawer.
    click(cx, point(px(120.), px(80.)));
    view.read_with(cx, |v, _| {
        assert!(v.open);
        assert!(v.intents.is_empty());
    });

    // Clicking the `#outline-dismiss` close tab attached to the right edge of the 240px panel emits Dismiss.
    click(cx, point(px(260.), px(22.)));
    view.read_with(cx, |v, _| {
        assert!(!v.open);
        assert_eq!(v.intents, vec![DrawerIntent::Dismiss]);
    });
}

struct StandaloneQuickCaptureConsumer {
    standalone_window: bool,
    destinations: Vec<DestinationRow>,
    selected: usize,
    picker_open: bool,
    picker_index: usize,
    has_draft: bool,
    can_save: bool,
    load_error: Option<gpui::SharedString>,
    focus: FocusHandle,
    picker_focus: FocusHandle,
    picker_scroll: ScrollHandle,
    intents: Vec<QuickCaptureIntent>,
}

impl StandaloneQuickCaptureConsumer {
    fn new(standalone_window: bool, load_error: Option<gpui::SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            standalone_window,
            destinations: vec![
                DestinationRow { icon: "calendar", label: "Today".into(), detail: None, is_starred: false, selected: true },
                DestinationRow { icon: "house", label: "Home".into(), detail: None, is_starred: false, selected: false },
                DestinationRow { icon: "star", label: "Launch".into(), detail: Some("Projects".into()), is_starred: true, selected: false },
            ],
            selected: 0,
            picker_open: false,
            picker_index: 0,
            has_draft: true,
            can_save: true,
            load_error,
            focus: cx.focus_handle(),
            picker_focus: cx.focus_handle(),
            picker_scroll: ScrollHandle::new(),
            intents: Vec::new(),
        }
    }

    fn on_intent(&mut self, intent: &QuickCaptureIntent, window: &mut Window, cx: &mut Context<Self>) {
        self.intents.push(*intent);
        match *intent {
            QuickCaptureIntent::TogglePicker => {
                self.picker_open = !self.picker_open;
                if self.picker_open {
                    self.picker_index = self.selected;
                    window.focus(&self.picker_focus, cx);
                } else {
                    window.focus(&self.focus, cx);
                }
            }
            QuickCaptureIntent::ClosePicker => {
                self.picker_open = false;
                window.focus(&self.focus, cx);
            }
            QuickCaptureIntent::HighlightDestination(idx) => {
                self.picker_index = idx;
                self.picker_scroll.scroll_to_item(idx);
            }
            QuickCaptureIntent::SelectDestination(idx) => {
                self.selected = idx;
                self.picker_index = idx;
                for (i, row) in self.destinations.iter_mut().enumerate() {
                    row.selected = i == idx;
                }
                self.picker_open = false;
                window.focus(&self.focus, cx);
            }
            QuickCaptureIntent::ClearDraft => {
                self.has_draft = false;
                self.can_save = false;
            }
            QuickCaptureIntent::Save { .. } | QuickCaptureIntent::OpenMainWindow | QuickCaptureIntent::Dismiss => {}
        }
        cx.notify();
    }
}

impl Render for StandaloneQuickCaptureConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let layout = CaptureLayout::measure(window.viewport_size(), theme.ui_scale, self.standalone_window);
        let active = &self.destinations[self.selected];
        let editor = self.load_error.is_none().then(|| div().size_full().child("Scratch editor").into_any_element());
        QuickCaptureSheet {
            standalone_window: self.standalone_window,
            destination_icon: active.icon,
            destination_label: active.label.clone(),
            destinations: &self.destinations,
            picker_open: self.picker_open,
            picker_index: self.picker_index,
            has_draft: self.has_draft,
            can_save: self.can_save,
            max_content_width: Some(720.),
            load_error: self.load_error.clone(),
            submit_error: None,
            copy: QuickCaptureCopy {
                title: "Quick Capture".into(),
                keep_draft: "Keep draft".into(),
                clear_draft: "Clear draft".into(),
                starred_section: "Starred".into(),
                open_flowie: "Open".into(),
                save_and_open: "Save & Open".into(),
                save: "Save".into(),
                hint: "Cmd+Enter to save".into(),
            },
        }
        .paint(layout, editor, &self.focus, &self.picker_focus, &self.picker_scroll, window, cx, cx.listener(Self::on_intent))
    }
}

#[gpui::test]
fn quick_capture_consumer_handles_picker_footer_scrim_and_standalone_error(cx: &mut TestAppContext) {
    init_default_theme(cx);

    let (view, cx) = mount_view(cx, win(800., 600.), |_, cx| StandaloneQuickCaptureConsumer::new(false, None, cx));

    // Open destination picker via header pill, move down twice to the starred row, and select with Enter.
    click_and_draw(cx, point(px(590.), px(86.)));
    view.read_with(cx, |v, _| assert!(v.picker_open));

    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert!(!v.picker_open);
        assert_eq!(v.selected, 2);
        assert!(v.destinations[2].selected);
    });

    // Save button in footer emits Save { open_after: false }.
    click(cx, point(px(636.), px(367.)));

    // Clear draft eraser button emits ClearDraft.
    click(cx, point(px(158.), px(367.)));

    // Clicking the outer scrim emits Dismiss.
    click(cx, point(px(20.), px(20.)));

    view.read_with(cx, |v, _| {
        assert_eq!(
            v.intents,
            vec![
                QuickCaptureIntent::TogglePicker,
                QuickCaptureIntent::HighlightDestination(1),
                QuickCaptureIntent::HighlightDestination(2),
                QuickCaptureIntent::SelectDestination(2),
                QuickCaptureIntent::Save { open_after: false },
                QuickCaptureIntent::ClearDraft,
                QuickCaptureIntent::Dismiss,
            ]
        );
    });

    // Standalone window with a load error renders the recovery footer and emits OpenMainWindow.
    let (err_view, err_cx) =
        mount_view(cx, win(PANEL_W, PANEL_H), |_, cx| StandaloneQuickCaptureConsumer::new(true, Some("Database locked".into()), cx));

    click(err_cx, point(px(500.), px(294.)));
    err_view.read_with(err_cx, |v, _| {
        assert_eq!(v.intents, vec![QuickCaptureIntent::OpenMainWindow]);
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StandaloneMenuToken {
    Kind(usize),
    Action(usize),
}

struct StandaloneReadingMenuConsumer {
    dock: ReadingMenuDock,
    cursor: MenuCursor,
    focus: FocusHandle,
    scroll: ScrollHandle,
    picked: Vec<StandaloneMenuToken>,
}

impl Render for StandaloneReadingMenuConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut menu = ReadingMenu::new("consumer-reading-menu", self.dock, self.cursor);
        menu.strip(
            "kind",
            "",
            (0..6)
                .map(|i| ReadingCell {
                    id: ("consumer-kind", i).into(),
                    icon: VisualIcon::Svg("list"),
                    tone: StripCellTone::Toggle,
                    selected: i == 0,
                    round: false,
                    label: format!("Kind {i}").into(),
                    shortcut: None,
                    token: StandaloneMenuToken::Kind(i),
                })
                .collect(),
        );
        menu.separator();
        for ix in 0..15 {
            menu.item(
                ReadingItem::new(
                    ("consumer-item", ix),
                    VisualIcon::Svg("copy"),
                    format!("Item {ix}"),
                    None,
                    StandaloneMenuToken::Action(ix),
                )
                .danger(ix == 14),
            );
        }
        div().relative().size_full().child(menu.paint(
            &self.focus,
            &self.scroll,
            window,
            cx,
            cx.listener(|this, intent: &ReadingMenuIntent<StandaloneMenuToken>, _, cx| {
                match *intent {
                    ReadingMenuIntent::Pick(tok) => this.picked.push(tok),
                    ReadingMenuIntent::CursorChanged(cur) => this.cursor = cur,
                    ReadingMenuIntent::Close => {}
                }
                cx.notify();
            }),
        ))
    }
}

#[gpui::test]
fn reading_menu_consumer_docks_clamps_in_tiny_windows_and_autoscrolls_at_edges(cx: &mut TestAppContext) {
    init_default_theme(cx);

    let row = Bounds::new(point(px(80.), px(90.)), size(px(300.), px(28.)));
    let (view, vcx) = mount_view(cx, win(720., 600.), |window, cx| {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        StandaloneReadingMenuConsumer {
            dock: ReadingMenuDock::Row { anchor_x: px(80.), row },
            cursor: MenuCursor::default(),
            focus,
            scroll: ScrollHandle::new(),
            picked: Vec::new(),
        }
    });

    // Resting pointer near the bottom edge of the menu triggers edge auto-scroll across frames.
    let card = view.read_with(vcx, |v, _| v.scroll.bounds());
    assert!(card.top() >= row.bottom(), "menu must dock below row without covering it");
    let bottom_edge_pt = point(card.center().x, card.bottom() - px(6.));
    vcx.simulate_event(MouseMoveEvent { position: bottom_edge_pt, pressed_button: None, modifiers: Modifiers::default() });
    for _ in 0..6 {
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
    let auto_scrolled = view.read_with(vcx, |v, _| f32::from(-v.scroll.offset().y));
    assert!(auto_scrolled > 0.0, "resting pointer near bottom edge must auto-scroll down ({auto_scrolled})");

    // In a tiny 220px-tall window, menu shrinks max_height and never covers `tiny_row`.
    let tiny_row = Bounds::new(point(px(40.), px(96.)), size(px(220.), px(28.)));
    vcx.simulate_resize(size(px(360.), px(220.)));
    view.update(vcx, |v, cx| {
        v.dock = ReadingMenuDock::Row { anchor_x: px(40.), row: tiny_row };
        cx.notify();
    });
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    let tiny_card = view.read_with(vcx, |v, _| v.scroll.bounds());
    assert!(
        tiny_card.top() >= tiny_row.bottom() || tiny_card.bottom() <= tiny_row.top(),
        "tiny-window menu must still never cover clicked row ({tiny_card:?} vs {tiny_row:?})"
    );
    assert!(tiny_card.bottom() <= px(220.), "tiny-window menu must clamp inside window ({tiny_card:?})");
}
