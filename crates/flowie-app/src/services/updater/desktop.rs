use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use flowie_sync::http;
use flowie_ui::build_info::{nightly_build, UpdateChannel};
use flowie_ui::platform::{UpdateKind, OS};
use sha2::{Digest, Sha256};

use super::{manifest_filenames, parse_app_store_lookup_json, parse_manifest_json, valid_sha256, InstallKind, UpdateAsset, UpdateRelease};

const R2_BASE: &str = "https://media.flowie.org/updates";
const SITE_BASE: &str = "https://flowie.org/updates";
const ITUNES_LOOKUP_BASE: &str = "https://itunes.apple.com/lookup?id=6835913837";

fn install_kind() -> InstallKind {
    if std::env::var_os("APPIMAGE").is_some() {
        InstallKind::AppImage
    } else if cfg!(target_os = "windows") && std::env::current_exe().is_ok_and(|exe| exe.with_file_name("unins000.exe").is_file()) {
        // Inno Setup puts its uninstaller next to Flowie.exe.
        InstallKind::WindowsInstaller
    } else {
        InstallKind::Archive
    }
}

pub fn fetch_latest_release(
    running_version: &str,
    channel: UpdateChannel,
    update_kind: UpdateKind,
    locale: &str,
) -> Result<Option<UpdateRelease>, String> {
    if (channel == UpdateChannel::Nightly) != nightly_build(running_version).is_some() {
        return Err("Switching between Nightly and Stable/RC requires a compatible manual installation; back up first.".to_string());
    }
    let agent = http::agent(Duration::from_secs(8), Duration::from_secs(15));
    let override_url = std::env::var("FLOWIE_UPDATE_URL").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());

    if update_kind == UpdateKind::AppStore {
        let candidates: Vec<String> = match override_url {
            Some(url) => vec![url],
            None if locale == "zh-CN" => vec![format!("{ITUNES_LOOKUP_BASE}&country=cn"), ITUNES_LOOKUP_BASE.to_string()],
            None => vec![ITUNES_LOOKUP_BASE.to_string()],
        };
        let mut last_err = String::new();
        for url in candidates {
            match agent.get(&url).set("User-Agent", "flowie-mas-updater").call() {
                Ok(resp) => {
                    let body = resp.into_string().map_err(|e| format!("failed to read App Store lookup: {e}"))?;
                    if let Some(release) = parse_app_store_lookup_json(&body, running_version)? {
                        return Ok(Some(release));
                    }
                    // If country storefront returned no/old result, allow fallback lookup or return up-to-date.
                    if url.contains("&country=") {
                        continue;
                    }
                    return Ok(None);
                }
                Err(err) => last_err = format!("{err}"),
            }
        }
        return if last_err.is_empty() { Ok(None) } else { Err(format!("couldn't check for updates: {last_err}")) };
    }

    let candidates: Vec<String> = match override_url {
        Some(url) => vec![url],
        None => manifest_filenames(channel)
            .iter()
            .copied()
            .flat_map(|filename| [format!("{R2_BASE}/{filename}"), format!("{SITE_BASE}/{filename}")])
            .collect(),
    };

    let mut last_err = String::new();
    let install = install_kind();

    for url in candidates {
        match agent.get(&url).set("User-Agent", "flowie-desktop-updater").call() {
            Ok(resp) => match resp.into_string() {
                Ok(body) => match parse_manifest_json(&body, running_version, channel, OS, std::env::consts::ARCH, install) {
                    Ok(res) => return Ok(res),
                    Err(err) => last_err = err,
                },
                Err(err) => {
                    last_err = format!("failed to read update manifest: {err}");
                }
            },
            Err(err) => {
                last_err = format!("{err}");
            }
        }
    }

    Err(format!("couldn't check for updates: {last_err}"))
}

pub fn download_and_install(
    release: &UpdateRelease,
    progress: &AtomicU64,
    total_bytes: &AtomicU64,
    installing: &AtomicBool,
) -> Result<(), String> {
    let asset = release.asset.as_ref().ok_or_else(|| "no installer package available for this platform".to_string())?;
    if !valid_sha256(&asset.sha256) {
        return Err("Update manifest has no valid SHA-256; download the package manually from flowie.org.".to_string());
    }

    let tmp_dir =
        tempfile::Builder::new().prefix("flowie-update-").tempdir().map_err(|e| format!("couldn't create temporary directory: {e}"))?;
    let archive_name = if !asset.name.is_empty() {
        asset.name.as_str()
    } else {
        asset
            .url
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .or_else(|| asset.github_url.rsplit('/').next().filter(|s| !s.is_empty()))
            .unwrap_or("flowie-update.bin")
    };
    if Path::new(archive_name).file_name().and_then(|name| name.to_str()) != Some(archive_name) {
        return Err("Invalid update package filename.".to_string());
    }
    let archive_path = tmp_dir.path().join(archive_name);

    download_with_fallback(asset, &archive_path, progress, total_bytes)?;
    installing.store(true, Ordering::Relaxed);
    install_and_relaunch(&archive_path, tmp_dir.path())
}

fn download_with_fallback(asset: &UpdateAsset, dest: &Path, progress: &AtomicU64, total_bytes: &AtomicU64) -> Result<(), String> {
    let agent = http::agent(Duration::from_secs(10), Duration::from_secs(120));
    let mut urls = Vec::new();
    if !asset.url.is_empty() {
        urls.push(asset.url.as_str());
    }
    if !asset.github_url.is_empty() && asset.github_url != asset.url {
        urls.push(asset.github_url.as_str());
    }
    if urls.is_empty() {
        return Err("missing download URL in update manifest".to_string());
    }

    let mut file = File::create(dest).map_err(|e| format!("couldn't create download file: {e}"))?;
    let mut last_err = String::new();

    for url in urls {
        progress.store(0, Ordering::Relaxed);
        let _ = file.seek(SeekFrom::Start(0));
        let _ = file.set_len(0);

        match stream_and_verify(&agent, url, &mut file, asset, progress, total_bytes) {
            Ok(()) => return Ok(()),
            Err(err) => last_err = err,
        }
    }

    Err(last_err)
}

fn stream_and_verify(
    agent: &http::ureq::Agent,
    url: &str,
    file: &mut File,
    asset: &UpdateAsset,
    progress: &AtomicU64,
    total_bytes: &AtomicU64,
) -> Result<(), String> {
    let resp = agent.get(url).set("User-Agent", "flowie-desktop-updater").call().map_err(|e| format!("download failed: {e}"))?;

    if let Some(len) = resp.header("Content-Length").and_then(|s| s.parse::<u64>().ok()) {
        if len > 0 {
            total_bytes.store(len, Ordering::Relaxed);
        }
    }

    let mut reader = resp.into_reader();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut downloaded: u64 = 0;

    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("download interrupted: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| format!("couldn't write downloaded file: {e}"))?;
        hasher.update(&buf[..n]);
        downloaded += n as u64;
        progress.store(downloaded, Ordering::Relaxed);
    }
    file.flush().map_err(|e| format!("couldn't flush downloaded file: {e}"))?;

    let actual: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let expected = asset.sha256.trim().to_ascii_lowercase();
    if actual != expected {
        return Err(format!("checksum verification failed (expected {expected}, got {actual})"));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
struct DmgMountGuard(Option<PathBuf>);

#[cfg(target_os = "macos")]
impl DmgMountGuard {
    fn detach(&mut self) {
        let Some(mount_dir) = self.0.take() else {
            return;
        };
        use std::process::{Command, Stdio};
        let ok = Command::new("/usr/bin/hdiutil")
            .args(["detach", "-quiet"])
            .arg(&mount_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            let _ = Command::new("/usr/bin/hdiutil")
                .args(["detach", "-force", "-quiet"])
                .arg(&mount_dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

#[cfg(target_os = "macos")]
impl Drop for DmgMountGuard {
    fn drop(&mut self) {
        self.detach();
    }
}

#[cfg(target_os = "macos")]
fn unpack_macos_archive(archive_path: &Path, workdir: &Path, stage: &Path) -> Result<PathBuf, String> {
    use std::process::{Command, Stdio};

    let is_dmg = archive_path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("dmg"));
    if is_dmg {
        let mount_dir = workdir.join("mnt");
        fs::create_dir_all(&mount_dir).map_err(|e| format!("couldn't create mount directory: {e}"))?;
        let attach = Command::new("/usr/bin/hdiutil")
            .args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"])
            .arg(&mount_dir)
            .arg(archive_path)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("couldn't run hdiutil: {e}"))?;
        if !attach.status.success() {
            let stderr = String::from_utf8_lossy(&attach.stderr).trim().to_string();
            return Err(if stderr.is_empty() {
                "failed to mount macOS update disk image".to_string()
            } else {
                format!("failed to mount macOS update disk image: {stderr}")
            });
        }
        let mut mount_guard = DmgMountGuard(Some(mount_dir.clone()));
        let mounted_app = find_app_bundle(&mount_dir)?;
        let staged_app = stage.join(mounted_app.file_name().unwrap_or_else(|| std::ffi::OsStr::new("Flowie.app")));
        let copy = Command::new("/usr/bin/ditto")
            .arg(&mounted_app)
            .arg(&staged_app)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("couldn't copy Flowie.app from disk image: {e}"))?;
        mount_guard.detach();
        if !copy.status.success() {
            let stderr = String::from_utf8_lossy(&copy.stderr).trim().to_string();
            return Err(if stderr.is_empty() {
                "failed to copy Flowie.app from disk image".to_string()
            } else {
                format!("failed to copy Flowie.app from disk image: {stderr}")
            });
        }
        Ok(staged_app)
    } else {
        let status = Command::new("/usr/bin/ditto")
            .args(["-x", "-k"])
            .arg(archive_path)
            .arg(stage)
            .stdin(Stdio::null())
            .status()
            .map_err(|e| format!("couldn't run ditto: {e}"))?;
        if !status.success() {
            return Err("failed to unpack macOS update archive".to_string());
        }
        find_app_bundle(stage)
    }
}

#[cfg(target_os = "macos")]
fn install_and_relaunch(archive_path: &Path, workdir: &Path) -> Result<(), String> {
    use std::process::{Command, Stdio};

    let exe = std::env::current_exe().map_err(|e| format!("couldn't locate executable: {e}"))?;
    let exe_str = exe.to_string_lossy();
    if exe_str.contains("/AppTranslocation/") {
        return Err("Move Flowie.app to Applications before updating.".to_string());
    }

    let macos_dir = exe.parent().ok_or_else(|| "Flowie must run from Flowie.app to auto-update".to_string())?;
    let contents_dir = macos_dir.parent().ok_or_else(|| "Flowie must run from Flowie.app to auto-update".to_string())?;
    let app_bundle = contents_dir.parent().ok_or_else(|| "Flowie must run from Flowie.app to auto-update".to_string())?;
    if app_bundle.extension().and_then(|e| e.to_str()) != Some("app") {
        return Err("Auto-update is only available when running from Flowie.app.".to_string());
    }
    let parent = app_bundle.parent().ok_or_else(|| "couldn't determine app parent directory".to_string())?;
    let parent = fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
    let target_app = parent.join(app_bundle.file_name().unwrap_or_else(|| std::ffi::OsStr::new("Flowie.app")));

    // Check write access before touching the live bundle.
    tempfile::NamedTempFile::new_in(&parent)
        .map_err(|e| format!("{} is not writable ({e}); download the update manually.", parent.display()))?;

    let stage = workdir.join("stage");
    fs::create_dir_all(&stage).map_err(|e| format!("couldn't create staging dir: {e}"))?;
    let new_app = unpack_macos_archive(archive_path, workdir, &stage)?;
    let verify = Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(&new_app)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("couldn't verify app signature: {e}"))?;
    if !verify.status.success() {
        return Err("downloaded Flowie.app failed code signature verification".to_string());
    }

    let backup = parent.join(format!(".Flowie.app.bak.{}", std::process::id()));
    if backup.exists() {
        let _ = fs::remove_dir_all(&backup);
    }
    fs::rename(&target_app, &backup).map_err(|e| format!("couldn't stage existing app: {e}"))?;

    if let Err(err) = move_or_ditto(&new_app, &target_app) {
        let _ = fs::rename(&backup, &target_app);
        return Err(format!("couldn't install new Flowie.app: {err}"));
    }
    let _ = fs::remove_dir_all(&backup);

    let pid = std::process::id().to_string();
    Command::new("/bin/sh")
        .args(["-c", "while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; sleep 0.3; open -n \"$2\"", "_", &pid])
        .arg(&target_app)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("updated successfully, but couldn't schedule relaunch: {e}"))?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn find_app_bundle(stage: &Path) -> Result<PathBuf, String> {
    let direct = stage.join("Flowie.app");
    if direct.is_dir() {
        return Ok(direct);
    }
    for entry in fs::read_dir(stage).map_err(|e| format!("couldn't read unpacked update: {e}"))? {
        let path = entry.map_err(|e| format!("{e}"))?.path();
        if path.is_dir() && path.extension().and_then(|e| e.to_str()) == Some("app") {
            return Ok(path);
        }
    }
    Err("Flowie.app was not found inside the downloaded archive".to_string())
}

#[cfg(target_os = "macos")]
fn move_or_ditto(src: &Path, dst: &Path) -> Result<(), String> {
    if fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    let status = std::process::Command::new("/usr/bin/ditto").arg(src).arg(dst).status().map_err(|e| format!("ditto failed: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("ditto exited with non-zero status".to_string())
    }
}

#[cfg(target_os = "windows")]
fn install_and_relaunch(archive_path: &Path, workdir: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if archive_path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
        // The installer can only run once Flowie has quit, and `workdir` is gone by then.
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("flowie-setup-{pid}"));
        fs::create_dir_all(&dir).map_err(|e| format!("couldn't create installer dir: {e}"))?;
        let setup = dir.join("Flowie-setup.exe");
        fs::copy(archive_path, &setup).map_err(|e| format!("couldn't keep the installer: {e}"))?;
        let exe = std::env::current_exe().map_err(|e| format!("couldn't locate executable: {e}"))?;
        let quote = |path: &Path| path.to_string_lossy().replace('\'', "''");
        // Forcing apps closed only reaches `Flowie.exe mcp` helpers, which lock the file. Flowie starts again
        // even when the installer fails, which leaves the old version in place.
        let script = format!(
            "Wait-Process -Id {pid} -ErrorAction SilentlyContinue; \
             Start-Process -Wait -FilePath '{setup}' \
             -ArgumentList '/SILENT','/SUPPRESSMSGBOXES','/NORESTART','/FORCECLOSEAPPLICATIONS'; \
             Start-Process -FilePath '{exe}'; \
             Remove-Item -Recurse -Force -LiteralPath '{dir}'",
            setup = quote(&setup),
            exe = quote(&exe),
            dir = quote(&dir),
        );
        Command::new("powershell")
            .args(["-NoProfile", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("couldn't start the installer: {e}"))?;
        return Ok(());
    }

    let stage = workdir.join("stage");
    fs::create_dir_all(&stage).map_err(|e| format!("couldn't create staging dir: {e}"))?;

    let tar_ok = Command::new("tar.exe")
        .args(["-xf"])
        .arg(archive_path)
        .arg("-C")
        .arg(&stage)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .is_ok_and(|s| s.success());

    if !tar_ok {
        let archive_esc = archive_path.to_string_lossy().replace('\'', "''");
        let stage_esc = stage.to_string_lossy().replace('\'', "''");
        let ps = Command::new("powershell")
            .args(["-NoProfile", "-Command", &format!("Expand-Archive -LiteralPath '{archive_esc}' -DestinationPath '{stage_esc}' -Force")])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| format!("couldn't unpack update zip: {e}"))?;
        if !ps.success() {
            return Err("failed to unpack Windows update zip".to_string());
        }
    }

    let new_exe = find_file_named(&stage, "Flowie.exe")
        .or_else(|| find_file_named(&stage, "flowie.exe"))
        .ok_or_else(|| "Flowie.exe was not found inside the downloaded archive".to_string())?;

    let current_exe = std::env::current_exe().map_err(|e| format!("couldn't locate executable: {e}"))?;
    self_replace::self_replace(&new_exe).map_err(|e| format!("couldn't replace executable: {e}"))?;

    let pid = std::process::id();
    let exe_esc = current_exe.to_string_lossy().replace('\'', "''");
    Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!("Wait-Process -Id {pid} -ErrorAction SilentlyContinue; Start-Process -FilePath '{exe_esc}'"),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("updated successfully, but couldn't schedule relaunch: {e}"))?;
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn install_and_relaunch(archive_path: &Path, workdir: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    let is_appimage_download = archive_path.extension().and_then(|e| e.to_str()) == Some("AppImage");

    let target_launch = if is_appimage_download {
        let appimage_path = std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or_else(|| "APPIMAGE path is unavailable".to_string())?;
        let parent = appimage_path.parent().ok_or_else(|| "invalid APPIMAGE path".to_string())?;
        let staged = parent.join(format!(".flowie-update-{}.AppImage", std::process::id()));
        fs::copy(archive_path, &staged).map_err(|e| format!("couldn't write update to {}: {e}", parent.display()))?;
        fs::set_permissions(&staged, fs::Permissions::from_mode(0o755)).map_err(|e| format!("couldn't mark AppImage executable: {e}"))?;
        if let Err(err) = fs::rename(&staged, &appimage_path) {
            let _ = fs::remove_file(&staged);
            return Err(format!("couldn't replace AppImage: {err}"));
        }
        appimage_path
    } else {
        let stage = workdir.join("stage");
        fs::create_dir_all(&stage).map_err(|e| format!("couldn't create staging dir: {e}"))?;
        let status = Command::new("tar")
            .args(["-xzf"])
            .arg(archive_path)
            .arg("-C")
            .arg(&stage)
            .status()
            .map_err(|e| format!("couldn't run tar: {e}"))?;
        if !status.success() {
            return Err("failed to unpack Linux update archive".to_string());
        }
        let new_bin =
            find_file_named(&stage, "flowie").ok_or_else(|| "flowie binary was not found inside the downloaded archive".to_string())?;
        fs::set_permissions(&new_bin, fs::Permissions::from_mode(0o755)).map_err(|e| format!("couldn't mark binary executable: {e}"))?;
        self_replace::self_replace(&new_bin).map_err(|e| format!("couldn't replace executable: {e}"))?;
        std::env::current_exe().map_err(|e| format!("couldn't locate executable: {e}"))?
    };

    let pid = std::process::id().to_string();
    Command::new("/bin/sh")
        .args(["-c", "while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; exec \"$2\"", "_", &pid])
        .arg(&target_launch)
        .spawn()
        .map_err(|e| format!("updated successfully, but couldn't schedule relaunch: {e}"))?;
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn find_file_named(dir: &Path, needle: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(hit) = find_file_named(&path, needle) {
                return Some(hit);
            }
        } else if path.file_name().and_then(|n| n.to_str()) == Some(needle) {
            return Some(path);
        }
    }
    None
}
