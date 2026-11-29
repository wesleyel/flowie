//! Sync with a self-hosted server or, on the Mac App Store build, through iCloud (Settings →
//! Sync, wiki: Per-Node-Sync §5.2, §6): when the driver runs, how the outline feeds it, and
//! what the window shows of it.

use std::time::Duration;

#[cfg(target_family = "wasm")]
use crate::web::{SyncPhase, WebSyncDriver};
#[cfg(not(target_family = "wasm"))]
use flowie_cloudkit::{Access, CloudDriver, CloudPhase};
#[cfg(not(target_family = "wasm"))]
use flowie_doc::{SyncDriver, SyncPhase};
#[cfg(not(target_family = "wasm"))]
use flowie_sync::http::HttpBackend;
use flowie_sync::RecordStore;
use futures::channel::mpsc::UnboundedSender;
use gpui::{Context, Task};
use serde::{Deserialize, Serialize};

use flowie_core::{NodeId, ROOT};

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
        #[cfg(not(target_family = "wasm"))]
        if self.icloud {
            return flowie_cloudkit::REMOTE.to_string();
        }
        format!("{}#{ZONE}", self.server.trim().trim_end_matches('/'))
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
    /// Why iCloud sync, turned on, didn't start (this build isn't signed for iCloud).
    #[cfg(not(target_family = "wasm"))]
    icloud_unavailable: Option<Access>,
}

impl SyncState {
    pub(crate) fn new(tutorial: Option<NodeId>) -> Self {
        SyncState { tutorial, ..Default::default() }
    }

    /// The running session, while sync is on.
    pub(crate) fn session(&self) -> Option<&SyncSession> {
        self.session.as_ref()
    }

    /// Why iCloud sync, turned on in Settings, isn't running.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn icloud_unavailable(&self) -> Option<&Access> {
        self.icloud_unavailable.as_ref()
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

/// Why iCloud can't sync, in a sentence for Settings.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn access_text(access: &Access) -> String {
    use crate::app::i18n::t;
    match access {
        Access::Available => t!("settings.sync.icloud.status.checking").to_string(),
        Access::NoAccount => t!("settings.sync.icloud.status.no_account").to_string(),
        Access::Restricted => t!("settings.sync.icloud.status.restricted").to_string(),
        Access::TemporarilyUnavailable => t!("settings.sync.icloud.status.temporarily").to_string(),
        Access::NotEntitled => t!("settings.sync.icloud.status.not_entitled").to_string(),
        Access::Unsupported => t!("settings.sync.icloud.status.unsupported").to_string(),
        Access::Failed(error) => t!("settings.sync.icloud.status.failed", error = error),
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

/// What moves the records: threads talking to a server, CKSyncEngine, or browser fetch.
enum Driver {
    #[cfg(not(target_family = "wasm"))]
    Server(SyncDriver),
    #[cfg(not(target_family = "wasm"))]
    Cloud(CloudDriver),
    #[cfg(target_family = "wasm")]
    Web(WebSyncDriver),
}

impl Driver {
    fn pump(&mut self, ws: &mut flowie_doc::Workspace) -> bool {
        match self {
            #[cfg(not(target_family = "wasm"))]
            Driver::Server(d) => d.pump(ws),
            #[cfg(not(target_family = "wasm"))]
            Driver::Cloud(d) => d.pump(ws),
            #[cfg(target_family = "wasm")]
            Driver::Web(d) => d.pump(ws),
        }
    }

    fn caught_up(&self) -> bool {
        match self {
            #[cfg(not(target_family = "wasm"))]
            Driver::Server(d) => d.caught_up(),
            #[cfg(not(target_family = "wasm"))]
            Driver::Cloud(d) => d.caught_up(),
            #[cfg(target_family = "wasm")]
            Driver::Web(d) => d.caught_up(),
        }
    }

    fn received(&self) -> usize {
        match self {
            #[cfg(not(target_family = "wasm"))]
            Driver::Server(d) => d.received(),
            #[cfg(not(target_family = "wasm"))]
            Driver::Cloud(d) => d.received(),
            #[cfg(target_family = "wasm")]
            Driver::Web(d) => d.received(),
        }
    }

    fn release_saves(&mut self) {
        match self {
            #[cfg(not(target_family = "wasm"))]
            Driver::Server(d) => d.release_saves(),
            #[cfg(not(target_family = "wasm"))]
            Driver::Cloud(d) => d.release_saves(),
            #[cfg(target_family = "wasm")]
            Driver::Web(d) => d.release_saves(),
        }
    }

    /// Where sync stands, and for iCloud its own account of it.
    #[cfg(not(target_family = "wasm"))]
    fn phase(&self, ws: &flowie_doc::Workspace) -> (SyncPhase, Option<CloudPhase>) {
        match self {
            Driver::Server(d) => (d.phase(ws), None),
            Driver::Cloud(d) => {
                let cloud = d.phase(ws);
                let phase = match &cloud {
                    CloudPhase::Checking | CloudPhase::Syncing => SyncPhase::Syncing,
                    CloudPhase::Synced => SyncPhase::Synced,
                    CloudPhase::Offline(error) => SyncPhase::Offline(error.clone()),
                    CloudPhase::Unavailable(access) => SyncPhase::Offline(access_text(access)),
                };
                (phase, Some(cloud))
            }
        }
    }

    #[cfg(target_family = "wasm")]
    fn phase(&self, ws: &flowie_doc::Workspace) -> SyncPhase {
        match self {
            Driver::Web(d) => d.phase(ws),
        }
    }
}

/// Sync running for this outline (it outlives a window closed to the tray).
pub struct SyncSession {
    config: SyncConfig,
    driver: Driver,
    phase: SyncPhase,
    /// iCloud's own account of where it stands (none for a server).
    #[cfg(not(target_family = "wasm"))]
    cloud: Option<CloudPhase>,
    /// Never synced with this server before: saves wait for the first fetch (`pump_sync`).
    first: bool,
    /// The untouched tutorial this device had before the first fetch.
    tutorial: Option<NodeId>,
    /// When everything was last in sync (local time, for Settings).
    pub last_synced: Option<chrono::DateTime<chrono::Local>>,
    _pump: Task<()>,
}

impl SyncSession {
    pub fn phase(&self) -> &SyncPhase {
        &self.phase
    }

    /// Where iCloud sync stands, when this is iCloud sync.
    #[cfg(not(target_family = "wasm"))]
    pub fn cloud(&self) -> Option<&CloudPhase> {
        self.cloud.as_ref()
    }
}

impl Outline {
    /// Where sync stands, for the toolbar and Settings → Sync.
    pub(crate) fn sync_status(&self) -> SyncStatus {
        use crate::app::i18n::t;
        let config = &self.config.sync;
        let icloud = config.enabled && config.icloud;
        // What a working sync goes through: the account, or the server's address.
        let through = || {
            if icloud {
                t!("settings.sync.icloud.hint").to_string()
            } else {
                config.server.trim().to_string()
            }
        };
        #[cfg(not(target_family = "wasm"))]
        let unavailable = |access: &Access| {
            SyncStatus::new("cloud-off", SyncTone::Problem, t!("settings.sync.icloud.status.unavailable"), Some(access_text(access)))
        };
        let Some(session) = self.sync.session() else {
            #[cfg(not(target_family = "wasm"))]
            return match (config.enabled, self.sync.icloud_unavailable()) {
                (false, _) => SyncStatus::new(
                    "cloud-off",
                    SyncTone::Idle,
                    t!("settings.sync.status.off"),
                    Some(t!("settings.sync.backup").to_string()),
                ),
                (true, Some(access)) if icloud => unavailable(access),
                (true, _) => SyncStatus::new(
                    "cloud-off",
                    SyncTone::Idle,
                    t!("settings.sync.status.incomplete"),
                    Some(t!("settings.sync.status.incomplete_hint").to_string()),
                ),
            };
            #[cfg(target_family = "wasm")]
            return if !config.enabled {
                SyncStatus::new("cloud-off", SyncTone::Idle, t!("settings.sync.status.off"), Some(t!("settings.sync.backup").to_string()))
            } else {
                SyncStatus::new(
                    "cloud-off",
                    SyncTone::Idle,
                    t!("settings.sync.status.incomplete"),
                    Some(t!("settings.sync.status.incomplete_hint").to_string()),
                )
            };
        };
        #[cfg(not(target_family = "wasm"))]
        match (session.phase(), session.cloud()) {
            (_, Some(CloudPhase::Unavailable(access))) => unavailable(access),
            (_, Some(CloudPhase::Checking)) => {
                SyncStatus::new("refresh-cw", SyncTone::Active, t!("settings.sync.icloud.status.checking"), Some(through()))
            }
            (_, Some(CloudPhase::Offline(error))) => SyncStatus::new(
                "cloud-alert",
                SyncTone::Problem,
                t!("settings.sync.icloud.status.offline"),
                Some(t!("settings.sync.icloud.status.offline_detail", error = error)),
            ),
            (SyncPhase::Syncing, _) => SyncStatus::new("refresh-cw", SyncTone::Active, t!("settings.sync.status.syncing"), Some(through())),
            (SyncPhase::Synced, _) => SyncStatus {
                time: session.last_synced.map(|at| t!("settings.sync.status.last_synced", time = at.format("%H:%M").to_string())),
                ..SyncStatus::new("cloud-check", SyncTone::Active, t!("settings.sync.status.synced"), Some(through()))
            },
            (SyncPhase::Offline(error), _) => SyncStatus::new(
                "cloud-alert",
                SyncTone::Problem,
                t!("settings.sync.status.offline"),
                Some(t!("settings.sync.status.offline_detail", error = error)),
            ),
        }
        #[cfg(target_family = "wasm")]
        match session.phase() {
            SyncPhase::Syncing => SyncStatus::new("refresh-cw", SyncTone::Active, t!("settings.sync.status.syncing"), Some(through())),
            SyncPhase::Synced => SyncStatus {
                time: session.last_synced.map(|at| t!("settings.sync.status.last_synced", time = at.format("%H:%M").to_string())),
                ..SyncStatus::new("cloud-check", SyncTone::Active, t!("settings.sync.status.synced"), Some(through()))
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
        #[cfg(not(target_family = "wasm"))]
        {
            self.sync.icloud_unavailable = None;
        }
        cx.notify();
        if !config.ready() || self.ws.writer.is_none() {
            return;
        }
        #[cfg(not(target_family = "wasm"))]
        if config.icloud && !flowie_cloudkit::entitled() {
            // Built from source, or not signed for iCloud: CloudKit must not be touched.
            self.sync.icloud_unavailable = Some(Access::NotEntitled);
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
        let (server, token) = (config.server.trim().to_string(), config.token.trim().to_string());
        let tutorial = if first { self.untouched_tutorial() } else { None };
        let wake = move || {
            let _ = wake.unbounded_send(());
        };
        #[cfg(not(target_family = "wasm"))]
        let driver = if config.icloud {
            // CKSyncEngine's own state, beside the database.
            let Some(db) = self.db_path.clone() else { return };
            let name = db.file_name().and_then(|n| n.to_str()).unwrap_or("flowie.sqlite");
            let state = db.with_file_name(format!("{name}.icloud-state.json"));
            match CloudDriver::start(&state, fresh, first, wake) {
                Ok(driver) => Driver::Cloud(driver),
                Err(access) => {
                    self.sync.icloud_unavailable = Some(access);
                    return;
                }
            }
        } else {
            let mut driver = SyncDriver::start(&self.ws, move || Box::new(HttpBackend::new(&server, ZONE, &token)), wake);
            if first {
                driver.hold_saves();
            }
            Driver::Server(driver)
        };
        #[cfg(target_family = "wasm")]
        let driver = {
            let _ = fresh;
            let mut driver = WebSyncDriver::start(&server, ZONE, &token, wake, cx);
            if first {
                driver.hold_saves();
            }
            Driver::Web(driver)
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
        #[cfg(not(target_family = "wasm"))]
        let session =
            SyncSession { config, driver, phase: SyncPhase::Syncing, cloud: None, first, tutorial, last_synced: None, _pump: pump };
        #[cfg(target_family = "wasm")]
        let session = SyncSession { config, driver, phase: SyncPhase::Syncing, first, tutorial, last_synced: None, _pump: pump };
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
        #[cfg(not(target_family = "wasm"))]
        let (phase, shown) = {
            let (phase, cloud) = session.driver.phase(&self.ws);
            let shown = session.phase != phase || session.cloud != cloud;
            session.cloud = cloud;
            (phase, shown)
        };
        #[cfg(target_family = "wasm")]
        let (phase, shown) = {
            let phase = session.driver.phase(&self.ws);
            let shown = session.phase != phase;
            (phase, shown)
        };
        if phase == SyncPhase::Synced {
            session.last_synced = Some(chrono::Local::now());
        }
        session.phase = phase;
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
        #[cfg(target_family = "wasm")]
        {
            crate::web::start_over_outline(self)?;
            self.set_meta("device", &self.device_id.clone());
            self.sync.tutorial = None;
            self.reset_view();
            self.apply_sync_config(cx);
            cx.notify();
            return Ok(());
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let db = self.db_path.clone().ok_or("no database")?;
            // Dropping the workspace saves what is left and closes the database.
            drop(std::mem::replace(&mut self.ws, flowie_doc::Workspace::new(flowie_core::Tree::new())));
            let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
            let aside =
                db.with_file_name(format!("{}.replaced-{stamp}", db.file_name().and_then(|n| n.to_str()).unwrap_or("flowie.sqlite")));
            let images = flowie_core::images::ImageDir::beside(&db);
            let moved = std::fs::rename(&db, &aside).and_then(|()| {
                for suffix in ["-wal", "-shm"] {
                    let side = std::path::PathBuf::from(format!("{}{suffix}", db.display()));
                    if side.exists() {
                        std::fs::rename(&side, format!("{}{suffix}", aside.display()))?;
                    }
                }
                if images.root().exists() {
                    std::fs::rename(images.root(), flowie_core::images::ImageDir::beside(&aside).root())?;
                }
                Ok(())
            });
            let status = self.sync.save_status.clone();
            let (ws, meta) = flowie_doc::Workspace::open(&db, images, move |s| {
                if let Some(tx) = &status {
                    let _ = tx.unbounded_send(s);
                }
            })
            .map_err(|e| e.to_string())?;
            self.ws = ws;
            moved.map_err(|e| e.to_string())?;
            let _ = meta;
            self.set_meta("device", &self.device_id.clone());
            self.sync.tutorial = None;
            self.reset_view();
            self.apply_sync_config(cx);
            cx.notify();
            Ok(())
        }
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
        #[cfg(target_family = "wasm")]
        {
            self.ws.flush()?;
            return crate::web::snapshot_outline();
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let Some(db) = self.db_path.clone() else { return Ok(()) };
            self.ws.flush()?;
            let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
            let name = format!("{}.before-sync-{stamp}", db.file_name().and_then(|n| n.to_str()).unwrap_or("flowie.sqlite"));
            flowie_core::store::snapshot(&db, &db.with_file_name(name)).map_err(|e| e.to_string())
        }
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
