use std::sync::Arc;

use gpui::{
    div, point, prelude::*, px, Context, Entity, Render, ScrollHandle, SharedString, TestAppContext, UniformListScrollHandle, Window,
};

use flowie_ui::components::{TextField, VisualIcon};
use flowie_ui::config::MathAlign;
use flowie_ui::ui::theme::{ActiveTheme, ThemeOptions};

use crate::{click, click_all, click_and_draw, draw, init_default_theme, mount_view, resize_and_draw, set_window_theme, win};

// ---------------------------------------------------------------------------
// Standalone outline popovers, capsule editor panel, and inline completion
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
        use flowie_ui::components::outline::{
            outline_display_math_row, outline_inline_math_slot, outline_inline_math_with_badge, outline_math_preview_item,
            outline_math_preview_strip,
        };

        let theme = cx.theme();
        let frame = AnnotationFrame::measure(window.viewport_size(), point(px(120.), px(80.)), theme.ui_scale);
        let entity = cx.entity();

        let warn_badge = math_warning_badge("demo-math-warn", false, false, true, cx).map(|el| el.into_any_element());
        let hard_badge = math_warning_badge("demo-math-hard", true, true, false, cx).map(|el| el.into_any_element());
        let preview_strip = outline_math_preview_strip(
            &theme,
            vec![outline_math_preview_item(div().child("x^2").into_any_element(), warn_badge).into_any_element()],
        );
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

struct StandaloneCapsulePanelConsumer {
    label_field: Entity<TextField>,
    date_field: Entity<TextField>,
    scroll: ScrollHandle,
    year: i32,
    month: u32,
    read_only: bool,
    has_error: bool,
    intents: Vec<flowie_ui::components::outline::capsule::CapsulePanelIntent>,
}

impl StandaloneCapsulePanelConsumer {
    fn new(cx: &mut Context<Self>) -> Self {
        let label_field = cx.new(|cx| TextField::new(cx).with_id("demo-cap-label").with_text("Custom alias").with_embedded(true));
        let date_field = cx.new(|cx| TextField::new(cx).with_id("demo-cap-date").with_text("2026-12-14").with_embedded(true));
        Self {
            label_field,
            date_field,
            scroll: ScrollHandle::new(),
            year: 2026,
            month: 12,
            read_only: false,
            has_error: true,
            intents: Vec::new(),
        }
    }
}

impl Render for StandaloneCapsulePanelConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use flowie_ui::components::outline::capsule::{
            capsule_panel, shift_month, CapsuleActionButton, CapsuleDateGridProps, CapsuleFieldHint, CapsuleFieldRow, CapsulePanelIntent,
            CapsulePanelProps, PanelFit,
        };

        let theme = cx.theme();
        let fit = PanelFit::new(window.viewport_size(), px(28.), point(px(120.), px(100.)), px(72.), theme.ui_scale);
        let selected_date: SharedString = self.date_field.read(cx).text().to_string().into();
        let fields = vec![
            CapsuleFieldRow {
                label: "Label".into(),
                read_only_value: self.label_field.read(cx).text().to_string().into(),
                input: Some(self.label_field.clone()),
                has_error: self.has_error,
                mono: false,
                multiline: false,
                reset_label: (!self.read_only).then(|| "Use page title".into()),
                hint: if self.has_error {
                    CapsuleFieldHint::Error("Invalid label".into())
                } else {
                    CapsuleFieldHint::TargetTitle("Original Page Title".into())
                },
            },
            CapsuleFieldRow {
                label: "Date".into(),
                read_only_value: selected_date.clone(),
                input: Some(self.date_field.clone()),
                has_error: false,
                mono: false,
                multiline: false,
                reset_label: None,
                hint: CapsuleFieldHint::Info("3 uses".into()),
            },
        ];
        let date_grid = (!self.read_only).then(|| CapsuleDateGridProps {
            year: self.year,
            month: self.month,
            selected_date,
            today: "2026-12-14".into(),
        });
        let actions = vec![
            CapsuleActionButton { icon: "copy", label: "Copy".into() },
            CapsuleActionButton { icon: "eraser", label: "Unlink".into() },
        ];
        let entity = cx.entity();
        let panel = capsule_panel(
            CapsulePanelProps {
                fit,
                read_only: self.read_only,
                fields,
                suggestions: Vec::new(),
                date_grid,
                actions,
                on_field_action: None,
            },
            &self.scroll,
            window,
            cx,
            move |intent, window, app| {
                entity.update(app, |this, cx| {
                    this.intents.push(intent.clone());
                    match intent {
                        CapsulePanelIntent::ResetField(0) => {
                            this.has_error = false;
                            this.label_field.update(cx, |f, cx| f.set_text("Original Page Title", false, cx));
                        }
                        CapsulePanelIntent::PickDate(d) => {
                            this.date_field.update(cx, |f, cx| {
                                f.set_text(d.to_string(), false, cx);
                                f.focus(window, cx);
                            });
                        }
                        CapsulePanelIntent::PickToday => {
                            this.year = 2026;
                            this.month = 12;
                            this.date_field.update(cx, |f, cx| f.set_text("2026-12-14", false, cx));
                        }
                        CapsulePanelIntent::ShiftMonth(delta) => {
                            let (y, m) = shift_month((this.year, this.month), delta);
                            this.year = y;
                            this.month = m;
                        }
                        CapsulePanelIntent::Commit
                        | CapsulePanelIntent::PickSuggestion(_)
                        | CapsulePanelIntent::Action(_)
                        | CapsulePanelIntent::DismissOutside
                        | CapsulePanelIntent::ResetField(_) => {}
                    }
                    cx.notify();
                });
            },
        );
        div().relative().size_full().child(panel)
    }
}

#[gpui::test]
fn outline_capsule_panel_consumer_edits_fields_date_grid_and_emits_intents(cx: &mut TestAppContext) {
    use flowie_ui::components::outline::capsule::{day_column, CapsulePanelIntent};

    init_default_theme(cx);

    let (view, cx) = mount_view(cx, win(800., 700.), |_, cx| StandaloneCapsulePanelConsumer::new(cx));

    // 0 = Label group, 1 = Date group, 2 = Date grid, 3 = Actions row.
    let label_group = view.read_with(cx, |v, _| v.scroll.bounds_for_item(0).expect("label group bounds"));

    // Click "Use page title" reset button at the top-right of the label group.
    click_and_draw(cx, point(label_group.right() - px(24.), label_group.top() + px(10.)));

    // Re-read grid & actions bounds after error message collapses to target title hint.
    let (grid_bounds, actions_bounds) = view.read_with(cx, |v, _| {
        (
            v.scroll.bounds_for_item(2).expect("date grid bounds after reset"),
            v.scroll.bounds_for_item(3).expect("actions row bounds after reset"),
        )
    });
    let col = day_column(grid_bounds.size.width);

    // 2026-12-01 is Tuesday (col index 1), so the first row's col 1 is 2026-12-01 and col 2 is 2026-12-02.
    // Header row (~24px) + gap (4px) + weekday row (~14px) + gap (4px) -> day row 0 center is around top + 60px.
    // Click next-month chevron at top-right of grid header.
    click(cx, point(grid_bounds.right() - px(8.), grid_bounds.top() + px(12.)));
    view.read_with(cx, |v, _| assert_eq!((v.year, v.month), (2027, 1)));

    // Shift back to 2026-12 via left chevron.
    click(cx, point(grid_bounds.right() - px(32.), grid_bounds.top() + px(12.)));
    view.read_with(cx, |v, _| assert_eq!((v.year, v.month), (2026, 12)));

    // Click a day cell in the middle of the calendar grid (row 2, col 1 -> 2026-12-15).
    click(cx, point(grid_bounds.left() + col * 1.5, grid_bounds.bottom() - px(28. * 2.5)));

    // Click the first secondary action button ("Copy") and then outside the popover.
    let copy_pt = point(actions_bounds.left() + px(24.), actions_bounds.center().y);
    let outside = point(px(4.), px(4.));
    click_all(cx, &[copy_pt, outside]);

    view.read_with(cx, |v, _| {
        assert!(!v.has_error);
        assert!(v.intents.contains(&CapsulePanelIntent::ResetField(0)));
        assert!(v.intents.contains(&CapsulePanelIntent::ShiftMonth(1)));
        assert!(v.intents.contains(&CapsulePanelIntent::ShiftMonth(-1)));
        assert!(v.intents.iter().any(|i| matches!(i, CapsulePanelIntent::PickDate(_))));
        assert!(v.intents.contains(&CapsulePanelIntent::Action(0)));
        assert!(v.intents.contains(&CapsulePanelIntent::DismissOutside));
    });

    // Switch to read-only mode in dark theme at narrow portrait width.
    set_window_theme(cx, ThemeOptions { dark: true, ui_size: 18, ..Default::default() });
    view.update(cx, |v, cx| {
        v.read_only = true;
        cx.notify();
    });
    cx.simulate_resize(win(340., 480.));
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |v, _| assert!(v.scroll.bounds().size.height > px(0.)));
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
