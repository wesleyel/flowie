//! Appearance settings tab: theme mode, accent swatches, preview card, language selector.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, SharedString, Window};

use crate::config::ThemeMode;
use crate::i18n::{self, t};
use crate::pages::settings::SettingsPage;
use crate::platform;
use crate::ui::theme::{active_theme, ACCENTS};

impl SettingsPage {
    pub(super) fn render_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = active_theme(cx);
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
        let segmented = crate::ui::segmented::track(theme).children(modes.into_iter().map(|(m, id, label)| {
            crate::ui::segmented::segment(theme, id, m == mode).child(label).on_click(cx.listener(move |this, _, _, cx| {
                this.config.update(cx, |store, cx| {
                    store.update_mut(cx, |c| c.theme = m);
                });
            }))
        }));

        let swatches = div().flex().gap_3().children(ACCENTS.iter().map(|(name, light, darkc)| {
            let name: &'static str = name;
            let color: gpui::Hsla = gpui::rgb(if dark { *darkc } else { *light }).into();
            let selected = accent == name;
            div()
                .id(name)
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .cursor_pointer()
                .child(
                    div().size(px(30.)).rounded_full().flex().items_center().justify_center().when(selected, |d| d.bg(color)).child(
                        div()
                            .size(px(26.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(selected, |d| d.bg(theme.bg))
                            .child(div().size(px(if selected { 22. } else { 26. })).rounded_full().bg(color)),
                    ),
                )
                .child(
                    div()
                        .text_size(px(11.))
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
        let languages = crate::ui::segmented::track(theme).children(choices.map(|(code, label)| {
            crate::ui::segmented::segment(theme, SharedString::from(format!("lang-{code}")), code == language).child(label).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.config.update(cx, |store, cx| {
                        store.update_mut(cx, |c| c.language = code.to_string());
                    });
                }),
            )
        }));

        let field = |label: Option<&'static str>, hint: SharedString, control: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .py_2()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .children(label.map(|l| div().font_weight(FontWeight::SEMIBOLD).child(l)))
                        .child(div().text_size(px(12.)).text_color(theme.muted).child(hint)),
                )
                .child(control)
        };
        let section = |last: bool| div().flex().flex_col().py_2().when(!last, |d| d.border_b_1().border_color(theme.divider));

        let preview = div()
            .mt_1()
            .mb_2()
            .p_3()
            .rounded(px(crate::ui::theme::R_LG))
            .border_1()
            .border_color(theme.border)
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().size(px(6.)).rounded_full().bg(theme.bullet))
                    .child(t!("settings.appearance.preview.before_link"))
                    .child(div().text_color(theme.link).child(t!("settings.appearance.preview.link")))
                    .child(t!("settings.appearance.preview.before_tag"))
                    .child(div().px_1().rounded_sm().bg(theme.tag_bg).text_color(theme.tag).child("#tag")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pl(px(20.))
                    .child(div().size(px(6.)).rounded_full().bg(theme.bullet))
                    .child(div().px_1().bg(theme.selection).child(t!("settings.appearance.preview.selected")))
                    .child(div().w(px(2.)).h(px(16.)).bg(theme.caret)),
            );

        let colors = section(false)
            .child(field(
                Some(t!("settings.appearance.theme.label")),
                t!("settings.appearance.theme.hint", os = os_name).into(),
                segmented.into_any_element(),
            ))
            .child(field(
                Some(t!("settings.appearance.accent.label")),
                t!("settings.appearance.accent.hint").into(),
                swatches.into_any_element(),
            ))
            .child(preview);
        let lang_sec = section(true).child(field(
            Some(t!("settings.appearance.language.label")),
            t!("settings.appearance.language.hint", os = os_name).into(),
            languages.into_any_element(),
        ));

        div()
            .id("appearance")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .px_4()
            .pt_3()
            .pb_6()
            .child(crate::ui::text::page_title(theme, t!("settings.appearance.title"), None))
            .child(colors)
            .child(lang_sec)
            .into_any_element()
    }
}
