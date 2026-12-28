use std::sync::Arc;

use gpui::{
    div, point, prelude::*, px, Context, Entity, Render, ScrollHandle, SharedString, TestAppContext, UniformListScrollHandle, Window,
};

use flowie_ui::components::{TextField, VisualIcon};
use flowie_ui::config::MathAlign;
use flowie_ui::ui::theme::{ActiveTheme, ThemeOptions};

use crate::{click, click_all, draw, init_default_theme, mount_view, resize_and_draw, set_window_theme, win};

// ---------------------------------------------------------------------------
// Standalone outline popovers, link and date cards, and inline completion
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum DemoAnnotationMode {
    PathList,
    LinkPreview,
    MathError,
    MathHardError,
    ImportAndRefs,
}

struct StandaloneOutlinePopoverConsumer {
    mode: DemoAnnotationMode,
    scroll: ScrollHandle,
    picked_path: Vec<usize>,
    opened_link: usize,
    hovered_states: Vec<bool>,
    dismissed: usize,
}

impl StandaloneOutlinePopoverConsumer {
    fn new() -> Self {
        Self {
            mode: DemoAnnotationMode::PathList,
            scroll: ScrollHandle::new(),
            picked_path: Vec::new(),
            opened_link: 0,
            hovered_states: Vec::new(),
            dismissed: 0,
        }
    }
}

impl Render for StandaloneOutlinePopoverConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use flowie_ui::components::outline::popover::{
            annotation_import_badge, annotation_link_preview, annotation_math_error_body, annotation_path, annotation_path_list,
            annotation_popover_shell, annotation_references_header, math_warning_badge, AnnotationFrame, AnnotationLinkPreview,
            AnnotationPathItem, AnnotationPathProps, AnnotationPopoverIntent, MathErrorView, RecoveryCode, RepairDiagnostic,
        };
        use flowie_ui::components::outline::{outline_display_math_row, outline_inline_math_slot, outline_inline_math_with_badge};

        let theme = cx.theme();
        let frame = AnnotationFrame::measure(window.viewport_size(), point(px(120.), px(80.)), theme.ui_scale);
        let entity = cx.entity();

        let warn_badge = math_warning_badge("demo-math-warn", false, false, true, cx).map(|el| el.into_any_element());
        let hard_badge = math_warning_badge("demo-math-hard", true, true, false, cx).map(|el| el.into_any_element());
        let preview_strip = div().child("x^2").children(warn_badge);
        let display_row =
            outline_display_math_row("demo-display-math", MathAlign::Center, div().child("E=mc^2").into_any_element(), hard_badge);
        let inline_slot = outline_inline_math_with_badge(
            outline_inline_math_slot("demo-inline-math", px(22.), px(2.), div().child("a+b").into_any_element()).into_any_element(),
            math_warning_badge("demo-inline-warn", false, false, true, cx).map(|el| el.into_any_element()),
            px(22.),
            px(0.),
        );

        let body = match self.mode {
            DemoAnnotationMode::PathList => {
                let target = entity.clone();
                annotation_path_list(
                    vec![
                        AnnotationPathItem { id: ("demo-crumb", 0usize).into(), label: "Home".into() },
                        AnnotationPathItem { id: ("demo-crumb", 1usize).into(), label: "Projects".into() },
                        AnnotationPathItem { id: ("demo-crumb", 2usize).into(), label: "Q4 Plan".into() },
                    ],
                    cx,
                    move |ix, _, app| {
                        target.update(app, |this, cx| {
                            this.picked_path.push(ix);
                            cx.notify();
                        });
                    },
                )
            }
            DemoAnnotationMode::LinkPreview => {
                let path_target = entity.clone();
                let path = annotation_path(
                    AnnotationPathProps {
                        id: "demo-link-path".into(),
                        labels: vec!["Home".into(), "Research".into()],
                        width: frame.path_width(),
                        interactive: true,
                    },
                    cx,
                    move |ix, _, app| {
                        path_target.update(app, |this, cx| {
                            this.picked_path.push(ix);
                            cx.notify();
                        });
                    },
                );
                let link_target = entity.clone();
                annotation_link_preview(
                    AnnotationLinkPreview {
                        id: "demo-link-card".into(),
                        path,
                        mirror: true,
                        text: "Outline Architecture".into(),
                        note: "Decoupled UI components".into(),
                        children: vec!["Popovers".into(), "Capsule panel".into()],
                        more_children: 3,
                        interactive: true,
                    },
                    cx,
                    move |_, app| {
                        link_target.update(app, |this, cx| {
                            this.opened_link += 1;
                            cx.notify();
                        });
                    },
                )
            }
            DemoAnnotationMode::MathError => annotation_math_error_body(
                &MathErrorView {
                    source: r"\frac{a}{b".into(),
                    diagnostics: Arc::from([RepairDiagnostic {
                        code: RecoveryCode::UnclosedBrace,
                        span: 9..10,
                        message: "Expected '}'".into(),
                    }]),
                    hard_error: None,
                },
                cx,
            ),
            DemoAnnotationMode::MathHardError => annotation_math_error_body(
                &MathErrorView { source: r"\bad".into(), diagnostics: Arc::from([]), hard_error: Some("Hard parse failure".into()) },
                cx,
            ),
            DemoAnnotationMode::ImportAndRefs => {
                vec![annotation_references_header(4), annotation_import_badge("Imported from Alice · today", cx)]
            }
        };

        let shell_target = entity;
        let popover = annotation_popover_shell(frame, &self.scroll, body, move |intent, _, app| {
            shell_target.update(app, |this, cx| {
                match intent {
                    AnnotationPopoverIntent::HoverPopup(h) => this.hovered_states.push(h),
                    AnnotationPopoverIntent::DismissOutside(_) => this.dismissed += 1,
                }
                cx.notify();
            });
        });

        div().relative().size_full().child(preview_strip).child(display_row).child(inline_slot).child(popover)
    }
}

#[gpui::test]
fn outline_annotation_popover_consumer_renders_variants_and_emits_intents(cx: &mut TestAppContext) {
    init_default_theme(cx);

    let (view, cx) = mount_view(cx, win(800., 600.), |_, _| StandaloneOutlinePopoverConsumer::new());

    // PathList mode: click the second item and then click outside the popover.
    let item1 = view.read_with(cx, |v, _| v.scroll.bounds_for_item(1).expect("path item 1 bounds"));
    click(cx, item1.center());
    view.read_with(cx, |v, _| assert_eq!(v.picked_path, vec![1]));

    // Click outside the popover (top-left corner).
    click(cx, point(px(4.), px(4.)));
    view.read_with(cx, |v, _| assert_eq!(v.dismissed, 1));

    // LinkPreview mode: render and click the link preview card body.
    view.update(cx, |v, cx| {
        v.mode = DemoAnnotationMode::LinkPreview;
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx);
    let card_bounds = view.read_with(cx, |v, _| v.scroll.bounds_for_item(0).expect("link preview card bounds"));
    click(cx, point(card_bounds.center().x, card_bounds.bottom() - px(10.)));
    view.read_with(cx, |v, _| assert_eq!(v.opened_link, 1));

    // MathError, MathHardError, and ImportAndRefs modes render cleanly in both light and dark themes.
    for mode in [DemoAnnotationMode::MathError, DemoAnnotationMode::MathHardError, DemoAnnotationMode::ImportAndRefs] {
        view.update(cx, |v, cx| {
            v.mode = mode;
            cx.notify();
        });
        cx.run_until_parked();
        draw(cx);
        view.read_with(cx, |v, _| assert!(v.scroll.bounds().size.height > px(0.)));
    }

    set_window_theme(cx, ThemeOptions { dark: true, ui_size: 18, ..Default::default() });
    resize_and_draw(cx, win(360., 640.));
    view.read_with(cx, |v, _| assert!(v.scroll.bounds().size.width > px(200.)));
}

struct StandaloneCapsuleConsumer {
    input: Option<Entity<TextField>>,
    fault: Option<SharedString>,
    month: Option<(i32, u32)>,
    intents: Vec<flowie_ui::components::outline::capsule::CapsuleIntent>,
}

impl Render for StandaloneCapsuleConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use flowie_ui::components::outline::capsule::{
            capsule_calendar, capsule_row, capsule_row_width, shift_month, CapsuleButton, CapsuleCalendarProps, CapsuleIntent, CapsuleLead,
            CapsulePlace, CapsuleRowProps, CapsuleTrail,
        };
        use flowie_ui::components::outline::math_preview::LineAnchor;
        use flowie_ui::ui::anim::MotionFrame;

        let view = window.viewport_size();
        let pane = gpui::Bounds::new(point(px(0.), px(28.)), gpui::size(view.width, view.height - px(28.)));
        let place = CapsulePlace { anchor: LineAnchor { left: px(120.), top: px(80.), bottom: px(104.), pane }, above: false };
        let entity = cx.entity();
        let on_intent = move |intent: CapsuleIntent, _: &mut Window, app: &mut gpui::App| {
            entity.update(app, |this, cx| {
                if let (CapsuleIntent::ShiftMonth(delta), Some(month)) = (&intent, this.month) {
                    this.month = Some(shift_month(month, *delta));
                }
                this.intents.push(intent);
                cx.notify();
            });
        };
        let buttons = vec![
            CapsuleButton { icon: "external-link", label: "Open".into() },
            CapsuleButton { icon: "unlink", label: "Remove link".into() },
        ];
        let card = match self.month {
            Some((year, month)) => capsule_calendar(
                CapsuleCalendarProps { place, year, month, day: "2026-12-30".into(), today: "2026-12-28".into(), buttons },
                MotionFrame::SETTLED,
                cx,
                on_intent,
            ),
            None => {
                let scale = cx.theme().ui_scale;
                capsule_row(
                    CapsuleRowProps {
                        place,
                        width: capsule_row_width(px(160.), pane.size.width, true, scale),
                        lead: match &self.input {
                            Some(input) => CapsuleLead::Input(input.clone()),
                            None => CapsuleLead::Shown { text: "flowie.org/docs".into(), faint: false },
                        },
                        trail: if self.input.is_some() { CapsuleTrail::Enter("Save".into()) } else { CapsuleTrail::Buttons(buttons) },
                        fault: self.fault.clone(),
                        matches: Vec::new(),
                        selected: None,
                        guard: None,
                    },
                    MotionFrame::SETTLED,
                    cx,
                    on_intent,
                )
            }
        };
        div().relative().size_full().child(card)
    }
}

#[gpui::test]
fn outline_capsule_consumer_shows_edits_and_picks_a_day(cx: &mut TestAppContext) {
    use flowie_ui::components::outline::capsule::CapsuleIntent;

    init_default_theme(cx);
    let (view, cx) =
        mount_view(cx, win(800., 700.), |_, _| StandaloneCapsuleConsumer { input: None, fault: None, month: None, intents: Vec::new() });
    let taken = |cx: &mut gpui::VisualTestContext| view.update(cx, |v, _| std::mem::take(&mut v.intents));

    // Resting: the text edits, the icons act, and a press elsewhere is not its business.
    let card = cx.debug_bounds("capsule-card").expect("resting card");
    assert_eq!(card.size.height, px(34.));
    click_all(
        cx,
        &[point(card.left() + px(30.), card.center().y), point(card.right() - px(17.), card.center().y), point(px(4.), px(400.))],
    );
    assert_eq!(taken(cx), vec![CapsuleIntent::Edit, CapsuleIntent::Button(1)]);

    // Editing: same place and size, Enter's label commits, and a press elsewhere is reported.
    view.update(cx, |v, cx| {
        v.input = Some(cx.new(|cx| TextField::new(cx).with_text("https://flowie.org/docs").with_embedded(true)));
        cx.notify();
    });
    draw(cx);
    assert_eq!(cx.debug_bounds("capsule-card").unwrap(), card);
    click_all(cx, &[point(card.right() - px(24.), card.center().y), point(px(4.), px(400.))]);
    assert_eq!(taken(cx), vec![CapsuleIntent::Commit, CapsuleIntent::DismissOutside]);
    view.update(cx, |v, cx| {
        v.fault = Some("Enter an address".into());
        cx.notify();
    });
    draw(cx);
    let faulty = cx.debug_bounds("capsule-card").unwrap();
    assert!(faulty.origin == card.origin && faulty.size.height > card.size.height);

    // The month, in the dark, large and narrow.
    view.update(cx, |v, cx| {
        v.month = Some((2026, 12));
        cx.notify();
    });
    draw(cx);
    let day = cx.debug_bounds("capsule-day-2026-12-15").expect("a day").center();
    click(cx, day);
    assert_eq!(taken(cx), vec![CapsuleIntent::PickDate("2026-12-15".into())]);
    set_window_theme(cx, ThemeOptions { dark: true, ui_size: 18, ..Default::default() });
    resize_and_draw(cx, win(340., 480.));
    let month = cx.debug_bounds("capsule-calendar").expect("a month");
    assert!(month.left() >= px(0.) && month.right() <= px(340.) && month.bottom() <= px(480.));
}

struct StandaloneInlineCompletionConsumer {
    items: std::rc::Rc<[flowie_ui::components::outline::inline::InlineCompletionItem]>,
    selected: usize,
    list_handle: UniformListScrollHandle,
    bar_handle: ScrollHandle,
    largest_slice: std::rc::Rc<std::cell::Cell<usize>>,
    picked: Vec<usize>,
}

impl StandaloneInlineCompletionConsumer {
    fn new() -> Self {
        use flowie_ui::components::outline::inline::InlineCompletionItem;
        let items: Vec<InlineCompletionItem> = (0..48)
            .map(|i| InlineCompletionItem {
                icon: VisualIcon::Svg("hash"),
                prefix: SharedString::default(),
                label: format!("Entry {i}").into(),
                detail: format!("⌘{i}").into(),
                indent: 0,
            })
            .collect();
        Self {
            items: items.into(),
            selected: 1,
            list_handle: UniformListScrollHandle::new(),
            bar_handle: ScrollHandle::new(),
            largest_slice: std::rc::Rc::new(std::cell::Cell::new(0)),
            picked: Vec::new(),
        }
    }
}

impl Render for StandaloneInlineCompletionConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use flowie_ui::components::outline::inline::{inline_completion_popover, InlineCompletionProps, InlineFrame};

        let frame =
            InlineFrame::measure(window.viewport_size(), point(px(64.), px(80.)), px(24.), cx.theme().ui_scale, self.items.len(), true);
        let items = std::rc::Rc::clone(&self.items);
        let largest = std::rc::Rc::clone(&self.largest_slice);
        let entity = cx.entity();
        let popup = inline_completion_popover(
            InlineCompletionProps {
                frame,
                count: self.items.len(),
                selected: self.selected,
                list_handle: self.list_handle.clone(),
                bar_handle: self.bar_handle.clone(),
            },
            move |visible, _| {
                largest.set(largest.get().max(visible.len()));
                items[visible].to_vec()
            },
            move |ix, _, app| {
                entity.update(app, |this, cx| {
                    this.picked.push(ix);
                    cx.notify();
                });
            },
        );
        div().relative().size_full().child(popup)
    }
}

#[gpui::test]
fn outline_inline_completion_consumer_virtualizes_and_picks_items(cx: &mut TestAppContext) {
    init_default_theme(cx);

    let (view, cx) = mount_view(cx, win(800., 600.), |_, _| StandaloneInlineCompletionConsumer::new());

    let (slice, row_h, bounds) = view.read_with(cx, |v, _| {
        let size = v.list_handle.0.borrow().last_item_size.expect("inline uniform_list measured");
        let row_h = px(f32::from(size.contents.height) / v.items.len() as f32);
        (v.largest_slice.get(), row_h, v.bar_handle.bounds())
    });
    assert!((1..=12).contains(&slice), "expected virtualized slice of <= 12 rows, got {slice}");
    assert!(row_h > px(20.));

    // Click row 1 inside the popover list.
    click(cx, point(bounds.center().x, bounds.top() + row_h * 1.5));
    view.read_with(cx, |v, _| assert_eq!(v.picked, vec![1]));

    // Verify dark-mode narrow-viewport rendering.
    set_window_theme(cx, ThemeOptions { dark: true, ui_size: 18, ..Default::default() });
    resize_and_draw(cx, win(320., 480.));
    view.read_with(cx, |v, _| assert!(v.bar_handle.bounds().size.height > px(0.)));
}
