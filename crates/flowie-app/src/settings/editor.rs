//! Editor settings tab: paragraph Enter behavior, content width, line spacing.

use gpui::{prelude::*, AnyElement, Context, SharedString};

use crate::actions::keymap;
use crate::settings::SettingsPage;
use flowie_ui::components::{Choice, Segment, Segmented, SettingRow, SettingsGroup, Switch};
use flowie_ui::config::{ContentWidth, LineSpacing, MathAlign, ParagraphEnter};
use flowie_ui::i18n::t;

impl SettingsPage {
    pub(super) fn render_editor(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let cfg = self.config.read(cx).config().clone();

        let current = cfg.paragraph_enter;
        let desc = match current {
            ParagraphEnter::Newline => t!("settings.editor.paragraph_enter.desc.newline"),
            ParagraphEnter::Split => t!("settings.editor.paragraph_enter.desc.split"),
        };
        let enter_id = |mode: ParagraphEnter| match mode {
            ParagraphEnter::Split => "split",
            ParagraphEnter::Newline => "newline",
        };
        let paragraph = self.select(
            "paragraph-enter",
            enter_id(current),
            [
                Choice::new("split", t!("settings.editor.paragraph_enter.split")),
                Choice::new("newline", t!("settings.editor.paragraph_enter.newline")),
            ],
            cx,
            |this, value, cx| {
                let mode = if value == "newline" { ParagraphEnter::Newline } else { ParagraphEnter::Split };
                this.config.update(cx, |store, cx| store.update_mut(cx, |c| c.paragraph_enter = mode));
            },
        );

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

        let math_align = cfg.math_align;
        let math_aligns = Segmented::new().children(MathAlign::ALL.into_iter().map(|a| {
            Segment::new(SharedString::from(format!("math-align-{}", a.id())), a == math_align).label(a.label()).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.config.update(cx, |store, cx| {
                        store.update_mut(cx, |c| c.math_align = a);
                    });
                },
            ))
        }));

        let typewriter_on = cfg.typewriter_mode;
        let typewriter = Switch::new("typewriter-mode", typewriter_on).on_click(cx.listener(move |this, _, _, cx| {
            this.config.update(cx, |store, cx| {
                store.update_mut(cx, |c| c.typewriter_mode = !typewriter_on);
            });
        }));

        let width_hint: SharedString = match keymap::shortcut_text("content-width", &cfg) {
            Some(shortcut) => t!("settings.editor.width.hint", shortcut = shortcut).into(),
            None => t!("settings.editor.width.hint_plain").into(),
        };
        let typewriter_hint: SharedString = match keymap::shortcut_text("typewriter-mode", &cfg) {
            Some(shortcut) => t!("settings.editor.typewriter_mode.hint", shortcut = shortcut).into(),
            None => t!("settings.editor.typewriter_mode.hint_plain").into(),
        };

        let group = SettingsGroup::new()
            .child(SettingRow::new(t!("settings.editor.paragraph_enter.label")).description(desc).control(paragraph))
            .child(SettingRow::new(t!("settings.editor.width.label")).description(width_hint).control(widths))
            .child(
                SettingRow::new(t!("settings.editor.line_spacing.label"))
                    .description(t!("settings.editor.line_spacing.hint"))
                    .control(spacings),
            )
            .child(
                SettingRow::new(t!("settings.editor.math_align.label"))
                    .description(t!("settings.editor.math_align.hint"))
                    .control(math_aligns),
            )
            .child(SettingRow::new(t!("settings.editor.typewriter_mode.label")).description(typewriter_hint).control(typewriter));
        self.tab_body("editor", cx, [group.into_any_element()])
    }
}
