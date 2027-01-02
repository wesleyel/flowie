//! Automatic desktop application updates: manifest fetching, SHA-256 verification,
//! platform-safe replacement, and relaunch coordination.

#[cfg(not(target_family = "wasm"))]
#[path = "desktop.rs"]
mod imp;
#[cfg(target_family = "wasm")]
#[path = "web.rs"]
mod imp;

use std::cmp::Ordering;
#[cfg(not(target_family = "wasm"))]
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
use std::sync::mpsc;
#[cfg(not(target_family = "wasm"))]
use std::sync::Arc;
use std::time::Duration;

use crate::services::config_store::ConfigStore;
use flowie_ui::build_info::{compare_semver, nightly_build, official_prerelease, UpdateChannel};
#[cfg(not(target_family = "wasm"))]
use flowie_ui::platform::UpdateKind;
use flowie_ui::platform::{self, Os};
use gpui::{App, Context, Entity, EventEmitter, Task};
use serde::Deserialize;

/// How the running copy was installed, which decides the package that can update it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallKind {
    /// A Mac app, a portable Windows folder or an unpacked Linux archive: files are replaced in place.
    Archive,
    AppImage,
    /// Installed by the Windows installer, which also does the update so Windows keeps the right version.
    WindowsInstaller,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateAsset {
    pub name: String,
    pub url: String,
    pub github_url: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateHistoryEntry {
    pub version: String,
    pub date: String,
    pub prerelease: bool,
    pub notes_en: String,
    pub notes_zh: String,
}

impl UpdateHistoryEntry {
    pub fn localized_notes(&self, locale: &str) -> &str {
        if locale == "zh-CN" && !self.notes_zh.trim().is_empty() {
            &self.notes_zh
        } else {
            &self.notes_en
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateRelease {
    pub version: String,
    pub tag: String,
    pub date: String,
    pub prerelease: bool,
    pub url: String,
    pub notes_en: String,
    pub notes_zh: String,
    pub history: Vec<UpdateHistoryEntry>,
    pub asset: Option<UpdateAsset>,
}

impl UpdateRelease {
    pub fn localized_notes(&self, locale: &str) -> &str {
        if locale == "zh-CN" && !self.notes_zh.trim().is_empty() {
            &self.notes_zh
        } else {
            &self.notes_en
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate { checked_manually: bool },
    Available { release: UpdateRelease, manual: bool },
    Downloading { release: UpdateRelease, downloaded: u64, total: Option<u64> },
    Installing { release: UpdateRelease },
    Failed { message: String, release: Option<UpdateRelease> },
}

#[derive(Clone, Debug)]
pub enum UpdateEvent {
    StateChanged,
    PromptAvailable(UpdateRelease),
    ReadyToRelaunch,
}

#[derive(Deserialize)]
struct ManifestAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    github_url: String,
    #[serde(default)]
    sha256: String,
    #[serde(default)]
    size: u64,
}

impl From<ManifestAsset> for UpdateAsset {
    fn from(a: ManifestAsset) -> Self {
        Self { name: a.name, url: a.url, github_url: a.github_url, sha256: a.sha256, size: a.size }
    }
}

#[derive(Deserialize, Default)]
struct ManifestAssets {
    macos_arm64: Option<ManifestAsset>,
    macos_x64: Option<ManifestAsset>,
    macos: Option<ManifestAsset>,
    windows_x64: Option<ManifestAsset>,
    windows_x64_setup: Option<ManifestAsset>,
    linux_appimage: Option<ManifestAsset>,
    linux_tar_gz: Option<ManifestAsset>,
}

#[derive(Deserialize, Default)]
struct ManifestNotes {
    #[serde(default)]
    en: String,
    #[serde(rename = "zh-CN", default)]
    zh_cn: String,
}

#[derive(Deserialize, Default)]
struct RawHistoryEntry {
    #[serde(default)]
    version: String,
    #[serde(default)]
    date: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    notes: ManifestNotes,
}

#[derive(Deserialize)]
struct RawManifest {
    version: String,
    #[serde(default)]
    channel: String,
    #[serde(default)]
    published: bool,
    #[serde(default)]
    source: String,
    #[serde(default)]
    commit: String,
    #[serde(default)]
    run_number: u64,
    #[serde(default)]
    run_attempt: u64,
    #[serde(default)]
    tag: String,
    #[serde(default)]
    date: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    url: String,
    #[serde(default)]
    notes: ManifestNotes,
    #[serde(default)]
    history: Vec<RawHistoryEntry>,
    #[serde(default)]
    assets: ManifestAssets,
}

/// SemVer ordering matching `whats_new` (major.minor.patch, then prerelease identifiers).
#[derive(Deserialize)]
struct AppStoreLookupResponse {
    #[serde(default)]
    results: Vec<AppStoreLookupEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppStoreLookupEntry {
    #[serde(default)]
    version: String,
    #[serde(default)]
    release_notes: String,
    #[serde(default)]
    current_version_release_date: String,
    #[serde(default)]
    track_view_url: String,
}

pub fn parse_app_store_lookup_json(raw: &str, running_version: &str) -> Result<Option<UpdateRelease>, String> {
    let parsed: AppStoreLookupResponse = serde_json::from_str(raw).map_err(|e| format!("invalid App Store lookup response: {e}"))?;
    let Some(entry) = parsed.results.into_iter().next() else {
        return Ok(None);
    };
    let version = entry.version.trim().trim_start_matches('v').to_string();
    if version.is_empty() || compare_semver(&version, running_version) != Some(Ordering::Greater) {
        return Ok(None);
    }
    let tag = format!("v{version}");
    let date = entry.current_version_release_date.get(..10).unwrap_or(entry.current_version_release_date.as_str()).to_string();
    let url = if entry.track_view_url.is_empty() { "https://apps.apple.com/app/id6835913837".to_string() } else { entry.track_view_url };
    Ok(Some(UpdateRelease {
        version,
        tag,
        date,
        prerelease: false,
        url,
        notes_en: entry.release_notes.clone(),
        notes_zh: entry.release_notes,
        history: Vec::new(),
        asset: None,
    }))
}

/// Stable/RC have legacy aliases. Nightly deliberately has none.
pub(super) fn manifest_filenames(channel: UpdateChannel) -> &'static [&'static str] {
    match channel {
        UpdateChannel::Stable => &["stable.json", "latest.json"],
        UpdateChannel::Rc => &["rc.json", "candidate.json"],
        UpdateChannel::Nightly => &["nightly.json"],
    }
}

pub(super) fn valid_sha256(sha256: &str) -> bool {
    let hash = sha256.trim();
    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn eligible_update(version: &str, prerelease: bool, running_version: &str, channel: UpdateChannel) -> bool {
    if channel == UpdateChannel::Nightly {
        return prerelease
            && nightly_build(version)
                .zip(nightly_build(running_version))
                .is_some_and(|(candidate, installed)| candidate.newer_than(installed));
    }
    let Some(rc) = official_prerelease(version) else { return false };
    if (!rc && prerelease) || (rc && channel != UpdateChannel::Rc) || official_prerelease(running_version).is_none() {
        return false;
    }
    compare_semver(version, running_version) == Some(Ordering::Greater)
}

impl RawManifest {
    /// Nightly gets its own immutable object namespace and explicit publication gate.
    /// A staged, mislabeled, partially published, or legacy release feed is never installable.
    fn valid_nightly(&self) -> bool {
        let Some(build) = nightly_build(&self.version) else { return false };
        if self.channel != "nightly"
            || !self.published
            || self.source != "main"
            || !self.prerelease
            || self.commit.len() != 40
            || !self.commit.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || !self.tag.is_empty()
            || self.assets.macos.is_some()
            || self.run_number != build.run_number
            || self.run_attempt != build.run_attempt
        {
            return false;
        }
        [
            (&self.assets.macos_arm64, "macos-arm64.dmg"),
            (&self.assets.macos_x64, "macos-x64.dmg"),
            (&self.assets.windows_x64, "windows-x64.zip"),
            (&self.assets.windows_x64_setup, "windows-x64-setup.exe"),
            (&self.assets.linux_appimage, "linux-x86_64.AppImage"),
            (&self.assets.linux_tar_gz, "linux-x86_64.tar.gz"),
        ]
        .into_iter()
        .all(|(asset, suffix)| {
            asset.as_ref().is_some_and(|a| {
                let expected = format!("Flowie-{}-{suffix}", self.version);
                a.name == expected
                    && a.size > 0
                    && valid_sha256(&a.sha256)
                    && a.url == format!("https://media.flowie.org/nightly/{}/{expected}", self.version)
                    && a.github_url.is_empty()
            })
        })
    }
}

pub fn parse_manifest_json(
    raw: &str,
    running_version: &str,
    channel: UpdateChannel,
    os: Os,
    arch: &str,
    install: InstallKind,
) -> Result<Option<UpdateRelease>, String> {
    let manifest: RawManifest = serde_json::from_str(raw).map_err(|e| format!("invalid update manifest: {e}"))?;
    if channel == UpdateChannel::Nightly {
        if !manifest.valid_nightly() {
            return Err("Nightly manifest is not a complete, approved main build".to_string());
        }
    } else if manifest.channel == "nightly" || nightly_build(&manifest.version).is_some() {
        return Ok(None);
    }
    let is_pre = manifest.prerelease || manifest.version.contains('-');
    if !eligible_update(&manifest.version, is_pre, running_version, channel) {
        return Ok(None);
    }

    let picked = match os {
        Os::Mac => match arch {
            "aarch64" => manifest.assets.macos_arm64.or(manifest.assets.macos),
            "x86_64" => manifest.assets.macos_x64.or(manifest.assets.macos),
            _ => None,
        },
        // Never switch installation format or CPU architecture just because the right file is missing.
        Os::Windows if arch == "x86_64" && install == InstallKind::WindowsInstaller => manifest.assets.windows_x64_setup,
        Os::Windows if arch == "x86_64" => manifest.assets.windows_x64,
        Os::Linux if arch == "x86_64" && install == InstallKind::AppImage => manifest.assets.linux_appimage,
        Os::Linux if arch == "x86_64" => manifest.assets.linux_tar_gz,
        Os::Windows | Os::Linux | Os::Web => None,
    }
    .map(UpdateAsset::from)
    .filter(|a| !a.url.is_empty() || !a.github_url.is_empty());

    let tag = if manifest.tag.is_empty() { format!("v{}", manifest.version.trim_start_matches('v')) } else { manifest.tag };
    let url = if channel == UpdateChannel::Nightly {
        "https://flowie.org/download/#nightly".to_string()
    } else if manifest.url.is_empty() {
        format!("https://flowie.org/changelog/#{tag}")
    } else {
        manifest.url
    };

    let target_version = manifest.version.clone();
    let mut history: Vec<UpdateHistoryEntry> = manifest
        .history
        .into_iter()
        .filter_map(|h| {
            let v = h.version.trim().trim_start_matches('v').to_string();
            let h_pre = h.prerelease || v.contains('-');
            if channel == UpdateChannel::Nightly || !eligible_update(&v, h_pre, running_version, channel) {
                return None;
            }
            if compare_semver(&v, running_version) != Some(Ordering::Greater) {
                return None;
            }
            if compare_semver(&v, &target_version) == Some(Ordering::Greater) {
                return None;
            }
            if h.notes.en.trim().is_empty() && h.notes.zh_cn.trim().is_empty() {
                return None;
            }
            Some(UpdateHistoryEntry { version: v, date: h.date, prerelease: h_pre, notes_en: h.notes.en, notes_zh: h.notes.zh_cn })
        })
        .collect();
    history.sort_by(|a, b| compare_semver(&b.version, &a.version).unwrap_or(Ordering::Equal));

    Ok(Some(UpdateRelease {
        version: target_version,
        tag,
        date: manifest.date,
        prerelease: is_pre,
        url,
        notes_en: manifest.notes.en,
        notes_zh: manifest.notes.zh_cn,
        history,
        asset: picked,
    }))
}

pub struct UpdateService {
    pub state: UpdateState,
    config: Entity<ConfigStore>,
    generation: u64,
    task: Option<Task<()>>,
}

impl EventEmitter<UpdateEvent> for UpdateService {}

impl UpdateService {
    pub fn new(config: Entity<ConfigStore>) -> Self {
        Self { state: UpdateState::Idle, config, generation: 0, task: None }
    }

    pub fn available_release(&self) -> Option<&UpdateRelease> {
        match &self.state {
            UpdateState::Available { release, .. } | UpdateState::Downloading { release, .. } | UpdateState::Installing { release } => {
                Some(release)
            }
            UpdateState::Failed { release, .. } => release.as_ref(),
            _ => None,
        }
    }

    /// Release that should be surfaced by the sidebar dock update indicator
    /// (excludes versions the user explicitly chose to skip).
    pub fn indicator_release(&self, cx: &App) -> Option<&UpdateRelease> {
        let skipped = &self.config.read(cx).config().skipped_update_version;
        match &self.state {
            UpdateState::Available { release, .. } if release.version != *skipped => Some(release),
            UpdateState::Downloading { release, .. } | UpdateState::Installing { release } => Some(release),
            UpdateState::Failed { release: Some(release), .. } => Some(release),
            _ => None,
        }
    }

    pub fn skip_version(&mut self, version: String, cx: &mut Context<Self>) {
        self.config.update(cx, |store, cx| {
            store.update(cx, |c| c.skipped_update_version = version);
        });
        cx.emit(UpdateEvent::StateChanged);
        cx.notify();
    }

    /// A channel switch must invalidate any in-flight check using the previous channel.
    pub fn check_channel_change(&mut self, running_version: &'static str, cx: &mut Context<Self>) {
        if matches!(self.state, UpdateState::Checking) {
            self.state = UpdateState::Idle;
        }
        self.check(false, running_version, cx);
    }

    fn release_still_eligible(&self, release: &UpdateRelease, cx: &App) -> bool {
        let host = platform::host(cx);
        let caps = host.capabilities();
        caps.supports_updates()
            && eligible_update(
                &release.version,
                release.prerelease,
                flowie_ui::build_info::running_version(),
                if caps.supports_prereleases() { self.config.read(cx).config().update_channel() } else { UpdateChannel::Stable },
            )
    }

    pub fn check(&mut self, manual: bool, running_version: &'static str, cx: &mut Context<Self>) {
        if !platform::host(cx).capabilities().supports_updates()
            || matches!(self.state, UpdateState::Downloading { .. } | UpdateState::Installing { .. })
        {
            return;
        }
        if !manual && matches!(self.state, UpdateState::Checking) {
            return;
        }
        let cfg = self.config.read(cx).config();
        let channel = if platform::host(cx).capabilities().supports_prereleases() { cfg.update_channel() } else { UpdateChannel::Stable };
        let skipped = cfg.skipped_update_version.clone();
        #[cfg(not(target_family = "wasm"))]
        let update_kind = platform::host(cx).capabilities().update_kind;
        #[cfg(not(target_family = "wasm"))]
        let locale = flowie_ui::i18n::active();

        self.generation += 1;
        let gen = self.generation;
        self.state = UpdateState::Checking;
        cx.emit(UpdateEvent::StateChanged);
        cx.notify();

        let (tx, rx) = mpsc::channel::<Result<Option<UpdateRelease>, String>>();
        #[cfg(not(target_family = "wasm"))]
        std::thread::spawn(move || {
            let res = imp::fetch_latest_release(running_version, channel, update_kind, locale);
            let _ = tx.send(res);
        });
        #[cfg(target_family = "wasm")]
        {
            let http = cx.http_client();
            let running = running_version.to_string();
            wasm_bindgen_futures::spawn_local(async move {
                let res = imp::fetch_latest_release(http, running, channel).await;
                let _ = tx.send(res);
            });
        }

        self.task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(80)).await;
            match rx.try_recv() {
                Ok(res) => {
                    let _ = this.update(cx, |svc, cx| {
                        if svc.generation != gen {
                            return;
                        }
                        svc.task = None;
                        match res {
                            Ok(Some(release)) => {
                                let should_prompt = manual || release.version != skipped;
                                svc.state = UpdateState::Available { release: release.clone(), manual };
                                cx.emit(UpdateEvent::StateChanged);
                                if should_prompt {
                                    cx.emit(UpdateEvent::PromptAvailable(release));
                                }
                            }
                            Ok(None) => {
                                svc.state = UpdateState::UpToDate { checked_manually: manual };
                                cx.emit(UpdateEvent::StateChanged);
                            }
                            Err(err) => {
                                if manual {
                                    svc.state = UpdateState::Failed { message: err, release: None };
                                } else {
                                    svc.state = UpdateState::Idle;
                                }
                                cx.emit(UpdateEvent::StateChanged);
                            }
                        }
                        cx.notify();
                    });
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => continue,
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        }));
    }

    #[cfg(target_family = "wasm")]
    pub fn start_install(&mut self, release: UpdateRelease, cx: &mut Context<Self>) {
        if !self.release_still_eligible(&release, cx) {
            self.check_channel_change(flowie_ui::build_info::running_version(), cx);
            return;
        }
        if let Err(err) = imp::apply_web_update() {
            self.state = UpdateState::Failed { message: err, release: Some(release) };
            cx.emit(UpdateEvent::StateChanged);
            cx.notify();
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn start_install(&mut self, release: UpdateRelease, cx: &mut Context<Self>) {
        if !self.release_still_eligible(&release, cx) {
            self.check_channel_change(flowie_ui::build_info::running_version(), cx);
            return;
        }
        if platform::host(cx).capabilities().update_kind == UpdateKind::AppStore {
            let url = if release.url.is_empty() { platform::APP_STORE_URL } else { &release.url };
            platform::host(cx).open_url(url, cx);
            return;
        }
        if matches!(self.state, UpdateState::Downloading { .. } | UpdateState::Installing { .. }) {
            return;
        }
        self.generation += 1;
        let gen = self.generation;
        let total = release.asset.as_ref().and_then(|a| (a.size > 0).then_some(a.size));
        self.state = UpdateState::Downloading { release: release.clone(), downloaded: 0, total };
        cx.emit(UpdateEvent::StateChanged);
        cx.notify();

        let progress = Arc::new(AtomicU64::new(0));
        let total_atomic = Arc::new(AtomicU64::new(total.unwrap_or(0)));
        let installing_flag = Arc::new(AtomicBool::new(false));

        let prog_bg = Arc::clone(&progress);
        let total_bg = Arc::clone(&total_atomic);
        let inst_bg = Arc::clone(&installing_flag);
        let rel_bg = release.clone();
        let (tx, rx) = mpsc::channel::<Result<(), String>>();

        std::thread::spawn(move || {
            let res = imp::download_and_install(&rel_bg, &prog_bg, &total_bg, &inst_bg);
            let _ = tx.send(res);
        });

        self.task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(100)).await;
            match rx.try_recv() {
                Ok(res) => {
                    let _ = this.update(cx, |svc, cx| {
                        if svc.generation != gen {
                            return;
                        }
                        svc.task = None;
                        match res {
                            Ok(()) => {
                                cx.emit(UpdateEvent::ReadyToRelaunch);
                            }
                            Err(err) => {
                                svc.state = UpdateState::Failed { message: err, release: Some(release.clone()) };
                                cx.emit(UpdateEvent::StateChanged);
                            }
                        }
                        cx.notify();
                    });
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    let dl = progress.load(AtomicOrdering::Relaxed);
                    let tot = total_atomic.load(AtomicOrdering::Relaxed);
                    let inst = installing_flag.load(AtomicOrdering::Relaxed);
                    let keep = this
                        .update(cx, |svc, cx| {
                            if svc.generation != gen {
                                return false;
                            }
                            svc.state = if inst {
                                UpdateState::Installing { release: release.clone() }
                            } else {
                                UpdateState::Downloading { release: release.clone(), downloaded: dl, total: (tot > 0).then_some(tot) }
                            };
                            cx.emit(UpdateEvent::StateChanged);
                            cx.notify();
                            true
                        })
                        .unwrap_or(false);
                    if !keep {
                        break;
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn update_hash_must_be_a_full_sha256_digest() {
        assert!(valid_sha256(&"a".repeat(64)));
        assert!(!valid_sha256(""));
        assert!(!valid_sha256("abc"));
        assert!(!valid_sha256(&"g".repeat(64)));
    }

    #[test]
    fn channels_keep_legacy_names_and_never_downgrade() {
        assert_eq!(manifest_filenames(UpdateChannel::Stable), ["stable.json", "latest.json"]);
        assert_eq!(manifest_filenames(UpdateChannel::Rc), ["rc.json", "candidate.json"]);
        assert!(!eligible_update("1.4.0-rc.1", false, "1.3.0", UpdateChannel::Stable));
        assert!(!eligible_update("1.4.0", true, "1.3.0", UpdateChannel::Stable));
        assert!(!eligible_update("1.3.0", false, "1.4.0-rc.1", UpdateChannel::Stable));
        assert!(eligible_update("1.4.0", false, "1.4.0-rc.10", UpdateChannel::Stable));
        assert!(eligible_update("1.4.0-rc.10", true, "1.4.0-rc.2", UpdateChannel::Rc));
        assert!(eligible_update("1.4.0", false, "1.4.0-rc.10", UpdateChannel::Rc));
    }

    #[test]
    fn nightly_is_an_isolated_opt_in_and_cross_channel_install_is_blocked() {
        let old = "1.4.0-nightly.20270102.2.1";
        let next = "1.4.0-nightly.20270102.10.1";
        assert_eq!(manifest_filenames(UpdateChannel::Nightly), ["nightly.json"]);
        assert!(eligible_update("1.3.1", false, "1.3.0", UpdateChannel::Stable));
        assert!(!eligible_update(next, true, "1.3.0", UpdateChannel::Stable));
        assert!(!eligible_update(next, true, "1.3.0", UpdateChannel::Rc));
        assert!(!eligible_update(next, true, "1.3.0", UpdateChannel::Nightly));
        assert!(!eligible_update("1.4.0", false, old, UpdateChannel::Stable));
        assert!(!eligible_update("1.5.0-rc.1", true, old, UpdateChannel::Rc));
        assert!(!eligible_update("1.5.0-beta.1", true, "1.3.0", UpdateChannel::Rc));
        assert!(eligible_update(next, true, old, UpdateChannel::Nightly));
        assert!(!eligible_update(old, true, next, UpdateChannel::Nightly));

        let mut assets = serde_json::Map::new();
        for (key, suffix) in [
            ("macos_arm64", "macos-arm64.dmg"),
            ("macos_x64", "macos-x64.dmg"),
            ("windows_x64", "windows-x64.zip"),
            ("windows_x64_setup", "windows-x64-setup.exe"),
            ("linux_appimage", "linux-x86_64.AppImage"),
            ("linux_tar_gz", "linux-x86_64.tar.gz"),
        ] {
            let name = format!("Flowie-{next}-{suffix}");
            let url = format!("https://media.flowie.org/nightly/{next}/{name}");
            assets.insert(key.into(), serde_json::json!({"name": name, "url": url, "size": 20, "sha256": "a".repeat(64)}));
        }
        let mut manifest = serde_json::json!({
            "version": next, "channel": "nightly", "published": true, "source": "main", "prerelease": true,
            "commit": "a".repeat(40), "run_number": 10, "run_attempt": 1, "assets": assets
        });
        let parsed = parse_manifest_json(&manifest.to_string(), old, UpdateChannel::Nightly, Os::Mac, "aarch64", InstallKind::Archive)
            .unwrap()
            .unwrap();
        assert!(parsed.asset.is_some());
        assert_eq!(
            parse_manifest_json(&manifest.to_string(), "1.3.0", UpdateChannel::Rc, Os::Mac, "aarch64", InstallKind::Archive).unwrap(),
            None
        );
        manifest["published"] = false.into();
        assert!(parse_manifest_json(&manifest.to_string(), old, UpdateChannel::Nightly, Os::Mac, "aarch64", InstallKind::Archive).is_err());
        manifest["published"] = true.into();
        manifest["assets"]["windows_x64"]["url"] = "https://media.flowie.org/releases/v1.4.0/file.zip".into();
        assert!(parse_manifest_json(&manifest.to_string(), old, UpdateChannel::Nightly, Os::Mac, "aarch64", InstallKind::Archive).is_err());
    }

    #[test]
    fn manifest_filters_prereleases_and_selects_platform_asset() {
        let raw = r####"{
            "version": "1.3.0-rc.1",
            "tag": "v1.3.0-rc.1",
            "date": "2026-12-10",
            "prerelease": true,
            "url": "https://flowie.org/changelog/#v1.3.0-rc.1",
            "notes": { "en": "### Added\n- Fast", "zh-CN": "### 新增\n- 更快" },
            "assets": {
                "macos_arm64": { "name": "Flowie-1.3.0-rc.1-macos-arm64.dmg", "url": "https://media.flowie.org/a-arm64.dmg", "sha256": "abc", "size": 100 },
                "macos_x64": { "name": "Flowie-1.3.0-rc.1-macos-x64.dmg", "url": "https://media.flowie.org/a-x64.dmg", "sha256": "abd", "size": 110 },
                "windows_x64": { "name": "Flowie-1.3.0-rc.1-windows-x64.zip", "url": "https://media.flowie.org/w.zip", "sha256": "def", "size": 200 },
                "windows_x64_setup": { "name": "Flowie-1.3.0-rc.1-windows-x64-setup.exe", "url": "https://media.flowie.org/w-setup.exe", "sha256": "dee", "size": 210 },
                "linux_appimage": { "name": "Flowie-1.3.0-rc.1-linux-x86_64.AppImage", "url": "https://media.flowie.org/l.AppImage", "sha256": "ghi", "size": 300 },
                "linux_tar_gz": { "name": "Flowie-1.3.0-rc.1-linux-x86_64.tar.gz", "url": "https://media.flowie.org/l.tar.gz", "sha256": "jkl", "size": 400 }
            }
        }"####;

        assert_eq!(parse_manifest_json(raw, "1.2.2", UpdateChannel::Stable, Os::Mac, "aarch64", InstallKind::Archive).unwrap(), None);

        let mac_arm = parse_manifest_json(raw, "1.2.2", UpdateChannel::Rc, Os::Mac, "aarch64", InstallKind::Archive).unwrap().unwrap();
        assert_eq!(mac_arm.version, "1.3.0-rc.1");
        assert_eq!(mac_arm.localized_notes("zh-CN"), "### 新增\n- 更快");
        assert_eq!(mac_arm.localized_notes("en"), "### Added\n- Fast");
        assert_eq!(mac_arm.asset.as_ref().unwrap().name, "Flowie-1.3.0-rc.1-macos-arm64.dmg");

        let mac_x64 = parse_manifest_json(raw, "1.2.2", UpdateChannel::Rc, Os::Mac, "x86_64", InstallKind::Archive).unwrap().unwrap();
        assert_eq!(mac_x64.asset.as_ref().unwrap().name, "Flowie-1.3.0-rc.1-macos-x64.dmg");

        let portable = parse_manifest_json(raw, "1.2.2", UpdateChannel::Rc, Os::Windows, "x86_64", InstallKind::Archive).unwrap().unwrap();
        assert_eq!(portable.asset.unwrap().name, "Flowie-1.3.0-rc.1-windows-x64.zip");
        let installed =
            parse_manifest_json(raw, "1.2.2", UpdateChannel::Rc, Os::Windows, "x86_64", InstallKind::WindowsInstaller).unwrap().unwrap();
        assert_eq!(installed.asset.unwrap().name, "Flowie-1.3.0-rc.1-windows-x64-setup.exe");
        let no_setup = raw.replace("windows_x64_setup", "other");
        let installed = parse_manifest_json(&no_setup, "1.2.2", UpdateChannel::Rc, Os::Windows, "x86_64", InstallKind::WindowsInstaller)
            .unwrap()
            .unwrap();
        assert!(installed.asset.is_none());
        let unsupported =
            parse_manifest_json(raw, "1.2.2", UpdateChannel::Rc, Os::Linux, "aarch64", InstallKind::Archive).unwrap().unwrap();
        assert!(unsupported.asset.is_none());

        let appimage = parse_manifest_json(raw, "1.2.2", UpdateChannel::Rc, Os::Linux, "x86_64", InstallKind::AppImage).unwrap().unwrap();
        assert_eq!(appimage.asset.as_ref().unwrap().name, "Flowie-1.3.0-rc.1-linux-x86_64.AppImage");

        let targz = parse_manifest_json(raw, "1.2.2", UpdateChannel::Rc, Os::Linux, "x86_64", InstallKind::Archive).unwrap().unwrap();
        assert_eq!(targz.asset.as_ref().unwrap().name, "Flowie-1.3.0-rc.1-linux-x86_64.tar.gz");

        assert_eq!(parse_manifest_json(raw, "1.3.0", UpdateChannel::Rc, Os::Mac, "aarch64", InstallKind::Archive).unwrap(), None);
    }

    #[test]
    fn manifest_falls_back_to_legacy_universal_macos_asset() {
        let raw = r####"{
            "version": "1.2.3",
            "assets": {
                "macos": { "name": "Flowie-1.2.3-macos.zip", "url": "https://media.flowie.org/a.zip", "sha256": "abc", "size": 100 }
            }
        }"####;
        let mac_arm = parse_manifest_json(raw, "1.2.2", UpdateChannel::Stable, Os::Mac, "aarch64", InstallKind::Archive).unwrap().unwrap();
        assert_eq!(mac_arm.asset.as_ref().unwrap().name, "Flowie-1.2.3-macos.zip");
        let mac_x64 = parse_manifest_json(raw, "1.2.2", UpdateChannel::Stable, Os::Mac, "x86_64", InstallKind::Archive).unwrap().unwrap();
        assert_eq!(mac_x64.asset.as_ref().unwrap().name, "Flowie-1.2.3-macos.zip");
    }

    #[test]
    fn app_store_lookup_parses_store_version_and_notes() {
        let raw = r####"{
            "resultCount": 1,
            "results": [{
                "version": "1.3.0",
                "releaseNotes": "• Added sync speedups\n• Fixed layout",
                "currentVersionReleaseDate": "2026-12-10T08:00:00Z",
                "trackViewUrl": "https://apps.apple.com/cn/app/id6835913837"
            }]
        }"####;
        assert_eq!(parse_app_store_lookup_json(raw, "1.3.0").unwrap(), None);
        let rel = parse_app_store_lookup_json(raw, "1.2.2").unwrap().unwrap();
        assert_eq!(rel.version, "1.3.0");
        assert_eq!(rel.date, "2026-12-10");
        assert_eq!(rel.url, "https://apps.apple.com/cn/app/id6835913837");
        assert!(rel.localized_notes("zh-CN").contains("Added sync speedups"));
        assert!(rel.history.is_empty());
        assert!(rel.asset.is_none());
    }

    #[test]
    fn multi_version_history_filters_to_versions_above_running() {
        let raw = r####"{
            "version": "1.3.0",
            "date": "2026-12-10",
            "notes": { "en": "### Added\n- Latest", "zh-CN": "### 新增\n- 最新" },
            "history": [
                { "version": "1.3.0", "date": "2026-12-10", "notes": { "en": "### Added\n- Latest" } },
                { "version": "1.2.3", "date": "2026-12-09", "notes": { "en": "### Fixed\n- Middle" } },
                { "version": "1.2.3-rc.1", "date": "2026-12-08", "prerelease": true, "notes": { "en": "### Added\n- RC" } },
                { "version": "1.2.2", "date": "2026-12-07", "notes": { "en": "### Fixed\n- Current" } },
                { "version": "1.2.1", "date": "2026-12-06", "notes": { "en": "### Fixed\n- Older" } }
            ],
            "assets": {}
        }"####;
        let rel = parse_manifest_json(raw, "1.2.2", UpdateChannel::Stable, Os::Mac, "aarch64", InstallKind::Archive).unwrap().unwrap();
        let versions: Vec<&str> = rel.history.iter().map(|h| h.version.as_str()).collect();
        assert_eq!(versions, vec!["1.3.0", "1.2.3"]);
    }
}
