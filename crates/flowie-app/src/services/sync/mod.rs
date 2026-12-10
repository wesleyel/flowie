//! Sync backend trait and status types, decoupled from UI views.

#[cfg(not(target_family = "wasm"))]
pub mod desktop;
#[cfg(target_family = "wasm")]
pub mod web;

#[cfg(not(target_family = "wasm"))]
pub use desktop as imp;
#[cfg(target_family = "wasm")]
pub use web as imp;

use std::time::Duration;

use flowie_core::NodeId;
use flowie_doc::{SyncPhase, Workspace};
use futures::channel::mpsc::UnboundedSender;
use gpui::Task;
use serde::{Deserialize, Serialize};

use flowie_ui::config::SyncConfig;
use flowie_ui::i18n::t;

/// How often sync polls while idle to release held edits or pick up agent writes.
pub const IDLE_PUMP: Duration = Duration::from_secs(2);
pub const ZONE: &str = "outline";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncTone {
    Idle,
    Active,
    Problem,
}

#[derive(Clone, PartialEq, Eq)]
pub struct SyncStatus {
    pub icon: &'static str,
    pub tone: SyncTone,
    pub title: String,
    pub detail: Option<String>,
    pub time: Option<String>,
    pub needs_app_store: bool,
}

impl SyncStatus {
    pub fn new(icon: &'static str, tone: SyncTone, title: impl Into<String>, detail: Option<String>) -> Self {
        SyncStatus { icon, tone, title: title.into(), detail, time: None, needs_app_store: false }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct DriverStatus {
    pub phase: SyncPhase,
    pub custom: Option<SyncStatus>,
}

impl Default for DriverStatus {
    fn default() -> Self {
        DriverStatus { phase: SyncPhase::Syncing, custom: None }
    }
}

pub trait SyncBackend {
    fn pump(&mut self, ws: &mut Workspace) -> bool;
    fn caught_up(&self) -> bool;
    fn received(&self) -> usize;
    fn release_saves(&mut self);
    fn status(&self, ws: &Workspace, through: &str) -> DriverStatus;
}

pub struct SyncSession {
    pub config: SyncConfig,
    pub driver: Box<dyn SyncBackend>,
    pub status: DriverStatus,
    pub first: bool,
    pub tutorial: Option<NodeId>,
    pub last_synced: Option<chrono::DateTime<chrono::Local>>,
    pub _pump: Task<()>,
}

#[derive(Default)]
pub struct SyncRuntime {
    pub session: Option<SyncSession>,
    pub tutorial: Option<NodeId>,
    pub save_status: Option<UnboundedSender<Option<String>>>,
    pub unavailable: Option<SyncStatus>,
}

impl SyncRuntime {
    pub fn new(tutorial: Option<NodeId>, save_status: Option<UnboundedSender<Option<String>>>) -> Self {
        Self { tutorial, save_status, ..Default::default() }
    }

    pub fn tutorial_added(&mut self, root: NodeId) {
        self.tutorial = Some(root);
    }

    pub fn status_for(&self, config: &SyncConfig) -> SyncStatus {
        let icloud = config.enabled && config.icloud;
        let through = config.through();
        let Some(session) = self.session.as_ref() else {
            return match (config.enabled, &self.unavailable) {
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
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UnusedMarker;
