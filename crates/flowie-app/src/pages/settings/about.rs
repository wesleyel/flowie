//! About settings tab: version, language, settings file and data folder, outline
//! statistics, and ways to get in touch.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight};

use crate::command_schema::BindingTarget;
use crate::components::{Button, Choice, SettingRow, SettingsGroup};
use crate::i18n::{self, t};
use crate::pages::settings::SettingsPage;
use crate::pages::PageEvent;
use crate::platform;
use crate::ui::styled::{h_flex, v_flex};
use crate::ui::theme::ActiveTheme;

impl SettingsPage {
    pub(super) fn render_about(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let host = platform::host(cx);
        let caps = host.capabilities().clone();
        let cfg = self.config.read(cx).config().clone();

        let version = env!("CARGO_PKG_VERSION");
        let commit = option_env!("FLOWIE_COMMIT").unwrap_or("dev");
        let session = self.session.read(cx);
        let db = session.db_path.clone();
        let nodes = session.ws.tree.len();
        let config_path = self.file_service.read(cx).config_path().to_path_buf();
        let files = caps.supports_reveal_in_file_manager;

        let muted = theme.colors.muted;
        let value = move |label: AnyElement| div().text_color(muted).child(label);
        let version_label = self.label("version", format!("{version} ({commit})"), cx);
        let bullets_label = self.label("bullets", format!("{nodes}"), cx);

        let languages = std::iter::once(Choice::new("", t!("settings.about.language.system")))
            .chain(i18n::languages().map(|(code, name)| Choice::new(code, name)));
        let language = self.select("language", cfg.language.clone(), languages, cx, |this, code, cx| {
            let code = code.to_string();
            this.config.update(cx, |store, cx| store.update_mut(cx, |c| c.language = code.clone()));
        });

        // A folder to reveal on desktop; elsewhere the platform names where the outline lives
        // ("OPFS (flowie.sqlite)" in the browser), or that it isn't saved at all.
        let data_control = match db {
            Some(path) if files => Button::secondary("reveal", t!("settings.about.reveal", manager = caps.file_manager_name))
                .on_click(cx.listener(move |_, _, _, cx| platform::host(cx).reveal_in_file_manager(&path, cx)))
                .into_any_element(),
            db => value(host.db_label(db.as_deref(), t!("settings.about.in_memory")).into_any_element()).into_any_element(),
        };

        let hero = h_flex()
            .px(px((2. * theme.ui_scale).round()))
            .gap_3()
            .items_baseline()
            .child(div().text_size(theme.font_size.display).font_weight(FontWeight::BOLD).text_color(theme.colors.text).child("Flowie"))
            .child(
                h_flex()
                    .gap_1p5()
                    .text_size(theme.font_size.caption)
                    .text_color(theme.colors.muted)
                    .child(t!("settings.about.version"))
                    .child(version_label),
            );

        let app = SettingsGroup::new()
            .child(SettingRow::new(t!("settings.about.bullets")).control(value(bullets_label.into_any_element())))
            .child(
                SettingRow::new(t!("settings.about.language.label"))
                    .description(t!("settings.about.language.hint", os = caps.os_display_name))
                    .control(language),
            )
            .when(files, |d| {
                d.child(SettingRow::new(t!("settings.about.settings")).description(t!("settings.about.settings_hint")).control(
                    Button::secondary("open-settings-file", t!("settings.about.open")).on_click(cx.listener(move |this, _, _, cx| {
                        // Write any pending change (or a first file) so the editor shows current settings.
                        this.file_service.update(cx, |files, cx| files.flush_config_sync(cx));
                        platform::host(cx).open_file(&config_path, cx);
                    })),
                ))
            })
            .child(SettingRow::new(t!("settings.about.data")).description(t!("settings.about.data_hint")).control(data_control));

        let main = v_flex().gap(px((12. * theme.ui_scale).round())).child(hero).child(app);

        let contact = SettingsGroup::new()
            .title(t!("settings.about.group.contact"))
            .child(
                SettingRow::new(t!("settings.about.feedback")).description(t!("settings.about.feedback_hint")).control(
                    Button::secondary("feedback", t!("settings.about.write"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(PageEvent::Dispatch(BindingTarget::simple("app.feedback"))))),
                ),
            )
            .child(
                SettingRow::new(t!("settings.about.github")).description(t!("settings.about.github_hint")).control(
                    Button::secondary("github", t!("settings.about.open"))
                        .on_click(cx.listener(|_, _, _, cx| platform::host(cx).open_url(platform::REPOSITORY_URL, cx))),
                ),
            );

        self.tab_body("about", cx, [main.into_any_element(), contact.into_any_element()])
    }
}
