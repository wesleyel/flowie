use std::path::Path;

use flowie_cloudkit::{Access, CloudDriver, CloudPhase};
use flowie_doc::{SyncDriver, SyncPhase, Workspace};
use flowie_sync::http::HttpBackend;
use gpui::App;

use super::{DriverStatus, SyncBackend, SyncConfig, SyncStatus, SyncTone};
use crate::app::i18n::t;

/// Why iCloud can't sync, in a sentence for Settings.
fn access_text(access: &Access) -> String {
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

fn unavailable_status(access: &Access) -> SyncStatus {
    SyncStatus::new("cloud-off", SyncTone::Problem, t!("settings.sync.icloud.status.unavailable"), Some(access_text(access)))
}

enum DesktopDriver {
    Server(SyncDriver),
    Cloud(CloudDriver),
}

impl SyncBackend for DesktopDriver {
    fn pump(&mut self, ws: &mut Workspace) -> bool {
        match self {
            DesktopDriver::Server(d) => d.pump(ws),
            DesktopDriver::Cloud(d) => d.pump(ws),
        }
    }

    fn caught_up(&self) -> bool {
        match self {
            DesktopDriver::Server(d) => d.caught_up(),
            DesktopDriver::Cloud(d) => d.caught_up(),
        }
    }

    fn received(&self) -> usize {
        match self {
            DesktopDriver::Server(d) => d.received(),
            DesktopDriver::Cloud(d) => d.received(),
        }
    }

    fn release_saves(&mut self) {
        match self {
            DesktopDriver::Server(d) => d.release_saves(),
            DesktopDriver::Cloud(d) => d.release_saves(),
        }
    }

    fn status(&self, ws: &Workspace, through: &str) -> DriverStatus {
        match self {
            DesktopDriver::Server(d) => DriverStatus { phase: d.phase(ws), custom: None },
            DesktopDriver::Cloud(d) => match d.phase(ws) {
                CloudPhase::Checking => DriverStatus {
                    phase: SyncPhase::Syncing,
                    custom: Some(SyncStatus::new(
                        "refresh-cw",
                        SyncTone::Active,
                        t!("settings.sync.icloud.status.checking"),
                        Some(through.to_string()),
                    )),
                },
                CloudPhase::Syncing => DriverStatus { phase: SyncPhase::Syncing, custom: None },
                CloudPhase::Synced => DriverStatus { phase: SyncPhase::Synced, custom: None },
                CloudPhase::Offline(error) => DriverStatus {
                    phase: SyncPhase::Offline(error.clone()),
                    custom: Some(SyncStatus::new(
                        "cloud-alert",
                        SyncTone::Problem,
                        t!("settings.sync.icloud.status.offline"),
                        Some(t!("settings.sync.icloud.status.offline_detail", error = error)),
                    )),
                },
                CloudPhase::Unavailable(access) => {
                    DriverStatus { phase: SyncPhase::Offline(access_text(&access)), custom: Some(unavailable_status(&access)) }
                }
            },
        }
    }
}

pub(super) fn precheck(config: &SyncConfig) -> Result<(), SyncStatus> {
    if config.icloud && !flowie_cloudkit::entitled() {
        // Built from source, or not signed for iCloud: CloudKit must not be touched.
        return Err(unavailable_status(&Access::NotEntitled));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn start_driver(
    config: &SyncConfig,
    ws: &Workspace,
    db_path: Option<&Path>,
    zone: &str,
    fresh: bool,
    first: bool,
    wake: impl Fn() + Send + Sync + 'static,
    _cx: &App,
) -> Result<Option<Box<dyn SyncBackend>>, SyncStatus> {
    if config.icloud {
        // CKSyncEngine's own state, beside the database.
        let Some(db) = db_path else { return Ok(None) };
        let name = db.file_name().and_then(|n| n.to_str()).unwrap_or("flowie.sqlite");
        let state = db.with_file_name(format!("{name}.icloud-state.json"));
        match CloudDriver::start(&state, fresh, first, wake) {
            Ok(driver) => Ok(Some(Box::new(DesktopDriver::Cloud(driver)))),
            Err(access) => Err(unavailable_status(&access)),
        }
    } else {
        let (server, token) = (config.server.trim().to_string(), config.token.trim().to_string());
        let zone = zone.to_string();
        let mut driver = SyncDriver::start(ws, move || Box::new(HttpBackend::new(&server, &zone, &token)), wake);
        if first {
            driver.hold_saves();
        }
        Ok(Some(Box::new(DesktopDriver::Server(driver))))
    }
}
