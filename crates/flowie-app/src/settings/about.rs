//! About settings tab: projects version, bullet count, update state, and
//! contact links into [`flowie_ui::components::settings::AboutTabProps`].

use gpui::{prelude::*, AnyElement, Context};

use crate::command_schema::BindingTarget;
use crate::page::PageEvent;
use crate::services::updater::UpdateState;
use crate::settings::SettingsPage;
use flowie_ui::build_info::{running_version, UpdateChannel};
use flowie_ui::components::settings::{
    AboutContactProps, AboutFontNoticeProps, AboutTabIntent, AboutTabProps, AboutToggleRowProps, AboutUpdateAction, AboutUpdatesProps,
};
use flowie_ui::i18n::t;
use flowie_ui::platform;

impl SettingsPage {
    pub(super) fn render_about(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let caps = platform::host(cx).capabilities().clone();
        let cfg = self.config.read(cx).config().clone();

        let version = running_version();
        let commit = flowie_ui::build_info::commit();
        let nodes = self.session.read(cx).ws.tree.len();

        let version_label = self.label("version", format!("{version} ({commit})"), cx);
        let bullets_label = self.label("bullets", format!("{nodes}"), cx);

        let updates = caps.supports_updates().then(|| {
            let state = self.updater.as_ref().map(|u| u.read(cx).state.clone()).unwrap_or(UpdateState::Idle);
            let status_description = match &state {
                UpdateState::Idle => None,
                UpdateState::Checking => Some(t!("settings.about.updates.checking").into()),
                UpdateState::UpToDate { .. } => Some(t!("settings.about.updates.up_to_date").into()),
                UpdateState::Available { release, .. } => Some(t!("settings.about.updates.available", version = release.version).into()),
                UpdateState::Downloading { downloaded, total, .. } => {
                    let percent = total.filter(|&t| t > 0).map(|t| (downloaded * 100 / t).min(100)).unwrap_or(0);
                    Some(t!("settings.about.updates.downloading", percent = percent).into())
                }
                UpdateState::Installing { .. } => Some(t!("settings.about.updates.installing").into()),
                UpdateState::Failed { message, .. } => Some(t!("settings.about.updates.failed", error = message).into()),
            };
            let status_action = match &state {
                UpdateState::Checking => AboutUpdateAction::Checking(t!("settings.about.updates.checking").into()),
                UpdateState::Available { .. }
                | UpdateState::Downloading { .. }
                | UpdateState::Installing { .. }
                | UpdateState::Failed { release: Some(_), .. } => AboutUpdateAction::View(t!("settings.about.updates.view").into()),
                _ => AboutUpdateAction::CheckNow(t!("settings.about.updates.check_now").into()),
            };

            AboutUpdatesProps {
                title: t!("settings.about.group.updates").into(),
                auto_check: AboutToggleRowProps {
                    label: t!("settings.about.updates.auto_check").into(),
                    hint: t!("settings.about.updates.auto_check_hint").into(),
                    on: cfg.auto_check_updates,
                },
                prereleases: caps.supports_prereleases().then(|| AboutToggleRowProps {
                    label: t!("settings.about.updates.prereleases").into(),
                    hint: t!("settings.about.updates.prereleases_hint").into(),
                    on: cfg.update_channel() == UpdateChannel::Rc,
                }),
                nightly: caps.supports_prereleases().then(|| AboutToggleRowProps {
                    label: t!("settings.about.updates.nightly").into(),
                    hint: t!("settings.about.updates.nightly_hint").into(),
                    on: cfg.update_channel() == UpdateChannel::Nightly,
                }),
                status_label: t!("settings.about.updates.status").into(),
                status_description,
                status_action,
            }
        });

        let entity = cx.entity();
        AboutTabProps {
            app_name: "Flowie".into(),
            version_prefix: t!("settings.about.version").into(),
            version_value: version_label.into_any_element(),
            bullets_label: t!("settings.about.bullets").into(),
            bullets_value: bullets_label.into_any_element(),
            updates,
            contact: AboutContactProps {
                title: t!("settings.about.group.contact").into(),
                feedback_label: t!("settings.about.feedback").into(),
                feedback_hint: t!("settings.about.feedback_hint").into(),
                feedback_button_label: t!("settings.about.write").into(),
                github_label: t!("settings.about.github").into(),
                github_hint: t!("settings.about.github_hint").into(),
                github_button_label: t!("settings.about.open").into(),
            },
            font_notice: Some(AboutFontNoticeProps {
                label: t!("settings.about.math_font_license.label").into(),
                hint: t!("settings.about.math_font_license.hint").into(),
                copy_label: t!("settings.about.math_font_license.copy").into(),
            }),
            scroll: &self.scroll,
        }
        .paint(cx, move |intent, _, app| {
            entity.update(app, |this, cx| this.on_about_intent(intent, cx));
        })
    }

    fn on_about_intent(&mut self, intent: AboutTabIntent, cx: &mut Context<Self>) {
        match intent {
            AboutTabIntent::ToggleAutoCheckUpdates => {
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.auto_check_updates = !c.auto_check_updates));
            }
            AboutTabIntent::TogglePrereleases | AboutTabIntent::ToggleNightly => {
                if self
                    .updater
                    .as_ref()
                    .is_some_and(|u| matches!(u.read(cx).state, UpdateState::Downloading { .. } | UpdateState::Installing { .. }))
                {
                    return;
                }
                let chosen = if intent == AboutTabIntent::ToggleNightly { UpdateChannel::Nightly } else { UpdateChannel::Rc };
                self.config.update(cx, |store, cx| {
                    store.update_mut(cx, |c| {
                        let next = if c.update_channel() == chosen { UpdateChannel::Stable } else { chosen };
                        c.set_update_channel(next);
                    })
                });
                if let Some(updater) = self.updater.clone() {
                    updater.update(cx, |svc, cx| svc.check_channel_change(running_version(), cx));
                }
            }
            AboutTabIntent::CheckOrViewUpdates => {
                cx.emit(PageEvent::Dispatch(BindingTarget::simple("app.check_updates")));
            }
            AboutTabIntent::WriteFeedback => {
                cx.emit(PageEvent::Dispatch(BindingTarget::simple("app.feedback")));
            }
            AboutTabIntent::CopyMathFontLicense => {
                platform::host(cx).write_clipboard(gpui::ClipboardItem::new_string(mathglyph::STIX_FONT_LICENSE.to_owned()), cx);
                cx.emit(PageEvent::Toast(t!("settings.about.math_font_license.copied").to_string()));
            }
            AboutTabIntent::OpenGitHub => {
                platform::host(cx).open_url(platform::REPOSITORY_URL, cx);
            }
        }
    }
}
