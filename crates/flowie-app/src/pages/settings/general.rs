//! General settings tab: author identity, close-to-tray behavior, release notes toggle.

use gpui::{div, prelude::*, AnyElement, Context, SharedString, Window};

use crate::commands::keymap;
use crate::components::{Button, CheckboxRow, PageTitle, Segment, Segmented, SettingField};
use crate::config::{Author, CloseAction};
use crate::i18n::t;
use crate::pages::settings::SettingsPage;
use crate::pages::PageEvent;
use crate::platform::{self, Os};
use crate::ui::styled::{h_flex, v_flex};
use crate::ui::theme::ActiveTheme;

impl SettingsPage {
    pub(super) fn render_general(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let scroll = self.scroll.clone();
        let host = platform::host(cx);
        let caps = host.capabilities().clone();
        let cfg = self.config.read(cx).config().clone();

        let id_label = self.label("author-id", cfg.author.id.clone(), cx);
        let author_id_for_copy = cfg.author.id.clone();
        let id_row = h_flex()
            .gap_2()
            .child(div().font_family(caps.mono_font).text_size(theme.font_size.caption).child(id_label))
            .child(Button::link("author-id-copy", t!("settings.general.author_id.copy")).on_click(cx.listener(move |_, _, _, cx| {
                platform::host(cx).write_clipboard(gpui::ClipboardItem::new_string(author_id_for_copy.clone()), cx);
                cx.emit(PageEvent::Toast(t!("settings.general.author_id.copied").to_string()));
            })))
            .child(Button::link("author-id-paste", t!("settings.general.author_id.paste")).on_click(cx.listener(|_this, _, _, cx| {
                let task = platform::host(cx).read_clipboard(cx);
                cx.spawn(async move |page, cx| {
                    let item = task.await;
                    let _ = page.update(cx, |this, cx| {
                        this.apply_author_id_paste(item.and_then(|c| c.text()), cx);
                    });
                })
                .detach();
            })));

        let on = cfg.whats_new_after_updates;
        let whats_new = CheckboxRow::new("whats-new-after-updates", on, t!("settings.general.whats_new.toggle")).on_click(cx.listener(
            move |this, _, _, cx| {
                this.config.update(cx, |store, cx| {
                    store.update_mut(cx, |c| c.whats_new_after_updates = !on);
                });
            },
        ));

        let close_action_field = caps.supports_close_action_setting.then(|| {
            let current = cfg.close_action;
            let segmented = Segmented::new().children(CloseAction::ALL.into_iter().map(|action| {
                Segment::new(SharedString::from(format!("close-action-{}", action.id())), action == current).label(action.label()).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.config.update(cx, |store, cx| {
                            store.update_mut(cx, |c| c.close_action = action);
                        });
                    }),
                )
            }));
            let tray_available = self.tray_available;
            let quit_shortcut = keymap::keys_for("quit", &cfg)
                .into_iter()
                .next()
                .map(|k| platform::key_text(&k))
                .unwrap_or_else(|| platform::key_text("ctrl-q"));
            let control = v_flex().gap_2().child(segmented).when(!tray_available, |d| {
                let note = if caps.os == Os::Linux {
                    t!("settings.general.close_action.tray_unavailable_linux")
                } else {
                    t!("settings.general.close_action.tray_unavailable")
                };
                d.child(div().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(note))
            });
            SettingField::new(control)
                .label(t!("settings.general.close_action.label"))
                .hint(t!("settings.general.close_action.hint", shortcut = quit_shortcut))
        });

        div()
            .id("general")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .px_4()
            .pt_3()
            .pb_6()
            .child(PageTitle::new(t!("settings.general.title")).pb_1())
            .child(
                SettingField::new(self.author_name_field.clone())
                    .label(t!("settings.general.author_name.label"))
                    .hint(t!("settings.general.author_name.hint", os = caps.os_display_name)),
            )
            .child(SettingField::new(id_row).label(t!("settings.general.author_id.label")).hint(t!("settings.general.author_id.hint")))
            .when_some(close_action_field, |d, f| d.child(f))
            .child(SettingField::new(whats_new).label(t!("settings.general.whats_new.label")).hint(t!("settings.general.whats_new.hint")))
            .into_any_element()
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
