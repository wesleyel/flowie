//! Sync with a self-hosted server or, on the Mac App Store build, through iCloud (Settings →
//! Sync, wiki: Per-Node-Sync §5.2, §6): when the driver runs, how the outline feeds it, and
//! what the window shows of it.

#[cfg(not(target_family = "wasm"))]
mod desktop;
#[cfg(target_family = "wasm")]
mod web;

use std::time::Duration;

#[cfg(not(target_family = "wasm"))]
use desktop as imp;
#[cfg(target_family = "wasm")]
use web as imp;

use flowie_core::{NodeId, ROOT};
use flowie_doc::{SyncPhase, Workspace};
use flowie_sync::RecordStore;
use futures::channel::mpsc::UnboundedSender;
use gpui::{Context, Task};
use serde::{Deserialize, Serialize};

use super::{Field, Outline, Target};

/// The outline's name on the server. One outline per server for now.
const ZONE: &str = "outline";
/// How often sync looks in while nothing wakes it: to apply what was held for the row being
/// edited once editing ends, and to send what an agent saved.
const IDLE_PUMP: Duration = Duration::from_secs(2);

/// Sync as Settings → Sync sets it up.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncConfig {
    #[serde(default)]
    pub enabled: bool,
    /// Through iCloud instead of a server (macOS).
    #[serde(default)]
    pub icloud: bool,
    /// The server's address (`https://sync.example.com`).
    #[serde(default)]
    pub server: String,
    /// This device's token, from `flowie-server token add`.
    #[serde(default)]
    pub token: String,
}

impl SyncConfig {
    fn ready(&self) -> bool {
        self.enabled && (self.icloud || !self.server.trim().is_empty() && !self.token.trim().is_empty())
    }

    /// The name sync keeps its place under, so another server starts afresh.
    fn remote(&self) -> String {
        if self.icloud {
            return "icloud".to_string();
        }
        format!("{}#{ZONE}", self.server.trim().trim_end_matches('/'))
    }

    /// What a working sync goes through: the account, or the server's address.
    fn through(&self) -> String {
        if self.enabled && self.icloud {
            crate::app::i18n::t!("settings.sync.icloud.hint").to_string()
        } else {
            self.server.trim().to_string()
        }
    }
}

/// Sync as the outline holds it: the session while sync runs, and what starting and starting
/// over need from the rest of the app.
#[derive(Default)]
pub(crate) struct SyncState {
    /// Sync with a server, while it is on (Settings → Sync).
    session: Option<SyncSession>,
    /// The tutorial this device added last (meta `tutorial`), which a first sync leaves out
    /// while it is untouched.
    tutorial: Option<NodeId>,
    /// Where the writer reports save errors (and recovery), for a workspace opened again.
    save_status: Option<UnboundedSender<Option<String>>>,
    /// Why a backend (such as iCloud), turned on, didn't start.
    unavailable: Option<SyncStatus>,
}

impl SyncState {
    pub(crate) fn new(tutorial: Option<NodeId>) -> Self {
        SyncState { tutorial, ..Default::default() }
    }

    /// The running session, while sync is on.
    pub(crate) fn session(&self) -> Option<&SyncSession> {
        self.session.as_ref()
    }

    /// Where a workspace opened again (by starting over) reports save errors.
    pub(crate) fn set_save_status(&mut self, tx: UnboundedSender<Option<String>>) {
        self.save_status = Some(tx);
    }

    /// This device just added the tutorial at `root`.
    pub(crate) fn tutorial_added(&mut self, root: NodeId) {
        self.tutorial = Some(root);
    }
}

/// How a sync status should look: quiet, at work, or needing attention.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyncTone {
    Idle,
    Active,
    Problem,
}

/// Where sync stands, as the toolbar's cloud and Settings → Sync show it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SyncStatus {
    pub icon: &'static str,
    pub tone: SyncTone,
    /// A few words: "Up to date", "Can't sync".
    pub title: String,
    /// What it means or why, in a sentence.
    pub detail: Option<String>,
    /// When everything was last in sync, shown beside the title.
    pub time: Option<String>,
}

impl SyncStatus {
    fn new(icon: &'static str, tone: SyncTone, title: impl Into<String>, detail: Option<String>) -> Self {
        SyncStatus { icon, tone, title: title.into(), detail, time: None }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct DriverStatus {
    pub phase: SyncPhase,
    /// Optional backend-specific UI status (used by macOS iCloud for Checking / Offline / Unavailable).
    pub custom: Option<SyncStatus>,
}

impl Default for DriverStatus {
    fn default() -> Self {
        DriverStatus { phase: SyncPhase::Syncing, custom: None }
    }
}

pub(super) trait SyncBackend {
    fn pump(&mut self, ws: &mut Workspace) -> bool;
    fn caught_up(&self) -> bool;
    fn received(&self) -> usize;
    fn release_saves(&mut self);
    fn status(&self, ws: &Workspace, through: &str) -> DriverStatus;
}

/// Sync running for this outline (it outlives a window closed to the tray).
pub struct SyncSession {
    config: SyncConfig,
    driver: Box<dyn SyncBackend>,
    status: DriverStatus,
    /// Never synced with this server before: saves wait for the first fetch (`pump_sync`).
    first: bool,
    /// The untouched tutorial this device had before the first fetch.
    tutorial: Option<NodeId>,
    /// When everything was last in sync (local time, for Settings).
    pub last_synced: Option<chrono::DateTime<chrono::Local>>,
    _pump: Task<()>,
}

impl Outline {
    /// Where sync stands, for the toolbar and Settings → Sync.
    pub(crate) fn sync_status(&self) -> SyncStatus {
        use crate::app::i18n::t;
        let config = &self.config.sync;
        let icloud = config.enabled && config.icloud;
        let through = config.through();
        let Some(session) = self.sync.session() else {
            return match (config.enabled, &self.sync.unavailable) {
                (false, _) => SyncStatus::new(
                    "cloud-off",
                    SyncTone::Idle,
                    t!("settings.sync.status.off"),
                    Some(t!("settings.sync.backup").to_string()),
                ),
                (true, Some(status)) if icloud => status.clone(),
                (true, _) => SyncStatus::new(
                    "cloud-off",
                    SyncTone::Idle,
                    t!("settings.sync.status.incomplete"),
                    Some(t!("settings.sync.status.incomplete_hint").to_string()),
                ),
            };
        };
        if let Some(custom) = &session.status.custom {
            return custom.clone();
        }
        match &session.status.phase {
            SyncPhase::Syncing => SyncStatus::new("refresh-cw", SyncTone::Active, t!("settings.sync.status.syncing"), Some(through)),
            SyncPhase::Synced => SyncStatus {
                time: session.last_synced.map(|at| t!("settings.sync.status.last_synced", time = at.format("%H:%M").to_string())),
                ..SyncStatus::new("cloud-check", SyncTone::Active, t!("settings.sync.status.synced"), Some(through))
            },
            SyncPhase::Offline(error) => SyncStatus::new(
                "cloud-alert",
                SyncTone::Problem,
                t!("settings.sync.status.offline"),
                Some(t!("settings.sync.status.offline_detail", error = error)),
            ),
        }
    }

    /// Start, restart or stop sync to match the settings. Not while a sync field is being
    /// typed in: that would connect with half an address.
    pub(crate) fn apply_sync_config(&mut self, cx: &mut Context<Self>) {
        if matches!(self.edit_target(), Some(Target::Field(Field::SyncServer | Field::SyncToken))) {
            return;
        }
        let config = self.config.sync.clone();
        if self.sync.session.as_ref().is_some_and(|s| s.config == config) || (self.sync.session.is_none() && !config.ready()) {
            return;
        }
        self.sync.session = None;
        self.sync.unavailable = None;
        cx.notify();
        if !config.ready() || self.ws.writer.is_none() {
            return;
        }
        if let Err(status) = imp::precheck(&config) {
            self.sync.unavailable = Some(status);
            return;
        }
        // Another backend than last time gets the whole outline (`use_remote`).
        let fresh = self.ws.use_remote(&config.remote());
        let first = self.ws.cursor().is_none();
        if first {
            // Never synced with this server: keep the outline as it was before merging.
            if let Err(error) = self.snapshot_before_sync() {
                self.toast(crate::app::i18n::t!("sync.snapshot_failed", error = error));
                return;
            }
        }
        let (wake, mut woken) = futures::channel::mpsc::unbounded::<()>();
        let tutorial = if first { self.untouched_tutorial() } else { None };
        let wake = move || {
            let _ = wake.unbounded_send(());
        };
        let driver = match imp::start_driver(&config, &self.ws, self.db_path.as_deref(), ZONE, fresh, first, wake, cx) {
            Ok(Some(driver)) => driver,
            Ok(None) => return,
            Err(status) => {
                self.sync.unavailable = Some(status);
                return;
            }
        };
        let pump = cx.spawn(async move |this, cx| {
            use futures::StreamExt;
            loop {
                let next = woken.next();
                let idle = cx.background_executor().timer(IDLE_PUMP);
                futures::pin_mut!(next);
                if let futures::future::Either::Left((None, _)) = futures::future::select(next, idle).await {
                    break;
                }
                if this.update(cx, |this, cx| this.pump_sync(cx)).is_err() {
                    break;
                }
            }
        });
        let session = SyncSession { config, driver, status: DriverStatus::default(), first, tutorial, last_synced: None, _pump: pump };
        self.sync.session = Some(session);
        self.pump_sync(cx);
    }

    /// Hand sync what changed here and take what came in. Called when sync wakes, every
    /// `IDLE_PUMP`, and after each save so edits go out at once.
    pub(crate) fn pump_sync(&mut self, cx: &mut Context<Self>) {
        if self.sync.session.is_none() {
            return;
        }
        // What comes in for the row being edited waits until editing ends.
        let editing = self.editing_node().map(|id| self.ws.tree.source(id));
        let mut changed = match editing {
            Some(id) => !self.ws.begin_edit(id).is_empty(),
            None => !self.ws.end_edit().is_empty(),
        };
        let prefs = self.ws.sync.prefs_revision();
        let Some(session) = self.sync.session.as_mut() else { return };
        changed |= session.driver.pump(&mut self.ws);
        if session.first && session.driver.caught_up() {
            // The first fetch is in: a fresh device joining an outline doesn't add its own
            // copy of the tutorial to it.
            session.first = false;
            let joined = session.driver.received() > 0;
            let tutorial = session.tutorial.take().filter(|&root| joined && self.untouched(root));
            if let Some(tutorial) = tutorial {
                self.ws.discard_unsent(tutorial);
                changed = true;
            }
            let Some(session) = self.sync.session.as_mut() else { return };
            session.driver.release_saves();
            session.driver.pump(&mut self.ws);
        }
        if self.ws.sync.prefs_revision() != prefs {
            self.saved_searches = Self::saved_searches_in(&self.ws);
            changed = true;
        }
        let Some(session) = self.sync.session.as_mut() else { return };
        let through = session.config.through();
        let status = session.driver.status(&self.ws, &through);
        let shown = session.status != status;
        if status.phase == SyncPhase::Synced {
            session.last_synced = Some(chrono::Local::now());
        }
        session.status = status;
        if changed {
            self.refresh(false);
        }
        if changed || shown {
            cx.notify();
        }
    }

    /// The tutorial this device added, if it is all the outline holds and nobody has touched
    /// it (`flowie_doc::tutorial::untouched_alone`).
    fn untouched_tutorial(&self) -> Option<NodeId> {
        let root = self.sync.tutorial?;
        flowie_doc::tutorial::untouched_alone(&self.ws, root).then_some(root)
    }

    fn untouched(&self, root: NodeId) -> bool {
        flowie_doc::tutorial::untouched(&self.ws, root)
    }

    /// Put the conflict copy at `index` back as a bullet after the one it was in (at the end of
    /// Home if that one is gone): its text, or for a note, an empty bullet with it as the note.
    /// An undo step.
    pub(crate) fn restore_lost(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(copy) = self.ws.sync.lost().get(index).cloned() else { return };
        let tree = &mut self.ws.tree;
        let (parent, at) = if tree.contains(copy.id) {
            (tree.parent(copy.id), tree.index_in_parent(copy.id) + 1)
        } else {
            (ROOT, tree.children(ROOT).len())
        };
        if copy.field == "note" {
            let id = tree.create_at(parent, at, "");
            tree.set_note(id, &copy.value);
        } else {
            tree.create_at(parent, at, &copy.value.replace('\n', " "));
        }
        self.ws.dismiss_lost(index);
        self.commit_structure(None, cx);
        self.toast(crate::app::i18n::t!("settings.sync.lost.restored"));
    }

    /// Ask before [`start_over_from_server`](Self::start_over_from_server).
    pub(crate) fn confirm_start_over(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        use crate::app::i18n::t;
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
        cx.spawn_in(window, async move |outline, cx| {
            if matches!(answer.await, Ok(1)) {
                let _ = outline.update(cx, |outline, cx| {
                    if let Err(error) = outline.start_over_from_server(cx) {
                        outline.toast(t!("settings.sync.start_over.failed", error = error));
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// Replace this device's outline with the server's: the database and its images are set
    /// aside beside themselves (`<name>.replaced-<time>`, a pair Flowie can open), and an empty
    /// outline fills from the server. For a device whose outline shouldn't merge in.
    pub(crate) fn start_over_from_server(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        if !self.config.sync.ready() {
            return Err("sync isn't set up".into());
        }
        self.sync.session = None;
        self.ws.flush()?;
        crate::app::host::storage::reset_workspace(&mut self.ws, self.db_path.as_deref(), self.sync.save_status.clone())?;
        self.set_meta("device", &self.device_id.clone());
        self.sync.tutorial = None;
        self.reset_view();
        self.apply_sync_config(cx);
        cx.notify();
        Ok(())
    }

    /// Forget everything the window showed of the outline it had (after the workspace was
    /// replaced): Home, no caret, no selection, popups and pages closed.
    fn reset_view(&mut self) {
        self.zoom = ROOT;
        self.back_pages.clear();
        self.forward_pages.clear();
        self.page_scrolls.clear();
        self.query.clear();
        self.edit = None;
        self.block = None;
        self.block_saved = None;
        self.palette = None;
        self.inline = None;
        self.calendar = None;
        self.trash = None;
        self.volatile_page = None;
        self.menu = None;
        self.package_export = None;
        self.package_import = None;
        self.image_preview = None;
        self.settings_return = None;
        self.ghosts.clear();
        self.anims.clear();
        self.saved_searches = Self::saved_searches_in(&self.ws);
        self.refresh_reset();
    }

    /// Copy the database beside itself before the first sync with a server.
    fn snapshot_before_sync(&mut self) -> Result<(), String> {
        crate::app::host::storage::snapshot_before_sync(&mut self.ws, self.db_path.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_starts_only_with_an_address_and_a_token() {
        let mut config =
            SyncConfig { enabled: true, server: " https://sync.example.com/ ".into(), token: "t".into(), ..Default::default() };
        assert!(config.ready());
        assert_eq!(config.remote(), "https://sync.example.com#outline");
        config.token = "  ".into();
        assert!(!config.ready());
        config = SyncConfig { enabled: false, ..SyncConfig { enabled: true, server: "s".into(), token: "t".into(), ..Default::default() } };
        assert!(!config.ready());
        // iCloud needs neither, and keeps its place under its own name.
        config = SyncConfig { enabled: true, icloud: true, ..Default::default() };
        assert!(config.ready());
        assert_eq!(config.remote(), "icloud");
    }
}
