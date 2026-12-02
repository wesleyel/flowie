//! General settings tab: author identity, close-to-tray behavior, release notes toggle.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, SharedString, Window};

use crate::commands::keymap;
use crate::config::{Author, CloseAction};
use crate::i18n::t;
use crate::pages::settings::SettingsPage;
use crate::pages::PageEvent;
use crate::platform::{self, Os};
use crate::ui::theme::active_theme;

impl SettingsPage {
    pub(super) fn render_general(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = active_theme(cx);
        let scroll = self.scroll.clone();
        let host = platform::host(cx);
        let caps = host.capabilities().clone();
        let cfg = self.config.read(cx).config().clone();

        let id_label = self.label("author-id", cfg.author.id.clone(), cx);
        let author_id_for_copy = cfg.author.id.clone();
        let id_row = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().font_family(caps.mono_font).text_size(px(12.)).child(id_label))
            .child(
                crate::ui::button::button(theme, "author-id-copy", crate::ui::button::Variant::Link)
                    .child(t!("settings.general.author_id.copy"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        platform::host(cx).write_clipboard(gpui::ClipboardItem::new_string(author_id_for_copy.clone()), cx);
                        cx.emit(PageEvent::Toast(t!("settings.general.author_id.copied").to_string()));
                    })),
            )
            .child(
                crate::ui::button::button(theme, "author-id-paste", crate::ui::button::Variant::Link)
                    .child(t!("settings.general.author_id.paste"))
                    .on_click(cx.listener(|_this, _, _, cx| {
                        let task = platform::host(cx).read_clipboard(cx);
                        cx.spawn(async move |page, cx| {
                            let item = task.await;
                            let _ = page.update(cx, |this, cx| {
                                this.apply_author_id_paste(item.and_then(|c| c.text()), cx);
                            });
                        })
                        .detach();
                    })),
            );

        let on = cfg.whats_new_after_updates;
        let whats_new = div()
            .id("whats-new-after-updates")
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .child(crate::ui::controls::checkbox(theme, on))
            .child(t!("settings.general.whats_new.toggle"))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.config.update(cx, |store, cx| {
                    store.update_mut(cx, |c| c.whats_new_after_updates = !on);
                });
            }));

        let field = |label: &'static str, hint: String, control: AnyElement| {
            div()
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
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                        .child(div().text_size(px(12.)).text_color(theme.muted).child(hint)),
                )
                .child(control)
        };

        let close_action_field = caps.supports_close_action_setting.then(|| {
            let current = cfg.close_action;
            let segmented = crate::ui::segmented::track(theme).children(CloseAction::ALL.into_iter().map(|action| {
                crate::ui::segmented::segment(theme, SharedString::from(format!("close-action-{}", action.id())), action == current)
                    .child(action.label())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.config.update(cx, |store, cx| {
                            store.update_mut(cx, |c| c.close_action = action);
                        });
                    }))
            }));
            let tray_available = self.tray_available;
            let quit_shortcut = keymap::keys_for("quit", &cfg)
                .into_iter()
                .next()
                .map(|k| platform::key_text(&k))
                .unwrap_or_else(|| platform::key_text("ctrl-q"));
            let control = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(segmented)
                .when(!tray_available, |d| {
                    let note = if caps.os == Os::Linux {
                        t!("settings.general.close_action.tray_unavailable_linux")
                    } else {
                        t!("settings.general.close_action.tray_unavailable")
                    };
                    d.child(div().text_size(px(12.)).text_color(theme.muted).child(note))
                })
                .into_any_element();
            field(t!("settings.general.close_action.label"), t!("settings.general.close_action.hint", shortcut = quit_shortcut), control)
        });

        div()
            .id("general")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .px_4()
            .pt_3()
            .pb_6()
            .child(crate::ui::text::page_title(theme, t!("settings.general.title"), None).pb_1())
            .child(field(
                t!("settings.general.author_name.label"),
                t!("settings.general.author_name.hint", os = caps.os_display_name),
                self.author_name_field.clone().into_any_element(),
            ))
            .child(field(t!("settings.general.author_id.label"), t!("settings.general.author_id.hint").into(), id_row.into_any_element()))
            .children(close_action_field)
            .child(field(
                t!("settings.general.whats_new.label"),
                t!("settings.general.whats_new.hint").into(),
                whats_new.into_any_element(),
            ))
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
