//! Cross-platform desktop packaging, signing, notarization, and smoke-testing.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};

use crate::smoke;
use crate::{command_exists, find_in_path, git_output, set_mode, workspace_version, TempDirGuard};

const APP_ID: &str = "flowie.spokey.cn";
const LINUX_BUNDLED_LIBS: &[&str] = &["libxkbcommon.so.0", "libxkbcommon-x11.so.0", "libxcb-xkb.so.1"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    MacosArm64,
    MacosX64,
    WindowsX64,
    LinuxX64,
}

impl Platform {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "macos-arm64" => Ok(Self::MacosArm64),
            "macos-x64" => Ok(Self::MacosX64),
            "windows-x64" => Ok(Self::WindowsX64),
            "linux-x64" => Ok(Self::LinuxX64),
            other => bail!("unsupported platform '{other}' (expected macos-arm64, macos-x64, windows-x64, or linux-x64)"),
        }
    }
}

pub fn run_package(root: &Path, platform: Platform, binary: &Path, outdir: Option<&Path>, smoke_test: bool) -> Result<()> {
    let outdir = outdir.unwrap_or_else(|| Path::new("dist"));
    match platform {
        Platform::MacosArm64 => package_macos(root, "arm64", binary, outdir, smoke_test),
        Platform::MacosX64 => package_macos(root, "x64", binary, outdir, smoke_test),
        Platform::WindowsX64 => package_windows(root, binary, outdir, smoke_test),
        Platform::LinuxX64 => package_linux(root, binary, outdir, smoke_test),
    }
}

pub fn run_bundle_macos(root: &Path, binary: &Path, app_name: &str, bundle_id: &str, outdir: Option<&Path>) -> Result<()> {
    let version = env_non_empty("FLOWIE_VERSION").unwrap_or(workspace_version(root)?);
    let outdir = outdir.unwrap_or_else(|| Path::new("build"));
    let app = create_macos_bundle(root, binary, app_name, bundle_id, outdir, &version, None)?;
    println!("{}", app.display());
    Ok(())
}

pub fn run_sign_macos(app: &Path, out: &Path) -> Result<()> {
    sign_macos_bundle(app, out)
}

pub fn run_bundle_linux(root: &Path, binary: &Path, outdir: Option<&Path>) -> Result<()> {
    let outdir = outdir.unwrap_or_else(|| Path::new("build"));
    let outputs = build_linux_packages(root, binary, outdir)?;
    for path in outputs {
        println!("{}", path.display());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// macOS packaging, bundling, signing, notarization
// ---------------------------------------------------------------------------

struct MacExtraPlist<'a> {
    build_number: &'a str,
}

fn package_macos(root: &Path, arch: &str, binary: &Path, outdir_in: &Path, smoke_test: bool) -> Result<()> {
    let expected_lipo = match arch {
        "arm64" => "arm64",
        "x64" => "x86_64",
        _ => bail!("unsupported macOS arch '{arch}' (expected arm64 or x64)"),
    };
    let bin_abs = resolve_executable(binary, "package-macos")?;
    verify_lipo_arch(&bin_abs, expected_lipo)?;
    crate::private_apis::verify_binary(&bin_abs)?;

    fs::create_dir_all(outdir_in).with_context(|| format!("creating {}", outdir_in.display()))?;
    let outdir = outdir_in.canonicalize()?;

    let marketing = env_non_empty("FLOWIE_MARKETING_VERSION").unwrap_or(workspace_version(root)?);
    let version = env_non_empty("FLOWIE_VERSION").unwrap_or_else(|| marketing.clone());
    let build_number = env_non_empty("FLOWIE_BUILD_NUMBER").unwrap_or_else(|| {
        git_output(root, &["rev-list", "--count", "HEAD"])
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "1".to_owned())
    });

    let workdir = TempDirGuard::new("flowie-package-macos")?;
    let extra = MacExtraPlist { build_number: &build_number };
    let app = create_macos_bundle(root, &bin_abs, "Flowie", APP_ID, &workdir.path.join("bundle"), &marketing, Some(extra))?;

    let plist = app.join("Contents/Info.plist");
    run_checked_quiet("plutil", &["-lint"], Some(&plist))?;

    let out_file = outdir.join(format!("Flowie-{version}-macos-{arch}.dmg"));
    sign_macos_bundle(&app, &out_file)?;

    if smoke_test {
        smoke_test_macos_dmg(&workdir.path, &out_file)?;
    }
    println!("{}", out_file.display());
    Ok(())
}

fn verify_lipo_arch(bin: &Path, expected: &str) -> Result<()> {
    if !command_exists("lipo") {
        return Ok(());
    }
    let out = Command::new("lipo").arg("-archs").arg(bin).output().context("running lipo -archs")?;
    if !out.status.success() {
        bail!("lipo -archs failed for {}", bin.display());
    }
    let archs = String::from_utf8_lossy(&out.stdout);
    if !archs.split_whitespace().any(|a| a == expected) {
        bail!("{} missing {expected} architecture (found: {})", bin.display(), archs.trim());
    }
    Ok(())
}

fn create_macos_bundle(
    root: &Path,
    binary: &Path,
    name: &str,
    bundle_id: &str,
    outdir: &Path,
    version: &str,
    extra: Option<MacExtraPlist<'_>>,
) -> Result<PathBuf> {
    let app = outdir.join(format!("{name}.app"));
    if app.exists() {
        fs::remove_dir_all(&app).with_context(|| format!("removing {}", app.display()))?;
    }
    let macos_dir = app.join("Contents/MacOS");
    let resources_dir = app.join("Contents/Resources");
    fs::create_dir_all(&macos_dir)?;
    fs::create_dir_all(&resources_dir)?;

    let dest_bin = macos_dir.join(name);
    fs::copy(binary, &dest_bin).with_context(|| format!("copying {} to {}", binary.display(), dest_bin.display()))?;
    set_executable_mode(&dest_bin)?;

    let icon = root.join("assets/AppIcon.icns");
    if icon.is_file() {
        fs::copy(&icon, resources_dir.join("AppIcon.icns"))?;
    }

    let plist_xml = render_info_plist(name, bundle_id, version, extra);
    fs::write(app.join("Contents/Info.plist"), plist_xml)?;

    let _ =
        Command::new("codesign").args(["--force", "--deep", "--sign", "-"]).arg(&app).stdout(Stdio::null()).stderr(Stdio::null()).status();

    Ok(app)
}

fn render_info_plist(name: &str, bundle_id: &str, version: &str, extra: Option<MacExtraPlist<'_>>) -> String {
    let build_number = extra.as_ref().map(|e| e.build_number).unwrap_or("1");
    let document_types = if name == "Flowie" {
        r#"  <key>CFBundleDocumentTypes</key><array><dict>
    <key>CFBundleTypeName</key><string>Flowie Package</string>
    <key>CFBundleTypeRole</key><string>Viewer</string>
    <key>LSHandlerRank</key><string>Owner</string>
    <key>LSItemContentTypes</key><array><string>cn.spokey.flowie.package</string></array>
  </dict></array>
  <key>CFBundleURLTypes</key><array><dict>
    <key>CFBundleURLName</key><string>cn.spokey.flowie.node</string>
    <key>CFBundleTypeRole</key><string>Viewer</string>
    <key>CFBundleURLSchemes</key><array><string>flowie</string></array>
  </dict></array>
  <key>UTExportedTypeDeclarations</key><array><dict>
    <key>UTTypeIdentifier</key><string>cn.spokey.flowie.package</string>
    <key>UTTypeDescription</key><string>Flowie Package</string>
    <key>UTTypeConformsTo</key><array><string>public.zip-archive</string><string>public.data</string></array>
    <key>UTTypeTagSpecification</key><dict>
      <key>public.filename-extension</key><array><string>flowie</string></array>
      <key>public.mime-type</key><array><string>application/x-flowie-package</string></array>
    </dict>
  </dict></array>
"#
    } else {
        ""
    };
    let extra_keys = if extra.is_some() {
        r#"  <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
  <key>CFBundleLocalizations</key><array>
    <string>en</string>
    <string>zh-Hans</string>
  </array>
"#
    } else {
        ""
    };

    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>{name}</string>
  <key>CFBundleDisplayName</key><string>{name}</string>
  <key>CFBundleIdentifier</key><string>{bundle_id}</string>
  <key>CFBundleExecutable</key><string>{name}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>{version}</string>
  <key>CFBundleVersion</key><string>{build_number}</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
{extra_keys}{document_types}</dict></plist>
"#
    )
}

fn sign_macos_bundle(app: &Path, out: &Path) -> Result<()> {
    if !app.is_dir() {
        bail!("app bundle not found: {}", app.display());
    }
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }

    let cert_p12 = env_non_empty("APPLE_DEVELOPER_ID_CERTIFICATE_P12");
    let key_id = env_non_empty("APPLE_NOTARY_KEY_ID");
    let issuer_id = env_non_empty("APPLE_NOTARY_ISSUER_ID");
    let api_key = env_non_empty("APPLE_NOTARY_API_KEY");

    if let (Some(cert_p12), Some(key_id), Some(issuer_id), Some(api_key)) =
        (cert_p12, key_id.as_ref(), issuer_id.as_ref(), api_key.as_ref())
    {
        let workdir = TempDirGuard::new("flowie-sign")?;
        let keychain = workdir.path.join("notary.keychain-db");
        let p12_path = workdir.path.join("dev-id.p12");
        let keychain_pass = random_hex_secret()?;
        let _keychain_guard = EphemeralKeychainGuard::create(&keychain, &keychain_pass)?;

        decode_base64_to_file(&cert_p12, &p12_path)?;
        set_mode(&p12_path, 0o600)?;

        let cert_pass = std::env::var("APPLE_DEVELOPER_ID_CERTIFICATE_PASSWORD").unwrap_or_default();
        run_status(
            Command::new("security")
                .args(["import"])
                .arg(&p12_path)
                .args(["-P", &cert_pass, "-A", "-t", "cert", "-f", "pkcs12", "-k"])
                .arg(&keychain),
            "security import",
        )?;
        run_status(
            Command::new("security")
                .args(["set-key-partition-list", "-S", "apple-tool:,apple:,codesign:", "-s", "-k", &keychain_pass])
                .arg(&keychain),
            "security set-key-partition-list",
        )?;

        let identity = find_developer_id_identity(&keychain)?;
        codesign_hardened(app, &identity)?;
        package_macos_output(app, out, Some(&identity))?;
        notarize_with_api_key(out, &workdir.path, key_id, issuer_id, api_key)?;
        staple_after_notarization(app, out)?;
        return Ok(());
    }

    if let Some(identity) = env_non_empty("APPLE_SIGN_IDENTITY") {
        codesign_hardened(app, &identity)?;
        package_macos_output(app, out, Some(&identity))?;

        if let Some(profile) = env_non_empty("APPLE_NOTARY_PROFILE") {
            run_status(
                Command::new("xcrun").args(["notarytool", "submit"]).arg(out).args(["--keychain-profile", &profile, "--wait"]),
                "xcrun notarytool submit",
            )?;
            staple_after_notarization(app, out)?;
        } else if let (Some(key_id), Some(issuer_id), Some(api_key)) = (key_id, issuer_id, api_key) {
            let workdir = TempDirGuard::new("flowie-sign")?;
            notarize_with_api_key(out, &workdir.path, &key_id, &issuer_id, &api_key)?;
            staple_after_notarization(app, out)?;
        }
        return Ok(());
    }

    emit_notice("APPLE_DEVELOPER_ID_CERTIFICATE_P12 / APPLE_NOTARY_API_KEY not set; signing ad-hoc without notarization.");
    run_status(Command::new("codesign").args(["--force", "--sign", "-"]).arg(app), "codesign ad-hoc")?;
    run_status(Command::new("codesign").args(["--verify", "--strict"]).arg(app), "codesign verify")?;
    package_macos_output(app, out, None)
}

fn codesign_hardened(app: &Path, identity: &str) -> Result<()> {
    run_status(Command::new("codesign").args(["--force", "--options", "runtime", "--timestamp", "--sign", identity]).arg(app), "codesign")?;
    run_status(Command::new("codesign").args(["--verify", "--strict", "--verbose=2"]).arg(app), "codesign verify")
}

fn package_macos_output(app: &Path, out: &Path, identity: Option<&str>) -> Result<()> {
    let ext = out.extension().and_then(|s| s.to_str()).unwrap_or("");
    match ext {
        "dmg" => {
            create_dmg(app, out)?;
            if let Some(id) = identity {
                run_status(Command::new("codesign").args(["--force", "--timestamp", "--sign", id]).arg(out), "codesign dmg")?;
            }
            Ok(())
        }
        "zip" => {
            let _ = fs::remove_file(out);
            run_status(Command::new("ditto").args(["-c", "-k", "--keepParent"]).arg(app).arg(out), "ditto zip")
        }
        _ => bail!("sign-macos: unsupported output extension (expected .dmg or .zip): {}", out.display()),
    }
}

fn create_dmg(app: &Path, dmg: &Path) -> Result<()> {
    let stage = TempDirGuard::new("flowie-dmg")?;
    let app_name = app.file_name().context("invalid app path")?;
    run_status(Command::new("ditto").arg(app).arg(stage.path.join(app_name)), "ditto stage dmg")?;
    symlink_file(Path::new("/Applications"), &stage.path.join("Applications"))?;
    let _ = fs::remove_file(dmg);
    run_status(
        Command::new("hdiutil")
            .args(["create", "-volname", "Flowie", "-srcfolder"])
            .arg(&stage.path)
            .args(["-ov", "-format", "UDZO"])
            .arg(dmg)
            .stdout(Stdio::null()),
        "hdiutil create",
    )
}

fn notarize_with_api_key(target: &Path, workdir: &Path, key_id: &str, issuer_id: &str, api_key: &str) -> Result<()> {
    let key_file = workdir.join("AuthKey.p8");
    fs::write(&key_file, api_key)?;
    set_mode(&key_file, 0o600)?;
    run_status(
        Command::new("xcrun")
            .args(["notarytool", "submit"])
            .arg(target)
            .arg("--key")
            .arg(&key_file)
            .args(["--key-id", key_id, "--issuer", issuer_id, "--wait"]),
        "xcrun notarytool submit",
    )
}

fn staple_after_notarization(app: &Path, out: &Path) -> Result<()> {
    let ext = out.extension().and_then(|s| s.to_str()).unwrap_or("");
    match ext {
        "dmg" => {
            run_status(Command::new("xcrun").args(["stapler", "staple"]).arg(out), "stapler staple")?;
            run_status(Command::new("xcrun").args(["stapler", "validate"]).arg(out), "stapler validate")
        }
        "zip" => {
            run_status(Command::new("xcrun").args(["stapler", "staple"]).arg(app), "stapler staple")?;
            run_status(Command::new("xcrun").args(["stapler", "validate"]).arg(app), "stapler validate")?;
            let _ = fs::remove_file(out);
            run_status(Command::new("ditto").args(["-c", "-k", "--keepParent"]).arg(app).arg(out), "ditto re-zip")
        }
        _ => Ok(()),
    }
}

fn find_developer_id_identity(keychain: &Path) -> Result<String> {
    let out = Command::new("security")
        .args(["find-identity", "-v", "-p", "codesigning"])
        .arg(keychain)
        .output()
        .context("running security find-identity")?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    for line in stdout.lines() {
        if let Some(start) = line.find("\"Developer ID Application: ") {
            let rest = &line[start + 1..];
            if let Some(end) = rest.find('"') {
                return Ok(rest[..end].to_owned());
            }
        }
    }
    bail!("no Developer ID Application identity found in ephemeral keychain");
}

fn random_hex_secret() -> Result<String> {
    let out = Command::new("openssl").args(["rand", "-hex", "24"]).output().context("running openssl rand")?;
    if !out.status.success() {
        bail!("openssl rand failed");
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn decode_base64_to_file(b64: &str, dest: &Path) -> Result<()> {
    let mut child =
        Command::new("base64").arg("--decode").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().context("spawning base64 --decode")?;
    {
        use std::io::Write;
        let mut stdin = child.stdin.take().context("base64 stdin")?;
        stdin.write_all(b64.as_bytes())?;
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        bail!("base64 --decode failed");
    }
    fs::write(dest, &out.stdout)?;
    Ok(())
}

fn smoke_test_macos_dmg(workdir: &Path, dmg: &Path) -> Result<()> {
    let smoke_dir = workdir.join("smoke");
    let smoke_app = smoke_dir.join("Flowie.app");
    let mount_point = workdir.join("smoke-mnt");
    fs::create_dir_all(&smoke_dir)?;
    fs::create_dir_all(&mount_point)?;

    {
        let _mount = DmgMountGuard::attach(dmg, &mount_point)?;
        run_status(Command::new("ditto").arg(mount_point.join("Flowie.app")).arg(&smoke_app), "ditto smoke app")?;
    }

    run_status(Command::new("codesign").args(["--verify", "--deep", "--strict"]).arg(&smoke_app), "codesign verify smoke app")?;

    let executable = smoke_app.join("Contents/MacOS/Flowie");
    smoke::run_quiet(&executable)?;

    let smoke_db = workdir.join("smoke.sqlite");
    let child =
        Command::new(&executable).env("FLOWIE_DB", &smoke_db).spawn().with_context(|| format!("launching {}", executable.display()))?;
    let mut guard = ChildGuard(Some(child));

    thread::sleep(Duration::from_secs(10));
    if !guard.is_alive()? {
        bail!("Flowie exited early during launch smoke test");
    }
    let db_len = fs::metadata(&smoke_db).with_context(|| format!("missing smoke db {}", smoke_db.display()))?.len();
    if db_len == 0 {
        bail!("smoke db {} is empty", smoke_db.display());
    }

    run_with_timeout(
        Command::new(&executable).arg("--background").env("FLOWIE_DB", &smoke_db),
        Duration::from_secs(30),
        "flowie --background",
    )?;
    if !guard.is_alive()? {
        bail!("Flowie exited after --background activation");
    }
    guard.kill_and_wait();
    Ok(())
}

// ---------------------------------------------------------------------------
// Windows packaging
// ---------------------------------------------------------------------------

fn package_windows(root: &Path, binary: &Path, outdir_in: &Path, smoke_test: bool) -> Result<()> {
    if !binary.is_file() {
        bail!("Windows binary not found: {}", binary.display());
    }
    fs::create_dir_all(outdir_in)?;
    let outdir = PathBuf::from(plain_windows_path(&outdir_in.canonicalize()?));
    let version = env_non_empty("FLOWIE_VERSION").unwrap_or(workspace_version(root)?);

    let workdir = TempDirGuard::new("flowie-package-windows")?;
    let stage = workdir.path.join("Flowie");
    fs::create_dir_all(&stage)?;
    fs::copy(binary, stage.join("Flowie.exe"))?;
    fs::copy(root.join("LICENSE"), stage.join("LICENSE"))?;

    let zip_path = outdir.join(format!("Flowie-{version}-windows-x64.zip"));
    let _ = fs::remove_file(&zip_path);
    compress_windows_zip(&stage, &zip_path)?;
    let setup_path = build_windows_setup(root, &stage, &outdir, &version)?;

    if smoke_test {
        let smoke_dir = workdir.path.join("smoke");
        fs::create_dir_all(&smoke_dir)?;
        expand_windows_zip(&zip_path, &smoke_dir)?;
        smoke::run_quiet(&smoke_dir.join("Flowie/Flowie.exe"))?;
        let setup = setup_path.as_deref().context("missing Windows installer (Inno Setup 6 is required for --smoke-test)")?;
        smoke_test_windows_setup(setup, &workdir.path.join("installed"))?;
    }

    println!("{}", zip_path.display());
    if let Some(setup) = setup_path {
        println!("{}", setup.display());
    }
    Ok(())
}

/// Compiles `assets/windows/flowie.iss`, or returns `None` when Inno Setup isn't installed.
fn build_windows_setup(root: &Path, stage: &Path, outdir: &Path, version: &str) -> Result<Option<PathBuf>> {
    let Some(iscc) = find_iscc() else {
        eprintln!("package: Inno Setup (ISCC.exe) not found, skipping the Windows installer");
        return Ok(None);
    };
    let name = format!("Flowie-{version}-windows-x64-setup");
    let setup = outdir.join(format!("{name}.exe"));
    let _ = fs::remove_file(&setup);
    // Test versions such as 1.3.0-test.0a1b2c3d aren't SemVer releases, so only the numeric part is used.
    let file_version = version.split('-').next().unwrap_or(version);
    run_status(
        Command::new(iscc)
            .arg("/Qp")
            .arg(format!("/DAppVersion={version}"))
            .arg(format!("/DFileVersion={file_version}"))
            .arg(format!("/DStageDir={}", plain_windows_path(stage)))
            .arg(format!("/O{}", plain_windows_path(outdir)))
            .arg(format!("/F{name}"))
            .arg(plain_windows_path(&root.join("assets/windows/flowie.iss"))),
        "ISCC",
    )?;
    if !setup.is_file() {
        bail!("ISCC produced no {}", setup.display());
    }
    Ok(Some(setup))
}

fn find_iscc() -> Option<PathBuf> {
    if let Some(iscc) = env_non_empty("ISCC") {
        return Some(PathBuf::from(iscc));
    }
    find_in_path("ISCC").or_else(|| {
        let program_files = env_non_empty("ProgramFiles(x86)")?;
        Some(Path::new(&program_files).join("Inno Setup 6").join("ISCC.exe")).filter(|p| p.is_file())
    })
}

/// `canonicalize` returns `\\?\C:\…` paths on Windows. PowerShell takes the `?` for a wildcard and other tools
/// may not accept the prefix either.
fn plain_windows_path(path: &Path) -> String {
    let text = path.display().to_string();
    text.strip_prefix(r"\\?\").map(str::to_owned).unwrap_or(text).replace('/', r"\")
}

/// Installs, updates over a running `mcp` helper (the in-app update path) and uninstalls again.
fn smoke_test_windows_setup(setup: &Path, dir: &Path) -> Result<()> {
    let dir_arg = format!("/DIR={}", plain_windows_path(dir));
    let run_setup = |extra: &[&str], label: &str| {
        let mut cmd = Command::new(setup);
        cmd.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]).arg(&dir_arg).args(extra);
        run_with_timeout(&mut cmd, Duration::from_secs(120), label)
    };
    let exe = dir.join("Flowie.exe");
    // The in-app updater recognizes an installed copy by this file.
    let uninstaller = dir.join("unins000.exe");

    run_setup(&[], "Windows installer")?;
    if !uninstaller.is_file() {
        bail!("the installer left no {}", uninstaller.display());
    }
    smoke::run_quiet(&exe)?;
    run_checked_quiet("reg", &["query", r"HKCU\Software\Classes\Flowie.Package\shell\open\command"], None)?;

    let helper = Command::new(&exe).arg("mcp").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().context("starting an mcp helper")?;
    let mut helper = ChildGuard(Some(helper));
    thread::sleep(Duration::from_secs(1));
    if !helper.is_alive()? {
        bail!("the mcp helper exited before the update could be tested");
    }
    run_setup(&["/FORCECLOSEAPPLICATIONS"], "Windows installer over a running helper")?;
    helper.kill_and_wait();
    smoke::run_quiet(&exe)?;

    run_with_timeout(
        Command::new(&uninstaller).args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]),
        Duration::from_secs(120),
        "uninstaller",
    )?;
    // The uninstaller finishes from a temporary copy of itself.
    let deadline = Instant::now() + Duration::from_secs(30);
    while exe.exists() {
        if Instant::now() >= deadline {
            bail!("{} is still there after uninstalling", exe.display());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn compress_windows_zip(stage_dir: &Path, dest_zip: &Path) -> Result<()> {
    let shell = find_pwsh().context("pwsh or powershell is required to package Windows zip")?;
    let script = format!(
        "$PSNativeCommandUseErrorActionPreference = $true; Compress-Archive -LiteralPath '{}' -DestinationPath '{}'",
        ps_escape(&stage_dir.display().to_string()),
        ps_escape(&dest_zip.display().to_string()),
    );
    run_status(Command::new(shell).args(["-NoProfile", "-Command", &script]), "Compress-Archive")
}

fn expand_windows_zip(zip_path: &Path, dest_dir: &Path) -> Result<()> {
    let shell = find_pwsh().context("pwsh or powershell is required to expand Windows zip")?;
    let script = format!(
        "$PSNativeCommandUseErrorActionPreference = $true; Expand-Archive -LiteralPath '{}' -DestinationPath '{}'",
        ps_escape(&zip_path.display().to_string()),
        ps_escape(&dest_dir.display().to_string()),
    );
    run_status(Command::new(shell).args(["-NoProfile", "-Command", &script]), "Expand-Archive")
}

fn find_pwsh() -> Option<&'static str> {
    if command_exists("pwsh") {
        Some("pwsh")
    } else if command_exists("powershell") {
        Some("powershell")
    } else {
        None
    }
}

fn ps_escape(s: &str) -> String {
    s.replace('\'', "''")
}

// ---------------------------------------------------------------------------
// Linux packaging
// ---------------------------------------------------------------------------

fn package_linux(root: &Path, binary: &Path, outdir_in: &Path, smoke_test: bool) -> Result<()> {
    let desktop = root.join(format!("assets/linux/{APP_ID}.desktop"));
    let mime = root.join(format!("assets/linux/{APP_ID}.xml"));
    if command_exists("desktop-file-validate") {
        run_status(Command::new("desktop-file-validate").arg(&desktop), "desktop-file-validate")?;
    }
    if command_exists("xmllint") {
        run_status(Command::new("xmllint").arg("--noout").arg(&mime), "xmllint")?;
    }

    let outputs = build_linux_packages(root, binary, outdir_in)?;
    if smoke_test {
        smoke_test_linux(&outputs)?;
    }
    for path in outputs {
        println!("{}", path.display());
    }
    Ok(())
}

fn build_linux_packages(root: &Path, binary: &Path, outdir_in: &Path) -> Result<Vec<PathBuf>> {
    let bin_abs = resolve_executable(binary, "bundle-linux")?;
    fs::create_dir_all(outdir_in)?;
    let outdir = outdir_in.canonicalize()?;

    let arch = env_non_empty("ARCH").unwrap_or_else(linux_uname_m);
    let version = env_non_empty("FLOWIE_VERSION").unwrap_or(workspace_version(root)?);
    let name = format!("Flowie-{version}-linux-{arch}");
    let stage = TempDirGuard::new("flowie-bundle-linux")?;

    let tarball_root = stage.path.join(&name);
    install_linux_prefix(root, &bin_abs, &tarball_root)?;
    let tarball = outdir.join(format!("{name}.tar.gz"));
    create_tar_gz(&stage.path, &name, &tarball)?;

    let mut outputs = vec![tarball];

    let appimagetool = env_non_empty("APPIMAGETOOL").or_else(|| command_exists("appimagetool").then(|| "appimagetool".to_owned()));
    let Some(tool) = appimagetool else {
        eprintln!("bundle-linux: appimagetool not found, skipping the AppImage");
        return Ok(outputs);
    };

    if !command_exists("patchelf") {
        bail!("bundle-linux: the AppImage needs patchelf");
    }

    let appdir = stage.path.join("Flowie.AppDir");
    let usr = appdir.join("usr");
    install_linux_prefix(root, &bin_abs, &usr)?;

    let lib_dir = usr.join("lib");
    fs::create_dir_all(&lib_dir)?;
    let ldd_out = Command::new("ldd").arg(&bin_abs).output().context("running ldd")?;
    if !ldd_out.status.success() {
        bail!("ldd failed for {}", bin_abs.display());
    }
    let ldd_text = String::from_utf8_lossy(&ldd_out.stdout);
    for lib in LINUX_BUNDLED_LIBS {
        let resolved =
            find_ldd_library_path(&ldd_text, lib).with_context(|| format!("bundle-linux: {} doesn't resolve {lib}", bin_abs.display()))?;
        let src = Path::new(resolved);
        if !src.is_file() {
            bail!("bundle-linux: resolved path missing for {lib}: {resolved}");
        }
        fs::copy(src, lib_dir.join(lib))?;
    }

    run_status(
        Command::new("patchelf").args(["--force-rpath", "--set-rpath", "$ORIGIN/../lib"]).arg(usr.join("bin/flowie")),
        "patchelf flowie",
    )?;
    run_status(
        Command::new("patchelf").args(["--force-rpath", "--set-rpath", "$ORIGIN"]).arg(lib_dir.join("libxkbcommon-x11.so.0")),
        "patchelf libxkbcommon-x11",
    )?;

    fs::copy(root.join(format!("assets/linux/{APP_ID}.desktop")), appdir.join(format!("{APP_ID}.desktop")))?;
    fs::copy(root.join("assets/icon.png"), appdir.join(format!("{APP_ID}.png")))?;
    symlink_file(Path::new(&format!("{APP_ID}.png")), &appdir.join(".DirIcon"))?;
    symlink_file(Path::new("usr/bin/flowie"), &appdir.join("AppRun"))?;

    let appimage = outdir.join(format!("{name}.AppImage"));
    let _ = fs::remove_file(&appimage);
    run_status(
        Command::new(&tool).env("APPIMAGE_EXTRACT_AND_RUN", "1").env("ARCH", &arch).arg("--no-appstream").arg(&appdir).arg(&appimage),
        "appimagetool",
    )?;
    outputs.push(appimage);
    Ok(outputs)
}

fn install_linux_prefix(root: &Path, bin: &Path, prefix: &Path) -> Result<()> {
    let bin_dest = prefix.join("bin/flowie");
    copy_with_mode(bin, &bin_dest, 0o755)?;
    copy_with_mode(
        &root.join(format!("assets/linux/{APP_ID}.desktop")),
        &prefix.join(format!("share/applications/{APP_ID}.desktop")),
        0o644,
    )?;
    copy_with_mode(&root.join(format!("assets/linux/{APP_ID}.xml")), &prefix.join(format!("share/mime/packages/{APP_ID}.xml")), 0o644)?;
    let icon_src = root.join("assets/icon.png");
    copy_with_mode(&icon_src, &prefix.join(format!("share/icons/hicolor/256x256/apps/{APP_ID}.png")), 0o644)?;

    let resize_tool = if command_exists("magick") {
        Some("magick")
    } else if command_exists("convert") {
        Some("convert")
    } else {
        None
    };
    if let Some(resize) = resize_tool {
        for size in [16, 24, 32, 48, 64, 128] {
            let dir = prefix.join(format!("share/icons/hicolor/{size}x{size}/apps"));
            fs::create_dir_all(&dir)?;
            run_status(
                Command::new(resize).arg(&icon_src).args(["-resize", &format!("{size}x{size}")]).arg(dir.join(format!("{APP_ID}.png"))),
                resize,
            )?;
        }
    } else {
        eprintln!("bundle-linux: no ImageMagick, so only the 256 px icon");
    }

    copy_with_mode(&root.join("LICENSE"), &prefix.join("share/doc/flowie/LICENSE"), 0o644)?;
    Ok(())
}

fn create_tar_gz(stage: &Path, folder_name: &str, dest: &Path) -> Result<()> {
    let gnu = Command::new("tar")
        .arg("-C")
        .arg(stage)
        .args(["--owner=0", "--group=0", "-czf"])
        .arg(dest)
        .arg(folder_name)
        .stderr(Stdio::null())
        .status();
    if matches!(gnu, Ok(s) if s.success()) {
        return Ok(());
    }
    run_status(Command::new("tar").arg("-C").arg(stage).arg("-czf").arg(dest).arg(folder_name), "tar -czf")
}

fn smoke_test_linux(outputs: &[PathBuf]) -> Result<()> {
    let tarball = outputs.iter().find(|p| p.to_string_lossy().ends_with(".tar.gz")).context("missing Linux tar.gz artifact")?;
    let appimage = outputs
        .iter()
        .find(|p| p.to_string_lossy().ends_with(".AppImage"))
        .context("missing Linux AppImage artifact (appimagetool required for --smoke-test)")?;

    let workdir = TempDirGuard::new("flowie-smoke-linux")?;
    let prefix = workdir.path.join("prefix");
    fs::create_dir_all(&prefix)?;
    run_status(Command::new("tar").arg("-xzf").arg(tarball).arg("-C").arg(&prefix).arg("--strip-components=1"), "extract tar.gz")?;
    smoke::run_quiet(&prefix.join("bin/flowie"))?;

    // Smoke-test the AppImage itself (without FUSE).
    let prev = std::env::var_os("APPIMAGE_EXTRACT_AND_RUN");
    // SAFETY: single-threaded CLI in xtask; restored right after.
    unsafe { std::env::set_var("APPIMAGE_EXTRACT_AND_RUN", "1") };
    let appimage_smoke = smoke::run_quiet(appimage);
    match prev {
        Some(v) => unsafe { std::env::set_var("APPIMAGE_EXTRACT_AND_RUN", v) },
        None => unsafe { std::env::remove_var("APPIMAGE_EXTRACT_AND_RUN") },
    }
    appimage_smoke?;

    let extract_dir = workdir.path.join("extract");
    fs::create_dir_all(&extract_dir)?;
    run_status(Command::new(appimage).arg("--appimage-extract").current_dir(&extract_dir).stdout(Stdio::null()), "appimage-extract")?;
    let extracted_bin = extract_dir.join("squashfs-root/usr/bin/flowie");
    let ldd_out = Command::new("ldd").arg(&extracted_bin).output()?;
    if !ldd_out.status.success() {
        bail!("ldd failed on extracted AppImage binary");
    }
    let ldd_text = String::from_utf8_lossy(&ldd_out.stdout);
    verify_appimage_bundled_libs(&ldd_text)
}

pub fn find_ldd_library_path<'a>(ldd_output: &'a str, lib_name: &str) -> Option<&'a str> {
    for line in ldd_output.lines() {
        let mut parts = line.split_whitespace();
        let Some(first) = parts.next() else {
            continue;
        };
        if first == lib_name && parts.next() == Some("=>") {
            let path = parts.next()?;
            if path != "not" {
                return Some(path);
            }
        }
    }
    None
}

pub fn verify_appimage_bundled_libs(ldd_output: &str) -> Result<()> {
    for lib in LINUX_BUNDLED_LIBS {
        let Some(path) = find_ldd_library_path(ldd_output, lib) else {
            bail!("{lib} missing from ldd output");
        };
        let normalized = path.replace('\\', "/");
        let expected_suffix_a = format!("/squashfs-root/usr/lib/{lib}");
        let expected_suffix_b = format!("/squashfs-root/usr/bin/../lib/{lib}");
        if !normalized.ends_with(&expected_suffix_a) && !normalized.ends_with(&expected_suffix_b) {
            bail!("{lib} isn't the bundled one (resolved: {path})");
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Generic process / filesystem / RAII helpers
// ---------------------------------------------------------------------------

fn env_non_empty(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|s| !s.is_empty())
}

fn emit_notice(msg: &str) {
    if std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true") {
        eprintln!("::notice::{msg}");
    } else {
        eprintln!("sign-macos: {msg}");
    }
}

fn resolve_executable(bin: &Path, label: &str) -> Result<PathBuf> {
    let abs = bin.canonicalize().with_context(|| format!("{label}: binary not found: {}", bin.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&abs)?.permissions().mode();
        if mode & 0o111 == 0 {
            bail!("{label}: {} is not an executable", abs.display());
        }
    }
    Ok(abs)
}

fn linux_uname_m() -> String {
    Command::new("uname")
        .arg("-m")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| match std::env::consts::ARCH {
            "x86_64" => "x86_64".to_owned(),
            "aarch64" => "aarch64".to_owned(),
            other => other.to_owned(),
        })
}

fn copy_with_mode(src: &Path, dst: &Path, mode: u32) -> Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(src, dst).with_context(|| format!("copying {} to {}", src.display(), dst.display()))?;
    set_mode(dst, mode)?;
    Ok(())
}

fn set_executable_mode(path: &Path) -> Result<()> {
    set_mode(path, 0o755)
}

#[cfg(unix)]
fn symlink_file(target: &Path, link: &Path) -> Result<()> {
    let _ = fs::remove_file(link);
    std::os::unix::fs::symlink(target, link).with_context(|| format!("symlinking {} -> {}", link.display(), target.display()))
}

#[cfg(not(unix))]
fn symlink_file(_target: &Path, _link: &Path) -> Result<()> {
    bail!("symlinks are only created on Unix packaging hosts");
}

fn run_status(cmd: &mut Command, label: &str) -> Result<()> {
    let mut child = cmd.stdout(Stdio::piped()).spawn().with_context(|| format!("spawning {label}"))?;
    if let Some(mut stdout) = child.stdout.take() {
        let _ = std::io::copy(&mut stdout, &mut std::io::stderr());
    }
    let status = child.wait().with_context(|| format!("waiting for {label}"))?;
    if !status.success() {
        bail!("{label} failed with {status}");
    }
    Ok(())
}

fn run_checked_quiet(prog: &str, args: &[&str], path_arg: Option<&Path>) -> Result<()> {
    let mut cmd = Command::new(prog);
    cmd.args(args);
    if let Some(p) = path_arg {
        cmd.arg(p);
    }
    let out = cmd.output().with_context(|| format!("running {prog}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("{prog} failed: {}", stderr.trim());
    }
    Ok(())
}

fn run_with_timeout(cmd: &mut Command, timeout: Duration, label: &str) -> Result<()> {
    let mut child = cmd.spawn().with_context(|| format!("spawning {label}"))?;
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                bail!("{label} exited with {status}");
            }
            return Ok(());
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("{label} timed out after {}s", timeout.as_secs());
        }
        thread::sleep(Duration::from_millis(25));
    }
}

struct DmgMountGuard<'a> {
    mount_point: &'a Path,
}

impl<'a> DmgMountGuard<'a> {
    fn attach(dmg: &Path, mount_point: &'a Path) -> Result<Self> {
        run_status(
            Command::new("hdiutil")
                .args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"])
                .arg(mount_point)
                .arg(dmg)
                .stdout(Stdio::null()),
            "hdiutil attach",
        )?;
        Ok(Self { mount_point })
    }
}

impl Drop for DmgMountGuard<'_> {
    fn drop(&mut self) {
        let _ =
            Command::new("hdiutil").arg("detach").arg(self.mount_point).arg("-force").stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
}

struct ChildGuard(Option<Child>);

impl ChildGuard {
    fn is_alive(&mut self) -> Result<bool> {
        let Some(child) = self.0.as_mut() else {
            return Ok(false);
        };
        Ok(child.try_wait()?.is_none())
    }

    fn kill_and_wait(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        self.kill_and_wait();
    }
}

struct EphemeralKeychainGuard<'a> {
    keychain: &'a Path,
    prev_keychains: Vec<String>,
}

impl<'a> EphemeralKeychainGuard<'a> {
    fn create(keychain: &'a Path, password: &str) -> Result<Self> {
        let list_out = Command::new("security").args(["list-keychains", "-d", "user"]).output().context("listing user keychains")?;
        let prev_keychains: Vec<String> = String::from_utf8_lossy(&list_out.stdout)
            .lines()
            .map(|l| l.trim().trim_matches('"').trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();

        let guard = Self { keychain, prev_keychains };
        run_status(Command::new("security").args(["create-keychain", "-p", password]).arg(keychain), "security create-keychain")?;
        run_status(
            Command::new("security").args(["set-keychain-settings", "-lut", "21600"]).arg(keychain),
            "security set-keychain-settings",
        )?;
        run_status(Command::new("security").args(["unlock-keychain", "-p", password]).arg(keychain), "security unlock-keychain")?;

        let mut list_cmd = Command::new("security");
        list_cmd.args(["list-keychains", "-d", "user", "-s"]).arg(keychain);
        for prev in &guard.prev_keychains {
            list_cmd.arg(prev);
        }
        run_status(&mut list_cmd, "security list-keychains")?;
        Ok(guard)
    }
}

impl Drop for EphemeralKeychainGuard<'_> {
    fn drop(&mut self) {
        if !self.prev_keychains.is_empty() {
            let _ = Command::new("security")
                .args(["list-keychains", "-d", "user", "-s"])
                .args(&self.prev_keychains)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = Command::new("security").arg("delete-keychain").arg(self.keychain).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_plist_with_and_without_extra_metadata() {
        let basic = render_info_plist("Flowie", APP_ID, "1.2.4", None);
        assert!(basic.contains("<key>CFBundleShortVersionString</key><string>1.2.4</string>"));
        assert!(basic.contains("<key>CFBundleVersion</key><string>1</string>"));
        assert!(basic.contains("UTExportedTypeDeclarations"));
        assert!(!basic.contains("LSApplicationCategoryType"));

        let release = render_info_plist("Flowie", APP_ID, "1.2.4", Some(MacExtraPlist { build_number: "912" }));
        assert!(release.contains("<key>CFBundleVersion</key><string>912</string>"));
        assert!(release.contains("public.app-category.productivity"));
        assert!(release.contains("<string>zh-Hans</string>"));
    }

    #[test]
    fn registers_node_urls_only_in_the_flowie_mac_app() {
        for extra in [None, Some(MacExtraPlist { build_number: "912" })] {
            let plist = render_info_plist("Flowie", APP_ID, "1.2.4", extra);
            assert_eq!(plist.matches("<key>CFBundleURLTypes</key>").count(), 1);
            assert!(plist.contains("<key>CFBundleURLSchemes</key><array><string>flowie</string></array>"));
            assert!(plist.contains("<key>CFBundleDocumentTypes</key>"));
            assert!(plist.contains("<key>public.filename-extension</key><array><string>flowie</string></array>"));
        }
        assert!(!render_info_plist("Helper", APP_ID, "1.2.4", None).contains("CFBundleURLTypes"));
    }

    #[test]
    fn strips_verbatim_prefix_for_inno_setup() {
        assert_eq!(plain_windows_path(Path::new(r"\\?\D:\a\flowie\dist")), r"D:\a\flowie\dist");
        assert_eq!(plain_windows_path(Path::new("D:/a/assets/windows/flowie.iss")), r"D:\a\assets\windows\flowie.iss");
    }

    #[test]
    fn installer_script_matches_the_app() {
        let root = crate::repo_root();
        let script = fs::read_to_string(root.join("assets/windows/flowie.iss")).unwrap();
        assert!(script.starts_with('\u{feff}'), "ISCC needs the BOM to read the Chinese texts");
        // Changing the ID would make Windows and winget treat updates as a second app.
        assert!(script.contains("AppId={{69D14BEE-EAFF-4FE4-B125-071922C2D90F}"));
        let platform = fs::read_to_string(root.join("crates/flowie-ui/src/platform/desktop/mod.rs")).unwrap();
        assert!(script.contains("AppMutex=FlowieRunning") && platform.contains("\"FlowieRunning\\0\""));
    }

    #[test]
    fn parses_and_validates_ldd_bundled_libraries() {
        let good = "\
\tlibxkbcommon.so.0 => /tmp/squashfs-root/usr/bin/../lib/libxkbcommon.so.0 (0x00007f00)
\tlibxkbcommon-x11.so.0 => /tmp/squashfs-root/usr/bin/../lib/libxkbcommon-x11.so.0 (0x00007f01)
\tlibxcb-xkb.so.1 => /tmp/squashfs-root/usr/bin/../lib/libxcb-xkb.so.1 (0x00007f02)
";
        verify_appimage_bundled_libs(good).unwrap();

        let bad = good.replace("/tmp/squashfs-root/usr/bin/../lib/libxcb-xkb.so.1", "/lib/x86_64-linux-gnu/libxcb-xkb.so.1");
        assert!(verify_appimage_bundled_libs(&bad).is_err());
    }
}
