//! Editor settings tab: paragraph Enter behavior, content width, line spacing.

use gpui::{div, prelude::*, AnyElement, Context, SharedString};

use crate::commands::keymap;
use crate::components::{FieldDivider, PageTitle, Segment, Segmented, SettingField, ToggleRow};
use crate::config::{ContentWidth, LineSpacing, ParagraphEnter};
use crate::i18n::t;
use crate::pages::settings::SettingsPage;
use crate::ui::styled::v_flex;
use crate::ui::theme::ActiveTheme;

impl SettingsPage {
    pub(super) fn render_editor(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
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

        let paragraph_toggle =
            ToggleRow::new("paragraph-enter-toggle", newline_on, state_label).on_click(cx.listener(move |this, _, _, cx| {
                this.config.update(cx, |store, cx| {
                    store.update_mut(cx, |c| {
                        c.paragraph_enter = if newline_on { ParagraphEnter::Split } else { ParagraphEnter::Newline };
                    });
                });
            }));

        let paragraph_control = v_flex()
            .gap_2()
            .child(paragraph_toggle)
            .child(div().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(desc));

        let width = cfg.content_width;
        let widths = Segmented::new().children(ContentWidth::ALL.into_iter().map(|w| {
            Segment::new(SharedString::from(format!("width-{}", w.id())), w == width).label(w.label()).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.config.update(cx, |store, cx| {
                        store.update_mut(cx, |c| c.content_width = w);
                    });
                },
            ))
        }));

        let spacing = cfg.line_spacing;
        let spacings = Segmented::new().children(LineSpacing::ALL.into_iter().map(|s| {
            Segment::new(SharedString::from(format!("line-spacing-{}", s.id())), s == spacing).label(s.label()).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.config.update(cx, |store, cx| {
                        store.update_mut(cx, |c| c.line_spacing = s);
                    });
                },
            ))
        }));

        div()
            .id("editor")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .px_4()
            .pt_3()
            .pb_6()
            .child(PageTitle::new(t!("settings.editor.title")).pb_1())
            .child(
                SettingField::new(paragraph_control)
                    .label(t!("settings.editor.paragraph_enter.label"))
                    .hint(t!("settings.editor.paragraph_enter.hint")),
            )
            .child(
                SettingField::new(widths)
                    .label(t!("settings.editor.width.label"))
                    .hint(t!("settings.editor.width.hint", shortcut = keymap::hint("content-width", &cfg))),
            )
            .child(
                SettingField::new(spacings)
                    .label(t!("settings.editor.line_spacing.label"))
                    .hint(t!("settings.editor.line_spacing.hint"))
                    .divider(FieldDivider::None),
            )
            .into_any_element()
    }
}
