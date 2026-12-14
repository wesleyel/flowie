use gpui::{div, point, prelude::*, px, Context, Render, ScrollHandle, TestAppContext, Window};

use flowie_ui::config::MathAlign;
use flowie_ui::ui::styled::v_flex;
use flowie_ui::ui::theme::ActiveTheme;

use crate::{click_all, draw, init_default_theme, mount_view, win};

struct StandaloneRichDisplayConsumer {
    raw: String,
    long_backlink_raw: String,
    target_id: &'static str,
    expanded: bool,
    scroll: ScrollHandle,
    token_count: std::cell::Cell<usize>,
    math_diagnostics_seen: std::cell::Cell<usize>,
    math_clicks: std::rc::Rc<std::cell::RefCell<Vec<usize>>>,
    last_overflow: std::cell::Cell<bool>,
}

impl Render for StandaloneRichDisplayConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use flowie_ui::components::outline::backlinks::{render_footer_backlink_body, FooterBacklinkBodyProps};
        use flowie_ui::text::display::{render_rich_pieces_with, MathDisplayLayout, RichDisplayOptions, RichMathClick};
        use flowie_ui::text::rich;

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
        let (pieces, _) = rich::build_display(&self.raw, &style);
        let mut tokens = 0usize;
        let mut diag_hits = 0usize;
        let clicks = self.math_clicks.clone();
        let rich_children = render_rich_pieces_with(
            pieces,
            &RichDisplayOptions {
                font: &font,
                font_size: theme.content.body.size,
                line_h: theme.content.body.line_height,
                color: theme.colors.text,
                pill_radius: theme.radius.sm,
                math_layout: MathDisplayLayout::BaselineAligned { align: MathAlign::Center },
            },
            window,
            |tok| {
                tokens += 1;
                div().pb(tok.extra_depth).child(tok.element).into_any_element()
            },
            |info| {
                if !info.diagnostics.is_empty() || info.hard_error.is_some() {
                    diag_hits += 1;
                    Some(div().w(px(12.)).h(px(12.)).bg(theme.colors.danger).into_any_element())
                } else {
                    None
                }
            },
            |info| {
                let clicks = clicks.clone();
                Some(RichMathClick {
                    id: ("standalone-math", info.raw_range.start).into(),
                    on_click: Box::new(move |raw_ix, _, _, _| {
                        clicks.borrow_mut().push(raw_ix);
                    }),
                })
            },
        );
        self.token_count.set(tokens);
        self.math_diagnostics_seen.set(diag_hits);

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
                    .text_size(px(theme.content.body.size))
                    .line_height(px(theme.content.body.line_height))
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .children(rich_children),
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
        token_count: std::cell::Cell::new(0),
        math_diagnostics_seen: std::cell::Cell::new(0),
        math_clicks: clicks_ref,
        last_overflow: std::cell::Cell::new(false),
    });

    let (rich_bounds, clamped_bounds, tokens, diags, overflow) = view.read_with(cx, |v, _| {
        (
            v.scroll.bounds_for_item(0).expect("rich row laid out"),
            v.scroll.bounds_for_item(1).expect("clamped backlink laid out"),
            v.token_count.get(),
            v.math_diagnostics_seen.get(),
            v.last_overflow.get(),
        )
    });
    assert!(tokens >= 2, "expected tokenized text pieces around math, got {tokens}");
    assert_eq!(diags, 1, "expected exactly one broken math formula diagnostic badge");
    assert!(overflow, "long backlink body should overflow FOOTER_MAX_LINES");

    // Click left and right halves of the bottom display math row inside item 0.
    let display_y = rich_bounds.bottom() - px(10.);
    let left_pt = point(rich_bounds.center().x - px(12.), display_y);
    let right_pt = point(rich_bounds.center().x + px(12.), display_y);
    click_all(cx, &[left_pt, right_pt]);
    assert_eq!(*math_clicks.borrow(), vec![display_start, display_end]);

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
