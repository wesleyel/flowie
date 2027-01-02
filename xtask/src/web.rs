//! Prebuilt Wasm tool management, `flowie-wasm` test runner, and `web/dist` builder.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::checksum::sha256_file;
use crate::{command_exists, find_in_path, set_mode, TempDirGuard};

const BINARYEN_VERSION: &str = "version_134.a";
const CARGO_ABOUT_VERSION: &str = "0.9.3";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebTool {
    WasmBindgen,
    WasmOpt,
    CargoAbout,
}

impl WebTool {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "wasm-bindgen" => Ok(Self::WasmBindgen),
            "wasm-opt" => Ok(Self::WasmOpt),
            "cargo-about" => Ok(Self::CargoAbout),
            other => bail!("unknown web tool '{other}' (expected wasm-bindgen, wasm-opt, or cargo-about)"),
        }
    }
}

pub fn ensure_tools(root: &Path, requested: &[WebTool]) -> Result<()> {
    let tools = if requested.is_empty() { &[WebTool::WasmBindgen][..] } else { requested };
    for &tool in tools {
        match tool {
            WebTool::WasmBindgen => ensure_wasm_bindgen(root)?,
            WebTool::WasmOpt => ensure_wasm_opt(root)?,
            WebTool::CargoAbout => ensure_cargo_about(root)?,
        }
    }
    Ok(())
}

pub fn run_check(root: &Path) -> Result<()> {
    ensure_tools(root, &[WebTool::WasmBindgen])?;
    let version = wasm_bindgen_lock_version(root)?;
    let runner = resolve_wasm_bindgen_test_runner(root, &version)?;
    let llvm_ar = resolve_llvm_ar()?;

    let status = Command::new("cargo")
        .args(["test", "-p", "flowie-wasm", "--target", "wasm32-unknown-unknown", "--locked"])
        .env("AR_wasm32_unknown_unknown", llvm_ar)
        .env("CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER", runner)
        .current_dir(root)
        .status()
        .context("running cargo test -p flowie-wasm")?;
    if !status.success() {
        bail!("flowie-wasm test suite failed with {status}");
    }
    Ok(())
}

pub fn run_build(root: &Path) -> Result<()> {
    ensure_tools(root, &[WebTool::WasmBindgen])?;
    let version = wasm_bindgen_lock_version(root)?;
    let augmented_path = build_augmented_path(root, &version);
    let llvm_ar = resolve_llvm_ar()?;
    let fast_mode = std::env::var("FLOWIE_WEB_FAST").as_deref() == Ok("1");

    let mut rustc_cmd = Command::new("cargo");
    rustc_cmd
        .args([
            "rustc",
            "-p",
            "flowie-app",
            "--no-default-features",
            "--lib",
            "--crate-type",
            "cdylib",
            "--target",
            "wasm32-unknown-unknown",
            "--release",
            "--locked",
        ])
        .env("AR_wasm32_unknown_unknown", llvm_ar)
        .env("PATH", &augmented_path)
        .current_dir(root);
    if fast_mode {
        if std::env::var_os("CARGO_PROFILE_RELEASE_LTO").is_none() {
            rustc_cmd.env("CARGO_PROFILE_RELEASE_LTO", "off");
        }
        if std::env::var_os("CARGO_PROFILE_RELEASE_CODEGEN_UNITS").is_none() {
            rustc_cmd.env("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "16");
        }
    }
    run_checked(&mut rustc_cmd, "cargo rustc wasm32")?;

    let wasm_bindgen = find_tool_in_path_env("wasm-bindgen", &augmented_path).context("wasm-bindgen not found after ensure_tools")?;
    let target = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|| root.join("target"));
    run_checked(
        Command::new(wasm_bindgen)
            .args(["--target", "web", "--out-dir", "web/pkg"])
            .arg(target.join("wasm32-unknown-unknown/release/flowie_app.wasm"))
            .current_dir(root),
        "wasm-bindgen",
    )?;

    if fast_mode {
        println!("FLOWIE_WEB_FAST=1: skipping wasm-opt");
    } else if let Some(wasm_opt) = find_tool_in_path_env("wasm-opt", &augmented_path) {
        let wasm_out = root.join("web/pkg/flowie_app_bg.wasm");
        let wasm_opt_out = root.join("web/pkg/flowie_app_bg.wasm.opt");
        run_checked(
            Command::new(wasm_opt)
                .args([
                    "-Os",
                    "--enable-bulk-memory",
                    "--enable-nontrapping-float-to-int",
                    "--enable-sign-ext",
                    "--enable-mutable-globals",
                    "--enable-reference-types",
                    "--enable-simd",
                    "--strip-debug",
                    "--strip-producers",
                    "-o",
                ])
                .arg(&wasm_opt_out)
                .arg(&wasm_out)
                .current_dir(root),
            "wasm-opt",
        )?;
        fs::rename(&wasm_opt_out, &wasm_out)?;
    } else if env_non_empty("CI").is_some() || env_non_empty("FLOWIE_REQUIRE_WASM_OPT").is_some() {
        bail!("error: wasm-opt not found (install binaryen)");
    } else {
        eprintln!("warning: wasm-opt not found; skipping wasm size optimization");
    }

    generate_web_notices(root, &augmented_path)?;

    let web_dir = root.join("web");
    run_checked(Command::new("npm").args(["ci", "--no-audit", "--no-fund"]).env("PATH", &augmented_path).current_dir(&web_dir), "npm ci")?;
    run_checked(
        Command::new("node").args(["scripts/notices.mjs", "public/notices.txt"]).env("PATH", &augmented_path).current_dir(&web_dir),
        "node scripts/notices.mjs",
    )?;
    run_checked(Command::new("npm").args(["run", "check"]).env("PATH", &augmented_path).current_dir(&web_dir), "npm run check")?;
    run_checked(Command::new("npm").args(["run", "build"]).env("PATH", &augmented_path).current_dir(&web_dir), "npm run build")?;
    println!("built web/pkg and web/dist");
    Ok(())
}

fn generate_web_notices(root: &Path, augmented_path: &OsString) -> Result<()> {
    let public_dir = root.join("web/public");
    fs::create_dir_all(&public_dir)?;
    let notices_path = public_dir.join("notices.txt");
    let _ = fs::remove_file(&notices_path);

    if let Some(cargo_about) = find_tool_in_path_env("cargo-about", augmented_path) {
        let status = Command::new(cargo_about)
            .args([
                "generate",
                "--no-default-features",
                "-c",
                "scripts/devops/web/about.toml",
                "-m",
                "crates/flowie-app/Cargo.toml",
                "scripts/devops/web/about.hbs",
                "-o",
            ])
            .arg(&notices_path)
            .env("PATH", augmented_path)
            .current_dir(root)
            .stderr(std::process::Stdio::null())
            .status();
        if !matches!(status, Ok(s) if s.success()) {
            let _ = fs::remove_file(&notices_path);
        }
    }

    // The font is embedded in the app regardless of optional cargo-about availability.
    if !notices_path.is_file() {
        fs::write(&notices_path, "Third-party software notices\n\n")?;
    }
    {
        let mut file = OpenOptions::new().append(true).open(&notices_path)?;
        let extra = [
            ("Lucide icons", "crates/flowie-ui/assets/icons/LICENSE"),
            ("gpui-macos (control metrics and colors)", "crates/flowie-ui/src/ui/LICENSE-gpui-macos"),
            ("Built-in theme palettes", "crates/flowie-ui/themes/LICENSE-themes"),
            ("STIX Two Math (SIL Open Font License 1.1)", "crates/mathglyph/fonts/OFL-STIX.txt"),
        ];
        for (title, rel_path) in extra {
            let body = fs::read_to_string(root.join(rel_path)).with_context(|| format!("reading {rel_path}"))?;
            writeln!(
                file,
                "\n================================================================================\n\
                 {title}\n\
                 --------------------------------------------------------------------------------"
            )?;
            file.write_all(body.as_bytes())?;
        }
        writeln!(file)?;
    }
    Ok(())
}

fn ensure_wasm_bindgen(root: &Path) -> Result<()> {
    let version = wasm_bindgen_lock_version(root)?;
    if command_exists("wasm-bindgen") && command_exists("wasm-bindgen-test-runner") {
        let out = Command::new("wasm-bindgen").arg("--version").output();
        if matches!(out, Ok(ref o) if o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == format!("wasm-bindgen {version}"))
        {
            return Ok(());
        }
    }

    let tool_root = root.join("target/wasm-tools").join(&version);
    let bin_dir = tool_root.join("bin");
    if bin_dir.join("wasm-bindgen").is_file() && bin_dir.join("wasm-bindgen-test-runner").is_file() {
        export_bin_dir(&bin_dir)?;
        return Ok(());
    }

    let os = host_os();
    let arch = host_arch();
    let target = match (os.as_str(), arch.as_str()) {
        ("Linux", "x86_64") => Some("x86_64-unknown-linux-musl"),
        ("Linux", "aarch64" | "arm64") => Some("aarch64-unknown-linux-gnu"),
        ("Darwin", "arm64" | "aarch64") => Some("aarch64-apple-darwin"),
        ("Darwin", "x86_64") => Some("x86_64-apple-darwin"),
        _ => None,
    };

    if let Some(target) = target {
        let base = format!("wasm-bindgen-{version}-{target}");
        let url = format!("https://github.com/wasm-bindgen/wasm-bindgen/releases/download/{version}/{base}.tar.gz");
        let tmp = TempDirGuard::new("flowie-wasm-tools")?;
        let tarball = tmp.path.join(format!("{base}.tar.gz"));
        let sum_file = tmp.path.join(format!("{base}.tar.gz.sha256sum"));

        if curl_download(&url, &tarball).is_ok() && curl_download(&format!("{url}.sha256sum"), &sum_file).is_ok() {
            let expected =
                fs::read_to_string(&sum_file).ok().and_then(|s| s.split_whitespace().next().map(ToOwned::to_owned)).unwrap_or_default();
            if !expected.is_empty() && verify_sha256(&expected, &tarball).is_ok() {
                run_checked(Command::new("tar").arg("-xzf").arg(&tarball).arg("-C").arg(&tmp.path), "extract wasm-bindgen")?;
                fs::create_dir_all(&bin_dir)?;
                for tool in ["wasm-bindgen", "wasm-bindgen-test-runner", "wasm2es6js"] {
                    let src = tmp.path.join(&base).join(tool);
                    if src.is_file() {
                        let dst = bin_dir.join(tool);
                        fs::rename(&src, &dst).or_else(|_| fs::copy(&src, &dst).map(|_| ()))?;
                        set_mode(&dst, 0o755)?;
                    }
                }
                export_bin_dir(&bin_dir)?;
                return Ok(());
            }
        }
        eprintln!("ensure-web-tools: prebuilt wasm-bindgen {version} unavailable, falling back to cargo install");
    }

    run_checked(
        Command::new("cargo")
            .args(["install", "wasm-bindgen-cli", "--version", &version, "--locked", "--root"])
            .arg(&tool_root)
            .current_dir(root),
        "cargo install wasm-bindgen-cli",
    )?;
    export_bin_dir(&bin_dir)
}

fn ensure_wasm_opt(root: &Path) -> Result<()> {
    if command_exists("wasm-opt") {
        return Ok(());
    }
    let tool_root = root.join("target/wasm-tools").join(format!("binaryen-{BINARYEN_VERSION}"));
    let bin_dir = tool_root.join("bin");
    if bin_dir.join("wasm-opt").is_file() {
        export_bin_dir(&bin_dir)?;
        return Ok(());
    }

    let os = host_os();
    let arch = host_arch();
    let (slug, sha) = match (os.as_str(), arch.as_str()) {
        ("Linux", "x86_64") => ("x86_64-linux", "1d36402f83ccef82f7d53ed5cc4a1f55b73b4e9e141e469397cdcdc33d46f6dd"),
        ("Linux", "aarch64" | "arm64") => ("aarch64-linux", "9dee1c7735f4aaff2a18bd62b6087147f49dff66e709de436ffa7560a208c4df"),
        ("Darwin", "arm64" | "aarch64") => ("arm64-macos", "59b85a599916ea2956cf2cd83d7daf26911b3aa695c2102bb1daf39b818d732c"),
        ("Darwin", "x86_64") => ("x86_64-macos", "d79456af91d338282f04bce729445c84da569442b91fb1f0eab2c94175ed99ac"),
        _ => bail!("ensure-web-tools: unsupported platform {os}/{arch} for prebuilt wasm-opt"),
    };

    let archive = format!("binaryen-{BINARYEN_VERSION}-{slug}.tar.gz");
    let url = format!("https://github.com/WebAssembly/binaryen/releases/download/{BINARYEN_VERSION}/{archive}");
    let tmp = TempDirGuard::new("flowie-wasm-opt")?;
    let archive_path = tmp.path.join(&archive);
    curl_download(&url, &archive_path)?;
    verify_sha256(sha, &archive_path)?;
    fs::create_dir_all(&tool_root)?;
    run_checked(
        Command::new("tar").arg("-xzf").arg(&archive_path).args(["--strip-components=1", "-C"]).arg(&tool_root),
        "extract binaryen",
    )?;
    set_mode(&bin_dir.join("wasm-opt"), 0o755)?;
    export_bin_dir(&bin_dir)
}

fn ensure_cargo_about(root: &Path) -> Result<()> {
    if command_exists("cargo-about") {
        return Ok(());
    }
    let tool_root = root.join("target/wasm-tools").join(format!("cargo-about-{CARGO_ABOUT_VERSION}"));
    let bin_dir = tool_root.join("bin");
    if bin_dir.join("cargo-about").is_file() {
        export_bin_dir(&bin_dir)?;
        return Ok(());
    }

    let os = host_os();
    let arch = host_arch();
    let (target, sha) = match (os.as_str(), arch.as_str()) {
        ("Linux", "x86_64") => ("x86_64-unknown-linux-musl", "3ad1e94ea1e63d69d1961f4fb15ccbbe9575d906111f96d2cb4dce6df48f71b4"),
        ("Linux", "aarch64" | "arm64") => {
            ("aarch64-unknown-linux-musl", "eb4d9ff6ebd2518152a8308729431a04b3836e71d2bd5ead7aea69f91a71162e")
        }
        ("Darwin", "arm64" | "aarch64") => ("aarch64-apple-darwin", "45520df8680978a6e7c4023ace0e3f311c73efc208cd68e5a7f4ed4822fa0349"),
        _ => {
            eprintln!("ensure-web-tools: no prebuilt cargo-about for {os}/{arch}; skipping optional notices");
            return Ok(());
        }
    };

    let base = format!("cargo-about-{CARGO_ABOUT_VERSION}-{target}");
    let url = format!("https://github.com/EmbarkStudios/cargo-about/releases/download/{CARGO_ABOUT_VERSION}/{base}.tar.gz");
    let tmp = TempDirGuard::new("flowie-cargo-about")?;
    let archive_path = tmp.path.join(format!("{base}.tar.gz"));
    curl_download(&url, &archive_path)?;
    verify_sha256(sha, &archive_path)?;
    run_checked(Command::new("tar").arg("-xzf").arg(&archive_path).arg("-C").arg(&tmp.path), "extract cargo-about")?;
    fs::create_dir_all(&bin_dir)?;
    let src = tmp.path.join(&base).join("cargo-about");
    let dst = bin_dir.join("cargo-about");
    fs::rename(&src, &dst).or_else(|_| fs::copy(&src, &dst).map(|_| ()))?;
    set_mode(&dst, 0o755)?;
    export_bin_dir(&bin_dir)
}

/// Extracts `wasm-bindgen`'s pinned version from `<root>/Cargo.lock`.
pub fn wasm_bindgen_lock_version(root: &Path) -> Result<String> {
    let lock_path = root.join("Cargo.lock");
    let content = fs::read_to_string(&lock_path).with_context(|| format!("reading {}", lock_path.display()))?;
    parse_lock_package_version(&content, "wasm-bindgen").context("wasm-bindgen not found in Cargo.lock")
}

pub fn parse_lock_package_version(lock: &str, package_name: &str) -> Option<String> {
    let target_line = format!("name = \"{package_name}\"");
    let mut lines = lock.lines();
    while let Some(line) = lines.next() {
        if line.trim() == target_line {
            let next = lines.next()?;
            let ver = next.trim().strip_prefix("version = \"")?.strip_suffix('"')?;
            return Some(ver.to_owned());
        }
    }
    None
}

fn resolve_wasm_bindgen_test_runner(root: &Path, version: &str) -> Result<PathBuf> {
    if let Some(runner) = find_in_path("wasm-bindgen-test-runner") {
        let out = Command::new("wasm-bindgen").arg("--version").output();
        if matches!(out, Ok(ref o) if o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == format!("wasm-bindgen {version}"))
        {
            return Ok(runner);
        }
    }
    let fallback = root.join("target/wasm-tools").join(version).join("bin/wasm-bindgen-test-runner");
    if fallback.is_file() {
        return Ok(fallback);
    }
    bail!("wasm-bindgen-test-runner {version} not found");
}

fn resolve_llvm_ar() -> Result<PathBuf> {
    let vv = Command::new("rustc").arg("-vV").output().context("running rustc -vV")?;
    let host = String::from_utf8_lossy(&vv.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("host: ").map(str::trim))
        .context("determining rustc host triple")?
        .to_owned();
    let sysroot_out = Command::new("rustc").args(["--print", "sysroot"]).output().context("running rustc --print sysroot")?;
    let sysroot = String::from_utf8_lossy(&sysroot_out.stdout).trim().to_owned();
    let ar = PathBuf::from(sysroot).join("lib/rustlib").join(host).join("bin/llvm-ar");
    if !ar.is_file() {
        bail!("llvm-ar missing: rustup component add llvm-tools");
    }
    Ok(ar)
}

fn build_augmented_path(root: &Path, wasm_bindgen_version: &str) -> OsString {
    let mut dirs = Vec::new();
    let tools_root = root.join("target/wasm-tools");
    for candidate in [
        tools_root.join(wasm_bindgen_version).join("bin"),
        tools_root.join(format!("binaryen-{BINARYEN_VERSION}/bin")),
        tools_root.join(format!("cargo-about-{CARGO_ABOUT_VERSION}/bin")),
    ] {
        if candidate.is_dir() {
            dirs.push(candidate);
        }
    }
    if let Some(existing) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&existing));
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

fn find_tool_in_path_env(name: &str, path_env: &OsString) -> Option<PathBuf> {
    std::env::split_paths(path_env).find_map(|dir| {
        let p = dir.join(name);
        p.is_file().then_some(p)
    })
}

fn export_bin_dir(dir: &Path) -> Result<()> {
    if let Some(gh_path) = env_non_empty("GITHUB_PATH") {
        let mut f = OpenOptions::new().create(true).append(true).open(gh_path)?;
        writeln!(f, "{}", dir.display())?;
    }
    Ok(())
}

fn verify_sha256(expected_hex: &str, file: &Path) -> Result<()> {
    let actual = sha256_file(file)?;
    if actual != expected_hex.to_ascii_lowercase() {
        bail!("SHA-256 mismatch for {}: expected {expected_hex}, got {actual}", file.display());
    }
    Ok(())
}

fn curl_download(url: &str, dest: &Path) -> Result<()> {
    run_checked(Command::new("curl").args(["--proto", "=https", "--tlsv1.2", "-fsSL", "--retry", "5", "-o"]).arg(dest).arg(url), "curl")
}

fn run_checked(cmd: &mut Command, label: &str) -> Result<()> {
    let status = cmd.status().with_context(|| format!("running {label}"))?;
    if !status.success() {
        bail!("{label} failed with {status}");
    }
    Ok(())
}

fn host_os() -> String {
    Command::new("uname")
        .arg("-s")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default()
}

fn host_arch() -> String {
    Command::new("uname")
        .arg("-m")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default()
}

fn env_non_empty(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wasm_bindgen_version_from_cargo_lock() {
        let lock = "\
[[package]]
name = \"anyhow\"
version = \"1.0.105\"

[[package]]
name = \"wasm-bindgen\"
version = \"0.2.114\"
source = \"registry+https://github.com/rust-lang/crates.io-index\"
";
        assert_eq!(parse_lock_package_version(lock, "wasm-bindgen").as_deref(), Some("0.2.114"));
        assert_eq!(parse_lock_package_version(lock, "missing"), None);
    }
}
