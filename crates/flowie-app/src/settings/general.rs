//! General settings tab: projects language, window close behavior, release
//! notes, author identity, and local data/settings file shortcuts into
//! [`flowie_ui::components::settings::GeneralTabProps`].

use gpui::{prelude::*, AnyElement, Context, SharedString, Window};

use crate::actions::keymap;
use crate::config::{Author, CloseAction};
use crate::page::PageEvent;
use crate::settings::SettingsPage;
use flowie_ui::components::settings::{
    GeneralCloseActionProps, GeneralDataControl, GeneralFileRowProps, GeneralTabIntent, GeneralTabProps,
};
use flowie_ui::components::Choice;
use flowie_ui::i18n::{self, t};
use flowie_ui::platform::{self, Os};
use flowie_ui::ui::theme::ActiveTheme;

impl SettingsPage {
    pub(super) fn render_general(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let host = platform::host(cx);
        let caps = host.capabilities().clone();
        let cfg = self.config.read(cx).config().clone();
        let id_label = self.label("author-id", cfg.author.id.clone(), cx);
        let db = self.session.read(cx).db_path.clone();
        let files = caps.supports_reveal_in_file_manager;

        let language_choices = std::iter::once(Choice::new("", t!("settings.general.language.system")))
            .chain(i18n::languages().map(|(code, name)| Choice::new(code, name)))
            .collect();

        let close_action = caps.supports_close_action_setting.then(|| {
            let description: SharedString = if self.tray_available {
                match keymap::shortcut_text("quit", &cfg) {
                    Some(shortcut) => t!("settings.general.close_action.hint", shortcut = shortcut).into(),
                    None => t!("settings.general.close_action.hint_plain").into(),
                }
            } else if caps.os == Os::Linux {
                t!("settings.general.close_action.tray_unavailable_linux").into()
            } else {
                t!("settings.general.close_action.tray_unavailable").into()
            };
            GeneralCloseActionProps {
                label: t!("settings.general.close_action.label").into(),
                description,
                current: cfg.close_action.id(),
                options: CloseAction::ALL.into_iter().map(|a| (a.id(), a.label().into())).collect(),
            }
        });

        // A folder to reveal on desktop; elsewhere the platform names where the outline lives
        // ("OPFS (flowie.sqlite)" in the browser), or that it isn't saved at all.
        let data_control = match db {
            Some(_) if files => {
                GeneralDataControl::Reveal { button_label: t!("settings.general.reveal", manager = caps.file_manager_name).into() }
            }
            db => GeneralDataControl::Location(host.db_label(db.as_deref(), t!("settings.general.in_memory")).into()),
        };

        let settings_file = files.then(|| GeneralFileRowProps {
            label: t!("settings.general.settings_file").into(),
            hint: t!("settings.general.settings_file_hint").into(),
            button_label: t!("settings.general.settings_file_open").into(),
        });

        let entity = cx.entity();
        GeneralTabProps {
            behavior_group_title: t!("settings.general.group.behavior").into(),
            language_label: t!("settings.general.language.label").into(),
            language_hint: t!("settings.general.language.hint", os = caps.os_display_name).into(),
            language_selected: cfg.language.into(),
            language_choices,
            open_select: self.open_select,
            close_action,
            whats_new_label: t!("settings.general.whats_new.label").into(),
            whats_new_hint: t!("settings.general.whats_new.hint").into(),
            whats_new_on: cfg.whats_new_after_updates,
            author_group_title: t!("settings.general.group.author").into(),
            author_name_label: t!("settings.general.author_name.label").into(),
            author_name_hint: t!("settings.general.author_name.hint", os = caps.os_display_name).into(),
            author_name_field: self.author_name_field.clone(),
            author_id_label: t!("settings.general.author_id.label").into(),
            author_id_hint: t!("settings.general.author_id.hint").into(),
            author_id_value: id_label.into_any_element(),
            author_id_copy_label: t!("settings.general.author_id.copy").into(),
            author_id_paste_label: t!("settings.general.author_id.paste").into(),
            mono_font: cx.theme().fonts.mono.into(),
            storage_group_title: t!("settings.general.group.storage").into(),
            data_label: t!("settings.general.data").into(),
            data_hint: t!("settings.general.data_hint").into(),
            data_control,
            settings_file,
            scroll: &self.scroll,
        }
        .paint(cx, move |intent, window, app| {
            entity.update(app, |this, cx| this.on_general_intent(intent, window, cx));
        })
    }

    fn on_general_intent(&mut self, intent: GeneralTabIntent, window: &mut Window, cx: &mut Context<Self>) {
        match intent {
            GeneralTabIntent::ToggleSelect(id) => self.toggle_select(id, window, cx),
            GeneralTabIntent::DismissSelect => {
                self.open_select = None;
                cx.notify();
            }
            GeneralTabIntent::SetLanguage(code) => {
                self.open_select = None;
                let code = code.to_string();
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.language = code.clone()));
                cx.notify();
            }
            GeneralTabIntent::SetCloseAction(id) => {
                if let Some(action) = CloseAction::parse_id(id) {
                    self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.close_action = action));
                }
            }
            GeneralTabIntent::ToggleWhatsNew => {
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.whats_new_after_updates = !c.whats_new_after_updates));
            }
            GeneralTabIntent::CopyAuthorId => {
                let id = self.config.read(cx).config().author.id.clone();
                platform::host(cx).write_clipboard(gpui::ClipboardItem::new_string(id), cx);
                cx.emit(PageEvent::Toast(t!("settings.general.author_id.copied").to_string()));
            }
            GeneralTabIntent::PasteAuthorId => {
                let task = platform::host(cx).read_clipboard(cx);
                cx.spawn(async move |page, cx| {
                    let item = task.await;
                    let _ = page.update(cx, |this, cx| {
                        this.apply_author_id_paste(item.and_then(|c| c.text()), cx);
                    });
                })
                .detach();
            }
            GeneralTabIntent::RevealDataFolder => {
                if let Some(path) = self.session.read(cx).db_path.clone() {
                    platform::host(cx).reveal_in_file_manager(&path, cx);
                }
            }
            GeneralTabIntent::OpenSettingsFile => {
                // Write any pending change (or a first file) so the editor shows current settings.
                self.file_service.update(cx, |files, cx| files.flush_config_sync(cx));
                let path = self.file_service.read(cx).config_path().to_path_buf();
                platform::host(cx).open_file(&path, cx);
            }
        }
    }

    fn apply_author_id_paste(&mut self, text: Option<String>, cx: &mut Context<Self>) {
        match text.and_then(|s| Author::parse_id(&s)) {
            Some(id) => {
                self.config.update(cx, |store, cx| {
                    store.update_mut(cx, |c| c.author.id = id);
                });
                cx.emit(PageEvent::Toast(t!("settings.general.author_id.pasted").to_string()));
            }
            None => {
                cx.emit(PageEvent::Toast(t!("settings.general.author_id.invalid").to_string()));
            }
        }
    }
}
