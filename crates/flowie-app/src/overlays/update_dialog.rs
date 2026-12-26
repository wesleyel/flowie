//! Modal update dialog showing release notes (via an ephemeral `NodePage`, like What's New),
//! download progress, and install/skip actions.

use std::collections::HashMap;

use flowie_core::ROOT;
use flowie_doc::Workspace;
use gpui::{prelude::*, Context, Entity, EventEmitter, FocusHandle, Render, ScrollHandle, Subscription, Window};

use crate::outline::node_page::NodePage;
use crate::outline::whats_new::{release_body_tree, release_versions_tree};
use crate::services::config_store::{ConfigEvent, ConfigStore};
use crate::services::session::{DocumentSession, SessionEvent};
use crate::services::updater::{UpdateEvent, UpdateRelease, UpdateService, UpdateState};
use flowie_ui::components::update_dialog::{download_fraction, UpdateDialogIntent, UpdateDialogProps, UpdatePrimaryKind, UpdateStatus};
use flowie_ui::i18n::{self, t};
use flowie_ui::platform::{self, UpdateKind};
use flowie_ui::ui::anim::EnterAnim;

#[derive(Clone, Debug)]
pub enum UpdateDialogEvent {
    Install(UpdateRelease),
    Skip(String),
    Close,
}

pub struct UpdateDialog {
    updater: Entity<UpdateService>,
    release: UpdateRelease,
    current_version: &'static str,
    locale: &'static str,
    notes_session: Entity<DocumentSession>,
    notes_page: Entity<NodePage>,
    notes_empty: bool,
    scroll: ScrollHandle,
    shown_state: Option<std::mem::Discriminant<UpdateState>>,
    focus: FocusHandle,
    pub(crate) entrance: EnterAnim,
    _subs: Vec<Subscription>,
}

impl EventEmitter<UpdateDialogEvent> for UpdateDialog {}

impl UpdateDialog {
    pub fn new(
        updater: Entity<UpdateService>,
        release: UpdateRelease,
        current_version: &'static str,
        config: Entity<ConfigStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);

        let locale = i18n::active();
        let tree = build_notes_tree(&release, locale);
        let notes_empty = tree.children(ROOT).is_empty();
        let notes_session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let notes_page = cx.new(|cx| {
            let mut np = NodePage::new(notes_session.clone(), config.clone(), ROOT, HashMap::new(), cx);
            np.ephemeral = true;
            np.reading_mode = true;
            np.compact_capture = true;
            np
        });

        let sub_updater = cx.subscribe(&updater, |this, _, ev: &UpdateEvent, cx| {
            if matches!(ev, UpdateEvent::StateChanged) {
                if let Some(rel) = this.updater.read(cx).available_release().cloned() {
                    if rel != this.release {
                        this.release = rel;
                        this.rebuild_notes(i18n::active(), cx);
                    }
                }
                cx.notify();
            }
        });
        let sub_config = cx.subscribe(&config, |this, _, ev: &ConfigEvent, cx| {
            if matches!(ev, ConfigEvent::Changed { .. } | ConfigEvent::ReloadedFromDisk) {
                let active_loc = i18n::active();
                if this.locale != active_loc {
                    this.rebuild_notes(active_loc, cx);
                }
                cx.notify();
            }
        });

        Self {
            updater,
            release,
            current_version,
            locale,
            notes_session,
            notes_page,
            notes_empty,
            scroll: ScrollHandle::new(),
            shown_state: None,
            focus,
            entrance: EnterAnim::start(cx),
            _subs: vec![sub_updater, sub_config],
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn rebuild_notes(&mut self, locale: &'static str, cx: &mut Context<Self>) {
        self.locale = locale;
        let tree = build_notes_tree(&self.release, locale);
        self.notes_empty = tree.children(ROOT).is_empty();
        self.notes_page.update(cx, |np, _| {
            np.reading_mode = true;
        });
        self.notes_session.update(cx, |s, cx| {
            s.ws = Workspace::new(tree);
            cx.emit(SessionEvent::WorkspaceReset);
        });
    }

    fn on_intent(&mut self, intent: &UpdateDialogIntent, _: &mut Window, cx: &mut Context<Self>) {
        let update_kind = platform::host(cx).capabilities().update_kind;
        let is_app_store = update_kind == UpdateKind::AppStore;
        let can_install = update_kind == UpdateKind::Web || is_app_store || self.release.asset.is_some();
        let download_url = "https://flowie.org/download/";

        match *intent {
            UpdateDialogIntent::OpenNotes => {
                let notes_url =
                    if is_app_store { format!("https://flowie.org/changelog/#{}", self.release.tag) } else { self.release.url.clone() };
                platform::host(cx).open_url(&notes_url, cx);
            }
            UpdateDialogIntent::OpenDownload => {
                platform::host(cx).open_url(download_url, cx);
            }
            UpdateDialogIntent::Primary => {
                if is_app_store {
                    let store_url = if self.release.url.is_empty() { platform::APP_STORE_URL } else { self.release.url.as_str() };
                    platform::host(cx).open_url(store_url, cx);
                    cx.emit(UpdateDialogEvent::Close);
                } else if can_install {
                    cx.emit(UpdateDialogEvent::Install(self.release.clone()));
                } else {
                    platform::host(cx).open_url(download_url, cx);
                    cx.emit(UpdateDialogEvent::Close);
                }
            }
            UpdateDialogIntent::Skip => {
                cx.emit(UpdateDialogEvent::Skip(self.release.version.clone()));
            }
            UpdateDialogIntent::Close => {
                cx.emit(UpdateDialogEvent::Close);
            }
        }
    }
}

fn build_notes_tree(release: &UpdateRelease, locale: &str) -> flowie_core::Tree {
    if release.history.len() > 1 {
        let versions: Vec<(&str, &str, &str)> =
            release.history.iter().map(|h| (h.version.as_str(), h.date.as_str(), h.localized_notes(locale))).collect();
        return release_versions_tree(&versions);
    }
    release_body_tree(release.localized_notes(locale))
}

fn format_bytes(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    const KB: f64 = 1024.0;
    if bytes as f64 >= MB {
        format!("{:.1} MB", bytes as f64 / MB)
    } else if bytes as f64 >= KB {
        format!("{:.0} KB", bytes as f64 / KB)
    } else {
        format!("{bytes} B")
    }
}

fn state_is_failed(state: &UpdateState) -> bool {
    matches!(state, UpdateState::Failed { .. })
}

impl Render for UpdateDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let release = &self.release;
        let state = self.updater.read(cx).state.clone();
        // Reveal a new failure or progress notice, not every download tick.
        let phase = std::mem::discriminant(&state);
        if self.shown_state.replace(phase) != Some(phase) {
            self.scroll.scroll_to_top_of_item(0);
        }

        let update_kind = platform::host(cx).capabilities().update_kind;
        let is_web = update_kind == UpdateKind::Web;
        let is_app_store = update_kind == UpdateKind::AppStore;
        let can_install = is_web || is_app_store || release.asset.is_some();

        let (downloading, installing, status) = match &state {
            UpdateState::Downloading { downloaded, total, .. } => {
                let fraction = download_fraction(*downloaded, *total);
                let label = match total {
                    Some(t) if *t > 0 => {
                        let pct = ((*downloaded as f64 / *t as f64) * 100.0).round().clamp(0.0, 100.0) as u64;
                        t!("update_dialog.downloading_pct", done = format_bytes(*downloaded), total = format_bytes(*t), percent = pct)
                    }
                    _ => t!("update_dialog.downloading_bytes", done = format_bytes(*downloaded)),
                };
                (true, false, Some(UpdateStatus::Progress { label: label.into(), fraction }))
            }
            UpdateState::Installing { .. } => {
                (false, true, Some(UpdateStatus::Progress { label: t!("update_dialog.installing").into(), fraction: Some(1.0) }))
            }
            UpdateState::Failed { message, .. } => (
                false,
                false,
                Some(UpdateStatus::Failed { message: message.clone().into(), download_label: t!("update_dialog.open_download").into() }),
            ),
            _ if !can_install => (false, false, Some(UpdateStatus::Unavailable { message: t!("update_dialog.unavailable").into() })),
            _ => (false, false, None),
        };

        let busy = downloading || installing;
        let (primary_kind, primary_label) = if is_app_store {
            (UpdatePrimaryKind::OpenAppStore, t!("update_dialog.open_app_store").into())
        } else if can_install {
            let label = if is_web {
                t!("update_dialog.refresh_install")
            } else if state_is_failed(&state) {
                t!("update_dialog.retry")
            } else {
                t!("update_dialog.install")
            };
            (UpdatePrimaryKind::Install, label.into())
        } else {
            (UpdatePrimaryKind::OpenDownload, t!("update_dialog.open_download").into())
        };

        let notes = (!self.notes_empty).then(|| self.notes_page.clone().into_any_element());

        let motion = self.entrance.sample(window, cx);
        UpdateDialogProps {
            title: t!("update_dialog.title", version = release.version.as_str()).into(),
            candidate_badge: release.prerelease.then(|| t!("update_dialog.candidate").into()),
            subtitle: t!("update_dialog.subtitle", current = self.current_version, date = release.date.as_str()).into(),
            open_notes_label: t!("update_dialog.open_notes").into(),
            status,
            notes,
            empty_notes_label: t!("update_dialog.no_notes").into(),
            skip_label: t!("update_dialog.skip").into(),
            later_label: t!("update_dialog.later").into(),
            primary_label,
            primary_kind,
            busy,
            installing,
        }
        .paint_with_motion(&self.focus, &self.scroll, motion, window, cx, cx.listener(Self::on_intent))
    }
}
