//! Sync settings tab: projects sync mode, live sync status, overwritten conflict
//! copies, and start-over reset into [`flowie_ui::components::settings::SyncTabProps`].

use gpui::{AnyElement, App, Context, Window};

use crate::page::PageEvent;
use crate::services::sync::SyncTone;
use crate::settings::SettingsPage;
use flowie_ui::components::settings::{
    SyncConflictIntent, SyncConflictView, SyncLostCopiesProps, SyncModeOption, SyncServerFieldsProps, SyncStartOverProps, SyncStatusTone,
    SyncStatusView, SyncTabIntent, SyncTabProps,
};
use flowie_ui::i18n::t;
use flowie_ui::platform;

impl SettingsPage {
    pub(super) fn render_sync(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let supports_icloud = platform::host(cx).capabilities().supports_icloud;
        let cfg = self.config.read(cx).config().clone();
        let on = cfg.sync.enabled;
        let icloud = on && cfg.sync.icloud;

        let mut modes = vec![SyncModeOption { enabled: false, icloud: false, id: "sync-off", label: t!("settings.sync.mode.off").into() }];
        if supports_icloud {
            modes.push(SyncModeOption { enabled: true, icloud: true, id: "sync-icloud", label: t!("settings.sync.mode.icloud").into() });
        }
        modes.push(SyncModeOption { enabled: true, icloud: false, id: "sync-server", label: t!("settings.sync.mode.server").into() });

        let status = self.project_sync_status(&cfg.sync, cx);
        let lost_cards = self.project_lost_conflicts(cx);
        let has_sync_session = self.session.read(cx).sync.session.is_some();

        let server_fields = (on && !icloud).then(|| SyncServerFieldsProps {
            server_label: t!("settings.sync.server.label").into(),
            server_hint: t!("settings.sync.server.hint").into(),
            server_field: self.sync_server_field.clone(),
            token_label: t!("settings.sync.token.label").into(),
            token_hint: t!("settings.sync.token.hint").into(),
            token_field: self.sync_token_field.clone(),
        });

        let lost_copies = (!lost_cards.is_empty()).then(|| SyncLostCopiesProps {
            title: t!("settings.sync.lost.label").into(),
            hint: t!("settings.sync.lost.hint").into(),
            cards: lost_cards,
        });

        let start_over = (has_sync_session && !icloud).then(|| SyncStartOverProps {
            title: t!("settings.sync.group.reset").into(),
            label: t!("settings.sync.start_over.label").into(),
            hint: t!("settings.sync.start_over.hint").into(),
            button_label: t!("settings.sync.start_over.button").into(),
        });

        let entity = cx.entity();
        SyncTabProps {
            connection_title: t!("settings.sync.group.connection").into(),
            intro: t!("settings.sync.intro").into(),
            mode_label: t!("settings.sync.mode.label").into(),
            modes,
            current_mode: (on, icloud),
            status,
            server_fields,
            lost_copies,
            start_over,
            scroll: &self.scroll,
        }
        .paint(cx, move |intent, window, app| {
            entity.update(app, |this, cx| this.on_sync_intent(intent, window, cx));
        })
    }

    fn on_sync_intent(&mut self, intent: SyncTabIntent, window: &mut Window, cx: &mut Context<Self>) {
        match intent {
            SyncTabIntent::SetMode { enabled, icloud } => {
                self.config.update(cx, |store, cx| {
                    store.update_mut(cx, |c| {
                        c.sync.enabled = enabled;
                        if enabled {
                            c.sync.icloud = icloud;
                        }
                    });
                });
                self.apply_sync_config(cx);
            }
            SyncTabIntent::OpenAppStore => {
                platform::host(cx).open_url(platform::APP_STORE_URL, cx);
            }
            SyncTabIntent::Conflict(SyncConflictIntent::Restore(ix)) => {
                self.session.update(cx, |s, cx| s.restore_lost(ix, cx));
            }
            SyncTabIntent::Conflict(SyncConflictIntent::Dismiss(ix)) => {
                self.session.update(cx, |s, cx| s.dismiss_lost(ix, cx));
            }
            SyncTabIntent::StartOver => self.confirm_start_over(window, cx),
        }
    }

    fn project_sync_status(&self, sync_cfg: &crate::config::SyncConfig, cx: &App) -> SyncStatusView {
        let status = self.session.read(cx).sync_status(sync_cfg);
        let tone = match status.tone {
            SyncTone::Idle => SyncStatusTone::Idle,
            SyncTone::Active => SyncStatusTone::Active,
            SyncTone::Problem => SyncStatusTone::Problem,
        };
        SyncStatusView {
            icon: status.icon,
            tone,
            title: status.title.into(),
            time: status.time.map(Into::into),
            detail: status.detail.map(Into::into),
            store_action_label: status.needs_app_store.then(|| t!("settings.sync.icloud.open_store")),
        }
    }

    fn project_lost_conflicts(&self, cx: &App) -> Vec<SyncConflictView> {
        let s = self.session.read(cx);
        let copies = s.ws.sync.lost();
        copies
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
                SyncConflictView {
                    index: ix,
                    summary: format!("{whose} · {when}").into(),
                    excerpt: excerpt_long(&copy.value).into(),
                    restore_label: t!("settings.sync.lost.restore"),
                    dismiss_label: t!("settings.sync.lost.dismiss"),
                }
            })
            .collect()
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
