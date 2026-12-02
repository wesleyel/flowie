//! Editor behavior and layout preferences in Settings.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, SharedString, Window};
use serde::{Deserialize, Serialize};

use crate::app::i18n::t;
use crate::app::keymap;
use crate::outline::{CycleContentWidth, Outline, LINE_H};
use crate::settings::ParagraphEnter;

/// How wide the outline's text column may grow: three steps. Narrow and Medium
/// center a column of at most that width (bullets and padding included) in a wide
/// window; Full uses the whole window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContentWidth {
    Narrow,
    #[default]
    Medium,
    Full,
}

impl ContentWidth {
    pub const ALL: [ContentWidth; 3] = [ContentWidth::Narrow, ContentWidth::Medium, ContentWidth::Full];

    /// The column's largest width in pixels (`None`: the whole window).
    pub fn max_px(self) -> Option<f32> {
        match self {
            ContentWidth::Narrow => Some(680.),
            ContentWidth::Medium => Some(960.),
            ContentWidth::Full => None,
        }
    }

    /// The next step, after Full back to Narrow (the shortcut cycles).
    pub fn next(self) -> ContentWidth {
        match self {
            ContentWidth::Narrow => ContentWidth::Medium,
            ContentWidth::Medium => ContentWidth::Full,
            ContentWidth::Full => ContentWidth::Narrow,
        }
    }

    fn id(self) -> &'static str {
        match self {
            ContentWidth::Narrow => "narrow",
            ContentWidth::Medium => "medium",
            ContentWidth::Full => "full",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ContentWidth::Narrow => t!("settings.editor.width.narrow"),
            ContentWidth::Medium => t!("settings.editor.width.medium"),
            ContentWidth::Full => t!("settings.editor.width.full"),
        }
    }
}

/// Vertical line spacing in the outline: three steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineSpacing {
    #[default]
    Normal,
    Wide,
    Relaxed,
}

impl LineSpacing {
    pub const ALL: [LineSpacing; 3] = [LineSpacing::Normal, LineSpacing::Wide, LineSpacing::Relaxed];

    /// Multiplier on base line heights (`1.0` for Normal).
    pub fn scale(self) -> f32 {
        match self {
            LineSpacing::Normal => 1.0,
            LineSpacing::Wide => 1.17,
            LineSpacing::Relaxed => 1.35,
        }
    }

    /// Extra vertical padding added to each row's top and bottom (`0.0` for Normal).
    pub fn extra_row_pad(self) -> f32 {
        match self {
            LineSpacing::Normal => 0.0,
            LineSpacing::Wide => 1.0,
            LineSpacing::Relaxed => 2.0,
        }
    }

    /// Standard body line height in pixels.
    pub fn line_h(self) -> f32 {
        self.scale_line_h(LINE_H)
    }

    /// Scale a base line height (rounded to whole pixels for crisp alignment).
    pub fn scale_line_h(self, base: f32) -> f32 {
        (base * self.scale()).round()
    }

    fn id(self) -> &'static str {
        match self {
            LineSpacing::Normal => "normal",
            LineSpacing::Wide => "wide",
            LineSpacing::Relaxed => "relaxed",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LineSpacing::Normal => t!("settings.editor.line_spacing.normal"),
            LineSpacing::Wide => t!("settings.editor.line_spacing.wide"),
            LineSpacing::Relaxed => t!("settings.editor.line_spacing.relaxed"),
        }
    }
}

impl Outline {
    /// The width of the outline's text column in `window`.
    pub fn content_width(&self, window: &Window) -> f32 {
        let full = f32::from(window.viewport_size().width);
        self.config.content_width.max_px().map_or(full, |max| full.min(max))
    }

    /// One list item (page header, row, footer) placed in the text column.
    pub fn in_content_column(&self, item: AnyElement) -> AnyElement {
        match self.config.content_width.max_px() {
            None => item,
            Some(max) => div().w_full().flex().justify_center().child(div().w_full().max_w(px(max)).child(item)).into_any_element(),
        }
    }

    pub fn set_content_width(&mut self, width: ContentWidth, cx: &mut Context<Self>) {
        self.config.content_width = width;
        self.save_config();
        // Rows wrap at the new width, so every height changes.
        self.list.remeasure();
        cx.notify();
    }

    pub fn cycle_content_width(&mut self, _: &CycleContentWidth, _: &mut Window, cx: &mut Context<Self>) {
        let width = self.config.content_width.next();
        self.set_content_width(width, cx);
        self.toast(t!("toast.content_width", width = width.label()));
    }

    pub fn set_line_spacing(&mut self, spacing: LineSpacing, cx: &mut Context<Self>) {
        self.config.line_spacing = spacing;
        self.save_config();
        self.list.remeasure();
        cx.notify();
    }

    pub(super) fn render_editor(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let scroll = self.settings.as_ref().map(|s| s.scroll.clone()).unwrap_or_default();
        let theme = self.theme;
        let current = self.config.paragraph_enter;
        let newline_on = current == ParagraphEnter::Newline;
        let state_label =
            if newline_on { t!("settings.editor.paragraph_enter.newline") } else { t!("settings.editor.paragraph_enter.split") };
        let desc = match current {
            ParagraphEnter::Newline => t!("settings.editor.paragraph_enter.desc.newline"),
            ParagraphEnter::Split => t!("settings.editor.paragraph_enter.desc.split"),
        };
        let paragraph_toggle = div()
            .id("paragraph-enter-toggle")
            .self_start()
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .child(crate::ui::controls::toggle(theme, newline_on))
            .child(div().text_size(px(13.)).text_color(theme.text).child(state_label))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.config.paragraph_enter = if newline_on { ParagraphEnter::Split } else { ParagraphEnter::Newline };
                this.save_config();
                cx.notify();
            }));
        let paragraph_control = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(paragraph_toggle)
            .child(div().text_size(px(12.)).text_color(theme.muted).child(desc))
            .into_any_element();

        let width = self.config.content_width;
        let widths = crate::ui::segmented::track(theme).children(ContentWidth::ALL.into_iter().map(|w| {
            crate::ui::segmented::segment(theme, SharedString::from(format!("width-{}", w.id())), w == width)
                .child(w.label())
                .on_click(cx.listener(move |this, _, _, cx| this.set_content_width(w, cx)))
        }));

        let spacing = self.config.line_spacing;
        let spacings = crate::ui::segmented::track(theme).children(LineSpacing::ALL.into_iter().map(|s| {
            crate::ui::segmented::segment(theme, SharedString::from(format!("line-spacing-{}", s.id())), s == spacing)
                .child(s.label())
                .on_click(cx.listener(move |this, _, _, cx| this.set_line_spacing(s, cx)))
        }));

        let field = |label: &'static str, hint: SharedString, last: bool, control: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .py_3()
                .when(!last, |d| d.border_b_1().border_color(theme.divider))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                        .child(div().text_size(px(12.)).text_color(theme.muted).child(hint)),
                )
                .child(control)
        };
        div()
            .id("editor")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .px_4()
            .pt_3()
            .pb_3()
            .child(crate::ui::text::page_title(theme, t!("settings.editor.title"), None).pb_1())
            .child(field(
                t!("settings.editor.paragraph_enter.label"),
                t!("settings.editor.paragraph_enter.hint").into(),
                false,
                paragraph_control,
            ))
            .child(field(
                t!("settings.editor.width.label"),
                t!("settings.editor.width.hint", shortcut = keymap::hint("content-width", &self.config.keys)).into(),
                false,
                widths.into_any_element(),
            ))
            .child(field(
                t!("settings.editor.line_spacing.label"),
                t!("settings.editor.line_spacing.hint").into(),
                true,
                spacings.into_any_element(),
            ))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Config;

    #[test]
    fn paragraph_enter_defaults_to_newline_and_round_trips() {
        let cfg: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(cfg.paragraph_enter, ParagraphEnter::Newline);
        for (raw, expected) in [("\"newline\"", ParagraphEnter::Newline), ("\"split\"", ParagraphEnter::Split)] {
            let parsed: ParagraphEnter = serde_json::from_str(raw).unwrap();
            assert_eq!(parsed, expected);
            assert_eq!(serde_json::to_string(&parsed).unwrap(), raw);
        }
    }

    #[test]
    fn content_width_defaults_to_medium() {
        let cfg: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(cfg.content_width, ContentWidth::Medium);
    }

    #[test]
    fn line_spacing_defaults_to_normal_and_round_trips() {
        let cfg: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(cfg.line_spacing, LineSpacing::Normal);
        for (raw, expected) in [("\"normal\"", LineSpacing::Normal), ("\"wide\"", LineSpacing::Wide), ("\"relaxed\"", LineSpacing::Relaxed)]
        {
            let parsed: LineSpacing = serde_json::from_str(raw).unwrap();
            assert_eq!(parsed, expected);
            assert_eq!(serde_json::to_string(&parsed).unwrap(), raw);
        }
        assert_eq!(LineSpacing::Normal.line_h(), LINE_H);
        assert!(LineSpacing::Wide.line_h() > LineSpacing::Normal.line_h());
        assert!(LineSpacing::Relaxed.line_h() > LineSpacing::Wide.line_h());
    }
}
