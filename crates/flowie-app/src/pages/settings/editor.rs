//! Editor settings tab: paragraph Enter behavior, content width, line spacing.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, SharedString};

use crate::commands::keymap;
use crate::config::{ContentWidth, LineSpacing, ParagraphEnter};
use crate::i18n::t;
use crate::pages::settings::SettingsPage;
use crate::ui::theme::active_theme;

impl SettingsPage {
    pub(super) fn render_editor(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = active_theme(cx);
        let scroll = self.scroll.clone();
        let cfg = self.config.read(cx).config().clone();

        let current = cfg.paragraph_enter;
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
                this.config.update(cx, |store, cx| {
                    store.update_mut(cx, |c| {
                        c.paragraph_enter = if newline_on { ParagraphEnter::Split } else { ParagraphEnter::Newline };
                    });
                });
            }));

        let paragraph_control = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(paragraph_toggle)
            .child(div().text_size(px(12.)).text_color(theme.muted).child(desc))
            .into_any_element();

        let width = cfg.content_width;
        let widths = crate::ui::segmented::track(theme).children(ContentWidth::ALL.into_iter().map(|w| {
            crate::ui::segmented::segment(theme, SharedString::from(format!("width-{}", w.id())), w == width).child(w.label()).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.config.update(cx, |store, cx| {
                        store.update_mut(cx, |c| c.content_width = w);
                    });
                }),
            )
        }));

        let spacing = cfg.line_spacing;
        let spacings = crate::ui::segmented::track(theme).children(LineSpacing::ALL.into_iter().map(|s| {
            crate::ui::segmented::segment(theme, SharedString::from(format!("line-spacing-{}", s.id())), s == spacing)
                .child(s.label())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.config.update(cx, |store, cx| {
                        store.update_mut(cx, |c| c.line_spacing = s);
                    });
                }))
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
            .pb_6()
            .child(crate::ui::text::page_title(theme, t!("settings.editor.title"), None).pb_1())
            .child(field(
                t!("settings.editor.paragraph_enter.label"),
                t!("settings.editor.paragraph_enter.hint").into(),
                false,
                paragraph_control,
            ))
            .child(field(
                t!("settings.editor.width.label"),
                t!("settings.editor.width.hint", shortcut = keymap::hint("content-width", &cfg)).into(),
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
