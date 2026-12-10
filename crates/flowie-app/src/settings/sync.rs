//! Sync settings tab: off / iCloud / self-hosted server, live sync status, conflict copies, and start-over reset.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, Window};

use crate::page::PageEvent;
use crate::services::sync::SyncTone;
use crate::settings::SettingsPage;
use flowie_ui::components::{Button, CodeBlock, Segment, Segmented, SettingRow, SettingsGroup};
use flowie_ui::i18n::t;
use flowie_ui::platform;
use flowie_ui::ui::icons::{icon, MD};
use flowie_ui::ui::styled::{h_flex, v_flex, StyledExt, Surface};
use flowie_ui::ui::theme::ActiveTheme;

impl SettingsPage {
    pub(super) fn render_sync(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let supports_icloud = platform::host(cx).capabilities().supports_icloud;
        let cfg = self.config.read(cx).config().clone();
        let on = cfg.sync.enabled;
        let icloud = on && cfg.sync.icloud;

        let mut modes = vec![(false, false, "sync-off", t!("settings.sync.mode.off"))];
        if supports_icloud {
            modes.push((true, true, "sync-icloud", t!("settings.sync.mode.icloud")));
        }
        modes.push((true, false, "sync-server", t!("settings.sync.mode.server")));
        let current = (on, icloud);

        let toggle = Segmented::new().children(modes.into_iter().map(|(enabled, cloud, id, label)| {
            Segment::new(id, (enabled, cloud) == current).label(label).on_click(cx.listener(move |this, _, _, cx| {
                this.config.update(cx, |store, cx| {
                    store.update_mut(cx, |c| {
                        c.sync.enabled = enabled;
                        if enabled {
                            c.sync.icloud = cloud;
                        }
                    });
                });
                this.apply_sync_config(cx);
            }))
        }));

        let server = self.sync_server_field.clone();
        let token = self.sync_token_field.clone();
        let status = self.render_sync_status(&cfg.sync, cx);
        let lost = self.render_lost(cx);
        let has_sync_session = self.session.read(cx).sync.session.is_some();

        let mut connection = SettingsGroup::new()
            .description(t!("settings.sync.intro"))
            .child(SettingRow::new(t!("settings.sync.mode.label")).control(toggle))
            .child(SettingRow::untitled().control(status).stacked());
        if on && !icloud {
            connection = connection
                .child(
                    SettingRow::new(t!("settings.sync.server.label"))
                        .description(t!("settings.sync.server.hint"))
                        .control(server)
                        .stacked(),
                )
                .child(
                    SettingRow::new(t!("settings.sync.token.label")).description(t!("settings.sync.token.hint")).control(token).stacked(),
                );
        }

        let mut groups = vec![connection.into_any_element()];
        groups.extend(lost);
        if has_sync_session && !icloud {
            groups.push(
                SettingsGroup::new()
                    .child(
                        SettingRow::new(t!("settings.sync.start_over.label")).description(t!("settings.sync.start_over.hint")).control(
                            Button::secondary("sync-start-over", t!("settings.sync.start_over.button"))
                                .on_click(cx.listener(|this, _, window, cx| this.confirm_start_over(window, cx))),
                        ),
                    )
                    .into_any_element(),
            );
        }
        self.tab_body("sync", cx, groups)
    }

    fn render_sync_status(&mut self, sync_cfg: &flowie_ui::config::SyncConfig, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let status = self.session.read(cx).sync_status(sync_cfg);
        let needs_store = status.needs_app_store;
        let color = match status.tone {
            SyncTone::Idle => theme.colors.muted,
            SyncTone::Active => theme.colors.accent,
            SyncTone::Problem => theme.colors.danger,
        };
        div()
            .flex()
            .items_start()
            .gap_3()
            .px_3()
            .py_2p5()
            .surface(&theme, Surface::Code)
            .rounded(theme.radius.lg)
            .child(h_flex().flex_none().h(px(20.)).child(icon(status.icon, MD, color)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .justify_between()
                            .gap_3()
                            .h(px(20.))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if status.tone == SyncTone::Problem { theme.colors.danger } else { theme.colors.text })
                                    .child(status.title),
                            )
                            .when_some(status.time, |d, time| {
                                d.child(div().flex_none().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(time))
                            }),
                    )
                    .when_some(status.detail, |d, detail| {
                        d.child(div().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(detail))
                    })
                    .when(needs_store, |d| {
                        d.child(
                            div().pt_1p5().child(
                                Button::secondary("open-app-store", t!("settings.sync.icloud.open_store"))
                                    .on_click(cx.listener(|_, _, _, cx| platform::host(cx).open_url(platform::APP_STORE_URL, cx))),
                            ),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_lost(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = self.session.read(cx);
        let copies = s.ws.sync.lost();
        if copies.is_empty() {
            return None;
        }
        let rows = copies
            .iter()
            .enumerate()
            .rev()
            .map(|(ix, copy)| {
                let bullet = s.ws.tree.get(copy.id).map(|n| flowie_core::markup::plain_text(&n.text));
                let whose = match (copy.field.as_str(), bullet) {
                    (_, None) => t!("settings.sync.lost.deleted").to_string(),
                    ("note", Some(text)) => t!("settings.sync.lost.note_of", bullet = excerpt(&text)),
                    (_, Some(text)) => t!("settings.sync.lost.text_of", bullet = excerpt(&text)),
                };
                let when = chrono::DateTime::from_timestamp_millis(copy.at)
                    .map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
                    .unwrap_or_default();
                SettingRow::untitled()
                    .description(format!("{whose} · {when}"))
                    .child(CodeBlock::new().child(excerpt_long(&copy.value)))
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(Button::link(("lost-restore", ix), t!("settings.sync.lost.restore")).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.session.update(cx, |s, cx| s.restore_lost(ix, cx));
                                },
                            )))
                            .child(Button::link(("lost-dismiss", ix), t!("settings.sync.lost.dismiss")).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.session.update(cx, |s, cx| s.dismiss_lost(ix, cx));
                                },
                            ))),
                    )
            })
            .collect::<Vec<_>>();

        Some(
            SettingsGroup::new()
                .title(t!("settings.sync.lost.label"))
                .description(t!("settings.sync.lost.hint"))
                .children(rows)
                .into_any_element(),
        )
    }

    fn confirm_start_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            t!("settings.sync.start_over.confirm"),
            Some(t!("settings.sync.start_over.detail")),
            &[
                gpui::PromptButton::cancel(t!("settings.sync.start_over.cancel")),
                gpui::PromptButton::new(t!("settings.sync.start_over.button")),
            ],
            cx,
        );
        cx.spawn_in(window, async move |page, cx| {
            if matches!(answer.await, Ok(1)) {
                let _ = page.update(cx, |_, cx| {
                    cx.emit(PageEvent::ResetWorkspace);
                });
            }
        })
        .detach();
    }
}

fn excerpt(text: &str) -> String {
    let line = text.lines().next().unwrap_or("").trim();
    match line.char_indices().nth(40) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line.to_string(),
    }
}

fn excerpt_long(text: &str) -> String {
    match text.char_indices().nth(400) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text.to_string(),
    }
}
