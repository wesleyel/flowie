use gpui::{div, point, prelude::*, px, size, Context, MouseButton, Render, ScrollHandle, TestAppContext, Window};

use flowie_ui::config::MathAlign;
use flowie_ui::text::segmented::{SegmentedLayout, SegmentedText};
use flowie_ui::ui::styled::v_flex;
use flowie_ui::ui::theme::ActiveTheme;

use crate::{click_all, draw, init_default_theme, mount_view, win};

struct StandaloneRichDisplayConsumer {
    raw: String,
    long_backlink_raw: String,
    target_id: &'static str,
    expanded: bool,
    scroll: ScrollHandle,
    layout: std::rc::Rc<std::cell::RefCell<Option<std::rc::Rc<SegmentedLayout>>>>,
    math_clicks: std::rc::Rc<std::cell::RefCell<Vec<(usize, usize)>>>,
    last_overflow: std::cell::Cell<bool>,
}

impl Render for StandaloneRichDisplayConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use flowie_ui::components::outline::backlinks::{render_footer_backlink_body, FooterBacklinkBodyProps};
        use flowie_ui::text::rich::{self, Piece};

        let theme = cx.theme();
        let mut font = window.text_style().font();
        font.family = theme.fonts.content.into();
        let style = rich::Style {
            theme: &theme,
            font: font.clone(),
            color: theme.colors.text,
            completed: false,
            highlights: &[],
            code: false,
            overdue_before: None,
        };
        let (pieces, map) = rich::build_display(&self.raw, &style);
        let badges: Vec<_> = pieces
            .iter()
            .filter_map(|piece| match piece {
                Piece::Math { raw_range, diagnostics, .. } if !diagnostics.is_empty() => {
                    Some((raw_range.start, div().size_full().bg(theme.colors.danger).into_any_element()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(badges.len(), 1, "expected exactly one broken math formula");
        let (painted, clicked, clicks) = (self.layout.clone(), self.layout.clone(), self.math_clicks.clone());
        let raw_len = self.raw.len();
        let row = SegmentedText::resting(
            pieces,
            map.clone(),
            raw_len,
            font.clone(),
            px(theme.content.body.size),
            px(theme.content.body.line_height),
            theme.colors.text,
            MathAlign::Center,
            theme.radius.sm,
            move |layout, _, _, _| *painted.borrow_mut() = Some(layout),
        )
        .with_badges(size(px(12.), px(12.)), badges);

        let (backlink_body, overflows) = render_footer_backlink_body(
            FooterBacklinkBodyProps {
                raw: &self.long_backlink_raw,
                code: false,
                completed: false,
                highlights: &[],
                target_link_id: Some(self.target_id),
                avail_width: 200.,
                font_size: theme.content.note.size,
                line_h: theme.content.note.line_height,
                text_expanded: self.expanded,
                untitled_label: "Untitled",
            },
            theme,
            window,
            |_| None,
        );
        self.last_overflow.set(overflows);

        let (empty_body, empty_overflows) = render_footer_backlink_body(
            FooterBacklinkBodyProps {
                raw: "   ",
                code: false,
                completed: false,
                highlights: &[],
                target_link_id: None,
                avail_width: 200.,
                font_size: theme.content.note.size,
                line_h: theme.content.note.line_height,
                text_expanded: false,
                untitled_label: "Untitled",
            },
            theme,
            window,
            |_| None,
        );
        assert!(!empty_overflows);

        v_flex()
            .id("standalone-rich-display-host")
            .size_full()
            .track_scroll(&self.scroll)
            .child(
                div()
                    .w(px(320.))
                    .on_mouse_down(MouseButton::Left, move |ev, _, _| {
                        let layout = clicked.borrow().clone().expect("painted row");
                        if let Some(math) = layout.pressed_math(ev.position) {
                            clicks.borrow_mut().push((math, layout.index_for_point(ev.position, true, &map, raw_len)));
                        }
                    })
                    .child(row),
            )
            .child(
                div()
                    .w(px(200.))
                    .text_size(px(theme.content.note.size))
                    .line_height(px(theme.content.note.line_height))
                    .child(backlink_body),
            )
            .child(empty_body)
    }
}

#[gpui::test]
fn rich_display_and_footer_backlink_body_consumer_renders_math_pills_and_clamping(cx: &mut TestAppContext) {
    const TARGET_ID: &str = "c239e043175d4aa28788a118eaf4eb92";
    init_default_theme(cx);

    let raw = r"Alpha $x^2$ broken $\frac{1$ $$\int_0^1 x\,dx$$".to_string();
    let display_start = raw.find("$$").unwrap();
    let display_end = raw.len();
    let long_backlink_raw = format!(
        "Referencing [Target Page](flowie:{TARGET_ID}) with inline $E=mc^2$ and lots of trailing prose that wraps across far more than four narrow lines in the footer preview so clamping visibly engages."
    );
    let math_clicks = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let clicks_ref = math_clicks.clone();

    let (view, cx) = mount_view(cx, win(480., 600.), |_, _| StandaloneRichDisplayConsumer {
        raw,
        long_backlink_raw,
        target_id: TARGET_ID,
        expanded: false,
        scroll: ScrollHandle::new(),
        layout: Default::default(),
        math_clicks: clicks_ref,
        last_overflow: std::cell::Cell::new(false),
    });

    let (rich_bounds, clamped_bounds, overflow) = view.read_with(cx, |v, _| {
        (
            v.scroll.bounds_for_item(0).expect("rich row laid out"),
            v.scroll.bounds_for_item(1).expect("clamped backlink laid out"),
            v.last_overflow.get(),
        )
    });
    assert!(overflow, "long backlink body should overflow FOOTER_MAX_LINES");

    // Click left and right halves of the bottom display math row inside item 0.
    let display_y = rich_bounds.bottom() - px(10.);
    let left_pt = point(rich_bounds.center().x - px(12.), display_y);
    let right_pt = point(rich_bounds.center().x + px(12.), display_y);
    click_all(cx, &[left_pt, right_pt]);
    assert_eq!(*math_clicks.borrow(), vec![(display_start, display_start), (display_start, display_end)]);

    // Expanding removes FOOTER_MAX_LINES max-height clamp and grows the rendered box.
    view.update(cx, |v, cx| {
        v.expanded = true;
        cx.notify();
    });
    draw(cx);
    let expanded_bounds = view.read_with(cx, |v, _| v.scroll.bounds_for_item(1).expect("expanded backlink laid out"));
    assert!(
        expanded_bounds.size.height > clamped_bounds.size.height,
        "expanded backlink ({:?}) must exceed clamped height ({:?})",
        expanded_bounds.size.height,
        clamped_bounds.size.height
    );
}
