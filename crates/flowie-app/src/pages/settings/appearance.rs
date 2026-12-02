//! Appearance settings tab: theme mode, accent swatches, preview card, language selector.

use gpui::{div, prelude::*, px, AnyElement, Context, SharedString, Window};

use crate::components::{FieldDivider, PageTitle, Segment, Segmented, SettingField};
use crate::config::ThemeMode;
use crate::i18n::{self, t};
use crate::pages::settings::SettingsPage;
use crate::platform;
use crate::ui::styled::{h_flex, v_flex, StyledExt};
use crate::ui::theme::{ActiveTheme, ACCENTS, TEXT_XS};

impl SettingsPage {
    pub(super) fn render_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let scroll = self.scroll.clone();
        let cfg = self.config.read(cx).config().clone();
        let os_name = platform::host(cx).capabilities().os_display_name;

        let mode = cfg.theme;
        let accent = if cfg.accent.is_empty() { "Blue".to_string() } else { cfg.accent.clone() };
        let dark = matches!(window.appearance(), gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark);

        let modes = [
            (ThemeMode::System, "system", t!("settings.appearance.theme.system")),
            (ThemeMode::Light, "light", t!("settings.appearance.theme.light")),
            (ThemeMode::Dark, "dark", t!("settings.appearance.theme.dark")),
        ];
        let segmented = Segmented::new().children(modes.into_iter().map(|(m, id, label)| {
            Segment::new(id, m == mode).label(label).on_click(cx.listener(move |this, _, _, cx| {
                this.config.update(cx, |store, cx| {
                    store.update_mut(cx, |c| c.theme = m);
                });
            }))
        }));

        let swatches = div().flex().gap_3().children(ACCENTS.iter().map(|(name, light, darkc)| {
            let name: &'static str = name;
            let color: gpui::Hsla = gpui::rgb(if dark { *darkc } else { *light }).into();
            let selected = accent == name;
            v_flex()
                .id(name)
                .items_center()
                .gap_1()
                .cursor_pointer()
                .child(
                    h_flex().size(px(30.)).rounded_full().justify_center().when(selected, |d| d.bg(color)).child(
                        h_flex()
                            .size(px(26.))
                            .rounded_full()
                            .justify_center()
                            .when(selected, |d| d.bg(theme.bg))
                            .child(div().size(px(if selected { 22. } else { 26. })).rounded_full().bg(color)),
                    ),
                )
                .child(
                    div()
                        .text_size(px(TEXT_XS))
                        .text_color(if selected { theme.text } else { theme.muted })
                        .child(i18n::text(&format!("settings.appearance.accent.{}", name.to_lowercase()))),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.config.update(cx, |store, cx| {
                        store.update_mut(cx, |c| c.accent = name.to_string());
                    });
                }))
        }));

        let language = cfg.language.clone();
        let choices = std::iter::once(("", t!("settings.appearance.language.system"))).chain(i18n::languages());
        let languages = Segmented::new().children(choices.map(|(code, label)| {
            Segment::new(SharedString::from(format!("lang-{code}")), code == language).label(label).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.config.update(cx, |store, cx| {
                        store.update_mut(cx, |c| c.language = code.to_string());
                    });
                },
            ))
        }));

        let preview = v_flex()
            .mt_1()
            .mb_2()
            .p_3()
            .card_surface(&theme)
            .bg(gpui::transparent_black())
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(div().size(px(6.)).rounded_full().bg(theme.bullet))
                    .child(t!("settings.appearance.preview.before_link"))
                    .child(div().text_color(theme.link).child(t!("settings.appearance.preview.link")))
                    .child(t!("settings.appearance.preview.before_tag"))
                    .child(div().px_1().rounded_sm().bg(theme.tag_bg).text_color(theme.tag).child("#tag")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .pl(px(20.))
                    .child(div().size(px(6.)).rounded_full().bg(theme.bullet))
                    .child(div().px_1().bg(theme.selection).child(t!("settings.appearance.preview.selected")))
                    .child(div().w(px(2.)).h(px(16.)).bg(theme.caret)),
            );

        let colors = v_flex()
            .py_2()
            .divider_b(&theme)
            .child(
                SettingField::new(segmented)
                    .label(t!("settings.appearance.theme.label"))
                    .hint(t!("settings.appearance.theme.hint", os = os_name))
                    .divider(FieldDivider::None)
                    .py_2(),
            )
            .child(
                SettingField::new(swatches)
                    .label(t!("settings.appearance.accent.label"))
                    .hint(t!("settings.appearance.accent.hint"))
                    .divider(FieldDivider::None)
                    .py_2(),
            )
            .child(preview);
        let lang_sec = v_flex().py_2().child(
            SettingField::new(languages)
                .label(t!("settings.appearance.language.label"))
                .hint(t!("settings.appearance.language.hint", os = os_name))
                .divider(FieldDivider::None)
                .py_2(),
        );

        div()
            .id("appearance")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .px_4()
            .pt_3()
            .pb_6()
            .child(PageTitle::new(t!("settings.appearance.title")))
            .child(colors)
            .child(lang_sec)
            .into_any_element()
    }
}
