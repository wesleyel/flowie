//! Shared `xtask` library: repository helpers, SemVer, temporary directory/process guards,
//! and subcommand modules invoked by the thin `xtask` CLI binary (`main.rs`).

pub mod checksum;
pub mod crates_release;
pub mod formats;
pub mod notes;
pub mod package;
pub mod private_apis;
pub mod smoke;
pub mod tap_update;
pub mod web;

use std::cmp::Ordering;
use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{bail, Context, Result};

/// Returns the Flowie workspace root directory containing `Cargo.toml`, resolved at runtime
/// from the caller's current working directory.
pub fn repo_root() -> PathBuf {
    try_repo_root().unwrap_or_else(|err| panic!("{err:#}"))
}

/// Locates the Flowie workspace root directory from the caller's current working directory.
pub fn try_repo_root() -> Result<PathBuf> {
    let cwd = std::env::current_dir().context("determining current working directory")?;
    repo_root_from(&cwd)
}

/// Locates the Flowie workspace root starting from `start` by walking ancestor directories.
pub fn repo_root_from(start: &Path) -> Result<PathBuf> {
    let abs = if start.is_absolute() {
        start.to_path_buf()
    } else {
        std::env::current_dir().context("determining current working directory")?.join(start)
    };

    let has_parent_dir = abs.components().any(|c| matches!(c, Component::ParentDir));
    if has_parent_dir {
        if let Ok(canonical) = fs::canonicalize(&abs) {
            if let Some(root) = find_workspace_root_in_ancestors(&canonical) {
                return Ok(root);
            }
        }
    } else {
        let normalized = normalize_lexical(&abs);
        if let Some(root) = find_workspace_root_in_ancestors(&normalized) {
            return Ok(root);
        }
        if let Ok(canonical) = fs::canonicalize(&normalized) {
            if canonical != normalized {
                if let Some(root) = find_workspace_root_in_ancestors(&canonical) {
                    return Ok(root);
                }
            }
        }
    }

    bail!("could not locate Flowie workspace root from '{}' (run xtask from inside a Flowie checkout)", start.display())
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn find_workspace_root_in_ancestors(start: &Path) -> Option<PathBuf> {
    start.ancestors().find(|dir| is_flowie_workspace_root(dir)).map(Path::to_path_buf)
}

fn is_flowie_workspace_root(dir: &Path) -> bool {
    let root_manifest = dir.join("Cargo.toml");
    let xtask_manifest = dir.join("xtask/Cargo.toml");
    let core_manifest = dir.join("crates/flowie-core/Cargo.toml");
    if !root_manifest.is_file() || !xtask_manifest.is_file() || !core_manifest.is_file() {
        return false;
    }

    let Ok(root_raw) = fs::read_to_string(&root_manifest) else {
        return false;
    };
    let Ok(root_doc) = toml_span::parse(&root_raw) else {
        return false;
    };
    let Some(members) = root_doc.pointer("/workspace/members").and_then(toml_span::Value::as_array) else {
        return false;
    };
    let has_member = |needle: &str| members.iter().any(|v| v.as_str() == Some(needle));
    has_member("xtask")
        && has_member("crates/flowie-core")
        && manifest_package_name(&xtask_manifest).as_deref() == Some("xtask")
        && manifest_package_name(&core_manifest).as_deref() == Some("flowie-core")
}

fn manifest_package_name(manifest_path: &Path) -> Option<String> {
    let raw = fs::read_to_string(manifest_path).ok()?;
    let doc = toml_span::parse(&raw).ok()?;
    doc.pointer("/package/name").and_then(toml_span::Value::as_str).map(str::to_owned)
}

/// Reads `[workspace.package].version` from `<root>/Cargo.toml`.
pub fn workspace_version(root: &Path) -> Result<String> {
    let manifest_path = root.join("Cargo.toml");
    let raw = fs::read_to_string(&manifest_path).with_context(|| format!("reading {}", manifest_path.display()))?;
    parse_workspace_package_version(&raw).with_context(|| format!("in {}", manifest_path.display()))
}

/// Extracts `version = "..."` from the `[workspace.package]` section of a `Cargo.toml` manifest.
pub fn parse_workspace_package_version(manifest: &str) -> Result<String> {
    let mut in_workspace_package = false;
    for raw_line in manifest.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && !line.starts_with("[[") {
            let section = strip_toml_comment(line).trim();
            in_workspace_package = section == "[workspace.package]";
            continue;
        }
        if !in_workspace_package {
            continue;
        }
        let code = strip_toml_comment(line).trim();
        if let Some((key, value)) = code.split_once('=') {
            if key.trim() == "version" {
                let val = value.trim();
                if let Some(inner) = val.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                    return Ok(inner.to_owned());
                }
                if let Some(inner) = val.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
                    return Ok(inner.to_owned());
                }
                bail!("expected quoted string for [workspace.package].version, got {val}");
            }
        }
    }
    bail!("missing [workspace.package].version in Cargo.toml")
}

pub(crate) fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        match ch {
            '"' => in_double = true,
            '\'' => in_single = true,
            '#' => return &line[..idx],
            _ => {}
        }
    }
    line
}

/// Runs `git` inside `root` and returns captured stdout/stderr without failing on non-zero exit.
pub fn git_output(root: &Path, args: &[&str]) -> Result<Output> {
    Command::new("git").args(args).current_dir(root).output().with_context(|| format!("running git {}", args.join(" ")))
}

/// Runs `git` inside `root`, bailing with stderr if it exits non-zero.
pub fn git_checked(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let out = git_output(root, args)?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("git {} failed ({}): {}", args.join(" "), out.status, stderr.trim());
    }
    Ok(out.stdout)
}

/// Returns `true` if `name` is an executable file on `PATH`.
pub fn command_exists(name: &str) -> bool {
    find_in_path(name).is_some()
}

/// Finds the full path of `name` on `PATH` (or `None`).
pub fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    std::env::split_paths(&path_var).find_map(|dir| {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            for ext in ["exe", "cmd"] {
                let win = dir.join(format!("{name}.{ext}"));
                if win.is_file() {
                    return Some(win);
                }
            }
        }
        None
    })
}

#[cfg(unix)]
pub fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[cfg(not(unix))]
pub fn set_mode(_path: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

/// Temporary directory automatically removed when dropped.
pub struct TempDirGuard {
    pub path: PathBuf,
}

impl TempDirGuard {
    pub fn new(prefix: &str) -> Result<Self> {
        let base = std::env::var_os("RUNNER_TEMP").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let path = base.join(format!("{prefix}-{}-{nonce}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).with_context(|| format!("creating {}", path.display()))?;
        Ok(Self { path })
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Flowie release SemVer (`X.Y.Z` or `X.Y.Z-rc.N`, with optional leading `v`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub rc: Option<u64>,
}

impl SemVer {
    /// Parses `X.Y.Z` or `X.Y.Z-rc.N`, accepting an optional leading `v`.
    pub fn parse(input: &str) -> Result<Self> {
        let trimmed = input.trim();
        let rest = trimmed.strip_prefix('v').unwrap_or(trimmed);
        let (core, rc) = match rest.split_once("-rc.") {
            Some((core, rc_str)) => {
                if rc_str.is_empty() || !rc_str.bytes().all(|b| b.is_ascii_digit()) {
                    bail!("invalid release version '{trimmed}' (expected X.Y.Z or X.Y.Z-rc.N)");
                }
                let rc_num: u64 = rc_str.parse().with_context(|| format!("invalid rc number in '{trimmed}'"))?;
                (core, Some(rc_num))
            }
            None => (rest, None),
        };

        let mut parts = core.split('.');
        let major_s = parts.next();
        let minor_s = parts.next();
        let patch_s = parts.next();
        if parts.next().is_some() {
            bail!("invalid release version '{trimmed}' (expected X.Y.Z or X.Y.Z-rc.N)");
        }
        let parse_part = |s: Option<&str>| -> Result<u64> {
            let s = s
                .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                .with_context(|| format!("invalid release version '{trimmed}' (expected X.Y.Z or X.Y.Z-rc.N)"))?;
            s.parse().with_context(|| format!("invalid numeric component in '{trimmed}'"))
        };

        Ok(Self { major: parse_part(major_s)?, minor: parse_part(minor_s)?, patch: parse_part(patch_s)?, rc })
    }

    pub fn base(self) -> (u64, u64, u64) {
        (self.major, self.minor, self.patch)
    }

    pub fn base_string(self) -> String {
        format!("{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        self.base().cmp(&other.base()).then_with(|| match (self.rc, other.rc) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => a.cmp(&b),
        })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(rc) = self.rc {
            write!(f, "-rc.{rc}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_orders_semver_and_rc() {
        let rc1 = SemVer::parse("v1.2.3-rc.1").unwrap();
        let rc2 = SemVer::parse("1.2.3-rc.2").unwrap();
        let rc10 = SemVer::parse("1.2.3-rc.10").unwrap();
        let final_v = SemVer::parse("1.2.3").unwrap();

        assert!(rc1 < rc2);
        assert!(rc2 < rc10);
        assert!(rc10 < final_v);
        assert_eq!(rc1.base(), (1, 2, 3));
        assert_eq!(final_v.to_string(), "1.2.3");
        assert_eq!(rc2.to_string(), "1.2.3-rc.2");
    }

    #[test]
    fn rejects_malformed_versions() {
        for bad in ["", "1.2", "1.2.3.4", "1.2.3-beta.1", "1.2.3-rc.", "v1.a.0"] {
            assert!(SemVer::parse(bad).is_err(), "expected error for {bad:?}");
        }
    }

    #[test]
    fn parses_workspace_package_version_ignoring_other_sections_and_comments() {
        let toml = r#"
[workspace]
members = ["crates/flowie-core", "xtask"]

[workspace.package] # inline comment
# version = "9.9.9"
version = "1.2.3" # release
edition = "2021"

[workspace.dependencies]
midrank = { version = "0.1.0", path = "crates/midrank" }
"#;
        assert_eq!(parse_workspace_package_version(toml).unwrap(), "1.2.3");
        assert!(parse_workspace_package_version("[workspace]\nmembers=[]\n").is_err());
    }

    fn write_synthetic_workspace(root: &Path, version: &str) -> Result<()> {
        fs::create_dir_all(root.join("xtask"))?;
        fs::create_dir_all(root.join("crates/flowie-core"))?;
        fs::create_dir_all(root.join("crates/flowie-app/src"))?;
        fs::create_dir_all(root.join("wiki/.git"))?;
        fs::write(
            root.join("Cargo.toml"),
            format!(
                "[workspace]\nmembers = [\"crates/flowie-core\", \"crates/flowie-app\", \"xtask\"]\n\n[workspace.package]\nversion = \"{version}\"\n"
            ),
        )?;
        fs::write(root.join("xtask/Cargo.toml"), "[package]\nname = \"xtask\"\nversion = \"0.1.0\"\n")?;
        fs::write(root.join("crates/flowie-core/Cargo.toml"), "[package]\nname = \"flowie-core\"\nversion = \"0.1.0\"\n")?;
        fs::write(root.join("crates/flowie-app/Cargo.toml"), "[package]\nname = \"flowie-app\"\nversion = \"0.1.0\"\n")?;
        Ok(())
    }

    #[test]
    fn repo_root_from_resolves_caller_workspace_and_subdirectories() {
        let tmp = TempDirGuard::new("flowie-repo-root-unit").unwrap();
        let ws_a = tmp.path.join("ws-a");
        let ws_b = tmp.path.join("ws-b");
        let nested_wt = ws_a.join("nested/wt");
        let unrelated = tmp.path.join("unrelated");
        let other_rust_ws = tmp.path.join("other-rust-ws");

        write_synthetic_workspace(&ws_a, "1.0.0").unwrap();
        write_synthetic_workspace(&ws_b, "2.0.0").unwrap();
        write_synthetic_workspace(&nested_wt, "3.0.0").unwrap();

        fs::create_dir_all(&unrelated).unwrap();
        fs::create_dir_all(other_rust_ws.join("xtask")).unwrap();
        fs::write(other_rust_ws.join("Cargo.toml"), "[workspace]\nmembers = [\"xtask\"]\n").unwrap();
        fs::write(other_rust_ws.join("xtask/Cargo.toml"), "[package]\nname = \"xtask\"\nversion = \"0.1.0\"\n").unwrap();

        assert_eq!(repo_root_from(&ws_a).unwrap(), ws_a);
        assert_eq!(repo_root_from(&ws_a.join("crates/flowie-app/src")).unwrap(), ws_a);
        assert_eq!(repo_root_from(&ws_a.join("xtask")).unwrap(), ws_a);
        assert_eq!(repo_root_from(&ws_a.join("wiki/.git")).unwrap(), ws_a);
        assert_eq!(repo_root_from(&ws_b).unwrap(), ws_b);
        assert_eq!(repo_root_from(&ws_b.join("crates/flowie-app/src")).unwrap(), ws_b);
        assert_eq!(repo_root_from(&nested_wt.join("xtask")).unwrap(), nested_wt);

        assert_eq!(repo_root_from(&ws_a.join("crates/..")).unwrap(), fs::canonicalize(&ws_a).unwrap());
        assert!(repo_root_from(&ws_a.join("../unrelated")).is_err());
        assert!(repo_root_from(&unrelated).is_err());
        assert!(repo_root_from(&other_rust_ws).is_err());
        assert!(repo_root_from(&other_rust_ws.join("xtask")).is_err());

        #[cfg(unix)]
        {
            let link_in = unrelated.join("link-to-b-sub");
            std::os::unix::fs::symlink(ws_b.join("crates/flowie-app"), &link_in).unwrap();
            assert_eq!(repo_root_from(&link_in).unwrap(), fs::canonicalize(&ws_b).unwrap());

            let link_out = ws_a.join("link-to-unrelated");
            std::os::unix::fs::symlink(&unrelated, &link_out).unwrap();
            assert!(repo_root_from(&link_out.join("..")).is_err());
        }
    }
}
