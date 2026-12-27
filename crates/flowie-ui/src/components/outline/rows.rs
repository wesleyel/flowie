//! Display-only outline row-ancillary chrome: [`DragPreview`],
//! [`outline_drop_indicator`], [`outline_ghost_row`], inline-query
//! [`QuerySourceTip`] / [`outline_query_source_margin`], and
//! [`outline_query_pagination`] and the complete [`QueryResults`] card.

use std::rc::Rc;

use gpui::{div, prelude::*, px, relative, AnyElement, App, Context, Div, MouseButton, Render, SharedString, Window};

use super::{outline_marker_width, OUTLINE_MARKER_GAP, PAD_X};
use crate::ui::icons::{icon, SM};
use crate::ui::theme::{ActiveTheme, Theme};

/// Insertion-line drop indicator painted at the top or bottom edge of a target row.
pub fn outline_drop_indicator(theme: &Theme, left: f32, below: bool) -> Div {
    let el = div().absolute().left(px(left)).right(px(PAD_X)).h(px(2.)).rounded_full().bg(theme.colors.accent);
    if below {
        el.bottom(px(-1.))
    } else {
        el.top(px(-1.))
    }
}

/// Fading placeholder row rendered while a deleted or moved bullet collapses out.
pub fn outline_ghost_row(theme: &Theme, left: f32, line_h: f32, pad_v: f32, est_h: f32, progress: f32, plain_text: String) -> AnyElement {
    div()
        .w_full()
        .opacity(progress)
        .max_h(px(est_h * progress))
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
                        .w(px(outline_marker_width(&theme.content)))
                        .h(px(line_h))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().size(px(theme.content.len(6.))).rounded_full().bg(theme.colors.faint)),
                )
                .child(div().pl(px(OUTLINE_MARKER_GAP)).text_color(theme.colors.muted).child(plain_text)),
        )
        .into_any_element()
}

/// Floating drag ghost pill for one or more dragged outline bullets.
pub struct DragPreview {
    pub label: SharedString,
    pub count: usize,
    pub theme: Theme,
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
            .flex()
            .items_center()
            .gap_2()
            .child(self.label.clone())
            .when(self.count > 1, |d| {
                d.child(
                    div()
                        .px_1p5()
                        .py(px(1.))
                        .rounded_full()
                        .bg(self.theme.colors.accent.opacity(0.14))
                        .border_1()
                        .border_color(self.theme.colors.accent.opacity(0.35))
                        .text_size(self.theme.font_size.xs)
                        .text_color(self.theme.colors.accent)
                        .child(format!("+{}", self.count - 1)),
                )
            })
    }
}

/// Tooltip displaying the full parent path/title of an inline query hit.
pub struct QuerySourceTip {
    pub label: SharedString,
    pub width: f32,
}

impl QuerySourceTip {
    pub fn available_width(view: f32, pointer: f32, scale: f32) -> f32 {
        // Prefer the blank margin beside the reading column. At a window
        // edge GPUI can flip the tip to the other side of the pointer.
        let right = (view - pointer - 6.).max(0.);
        let room = if right >= 120. * scale { right } else { right.max(pointer - 6.) };
        room.min(320. * scale)
    }
}

fn source_tip_surface(width: f32, theme: &Theme) -> Div {
    div()
        .max_w(px(width))
        .px_2()
        .py_1()
        .rounded(theme.radius.sm)
        .bg(theme.colors.elevated)
        .border_1()
        .border_color(theme.colors.border)
        .font_family(theme.fonts.ui)
        .text_size(theme.font_size.caption)
        .line_height(px(18. * theme.ui_scale))
        .text_color(theme.colors.text)
}

impl Render for QuerySourceTip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        source_tip_surface(self.width, &cx.theme()).line_clamp(3).text_ellipsis().child(self.label.clone())
    }
}

struct MirrorSourceTip(QuerySourceTip);

impl Render for MirrorSourceTip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        source_tip_surface(self.0.width, &cx.theme()).child(self.0.label.clone())
    }
}

/// Right-justify a source path in its reserved slot, but only make the
/// printed label clickable. Keep the nearest page when the prefix overflows.
pub fn outline_mirror_source(
    theme: &Theme,
    id: gpui::ElementId,
    path: SharedString,
    full_path: SharedString,
    layout: super::MarkLayout,
    on_locate: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let scale = theme.ui_scale;
    let label = div()
        .id(id)
        .debug_selector(|| "mirror-source".into())
        .role(gpui::Role::Button)
        .aria_label(crate::i18n::t!("shortcut.mirror-source"))
        .aria_value(full_path.clone())
        .max_w(px(layout.source))
        .h(px(layout.line))
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_start()
        .text_size(theme.font_size.xs)
        .text_color(theme.colors.muted)
        .cursor_pointer()
        .hover(|s| s.text_color(theme.colors.link))
        .child(path)
        .tooltip(move |window, cx| {
            let width =
                QuerySourceTip::available_width(f32::from(window.viewport_size().width), f32::from(window.mouse_position().x), scale);
            cx.new(|_| MirrorSourceTip(QuerySourceTip { label: full_path.clone(), width })).into()
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |ev, window, cx| {
            cx.stop_propagation();
            on_locate(ev, window, cx);
        });
    div().flex_none().flex().justify_end().w(px(layout.source)).child(label).into_any_element()
}

/// Projection for the trailing source-parent column of an inline query hit row.
pub struct QuerySourceProps {
    pub owner_id: u64,
    pub label: SharedString,
    pub continued: bool,
    pub line_h: f32,
}

/// Renders the trailing parent source label (or vertical continuation tick) with
/// hover [`QuerySourceTip`].
pub fn outline_query_source_margin(theme: Theme, props: QuerySourceProps) -> AnyElement {
    query_source_margin(theme, props, false)
}

fn query_source_margin(theme: Theme, props: QuerySourceProps, joined: bool) -> AnyElement {
    let source = props.label;
    let res_line_h = props.line_h;
    div()
        .id(("query-source", props.owner_id))
        .role(gpui::Role::Label)
        .aria_value(source.clone())
        .flex_none()
        .flex()
        .items_center()
        .justify_end()
        .min_w_0()
        .max_w(relative(1. / 3.))
        .when(props.continued, |d| {
            // The rule spans the gap, but its hover target stays inside this row.
            // It sits flush with the right edge of the source label above it.
            let guide = if joined {
                div()
                    .absolute()
                    .right_0()
                    .top(px(-(QueryResults::GAP + 2. * QueryResults::ROW_PAD)))
                    .bottom_0()
                    .w(px(1.))
                    .bg(theme.colors.muted.opacity(0.30))
                    .group_hover("query-source", |s| s.bg(theme.colors.muted.opacity(0.55)))
            } else {
                div().w(px(1.)).h(px((res_line_h * 0.5).round())).bg(theme.colors.muted.opacity(0.55))
            };
            #[cfg(all(test, debug_assertions))]
            let guide = guide.id(("query-guide", props.owner_id)).debug_selector(move || format!("query-guide-{}", props.owner_id));
            d.relative().group("query-source").w(px(16.)).h(px(res_line_h)).child(guide)
        })
        .when(!props.continued, |d| {
            d.child(
                div()
                    .debug_selector(move || format!("query-label-{}", props.owner_id))
                    .min_w_0()
                    .max_w(px(140.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(theme.font_size.xs)
                    .line_height(px(res_line_h))
                    .text_color(theme.colors.muted)
                    .child(source.clone()),
            )
        })
        .tooltip(move |window, cx| {
            let width = QuerySourceTip::available_width(
                f32::from(window.viewport_size().width),
                f32::from(window.mouse_position().x),
                theme.ui_scale,
            );
            cx.new(|_| QuerySourceTip { label: source.clone(), width }).into()
        })
        .into_any_element()
}

/// Typed interaction intent emitted by [`outline_query_pagination`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryPaginationIntent {
    Prev,
    Next,
    ShowAll,
}

/// Projection for an inline query's pagination footer bar.
pub struct QueryPaginationProps {
    pub id_salt: usize,
    pub page: usize,
    pub page_count: usize,
    pub range_label: SharedString,
    pub prev_label: &'static str,
    pub next_label: &'static str,
    pub show_all_label: &'static str,
    pub width: f32,
    pub line_h: f32,
    pub row_pad: f32,
}

/// Renders the inline query pagination strip (`Prev`, range or `page/total`,
/// `Next`, `Show all`), switching to compact icons on narrow columns.
pub fn outline_query_pagination(
    theme: &Theme,
    props: QueryPaginationProps,
    on_intent: impl Fn(&QueryPaginationIntent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let has_prev = props.page > 0;
    let has_next = props.page + 1 < props.page_count;
    // One physical footer row even on a deeply indented phone.
    // Keep the full accessible names when the controls become icons.
    let compact = props.width < 336. * theme.ui_scale;
    let res_line_h = props.line_h;
    let on_intent: Rc<dyn Fn(&QueryPaginationIntent, &mut Window, &mut App)> = Rc::new(on_intent);

    let control = |name: &'static str, label: &'static str, glyph: &'static str, enabled: bool, intent: QueryPaginationIntent| {
        let ink = if enabled { theme.colors.link } else { theme.colors.faint };
        let on_click = Rc::clone(&on_intent);
        div()
            .id((name, props.id_salt))
            .debug_selector(move || format!("{name}-{}", props.id_salt))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .h(px(res_line_h))
            .px(px(4.))
            .rounded(theme.radius.sm)
            .text_size(theme.font_size.xs)
            .line_height(px(res_line_h))
            .text_color(ink)
            .whitespace_nowrap()
            .when(compact, |d| d.child(icon(glyph, SM, ink)))
            .when(!compact, |d| d.child(label))
            .when(enabled, |d| {
                d.role(gpui::Role::Button)
                    .aria_label(label)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.colors.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_click(&intent, window, cx);
                    })
            })
    };

    let prev_btn = control("query-prev", props.prev_label, "chevron-left", has_prev, QueryPaginationIntent::Prev);
    let next_btn = control("query-next", props.next_label, "chevron-right", has_next, QueryPaginationIntent::Next);
    let show_all_btn = control("query-more", props.show_all_label, "search", true, QueryPaginationIntent::ShowAll);

    div()
        .py(px(props.row_pad))
        .flex()
        .items_center()
        .gap(px(if compact { 2. } else { 4. }))
        .child(prev_btn)
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(theme.font_size.xs)
                .line_height(px(res_line_h))
                .text_color(theme.colors.muted)
                .child(if compact { format!("{}/{}", props.page + 1, props.page_count) } else { props.range_label.to_string() }),
        )
        .child(next_btn)
        .when(!compact, |d| {
            d.child(div().text_size(theme.font_size.xs).line_height(px(res_line_h)).text_color(theme.colors.faint).child("·"))
        })
        .child(show_all_btn)
        .into_any_element()
}

/// One hit projected by the host. The opaque target passes through unchanged;
/// the slot on this page is never used to resolve an action.
pub struct QueryHit<K> {
    pub target: K,
    pub id_salt: usize,
    pub todo: bool,
    pub completed: bool,
    pub snippet: SharedString,
    pub source: QuerySourceProps,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryResultIntent<K> {
    Locate(K),
    Toggle(K),
    Page(QueryPaginationIntent),
}

pub struct QueryResults {
    pub id_salt: usize,
    pub line_h: f32,
    pub empty_label: &'static str,
    pub pagination: Option<QueryPaginationProps>,
}

impl QueryResults {
    const TOP: f32 = 4.;
    const GAP: f32 = 2.;
    pub const ROW_PAD: f32 = 2.;

    /// The empty hint and the optional pagination strip each occupy one row.
    pub fn height(result_count: usize, has_footer: bool, line_h: f32) -> f32 {
        let rows = result_count.max(1) + usize::from(has_footer);
        Self::TOP + rows as f32 * (line_h + 2. * Self::ROW_PAD) + (rows - 1) as f32 * Self::GAP
    }

    /// Consume only this page's hits in one pass. The margin belongs to
    /// the row's click target; only the checkbox consumes its own click.
    pub fn paint<K: Copy + 'static>(
        self,
        theme: &Theme,
        hits: impl ExactSizeIterator<Item = QueryHit<K>>,
        on_intent: impl Fn(&QueryResultIntent<K>, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let mut rows = Vec::with_capacity(hits.len().max(1));
        let on_intent = Rc::new(on_intent);
        let card = self.id_salt;
        for (slot, hit) in hits.enumerate() {
            let target = hit.target;
            let key = card ^ hit.id_salt;
            let marker_id = ("query-hit-cb", key).into();
            let marker = super::outline_query_hit_marker(theme, marker_id, hit.todo, hit.completed, self.line_h, hit.snippet.clone());
            let marker = if hit.todo {
                let toggle = Rc::clone(&on_intent);
                marker
                    .debug_selector(move || format!("query-box-{card}-{slot}"))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        toggle(&QueryResultIntent::Toggle(target), window, cx);
                    })
            } else {
                marker
            };
            // The host identifies adjacent parents, even when their titles are identical.
            // Each rule fills its own text line, so a run never reaches the pagination strip.
            let source = query_source_margin(*theme, hit.source, true);
            let locate = Rc::clone(&on_intent);
            rows.push(
                super::outline_query_hit_row(
                    theme,
                    ("query-hit", key).into(),
                    hit.completed,
                    self.line_h,
                    Self::ROW_PAD,
                    marker.into_any_element(),
                    hit.snippet,
                    source,
                )
                .debug_selector(move || format!("query-row-{card}-{slot}"))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    locate(&QueryResultIntent::Locate(target), window, cx);
                })
                .into_any_element(),
            );
        }
        if rows.is_empty() {
            rows.push(super::outline_query_empty(theme, self.line_h, Self::ROW_PAD, self.empty_label));
        }
        let footer = self.pagination.map(|props| {
            outline_query_pagination(theme, props, move |intent, window, cx| on_intent(&QueryResultIntent::Page(*intent), window, cx))
        });
        super::outline_query_results_container(theme, Self::TOP, Self::GAP, rows, footer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Refineable, Style};

    #[cfg(all(debug_assertions, not(target_family = "wasm")))]
    #[gpui::test]
    fn query_source_guide_joins_only_adjacent_hits_and_lines_up_with_their_label(cx: &mut gpui::TestAppContext) {
        struct Probe(f32);
        impl Render for Probe {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let line_h = self.0;
                let card = QueryResults { id_salt: 1, line_h, empty_label: "", pagination: None };
                // Two different parents with the same name; the second run ends at the page edge.
                let hits = [false, true, true, false, true].into_iter().enumerate().map(|(slot, continued)| QueryHit {
                    target: slot,
                    id_salt: slot,
                    todo: false,
                    completed: false,
                    snippet: "任务".into(),
                    source: QuerySourceProps { owner_id: slot as u64, label: "快速上手".into(), continued, line_h },
                });
                card.paint(&Theme::light(), hits, |_, _, _| {})
            }
        }

        let (view, cx) = cx.add_window_view(|_, _| Probe(20.));
        for h in [16., 20., 32.] {
            view.update(cx, |probe, cx| {
                probe.0 = h;
                cx.notify();
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let first = cx.debug_bounds("query-row-1-0").unwrap();
            let middle = cx.debug_bounds("query-guide-1").unwrap();
            let end = cx.debug_bounds("query-guide-2").unwrap();
            let next = cx.debug_bounds("query-row-1-3").unwrap();
            let last = cx.debug_bounds("query-guide-4").unwrap();
            assert_eq!(middle.size.width, px(1.));
            assert_eq!(middle.left(), end.left());
            assert_eq!(middle.top(), first.bottom() - px(QueryResults::ROW_PAD));
            assert_eq!(middle.bottom(), end.top());
            assert_eq!(end.right(), cx.debug_bounds("query-label-0").unwrap().right());
            assert_eq!(end.bottom(), cx.debug_bounds("query-row-1-2").unwrap().bottom() - px(QueryResults::ROW_PAD));
            assert!(cx.debug_bounds("query-guide-3").is_none());
            assert_eq!(last.top(), next.bottom() - px(QueryResults::ROW_PAD));
            assert_eq!(last.bottom(), cx.debug_bounds("query-row-1-4").unwrap().bottom() - px(QueryResults::ROW_PAD));
        }
    }

    #[test]
    fn query_source_tip_prefers_the_desktop_margin_but_can_flip_at_the_edge() {
        assert_eq!(QuerySourceTip::available_width(1280., 1095., 1.), 179.);
        assert_eq!(QuerySourceTip::available_width(1440., 1175., 1.), 259.);
        assert_eq!(QuerySourceTip::available_width(1280., 1215., 1.), 320.);
        assert_eq!(QuerySourceTip::available_width(320., 298., 1.4), 292.);
    }

    #[test]
    fn drop_indicator_anchors_to_top_or_bottom_edge() {
        let theme = Theme::light();
        let mut above_style = Style::default();
        above_style.refine(outline_drop_indicator(&theme, 44., false).style());
        assert_eq!(above_style.inset.top, px(-1.).into());
        assert_eq!(above_style.inset.left, px(44.).into());

        let mut below_style = Style::default();
        below_style.refine(outline_drop_indicator(&theme, 68., true).style());
        assert_eq!(below_style.inset.bottom, px(-1.).into());
        assert_eq!(below_style.inset.left, px(68.).into());
    }
}
