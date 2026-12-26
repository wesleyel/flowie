//! Display-only command and destination palette. The caller owns the input,
//! query, virtual list and selection. A click echoes the rendered row's token.
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, App, Entity, FontWeight, Hsla, MouseButton, Pixels, ScrollHandle, Size,
    UniformListScrollHandle, Window,
};
use unicode_segmentation::UnicodeSegmentation;

use super::outline::header::HistoryTip;
use super::search::{command_title_excerpt, find_match_ranges, match_line, title_column_budget, MatchInk, SearchResultRow};
use super::{Button, Icon, IconButton, Overline, PaperRow, ScrollArea, Sheet, Shortcut, TextField, VisualIcon, VisualIconSlot};
use crate::platform;
use crate::ui::icons::{MD, SM};
use crate::ui::styled::{h_flex, StyledExt};
use crate::ui::theme::{ActiveTheme, ControlSize, Theme};

/// Star toggle state for saving or removing a search query from the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveSearchAction {
    pub saved: bool,
    pub label: &'static str,
}

/// The owner validates a pick against its current results before committing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteIntent {
    Pick { position: usize, revision: u64 },
    ToggleSaveSearch,
    ToggleSavedSearchRow { position: usize, revision: u64 },
    Switch,
    Dismiss,
    Focus,
}

const ROW_HEIGHT: f32 = 46.;

/// The occupied slot also tells search rows where to reserve path space.
#[derive(Default)]
pub(super) struct PaletteShortcut {
    pub(super) second_line: Option<AnyElement>,
    pub(super) trailing: Option<AnyElement>,
}

/// Size the sheet in complete result lines. Keep both the query and the mode
/// control outside the scroller, even with a software keyboard or large type.
#[derive(Clone, Copy)]
pub struct PaletteLayout {
    top: Pixels,
    width: Pixels,
    inset: Pixels,
    bar: Pixels,
    input: Pixels,
    row: Pixels,
    rows: usize,
    stacked: bool,
    key_limit: Pixels,
}

impl PaletteLayout {
    pub fn measure(view: Size<Pixels>, scale: f32) -> Self {
        let w = f32::from(view.width);
        let h = f32::from(view.height);
        let compact = h < 420. * scale;
        let edges = if w < 420. { 8. } else { 16. };
        let width = (w - 2. * edges).max(0.).min((576. * scale).round());
        let stacked = width < 448. * scale;
        let top = if compact { 8. } else { (h / 9.).round().min(96.) };
        let inset = ((if stacked { 6. } else { 9. }) * scale).round();
        let bar = (29. * scale).round();
        let input = ((if compact { 34. } else { 42. }) * scale).round();
        let row = ((if compact { 42. } else { ROW_HEIGHT }) * scale).round();
        // Outer strokes, rule, gap below it and top/bottom padding.
        let chrome = top + 2. * inset + bar + input + 3. + 4. + 8.;
        let rows = ((h - chrome) / row).floor().clamp(1., 11.) as usize;
        Self {
            top: px(top),
            width: px(width),
            inset: px(inset),
            bar: px(bar),
            input: px(input),
            row: px(row),
            rows,
            stacked,
            key_limit: px(width * if stacked { 0.49 } else { 0.36 }),
        }
    }

    /// A full page of result rows, independent of the current query's length.
    pub fn page_rows(self) -> usize {
        self.rows
    }

    /// One non-interactive line for status, otherwise only the rows that fit.
    pub fn results_height(self, count: usize) -> Pixels {
        self.row * count.max(1).min(self.page_rows()) as f32
    }

    pub fn width(self) -> Pixels {
        self.width
    }

    pub fn row_height(self) -> Pixels {
        self.row
    }

    pub fn is_stacked(self) -> bool {
        self.stacked
    }

    pub fn key_limit(self) -> Pixels {
        self.key_limit
    }

    /// Use platform glyphs beside the title, or compact text beside the detail.
    /// Each row supplies its own ink, including disabled and selected states.
    pub(super) fn shortcut(self, stroke: Option<&str>, ink: Hsla, theme: &Theme) -> PaletteShortcut {
        let Some(stroke) = stroke else { return PaletteShortcut::default() };
        let slot = div().flex_none().max_w(self.key_limit);
        if self.stacked {
            let text = slot.truncate_line().text_size(theme.font_size.xs).text_color(ink).child(platform::key_text(stroke));
            PaletteShortcut { second_line: Some(text.into_any_element()), trailing: None }
        } else {
            let keys = slot.overflow_hidden().font_weight(FontWeight::NORMAL).child(Shortcut::new(stroke.to_owned(), ink));
            PaletteShortcut { second_line: None, trailing: Some(keys.into_any_element()) }
        }
    }

    pub fn status_line(self, message: &'static str, cx: &App) -> AnyElement {
        let theme = cx.theme();
        h_flex()
            .h(self.row)
            .w_full()
            .px_3()
            .text_color(theme.colors.muted)
            .text_size(theme.font_size.caption)
            .child(div().truncate_line().child(message))
            .into_any_element()
    }

    /// Virtualized palette result viewport: renders `status` on an empty or
    /// pending result set, or paints only the visible slice inside a
    /// fixed-height [`ScrollArea`].
    pub fn results_list(
        self,
        list_id: &'static str,
        scroll_id: &'static str,
        count: usize,
        status: Option<&'static str>,
        list_scroll: &UniformListScrollHandle,
        scroll: &ScrollHandle,
        paint_slice: impl Fn(Range<usize>, PaletteLayout, &mut Window, &mut App) -> Vec<AnyElement> + 'static,
    ) -> ScrollArea {
        let height = self.results_height(count);
        let list = uniform_list(list_id, count.max(1), move |visible, window, cx| {
            if let Some(message) = status {
                return visible.map(|_| self.status_line(message, cx)).collect();
            }
            paint_slice(visible, self, window, cx)
        })
        .absolute()
        .inset_0()
        .track_scroll(list_scroll);
        ScrollArea::new(scroll_id, scroll, list).flex_none().h(height)
    }
}

/// Localized copy and display state only. No catalog, search operation or field
/// subscription is created by the sheet.
pub struct PaletteSheet {
    pub title: &'static str,
    pub switch_label: Option<&'static str>,
    pub input_icon: VisualIcon,
    pub save_search: Option<SaveSearchAction>,
    pub selected: usize,
    pub count: usize,
}

impl PaletteSheet {
    fn position(&self, layout: PaletteLayout, scale: f32) -> Option<String> {
        (self.count > 1 && (self.switch_label.is_none() || layout.width > px(330. * scale)))
            .then(|| format!("{} / {}", self.selected + 1, self.count))
    }

    pub fn paint(
        self,
        layout: PaletteLayout,
        field: Entity<TextField>,
        results: ScrollArea,
        cx: &App,
        on_intent: impl Fn(&PaletteIntent, &mut Window, &mut App) + 'static,
    ) -> Sheet {
        let theme = cx.theme();
        let focus = Rc::new(on_intent);
        let dismiss = focus.clone();
        let header = h_flex()
            .flex_none()
            .h(layout.bar)
            .pl(px(9. * theme.ui_scale))
            .gap_1()
            .child(Overline::new(self.title).truncate_line().text_size(theme.font_size.caption))
            .when_some(self.position(layout, theme.ui_scale), |bar, position| {
                bar.child(div().truncate_line().pl_1().text_size(theme.font_size.xs).text_color(theme.colors.muted).child(position))
            })
            .child(div().flex_1())
            .when_some(self.switch_label, |bar, switch| {
                let toggle = focus.clone();
                bar.child(
                    Button::plain("palette-switch-mode", switch)
                        .control_size(ControlSize::Medium)
                        .text_size(theme.font_size.caption)
                        .text_color(theme.colors.accent)
                        .on_click(move |_, window, cx| toggle(&PaletteIntent::Switch, window, cx)),
                )
            })
            .child(IconButton::tool("palette-dismiss", "x").on_click(move |_, window, cx| dismiss(&PaletteIntent::Dismiss, window, cx)));
        let save_cb = focus.clone();
        let input = h_flex()
            .flex_none()
            .h(layout.input)
            .px(px(9. * theme.ui_scale))
            .gap(px(7. * theme.ui_scale))
            .text_size(if layout.stacked { theme.font_size.body } else { theme.font_size.heading })
            .cursor_text()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| focus(&PaletteIntent::Focus, window, cx))
            .child(VisualIconSlot::new(self.input_icon).size(MD).color(theme.colors.accent))
            .child(div().flex_1().min_w_0().child(field))
            .when_some(self.save_search, |row, save| {
                let toggle = save_cb.clone();
                let tip: gpui::SharedString = save.label.into();
                row.child(
                    div()
                        .id("palette-save-search-wrap")
                        .flex_none()
                        .role(gpui::Role::Button)
                        .aria_label(save.label)
                        .tooltip(move |_, cx| {
                            let text = tip.clone();
                            cx.new(|_| HistoryTip(text)).into()
                        })
                        .child(
                            IconButton::tool("palette-save-search", "star")
                                .color(if save.saved { theme.colors.star } else { theme.colors.muted })
                                .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    toggle(&PaletteIntent::ToggleSaveSearch, window, cx);
                                }),
                        ),
                )
            });
        Sheet::new("palette-card")
            .v_flex()
            .mt(layout.top)
            .w(layout.width)
            .p(layout.inset)
            .child(header)
            .child(input)
            .child(div().flex_none().h(px(1.)).mx(layout.inset).mb(px(4.)).bg(theme.colors.divider))
            .child(results)
    }
}

#[derive(Clone, Copy)]
pub enum LineKind {
    Caption,
    Path { starred: bool },
}

/// Borrow only display strings from a visible item, never its action or model.
pub struct CommandLine<'a> {
    pub position: usize,
    pub revision: u64,
    pub active: bool,
    pub disabled: bool,
    pub checked: bool,
    pub kind: LineKind,
    pub icon: VisualIcon,
    pub label: &'a str,
    pub detail: &'a str,
    pub shortcut: Option<&'a str>,
}

impl CommandLine<'_> {
    pub fn paint(self, layout: PaletteLayout, cx: &App, on_intent: impl Fn(&PaletteIntent, &mut Window, &mut App) + 'static) -> AnyElement {
        self.paint_matching(layout, &[], cx, on_intent)
    }

    fn paint_matching(
        self,
        layout: PaletteLayout,
        terms: &[String],
        cx: &App,
        on_intent: impl Fn(&PaletteIntent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let Self { position, revision, active, .. } = self;
        let theme = cx.theme();
        let terms: &[String] = if self.disabled { &[] } else { terms };
        let paint = MatchInk::resolve(theme, active, self.disabled);
        let colors = theme.colors;
        let quiet = paint.quiet;
        let ink = match (self.disabled, active, self.kind) {
            (true, _, _) => colors.faint,
            (_, true, _) => colors.accent,
            (_, _, LineKind::Path { starred: true }) => colors.star,
            _ => colors.muted,
        };
        let keys = layout.shortcut(self.shortcut, quiet, &theme);
        let columns = title_column_budget(layout, &theme, &keys, self.checked);
        let (title_text, title_hits) = command_title_excerpt(preview(self.label), terms, columns);
        let title = h_flex()
            .min_w_0()
            .gap_1()
            .line_height(px((19. * theme.ui_scale).round()))
            .child(match_line(title_text, title_hits, paint.hit))
            .when(self.checked, |line| line.child(Icon::new("check").size(SM).color(ink)));

        let label = div().v_flex().flex_1().min_w_0().child(title).when(!self.detail.is_empty() || keys.second_line.is_some(), |body| {
            let detail = match self.kind {
                LineKind::Path { .. } => trail(self.detail, layout.stacked),
                _ => preview(self.detail),
            };
            let hits = find_match_ranges(&detail, terms);
            body.child(
                h_flex()
                    .min_w_0()
                    .gap_1()
                    .text_size(theme.font_size.caption)
                    .font_weight(FontWeight::NORMAL)
                    .line_height(px((16. * theme.ui_scale).round()))
                    .text_color(quiet)
                    .child(match_line(detail, hits, paint.hit).flex_1())
                    .children(keys.second_line),
            )
        });
        // GPUI retains a press by element id until release. A replacement
        // result at this position must not inherit a previous query's press.
        let mut row_id = [0u8; 20];
        row_id[..4].copy_from_slice(b"palt");
        row_id[4..12].copy_from_slice(&revision.to_le_bytes());
        row_id[12..].copy_from_slice(&(position as u64).to_le_bytes());
        PaperRow::new(row_id, active)
            .disabled(self.disabled)
            .h(layout.row)
            .w_full()
            .child(VisualIconSlot::new(self.icon).size(MD).color(ink).dimmed(self.disabled))
            .child(label)
            .children(keys.trailing)
            .on_click(move |_, window, cx| on_intent(&PaletteIntent::Pick { position, revision }, window, cx))
            .into_any_element()
    }
}

/// Borrowed display projection of one visible row in a palette result list:
/// either a command action row or an outline/query search result row.
pub enum PaletteRow<'a> {
    Command(CommandLine<'a>),
    Search(SearchResultRow<'a>),
}

impl PaletteRow<'_> {
    pub fn paint(self, layout: PaletteLayout, cx: &App, on_intent: impl Fn(&PaletteIntent, &mut Window, &mut App) + 'static) -> AnyElement {
        self.paint_with_command_terms(layout, &[], cx, on_intent)
    }

    /// Only the command branch receives these terms. Search rows already carry
    /// their own query, including intentionally unmarked create/search actions.
    pub fn paint_with_command_terms(
        self,
        layout: PaletteLayout,
        terms: &[String],
        cx: &App,
        on_intent: impl Fn(&PaletteIntent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        match self {
            Self::Command(line) => line.paint_matching(layout, terms, cx, on_intent),
            Self::Search(row) => row.paint(layout, cx, on_intent),
        }
    }
}

// Bound shaping work even for pasted paragraphs, without changing the actual
// label, search corpus or destination held by the owner.
fn preview(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    match line.grapheme_indices(true).nth(120) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line.to_owned(),
    }
}

// Prefer the immediate parent when two destinations have the same name.
fn trail(path: &str, narrow: bool) -> String {
    if let Some((prefix, parent)) = path.rsplit_once(" › ") {
        if narrow || prefix.chars().nth(34).is_some() {
            return format!("… › {}", preview(parent));
        }
    }
    preview(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_deep_hit_keeps_the_match_and_the_next_wide_cluster_in_the_title_lane() {
        use crate::components::search::{command_result_label, display_columns, path_column_budget};
        use crate::ui::theme::{ThemeOptions, ThemeRegistry};

        let terms = ["归档".to_owned()];
        for (width, ui_size) in [(1280., 13), (360., 16), (320., 18)] {
            let theme = ThemeRegistry::builtin().resolve(&ThemeOptions { ui_size, ..Default::default() });
            let layout = PaletteLayout::measure(gpui::size(px(width), px(640.)), theme.ui_scale);
            let keys = layout.shortcut(Some("cmd-alt-8"), theme.colors.muted, &theme);
            let columns = title_column_budget(layout, &theme, &keys, false);
            assert_eq!(columns, path_column_budget(layout, &theme, keys.trailing.is_some()) * 3 / 4);
            for cluster in ["文", "👨‍👩‍👧‍👦"] {
                for tail in ["甲", "乙"] {
                    // Isolate the title lane: even a query-centered app projection can be too long.
                    let raw = format!("{}季度归档{tail}", cluster.repeat(132));
                    let label = command_result_label(&raw, &terms);
                    let (text, hits) = command_title_excerpt(preview(&label), &terms, columns);
                    assert_eq!(hits.len(), 1);
                    let hit = hits[0].clone();
                    assert_eq!(&text[hit.clone()], "归档");
                    assert_eq!(&text[hit.end..], tail);
                    assert!(display_columns(&text) <= columns, "{width}px at {ui_size}: {text} does not fit {columns} columns");
                    let prefix = text[..hit.start].trim_start_matches('…').trim_end_matches("季度");
                    assert!(prefix.graphemes(true).all(|g| g == cluster));
                }
            }
        }
    }

    #[test]
    fn shortcut_reserves_exactly_one_lane_at_the_scaled_breakpoint() {
        let theme = Theme::light();
        for scale in [1., 1.25] {
            // With 16px margins on either side, 448 scaled pixels remain at the breakpoint.
            for (offset, stacked) in [(-1., true), (0., false)] {
                let layout = PaletteLayout::measure(gpui::size(px(448. * scale + 32. + offset), px(800.)), scale);
                let none = layout.shortcut(None, theme.colors.muted, &theme);
                assert!(none.second_line.is_none() && none.trailing.is_none());
                let keys = layout.shortcut(Some("cmd-k cmd-shift-up"), theme.colors.faint, &theme);
                assert_eq!(keys.second_line.is_some(), stacked);
                assert_eq!(keys.trailing.is_some(), !stacked);
            }
        }
    }

    #[test]
    fn path_tail_and_extended_clusters_survive_compaction() {
        assert_eq!(trail("Notes › Today", true), "… › Today");
        assert_eq!(trail("Notes › Today", false), "Notes › Today");
        let family = "👩‍💻";
        assert_eq!(preview(&format!("{}{}", family.repeat(120), "more")), format!("{}…", family.repeat(120)));
    }

    #[test]
    fn index_fits_in_portrait_and_landscape_at_both_type_sizes() {
        for (w, h) in [(1280., 800.), (390., 844.), (320., 600.), (400., 320.), (320., 240.)] {
            for scale in [1., 18. / 13.] {
                let m = PaletteLayout::measure(gpui::size(px(w), px(h)), scale);
                assert!(m.width <= px(w - 16.));
                assert_eq!(m.stacked, w < 448.);
                let bottom = m.top + m.inset * 2. + m.bar + m.input + px(7.) + m.row * m.rows as f32;
                assert!(bottom <= px(h - 8.), "{w}x{h} at {scale}: {bottom:?}");
                assert!(m.rows >= if h >= 600. { 5 } else { 1 });
                if w == 1280. && scale == 1. {
                    assert_eq!(m.rows, 11);
                }
            }
        }
    }

    #[test]
    fn status_is_one_line_and_position_yields_to_the_mode_switch() {
        let wide = PaletteLayout::measure(gpui::size(px(1280.), px(800.)), 1.);
        let narrow = PaletteLayout::measure(gpui::size(px(320.), px(600.)), 1.);
        let mut sheet = PaletteSheet {
            title: "Jump",
            switch_label: Some("Commands"),
            input_icon: VisualIcon::Svg("search"),
            save_search: None,
            selected: usize::MAX, // Pending selection, no results to count yet.
            count: 0,
        };
        assert_eq!(sheet.position(wide, 1.), None);
        assert_eq!(wide.results_height(0), wide.results_height(1));
        assert_eq!(wide.results_height(240), px(11. * 46.));
        sheet.selected = 7;
        sheet.count = 240;
        assert_eq!(sheet.position(wide, 1.).as_deref(), Some("8 / 240"));
        assert_eq!(sheet.position(narrow, 1.), None);
        sheet.switch_label = None;
        assert_eq!(sheet.position(narrow, 1.).as_deref(), Some("8 / 240"));
    }
}
