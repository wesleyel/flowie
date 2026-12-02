//! Sync settings tab: off / iCloud / self-hosted server, live sync status, conflict copies, and start-over reset.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, Window};

use crate::i18n::t;
use crate::pages::settings::SettingsPage;
use crate::pages::PageEvent;
use crate::platform;
use crate::services::sync::SyncTone;
use crate::ui::theme::active_theme;

impl SettingsPage {
    pub(super) fn render_sync(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = active_theme(cx);
        let scroll = self.scroll.clone();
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

        let toggle = crate::ui::segmented::track(theme).children(modes.into_iter().map(|(enabled, cloud, id, label)| {
            crate::ui::segmented::segment(theme, id, (enabled, cloud) == current).child(label).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.config.update(cx, |store, cx| {
                        store.update_mut(cx, |c| {
                            c.sync.enabled = enabled;
                            if enabled {
                                c.sync.icloud = cloud;
                            }
                        });
                    });
                    this.apply_sync_config(cx);
                },
            ))
        }));

        let server = self.sync_server_field.clone().into_any_element();
        let token = self.sync_token_field.clone().into_any_element();
        let status = self.render_sync_status(&cfg.sync, cx);
        let lost = self.render_lost(cx);
        let has_sync_session = self.session.read(cx).sync.session.is_some();

        let field = |label: String, hint: String, control: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .py_3()
                .border_t_1()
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

        div()
            .id("sync")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .px_4()
            .pt_3()
            .pb_6()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pb_1()
                    .child(crate::ui::text::page_title(theme, t!("settings.sync.title"), None))
                    .child(
                        div()
                            .px_1p5()
                            .rounded_sm()
                            .border_1()
                            .border_color(theme.accent)
                            .text_color(theme.accent)
                            .text_size(px(10.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t!("settings.sync.beta")),
                    ),
            )
            .child(div().text_size(px(12.)).text_color(theme.muted).pb_3().child(t!("settings.sync.intro")))
            .child(div().flex().flex_col().gap_3().pb_3().child(toggle).child(status))
            .when(on && !icloud, |d| {
                d.child(field(t!("settings.sync.server.label").into(), t!("settings.sync.server.hint").into(), server)).child(field(
                    t!("settings.sync.token.label").into(),
                    t!("settings.sync.token.hint").into(),
                    token,
                ))
            })
            .children(lost)
            .when(has_sync_session && !icloud, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .py_3()
                        .border_t_1()
                        .border_color(theme.divider)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(t!("settings.sync.start_over.label")))
                                .child(div().text_size(px(12.)).text_color(theme.muted).child(t!("settings.sync.start_over.hint"))),
                        )
                        .child(
                            div().child(
                                crate::ui::button::button(theme, "sync-start-over", crate::ui::button::Variant::Link)
                                    .child(t!("settings.sync.start_over.button"))
                                    .on_click(cx.listener(|this, _, window, cx| this.confirm_start_over(window, cx))),
                            ),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_sync_status(&self, sync_cfg: &crate::config::SyncConfig, cx: &gpui::App) -> AnyElement {
        let theme = active_theme(cx);
        let status = self.session.read(cx).sync_status(sync_cfg);
        let color = match status.tone {
            SyncTone::Idle => theme.muted,
            SyncTone::Active => theme.accent,
            SyncTone::Problem => theme.danger,
        };
        div()
            .flex()
            .items_start()
            .gap_3()
            .px_3()
            .py_2p5()
            .rounded(px(crate::ui::theme::R_LG))
            .bg(theme.code_bg)
            .child(div().flex_none().h(px(20.)).flex().items_center().child(crate::ui::icons::icon(
                status.icon,
                crate::ui::icons::MD,
                color,
            )))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .h(px(20.))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if status.tone == SyncTone::Problem { theme.danger } else { theme.text })
                                    .child(status.title),
                            )
                            .children(status.time.map(|time| div().flex_none().text_size(px(12.)).text_color(theme.muted).child(time))),
                    )
                    .children(status.detail.map(|detail| div().text_size(px(12.)).text_color(theme.muted).child(detail))),
            )
            .into_any_element()
    }

    fn render_lost(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = active_theme(cx);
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
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .py_2()
                    .border_t_1()
                    .border_color(theme.divider)
                    .child(div().text_size(px(12.)).text_color(theme.muted).child(format!("{whose} · {when}")))
                    .child(div().p_2().rounded_md().bg(theme.code_bg).child(excerpt_long(&copy.value)))
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(
                                crate::ui::button::button(theme, ("lost-restore", ix), crate::ui::button::Variant::Link)
                                    .child(t!("settings.sync.lost.restore"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.session.update(cx, |s, cx| s.restore_lost(ix, cx));
                                    })),
                            )
                            .child(
                                crate::ui::button::button(theme, ("lost-dismiss", ix), crate::ui::button::Variant::Link)
                                    .child(t!("settings.sync.lost.dismiss"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.session.update(cx, |s, cx| s.dismiss_lost(ix, cx));
                                    })),
                            ),
                    )
            })
            .collect::<Vec<_>>();

        Some(
            div()
                .flex()
                .flex_col()
                .pt_3()
                .border_t_1()
                .border_color(theme.divider)
                .child(div().font_weight(FontWeight::SEMIBOLD).child(t!("settings.sync.lost.label")))
                .child(div().text_size(px(12.)).text_color(theme.muted).pb_1().child(t!("settings.sync.lost.hint")))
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
