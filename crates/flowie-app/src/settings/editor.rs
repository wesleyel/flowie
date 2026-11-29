//! Editor behavior preferences in Settings.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, SharedString};

use crate::app::i18n::t;
use crate::outline::Outline;
use crate::settings::ParagraphEnter;

impl Outline {
    pub(super) fn render_editor(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let scroll = self.settings.as_ref().map(|s| s.scroll.clone()).unwrap_or_default();
        let theme = self.theme;
        let current = self.config.paragraph_enter;
        let options = [
            (ParagraphEnter::Newline, "newline", t!("settings.editor.paragraph_enter.newline")),
            (ParagraphEnter::Split, "split", t!("settings.editor.paragraph_enter.split")),
        ];
        let segmented = crate::ui::segmented::track(theme).children(options.into_iter().map(|(mode, id, label)| {
            crate::ui::segmented::segment(theme, SharedString::from(format!("paragraph-enter-{id}")), mode == current)
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.config.paragraph_enter = mode;
                    this.save_config();
                    cx.notify();
                }))
        }));
        let desc = match current {
            ParagraphEnter::Newline => t!("settings.editor.paragraph_enter.desc.newline"),
            ParagraphEnter::Split => t!("settings.editor.paragraph_enter.desc.split"),
        };
        let control = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(segmented)
            .child(div().text_size(px(12.)).text_color(theme.muted).child(desc))
            .into_any_element();
        let field = div()
            .flex()
            .flex_col()
            .gap_2()
            .py_3()
            .border_b_1()
            .border_color(theme.divider)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(t!("settings.editor.paragraph_enter.label")))
                    .child(div().text_size(px(12.)).text_color(theme.muted).child(t!("settings.editor.paragraph_enter.hint"))),
            )
            .child(control);
        div()
            .id("editor")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .px_4()
            .pt_3()
            .pb_3()
            .child(crate::ui::text::page_title(theme, t!("settings.editor.title"), None).pb_1())
            .child(field)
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
}
