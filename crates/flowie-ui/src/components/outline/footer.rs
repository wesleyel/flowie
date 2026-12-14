//! Display-only outline page footer and margin-mark chrome: [`MarkLayout`],
//! reference-count chip, template badges, and [`OutlineFooter`] (backlinks and
//! mirrors sections, Show more paging trigger, and trailing click-to-append area).
//!
//! Hosts own backlink/mirror caches, template registries, and pagination state;
//! this module renders projections and emits typed intents.

use std::rc::Rc;

use gpui::{div, prelude::*, px, AnyElement, App, ElementId, FontWeight, MouseButton, SharedString, Stateful, Window};

use super::PAD_X;
use crate::ui::icons::{icon, SM};
use crate::ui::theme::Theme;

/// Margin-mark rail geometry shared between height prediction and row rendering.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MarkLayout {
    pub text_width: f32,
    pub template: f32,
    pub links: f32,
    pub source: f32,
    pub line: f32,
    pub below: bool,
    pub split: bool,
    pub spare: f32,
}

impl MarkLayout {
    pub const GAP: f32 = 6.;
    pub const TOP: f32 = 2.;

    pub fn body_height(self, body: f32, minimum: f32) -> f32 {
        (body + self.spare).max(minimum)
    }

    pub fn measure(has_template: bool, references: usize, width: f32, theme: &Theme, line_h: f32, caption: bool) -> Self {
        Self::measure_with_source(has_template, references, false, width, theme, line_h, caption)
    }

    /// Give a mirror a stable right margin, never more than a quarter of a
    /// wide row. Narrow rows keep their full text width and put marks below.
    pub fn measure_with_source(
        has_template: bool,
        references: usize,
        has_source: bool,
        width: f32,
        theme: &Theme,
        line_h: f32,
        caption: bool,
    ) -> Self {
        let mut plan = Self { text_width: width, ..Default::default() };
        if !has_template && references == 0 && !has_source {
            return plan;
        }
        let k = theme.ui_scale;
        plan.line = (20. * k).round().max(18.);
        let both = has_template && references > 0;
        let gap = if both { Self::GAP } else { 0. };
        let reserve = if has_template { (140. * k).round() } else { 0. };
        if references > 0 {
            // Keep two- and three-digit counts stable as backlinks change.
            let digits = (references.ilog10() + 1).max(3);
            plan.links = ((26. + 8. * digits as f32) * k).ceil().min(width);
        }
        let other = reserve + gap + plan.links;
        let source_gap = if has_source && other > 0. { Self::GAP } else { 0. };
        if has_source {
            plan.source = (width * 0.25).min(240. * k).floor();
        }
        let rail = other + source_gap + plan.source;
        // Never narrow the note, query results, or an image to make room
        // for metadata. A caption can be entirely absent and still have a rail.
        plan.below = caption || line_h < plan.line || width - rail - Self::GAP < (16. * theme.content.body.size).max(304.);
        plan.split = both && width - plan.links - gap < (46. * k).round();
        if plan.below {
            if has_source {
                // Keep the terminal page name legible next to template and link marks.
                let remaining = width - other - source_gap;
                plan.split |= other > 0. && remaining < 80. * k;
                plan.source = (320. * k).min(if plan.split { width } else { remaining }).max(0.);
            }
            let rows = if plan.split { usize::from(has_template) + usize::from(references > 0) + usize::from(has_source) } else { 1 };
            plan.spare = (Self::TOP + plan.line) * rows as f32;
        } else {
            plan.text_width -= rail + Self::GAP;
        }
        plan.template = reserve.min(if plan.split { width } else { width - gap - plan.links }).max(0.);
        plan
    }
}

/// Typed interaction intent emitted by template badges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateBadgeIntent {
    Open,
}

/// Projection for a row margin-rail template badge.
pub struct RowTemplateBadgeProps {
    pub id: ElementId,
    pub title: SharedString,
    pub abbr: Option<SharedString>,
    pub width: f32,
    pub line_h: f32,
}

/// Renders a compact template badge inside a row's margin rail.
pub fn outline_row_template_badge(
    theme: &Theme,
    props: RowTemplateBadgeProps,
    on_intent: impl Fn(&TemplateBadgeIntent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let abbr = props.abbr.as_deref().unwrap_or("");
    let label = if abbr.is_empty() { props.title.to_string() } else { format!("{} · /{abbr}", props.title) };
    let shown = if !abbr.is_empty() && props.width < 112. * theme.ui_scale { format!("/{abbr}") } else { label.clone() };
    div()
        .id(props.id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .flex_none()
        .w(px(props.width))
        .h(px(props.line_h))
        .text_size(theme.font_size.xs)
        .text_color(theme.colors.muted)
        .cursor_pointer()
        .rounded_sm()
        .hover(|s| s.bg(theme.colors.hover).text_color(theme.colors.text))
        .child(div().w_full().truncate().child(shown))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_intent(&TemplateBadgeIntent::Open, window, cx);
        })
        .into_any_element()
}

/// Projection for a zoomed page title's template badge pill.
pub struct TitleTemplateBadgeProps {
    pub id: ElementId,
    pub label: SharedString,
}

/// Renders the template badge beside a zoomed page title.
pub fn outline_title_template_badge(
    theme: &Theme,
    props: TitleTemplateBadgeProps,
    on_intent: impl Fn(&TemplateBadgeIntent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(props.id)
        .flex_none()
        .ml_2()
        .px(px(6.))
        .py(px(1.))
        .rounded_sm()
        .bg(theme.colors.code_bg)
        .text_color(theme.colors.muted)
        .text_size(theme.font_size.xs)
        .line_height(px(16.))
        .cursor_pointer()
        .hover(|s| s.bg(theme.colors.hover).text_color(theme.colors.text))
        .child(props.label)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_intent(&TemplateBadgeIntent::Open, window, cx);
        })
        .into_any_element()
}

/// Projection for a reference-count chip in a row margin rail, page title, or top bar.
pub struct ReferenceChipProps {
    pub id: ElementId,
    pub count: usize,
    pub open: bool,
    pub layout: Option<MarkLayout>,
}

/// Renders the reference-count chip (`Stateful<Div>` so hosts can attach either
/// hover popovers or direct click handlers).
pub fn outline_reference_chip(theme: &Theme, props: ReferenceChipProps) -> Stateful<gpui::Div> {
    let fg = if props.open { theme.colors.link } else { theme.colors.muted };
    div()
        .id(props.id)
        .group("ref-count")
        .flex_none()
        .when(props.layout.is_none(), |el| el.ml_2().px_1())
        .when_some(props.layout, |el, plan| el.w(px(plan.links)).h(px(plan.line)).justify_center())
        .rounded_sm()
        .flex()
        .items_center()
        .gap_1()
        .text_size(if props.layout.is_some() { theme.font_size.caption } else { px(12.) })
        .text_color(fg)
        .when(props.open, |d| d.bg(theme.colors.hover))
        .cursor_pointer()
        .hover(|s| s.bg(theme.colors.hover).text_color(theme.colors.link))
        .when(props.layout.is_none_or(|p| p.links >= 44. * theme.ui_scale), |el| {
            el.child(icon("link", SM, fg).group_hover("ref-count", |s| s.text_color(theme.colors.link)))
        })
        .child(props.count.to_string())
}

/// Container that lays out optional row template badge and reference-count chip
/// according to [`MarkLayout`].
pub fn outline_row_marks_strip(
    theme: &Theme,
    layout: MarkLayout,
    template_badge: Option<AnyElement>,
    reference_chip: Option<AnyElement>,
) -> AnyElement {
    outline_row_marks_with_source(theme, layout, template_badge, reference_chip, None)
}

pub fn outline_row_marks_with_source(
    theme: &Theme,
    layout: MarkLayout,
    template_badge: Option<AnyElement>,
    reference_chip: Option<AnyElement>,
    source: Option<AnyElement>,
) -> AnyElement {
    div()
        .flex_none()
        .flex()
        .items_start()
        .when(layout.below && source.is_some(), |el| el.w_full().justify_end().when(layout.split, |el| el.items_end()))
        .font_family(theme.fonts.ui)
        .font_weight(FontWeight::NORMAL)
        .line_height(px(layout.line))
        .when(layout.below, |el| el.mt(px(MarkLayout::TOP)))
        .when(!layout.below, |el| el.ml(px(MarkLayout::GAP)))
        .when(layout.split, |el| el.flex_col().gap(px(MarkLayout::TOP)))
        .when(!layout.split, |el| el.gap(px(MarkLayout::GAP)))
        .children(template_badge)
        .children(reference_chip)
        .children(source)
        .into_any_element()
}

/// Minimum height of the page footer below the bullet list, accounting for
/// empty outlines and typewriter scroll room.
pub fn footer_min_height(viewport_h: f32, display_empty: bool, typewriter_mode: bool) -> f32 {
    let base = if display_empty { (viewport_h - 160.).max(240.) } else { 240. };
    if typewriter_mode {
        base.max((viewport_h * 0.55).max(240.))
    } else {
        base
    }
}

/// Discriminates the backlinks and mirrors sections inside [`OutlineFooter`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FooterSectionKind {
    Links,
    Mirrors,
}

/// Typed interaction intent emitted by [`OutlineFooter`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutlineFooterIntent {
    ShowMore(FooterSectionKind),
    AppendAndEdit,
}

/// Projection of a single footer section ("Linked from" or "Mirrored in").
pub struct FooterSectionView {
    pub kind: FooterSectionKind,
    pub title: SharedString,
    pub total_count: usize,
    pub show_more_label: Option<SharedString>,
    pub groups: Vec<AnyElement>,
}

/// Display-only outline page footer: optional backlinks/mirrors sections with
/// Show more buttons plus the trailing click-to-append region.
pub struct OutlineFooter {
    pub sections: Vec<FooterSectionView>,
    pub inset: f32,
    pub min_height: f32,
    pub compact_capture: bool,
}

impl OutlineFooter {
    pub fn paint(self, theme: &Theme, on_intent: impl Fn(&OutlineFooterIntent, &mut Window, &mut App) + 'static) -> AnyElement {
        let on_intent: Rc<dyn Fn(&OutlineFooterIntent, &mut Window, &mut App)> = Rc::new(on_intent);
        if self.compact_capture {
            return div()
                .id("footer")
                .w_full()
                .h(px(16.))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    on_intent(&OutlineFooterIntent::AppendAndEdit, window, cx);
                })
                .into_any_element();
        }

        let inset = self.inset;
        let mut section_els = Vec::new();
        for section in self.sections {
            section_els.push(
                div()
                    .pl(px(inset))
                    .pr(px(PAD_X))
                    .pt_4()
                    .pb_1()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .text_size(theme.font_size.body)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.colors.text)
                    .child(section.title)
                    .child(
                        div()
                            .text_size(theme.font_size.caption)
                            .font_weight(FontWeight::NORMAL)
                            .text_color(theme.colors.muted)
                            .child(section.total_count.to_string()),
                    )
                    .into_any_element(),
            );
            section_els.extend(section.groups);
            if let Some(label) = section.show_more_label {
                let kind = section.kind;
                let on_more = Rc::clone(&on_intent);
                section_els.push(
                    div()
                        .id(match kind {
                            FooterSectionKind::Mirrors => "footer-more-mirrors",
                            FooterSectionKind::Links => "footer-more-links",
                        })
                        .mt_1()
                        .ml(px(inset - 4.))
                        .mr(px(PAD_X))
                        .px(px(4.))
                        .rounded_sm()
                        .cursor_pointer()
                        .text_size(theme.font_size.caption)
                        .text_color(theme.colors.link)
                        .hover(|s| s.bg(theme.colors.hover))
                        .child(label)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_more(&OutlineFooterIntent::ShowMore(kind), window, cx);
                        })
                        .into_any_element(),
                );
            }
        }

        let backlinks_block = (!section_els.is_empty()).then(|| {
            div()
                .mt_3()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().ml(px(inset)).mr(px(PAD_X)).h(px(1.)).bg(theme.colors.divider))
                .children(section_els)
        });
        let on_append = on_intent;
        div()
            .id("footer")
            .w_full()
            .min_h(px(self.min_height))
            .flex()
            .flex_col()
            .children(backlinks_block)
            .child(div().flex_1().min_h(px((self.min_height - 40.).max(200.))))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                on_append(&OutlineFooterIntent::AppendAndEdit, window, cx);
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::outline::{outline_marker_width, OutlineGrid, OUTLINE_MARKER_GAP};
    use crate::ui::theme::ContentMetrics;

    #[test]
    fn margin_rail_keeps_the_text_column_and_unbroken_two_digit_counts() {
        for (column, depth) in [(320., 6), (390., 5), (320., 0), (390., 0)] {
            for size in [15., 24.] {
                let mut theme = Theme::light();
                theme.content = ContentMetrics::from_base(size);
                theme.ui_scale = 18. / 13.;
                let grid = OutlineGrid::new(column, &theme.content);
                let width = (column - grid.row_left(depth) - outline_marker_width(&theme.content) - OUTLINE_MARKER_GAP - PAD_X).max(60.);
                let plan = MarkLayout::measure(true, 12, width, &theme, theme.content.body.line_height, false);
                assert!(plan.below);
                assert_eq!(plan.text_width, width);
                assert!(plan.links >= 44. * theme.ui_scale);
                assert!(plan.template > 0. && plan.template <= width);
                if !plan.split {
                    assert!(plan.template + MarkLayout::GAP + plan.links <= width);
                }
                assert_eq!(plan.spare, (plan.line + MarkLayout::TOP) * if plan.split { 2. } else { 1. });
            }
        }
        let wide = MarkLayout::measure(true, 12, 900., &Theme::light(), 24., false);
        assert!(!wide.below);
        assert_eq!(wide.text_width + 2. * MarkLayout::GAP + wide.template + wide.links, 900.);
        assert_eq!(wide.spare, 0.);
    }

    #[test]
    fn mirror_source_rail_preserves_body_and_accounts_for_every_stacked_mark() {
        let theme = Theme::light();
        for width in [960., 1440.] {
            let rail = MarkLayout::measure_with_source(true, 12, true, width, &theme, 24., false);
            assert!(!rail.below && !rail.split);
            assert!(rail.source <= 240.);
            assert_eq!(rail.text_width + rail.template + rail.links + rail.source + 3. * MarkLayout::GAP, width);
            assert_eq!(rail.spare, 0.);
        }
        for (width, template, links, lines) in [(960., true, 12, 1.), (320., false, 0, 1.), (104., false, 12, 2.), (88., true, 12, 3.)] {
            let rail = MarkLayout::measure_with_source(template, links, true, width, &theme, 24., width == 960.);
            assert!(rail.below && rail.source > 0. && rail.source <= width);
            assert_eq!(rail.text_width, width);
            assert_eq!(rail.spare, (rail.line + MarkLayout::TOP) * lines);
        }
    }

    #[test]
    fn margin_rail_is_real_height_even_without_an_image_caption() {
        let theme = Theme::light();
        let image = 140. + 6.;
        let empty = MarkLayout::measure(false, 0, 900., &theme, 24., true);
        let labels = MarkLayout::measure(false, 12, 900., &theme, 24., true);
        assert_eq!(empty.body_height(image, 24.), image);
        assert!(labels.below);
        assert_eq!(labels.body_height(image, 24.), image + MarkLayout::TOP + labels.line);
        assert_eq!(labels.body_height(image + 40., 24.), image + 40. + MarkLayout::TOP + labels.line);
        assert_eq!(labels.text_width, 900.);
    }

    #[test]
    fn footer_min_height_expands_for_empty_and_typewriter_modes() {
        assert_eq!(footer_min_height(800., false, false), 240.);
        assert!((footer_min_height(800., false, true) - 440.).abs() < 0.1);
        assert_eq!(footer_min_height(800., true, false), 640.);
    }
}
