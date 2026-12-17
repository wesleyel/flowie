//! Verification, version bumping, tagging, and publishing for standalone crates.io crates.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};

use toml_span::Value;

use crate::notes::extract_section;
use crate::{git_checked, git_output, strip_toml_comment, SemVer};

pub const ALL_CRATES: &[&str] = &["midrank", "mathglyph", "outlinemd", "scrollmap", "treeloom"];

const REQUIRED_FILES: &[&str] = &["README.md", "CHANGELOG.md", "LICENSE-MIT", "LICENSE-APACHE"];
const REQUIRED_PACKAGE_FILES: &[&str] = &["Cargo.toml", "README.md", "LICENSE-MIT", "LICENSE-APACHE"];

/// Printed when `cargo xtask crate` runs without a subcommand.
pub const HELP: &str = "\
Usage: cargo xtask crate <subcommand> [args...]

Subcommands:
  status                        Show version, latest <crate>-v* tag, and changed files per crate
  check [--quick] [<crate>...]  Verify metadata, packaging, tests, doctests, wasm, and docs
  bump <crate> <version>        Bump crate Cargo.toml, root Cargo.toml, CHANGELOG.md, and Cargo.lock
  notes <crate> [<version>]     Print release notes for <version> (default: crate Cargo.toml version)
  version <crate>               Print <crate> version from crates/<crate>/Cargo.toml
  tag <crate>                   Verify clean tree & checks, then create <crate>-v<version> tag
  publish <crate> [--dry-run]   Run cargo publish --locked -p <crate> [--dry-run]
";

#[derive(Debug, PartialEq, Eq)]
pub enum CrateCommand {
    /// Print [`HELP`].
    Help,
    Status,
    Check {
        quick: bool,
        crates: Vec<String>,
    },
    Bump {
        crate_name: String,
        version: String,
    },
    Notes {
        crate_name: String,
        version: Option<String>,
    },
    Version {
        crate_name: String,
    },
    Tag {
        crate_name: String,
    },
    Publish {
        crate_name: String,
        dry_run: bool,
    },
}

pub fn run(root: &Path, cmd: CrateCommand) -> Result<()> {
    match cmd {
        CrateCommand::Help => {
            print!("{HELP}");
            Ok(())
        }
        CrateCommand::Status => cmd_status(root),
        CrateCommand::Check { quick, crates } => cmd_check(root, quick, &crates),
        CrateCommand::Bump { crate_name, version } => cmd_bump(root, &crate_name, &version),
        CrateCommand::Notes { crate_name, version } => cmd_notes(root, &crate_name, version.as_deref()),
        CrateCommand::Version { crate_name } => {
            require_crate(&crate_name)?;
            println!("{}", read_crate_version(root, &crate_name)?);
            Ok(())
        }
        CrateCommand::Tag { crate_name } => cmd_tag(root, &crate_name),
        CrateCommand::Publish { crate_name, dry_run } => cmd_publish(root, &crate_name, dry_run),
    }
}

pub fn require_crate(name: &str) -> Result<()> {
    if ALL_CRATES.contains(&name) {
        return Ok(());
    }
    bail!("expected crate in ({}), got '{name}'", ALL_CRATES.join(" "));
}

fn read_crate_version(root: &Path, crate_name: &str) -> Result<String> {
    let manifest_path = root.join("crates").join(crate_name).join("Cargo.toml");
    package_version(&manifest_path)
}

/// `package.version` from a manifest.
fn package_version(manifest_path: &Path) -> Result<String> {
    let raw = fs::read_to_string(manifest_path).with_context(|| format!("reading {}", manifest_path.display()))?;
    let doc = parse_manifest(&raw, manifest_path)?;
    doc.pointer("/package/version")
        .and_then(Value::as_str)
        .filter(|version| !version.is_empty())
        .map(str::to_owned)
        .with_context(|| format!("missing package.version in {}", manifest_path.display()))
}

/// Parse a manifest, naming the file in the error.
fn parse_manifest<'a>(raw: &'a str, path: &Path) -> Result<Value<'a>> {
    toml_span::parse(raw).map_err(|err| anyhow::anyhow!("parsing {}: {err}", path.display()))
}

fn cmd_status(root: &Path) -> Result<()> {
    println!("{:<12} {:<12} {:<22} CHANGED FILES", "CRATE", "VERSION", "LATEST TAG");
    for &crate_name in ALL_CRATES {
        let version = read_crate_version(root, crate_name)?;
        let tag_pattern = format!("{crate_name}-v*");
        let tags_raw = git_checked(root, &["-c", "versionsort.suffix=-rc", "tag", "-l", &tag_pattern, "--sort=-v:refname"])?;
        let latest_tag = String::from_utf8_lossy(&tags_raw).lines().next().map(str::trim).filter(|s| !s.is_empty()).map(ToOwned::to_owned);

        let crate_rel = format!("crates/{crate_name}");
        let (tag_label, changed_count) = match latest_tag {
            Some(tag) => {
                let range = format!("{tag}..HEAD");
                let out = git_checked(root, &["diff", "--name-only", &range, "--", &crate_rel])?;
                let count = String::from_utf8_lossy(&out).lines().filter(|l| !l.is_empty()).count();
                (tag, count)
            }
            None => {
                let out = git_checked(root, &["ls-files", "--", &crate_rel])?;
                let count = String::from_utf8_lossy(&out).lines().filter(|l| !l.is_empty()).count();
                ("unreleased".to_owned(), count)
            }
        };
        println!("{crate_name:<12} {version:<12} {tag_label:<22} {changed_count}");
    }
    Ok(())
}

fn cmd_check(root: &Path, quick: bool, requested: &[String]) -> Result<()> {
    let crates: Vec<&str> = if requested.is_empty() {
        ALL_CRATES.to_vec()
    } else {
        for c in requested {
            require_crate(c)?;
        }
        requested.iter().map(String::as_str).collect()
    };

    verify_crate_metadata_and_packages(root, &crates)?;
    if quick {
        return Ok(());
    }

    for crate_name in &crates {
        println!("==> Checking crate: {crate_name}");
        run_cargo(root, &["clippy", "--locked", "-p", crate_name, "--no-default-features", "--all-targets", "--", "-D", "warnings"], &[])?;
        run_cargo(root, &["clippy", "--locked", "-p", crate_name, "--all-features", "--all-targets", "--", "-D", "warnings"], &[])?;
        run_cargo(root, &["test", "--locked", "-p", crate_name, "--no-default-features"], &[])?;
        run_cargo(root, &["test", "--locked", "-p", crate_name, "--all-features"], &[])?;
        run_cargo(root, &["test", "--doc", "--locked", "-p", crate_name, "--no-default-features"], &[])?;
        run_cargo(root, &["test", "--doc", "--locked", "-p", crate_name, "--all-features"], &[])?;
        run_cargo(root, &["check", "--locked", "-p", crate_name, "--no-default-features", "--target", "wasm32-unknown-unknown"], &[])?;
        run_cargo(root, &["check", "--locked", "-p", crate_name, "--all-features", "--target", "wasm32-unknown-unknown"], &[])?;
        run_cargo(
            root,
            &["doc", "--locked", "--no-deps", "--all-features", "-p", crate_name],
            &[("RUSTDOCFLAGS", "-D warnings --cfg docsrs")],
        )?;
        let patched = patched_direct_deps(root, crate_name)?;
        if patched.is_empty() {
            run_cargo(root, &["package", "--locked", "--allow-dirty", "-p", crate_name], &[])?;
        } else {
            eprintln!(
                "warning: running `cargo package --no-verify` for {crate_name}; direct dependencies overridden in root [patch.crates-io]: {}",
                patched.join(", ")
            );
            run_cargo(root, &["package", "--locked", "--allow-dirty", "--no-verify", "-p", crate_name], &[])?;
        }
    }

    println!("check-crates: all checks passed ({})", crates.join(" "));
    Ok(())
}

fn verify_crate_metadata_and_packages(root: &Path, crates: &[&str]) -> Result<()> {
    let mut errors = Vec::new();
    let root_manifest_path = root.join("Cargo.toml");
    let root_text = fs::read_to_string(&root_manifest_path).with_context(|| format!("reading {}", root_manifest_path.display()))?;
    let ws_deps = parse_workspace_dep_versions(&root_text, &root_manifest_path)?;

    let col0_count = count_col0_versions(&root_text);
    if col0_count != 1 {
        errors.push(format!("Cargo.toml: expected exactly 1 column-0 'version = \"...\"' line, found {col0_count}"));
    }

    for &crate_name in crates {
        let crate_dir = root.join("crates").join(crate_name);
        let manifest_path = crate_dir.join("Cargo.toml");
        if !manifest_path.is_file() {
            errors.push(format!("{crate_name}: missing {}", manifest_path.display()));
            continue;
        }
        let manifest_raw = fs::read_to_string(&manifest_path).with_context(|| format!("reading {}", manifest_path.display()))?;
        let doc = parse_manifest(&manifest_raw, &manifest_path)?;
        let pkg = doc.pointer("/package").and_then(Value::as_table);
        let field = |key: &str| pkg.and_then(|table| table.get(key));
        let rel_manifest = format!("crates/{crate_name}/Cargo.toml");

        if field("name").and_then(Value::as_str) != Some(crate_name) {
            errors.push(format!("{rel_manifest}: package.name must be '{crate_name}'"));
        }
        if field("publish").and_then(Value::as_bool) != Some(true) {
            errors.push(format!("{rel_manifest}: package.publish must be true"));
        }
        let version = field("version").and_then(Value::as_str);
        if !version.is_some_and(is_valid_crate_semver) {
            errors.push(format!("{rel_manifest}: package.version must match X.Y.Z or X.Y.Z-rc.N"));
        }
        if field("license").and_then(Value::as_str) != Some("MIT OR Apache-2.0") {
            errors.push(format!("{rel_manifest}: package.license must be 'MIT OR Apache-2.0'"));
        }
        if string_list(field("authors")) != Some(vec!["Wesley Yang"]) {
            errors.push(format!("{rel_manifest}: package.authors must be ['Wesley Yang']"));
        }
        if field("homepage").and_then(Value::as_str) != Some("https://flowie.org") {
            errors.push(format!("{rel_manifest}: package.homepage must be 'https://flowie.org'"));
        }
        if field("repository").and_then(Value::as_str) != Some("https://github.com/wesleyel/flowie") {
            errors.push(format!("{rel_manifest}: package.repository must be 'https://github.com/wesleyel/flowie'"));
        }
        if !field("description").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty()) {
            errors.push(format!("{rel_manifest}: package.description must be a non-empty string"));
        }
        if field("readme").and_then(Value::as_str) != Some("README.md") {
            errors.push(format!("{rel_manifest}: package.readme must be 'README.md'"));
        }
        for key in ["keywords", "categories"] {
            let ok = string_list(field(key)).is_some_and(|list| (1..=5).contains(&list.len()) && list.iter().all(|s| !s.trim().is_empty()));
            if !ok {
                errors.push(format!("{rel_manifest}: package.{key} must contain 1..=5 non-empty strings"));
            }
        }

        match ws_deps.get(crate_name) {
            None => errors.push(format!("Cargo.toml: [workspace.dependencies] missing inline table for '{crate_name}'")),
            Some(ws_ver) if Some(ws_ver.as_str()) != version => {
                errors.push(format!("Cargo.toml: workspace.dependencies.{crate_name}.version ({ws_ver:?}) != {rel_manifest} ({version:?})"))
            }
            _ => {}
        }

        for rel in REQUIRED_FILES {
            let p = crate_dir.join(rel);
            let ok = fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() > 0);
            if !ok {
                errors.push(format!("{crate_name}: missing or empty crates/{crate_name}/{rel}"));
            }
        }

        let changelog_path = crate_dir.join("CHANGELOG.md");
        if let Some(ver) = version {
            if changelog_path.is_file() {
                let changelog = fs::read_to_string(&changelog_path)?;
                let rel_cl = format!("crates/{crate_name}/CHANGELOG.md");
                if let Err(err) = extract_section(&changelog, ver, &rel_cl) {
                    errors.push(err.to_string());
                }
            }
        }

        let list_out = Command::new("cargo")
            .args(["package", "--list", "--allow-dirty", "-p", crate_name])
            .current_dir(root)
            .output()
            .context("running cargo package --list")?;
        if !list_out.status.success() {
            let detail = String::from_utf8_lossy(&list_out.stderr).trim().to_owned();
            errors.push(format!("{crate_name}: cargo package --list failed: {detail}"));
        } else {
            let packaged: HashSet<String> =
                String::from_utf8_lossy(&list_out.stdout).lines().map(|l| l.trim().replace('\\', "/")).filter(|s| !s.is_empty()).collect();
            let missing: Vec<&str> = REQUIRED_PACKAGE_FILES.iter().copied().filter(|f| !packaged.contains(*f)).collect();
            if !missing.is_empty() {
                errors.push(format!("{crate_name}: cargo package --list missing required file(s): {}", missing.join(", ")));
            }
        }
    }

    if !errors.is_empty() {
        for err in &errors {
            eprintln!("check-crates: {err}");
        }
        bail!("crate metadata check failed ({} error(s))", errors.len());
    }
    println!("check-crates: manifest and package-list checks passed ({})", crates.join(", "));
    Ok(())
}

fn cmd_bump(root: &Path, crate_name: &str, new_version: &str) -> Result<()> {
    require_crate(crate_name)?;
    if !is_valid_crate_semver(new_version) {
        bail!("invalid version '{new_version}' (expected X.Y.Z or X.Y.Z-rc.N)");
    }

    let crate_manifest_path = root.join("crates").join(crate_name).join("Cargo.toml");
    let root_manifest_path = root.join("Cargo.toml");
    let changelog_path = root.join("crates").join(crate_name).join("CHANGELOG.md");
    for path in [&crate_manifest_path, &root_manifest_path, &changelog_path] {
        if !path.is_file() {
            bail!("missing {}", path.display());
        }
    }

    let old_version = read_crate_version(root, crate_name)?;
    let crate_text = fs::read_to_string(&crate_manifest_path)?;
    let new_crate_text =
        replace_package_version(&crate_text, new_version).with_context(|| format!("updating {}", crate_manifest_path.display()))?;

    let root_text = fs::read_to_string(&root_manifest_path)?;
    let new_root_text = replace_workspace_dep_version(&root_text, crate_name, new_version)?;
    if count_col0_versions(&new_root_text) != 1 {
        bail!("Cargo.toml must keep exactly 1 column-0 'version = \"...\"' line");
    }

    let changelog_text = fs::read_to_string(&changelog_path)?;
    let today = today_iso_date();
    let (new_changelog_text, action) = promote_crate_changelog(&changelog_text, new_version, &today, crate_name)?;

    fs::write(&crate_manifest_path, new_crate_text)?;
    fs::write(&root_manifest_path, new_root_text)?;
    if new_changelog_text != changelog_text {
        fs::write(&changelog_path, new_changelog_text)?;
    }

    println!("Bumped {crate_name}: {old_version} -> {new_version} ({action})");
    run_cargo_quiet(root, &["metadata", "--format-version", "1"])?;
    run_cargo(root, &["update", "-w"], &[])?;
    println!("Updated Cargo.lock for {crate_name} {new_version}");
    Ok(())
}

fn cmd_notes(root: &Path, crate_name: &str, version_arg: Option<&str>) -> Result<()> {
    require_crate(crate_name)?;
    let version = match version_arg {
        Some(v) => v.to_owned(),
        None => read_crate_version(root, crate_name)?,
    };
    if !is_valid_crate_semver(&version) {
        bail!("invalid version '{version}'");
    }
    let changelog_path = root.join("crates").join(crate_name).join("CHANGELOG.md");
    if !changelog_path.is_file() {
        bail!("missing {}", changelog_path.display());
    }
    let text = fs::read_to_string(&changelog_path)?;
    let rel = format!("crates/{crate_name}/CHANGELOG.md");
    let body = extract_section(&text, &version, &rel)?;
    println!("{body}");
    Ok(())
}

fn cmd_tag(root: &Path, crate_name: &str) -> Result<()> {
    require_crate(crate_name)?;
    reject_if_patched(root, crate_name, "tag")?;
    let dirty = git_checked(root, &["status", "--porcelain"])?;
    if !dirty.is_empty() {
        bail!("working tree is not clean; commit or stash changes before tagging");
    }
    let version = read_crate_version(root, crate_name)?;
    let tag = format!("{crate_name}-v{version}");
    let ref_name = format!("refs/tags/{tag}");
    let exists = git_output(root, &["rev-parse", "-q", "--verify", &ref_name])?;
    if exists.status.success() {
        bail!("tag '{tag}' already exists");
    }

    cmd_check(root, false, &[crate_name.to_owned()])?;
    let changelog_path = root.join("crates").join(crate_name).join("CHANGELOG.md");
    let text = fs::read_to_string(&changelog_path)?;
    let _ = extract_section(&text, &version, &format!("crates/{crate_name}/CHANGELOG.md"))?;

    let msg = format!("{crate_name} {version}");
    git_checked(root, &["tag", "-a", &tag, "-m", &msg])?;
    println!("Created tag {tag}.");
    println!("git push origin main {tag}");
    Ok(())
}

fn cmd_publish(root: &Path, crate_name: &str, dry_run: bool) -> Result<()> {
    require_crate(crate_name)?;
    reject_if_patched(root, crate_name, "publish")?;
    let mut extra_env: Vec<(&str, String)> = Vec::new();
    if std::env::var("CARGO_REGISTRY_TOKEN").ok().filter(|s| !s.is_empty()).is_none() {
        if let Some(tok) = std::env::var("CRATES_IO_TOKEN").ok().filter(|s| !s.is_empty()) {
            extra_env.push(("CARGO_REGISTRY_TOKEN", tok));
        } else if let Some(tok) = read_dotenv_token(&root.join(".env"), "CRATES_IO_TOKEN")? {
            extra_env.push(("CARGO_REGISTRY_TOKEN", tok));
        }
    }

    let mut args = vec!["publish", "--locked", "-p", crate_name];
    if dry_run {
        args.push("--dry-run");
    }
    let env_refs: Vec<(&str, &str)> = extra_env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    run_cargo(root, &args, &env_refs)
}

// ---------------------------------------------------------------------------
// Manifest & changelog manipulation helpers (zero-dependency)
// ---------------------------------------------------------------------------

fn is_valid_crate_semver(version: &str) -> bool {
    !version.starts_with('v') && SemVer::parse(version).is_ok()
}

fn count_col0_versions(manifest: &str) -> usize {
    manifest
        .lines()
        .filter(|line| {
            let Some(rest) = line.strip_prefix("version = \"") else {
                return false;
            };
            rest.contains('"')
        })
        .count()
}

/// The strings of a TOML array of strings.
fn string_list<'a>(value: Option<&'a Value<'a>>) -> Option<Vec<&'a str>> {
    value?.as_array()?.iter().map(Value::as_str).collect()
}

/// `[workspace.dependencies]` versions, whether written as `"0.1.0"` or `{ version = "0.1.0" }`.
fn parse_workspace_dep_versions(root_manifest: &str, path: &Path) -> Result<std::collections::HashMap<String, String>> {
    let doc = parse_manifest(root_manifest, path)?;
    let mut out = std::collections::HashMap::new();
    let Some(table) = doc.pointer("/workspace/dependencies").and_then(Value::as_table) else { return Ok(out) };
    for (name, value) in table {
        let version = value.pointer("/version").and_then(Value::as_str).or_else(|| value.as_str());
        if let Some(version) = version {
            out.insert(name.name.to_string(), version.to_owned());
        }
    }
    Ok(out)
}

fn reject_if_patched(root: &Path, crate_name: &str, action: &str) -> Result<()> {
    let patched = patched_direct_deps(root, crate_name)?;
    if !patched.is_empty() {
        bail!(
            "cannot {action} '{crate_name}' while direct dependencies are overridden in root [patch.crates-io]: {}; remove the patch after upstream releases",
            patched.join(", ")
        );
    }
    Ok(())
}

fn patched_direct_deps(root: &Path, crate_name: &str) -> Result<Vec<String>> {
    let root_path = root.join("Cargo.toml");
    let root_text = fs::read_to_string(&root_path).with_context(|| format!("reading {}", root_path.display()))?;
    let patched = parse_patched_crates_io(&root_text, &root_path)?;
    if patched.is_empty() {
        return Ok(Vec::new());
    }
    let crate_path = root.join("crates").join(crate_name).join("Cargo.toml");
    let crate_text = fs::read_to_string(&crate_path).with_context(|| format!("reading {}", crate_path.display()))?;
    let mut found = Vec::new();
    for pkg in parse_direct_dep_packages(&crate_text, &crate_path)? {
        if patched.contains(&pkg) && !found.contains(&pkg) {
            found.push(pkg);
        }
    }
    Ok(found)
}

fn parse_patched_crates_io(root_manifest: &str, path: &Path) -> Result<HashSet<String>> {
    let doc = parse_manifest(root_manifest, path)?;
    let table = doc.pointer("/patch/crates-io").and_then(Value::as_table);
    Ok(table.map(|table| table.keys().map(|key| key.name.to_string()).collect()).unwrap_or_default())
}

fn parse_direct_dep_packages(crate_manifest: &str, path: &Path) -> Result<Vec<String>> {
    const TABLES: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];
    let doc = parse_manifest(crate_manifest, path)?;
    let mut deps = Vec::new();
    let mut collect = |table: &toml_span::value::Table<'_>| {
        for (name, value) in table {
            let package = value.pointer("/package").and_then(Value::as_str).unwrap_or(&name.name);
            deps.push(package.to_owned());
        }
    };
    for name in TABLES {
        if let Some(table) = doc.pointer(&format!("/{name}")).and_then(Value::as_table) {
            collect(table);
        }
    }
    if let Some(targets) = doc.pointer("/target").and_then(Value::as_table) {
        for value in targets.values() {
            for name in TABLES {
                if let Some(table) = value.pointer(&format!("/{name}")).and_then(Value::as_table) {
                    collect(table);
                }
            }
        }
    }
    Ok(deps)
}

pub fn replace_package_version(manifest: &str, new_version: &str) -> Result<String> {
    let mut in_package = false;
    let mut replaced = 0;
    let mut out = String::with_capacity(manifest.len());
    for segment in manifest.split_inclusive('\n') {
        let line_no_nl = segment.strip_suffix('\n').unwrap_or(segment);
        let nl = if segment.ends_with('\n') { "\n" } else { "" };
        let trimmed = line_no_nl.trim();
        if trimmed.starts_with('[') && !trimmed.starts_with("[[") {
            in_package = strip_toml_comment(trimmed).trim() == "[package]";
            out.push_str(segment);
            continue;
        }
        if in_package && replaced == 0 {
            if let Some((lhs, rhs)) = line_no_nl.split_once('=') {
                if lhs.trim() == "version" {
                    let rhs_trim = rhs.trim_start();
                    if let Some(after_q) = rhs_trim.strip_prefix('"') {
                        if let Some((_old, tail)) = after_q.split_once('"') {
                            let ws_len = rhs.len() - rhs_trim.len();
                            out.push_str(lhs);
                            out.push('=');
                            out.push_str(&rhs[..ws_len]);
                            out.push('"');
                            out.push_str(new_version);
                            out.push('"');
                            out.push_str(tail);
                            out.push_str(nl);
                            replaced += 1;
                            continue;
                        }
                    }
                }
            }
        }
        out.push_str(segment);
    }
    if replaced != 1 {
        bail!("could not locate [package] version");
    }
    Ok(out)
}

pub fn replace_workspace_dep_version(root_manifest: &str, crate_name: &str, new_version: &str) -> Result<String> {
    let mut in_ws_deps = false;
    let mut replaced = 0;
    let mut out = String::with_capacity(root_manifest.len());

    for segment in root_manifest.split_inclusive('\n') {
        let line_no_nl = segment.strip_suffix('\n').unwrap_or(segment);
        let nl = if segment.ends_with('\n') { "\n" } else { "" };
        let trimmed = line_no_nl.trim();
        if trimmed.starts_with('[') && !trimmed.starts_with("[[") {
            in_ws_deps = strip_toml_comment(trimmed).trim() == "[workspace.dependencies]";
            out.push_str(segment);
            continue;
        }
        if in_ws_deps {
            if let Some((lhs, rhs)) = line_no_nl.split_once('=') {
                if lhs.trim() == crate_name && rhs.trim_start().starts_with('{') {
                    if let Some(updated_rhs) = replace_inline_version_field(rhs, new_version) {
                        out.push_str(lhs);
                        out.push('=');
                        out.push_str(&updated_rhs);
                        out.push_str(nl);
                        replaced += 1;
                        continue;
                    }
                }
            }
        }
        out.push_str(segment);
    }

    if replaced != 1 {
        bail!("expected 1 inline-table entry for '{crate_name}' under [workspace.dependencies] in Cargo.toml, found {replaced}");
    }
    Ok(out)
}

fn replace_inline_version_field(rhs: &str, new_version: &str) -> Option<String> {
    let brace_open = rhs.find('{')?;
    let brace_close = rhs.rfind('}')?;
    let inner = &rhs[brace_open + 1..brace_close];
    for (idx, _) in inner.match_indices("version") {
        let before_ok = idx == 0 || matches!(inner.as_bytes()[idx - 1], b' ' | b'\t' | b',');
        if !before_ok {
            continue;
        }
        let after = &inner[idx + "version".len()..];
        let trimmed = after.trim_start();
        let Some(after_eq) = trimmed.strip_prefix('=') else {
            continue;
        };
        let after_eq_trim = after_eq.trim_start();
        let Some(after_q) = after_eq_trim.strip_prefix('"') else {
            continue;
        };
        let (old_ver, _) = after_q.split_once('"')?;
        let ver_start =
            brace_open + 1 + idx + "version".len() + (after.len() - trimmed.len()) + 1 + (after_eq.len() - after_eq_trim.len()) + 1;
        let ver_end = ver_start + old_ver.len();
        let mut res = String::with_capacity(rhs.len());
        res.push_str(&rhs[..ver_start]);
        res.push_str(new_version);
        res.push_str(&rhs[ver_end..]);
        return Some(res);
    }
    None
}

pub fn promote_crate_changelog(changelog: &str, new_version: &str, today: &str, crate_name: &str) -> Result<(String, String)> {
    let rel = format!("crates/{crate_name}/CHANGELOG.md");
    if extract_section(changelog, new_version, &rel).is_ok() {
        return Ok((changelog.to_owned(), format!("kept existing '## [{new_version}]'")));
    }
    if changelog.lines().any(|l| {
        l.strip_prefix(&format!("## [{new_version}]")).is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
    }) {
        return Ok((changelog.to_owned(), format!("kept existing '## [{new_version}]'")));
    }

    if let Err(err) = extract_section(changelog, "Unreleased", &rel) {
        if changelog.lines().any(|l| l.trim_end() == "## [Unreleased]") {
            bail!("{rel}: '## [Unreleased]' is empty; add release notes before bumping");
        }
        let _ = err;
        bail!("{rel}: expected '## [Unreleased]' or '## [{new_version}]' heading");
    }

    let mut replaced = false;
    let mut out = String::with_capacity(changelog.len() + 32);
    for segment in changelog.split_inclusive('\n') {
        let line_no_nl = segment.strip_suffix('\n').unwrap_or(segment);
        let nl = if segment.ends_with('\n') { "\n" } else { "" };
        if !replaced && line_no_nl.trim_end() == "## [Unreleased]" {
            out.push_str("## [Unreleased]\n\n## [");
            out.push_str(new_version);
            out.push_str("] - ");
            out.push_str(today);
            out.push_str(nl);
            replaced = true;
            continue;
        }
        out.push_str(segment);
    }
    Ok((out, format!("promoted '## [Unreleased]' to '## [{new_version}] - {today}'")))
}

fn read_dotenv_token(dotenv: &Path, key: &str) -> Result<Option<String>> {
    if !dotenv.is_file() {
        return Ok(None);
    }
    let content = fs::read_to_string(dotenv)?;
    for raw in content.lines() {
        let mut line = raw.trim();
        if let Some(after) = line.strip_prefix("export ") {
            line = after.trim();
        }
        if let Some(val) = line.strip_prefix(&format!("{key}=")) {
            let mut v = val.trim();
            if let Some(inner) = v.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                v = inner;
            } else if let Some(inner) = v.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
                v = inner;
            }
            if !v.is_empty() {
                return Ok(Some(v.to_owned()));
            }
        }
    }
    Ok(None)
}

fn today_iso_date() -> String {
    if let Ok(out) = Command::new("date").arg("+%Y-%m-%d").output() {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if s.len() == 10 {
                return s;
            }
        }
    }
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let days = secs.div_euclid(86_400);
    // Howard Hinnant's civil-from-days algorithm.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

fn run_cargo(root: &Path, args: &[&str], extra_env: &[(&str, &str)]) -> Result<()> {
    let mut cmd = Command::new("cargo");
    cmd.args(args).current_dir(root);
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let status = cmd.status().with_context(|| format!("running cargo {}", args.join(" ")))?;
    if !status.success() {
        bail!("cargo {} failed with {status}", args.join(" "));
    }
    Ok(())
}

fn run_cargo_quiet(root: &Path, args: &[&str]) -> Result<()> {
    let out = Command::new("cargo")
        .args(args)
        .current_dir(root)
        .stdout(Stdio::null())
        .output()
        .with_context(|| format!("running cargo {}", args.join(" ")))?;
    if !out.status.success() {
        bail!("cargo {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bumps_crate_manifest_and_workspace_dep_preserving_col0_count() {
        let crate_toml = "[package]\nname = \"midrank\"\nversion = \"0.1.0\"\n";
        let updated = replace_package_version(crate_toml, "0.2.0-rc.1").unwrap();
        assert!(updated.contains("version = \"0.2.0-rc.1\""));

        let root_toml = "[workspace.package]\nversion = \"1.2.3\"\n\n[workspace.dependencies]\nmidrank = { version = \"0.1.0\", path = \"crates/midrank\" }\n";
        let updated_root = replace_workspace_dep_version(root_toml, "midrank", "0.2.0-rc.1").unwrap();
        assert_eq!(count_col0_versions(&updated_root), 1);
        assert!(updated_root.contains("midrank = { version = \"0.2.0-rc.1\", path = \"crates/midrank\" }"));
    }

    #[test]
    fn promotes_unreleased_changelog_and_rejects_empty() {
        let cl = "# Changelog\n\n## [Unreleased]\n\n- Fast order.\n\n## [0.1.0]\n\n- Initial.\n";
        let (next, action) = promote_crate_changelog(cl, "0.2.0", "2026-12-10", "midrank").unwrap();
        assert!(action.contains("promoted"));
        assert!(next.contains("## [Unreleased]\n\n## [0.2.0] - 2026-12-10\n\n- Fast order."));

        let empty_cl = "# Changelog\n\n## [Unreleased]\n\n## [0.1.0]\n\n- Initial.\n";
        assert!(promote_crate_changelog(empty_cl, "0.2.0", "2026-12-10", "midrank").is_err());
    }

    #[test]
    fn detects_patched_direct_dependencies_only() {
        let root_toml = "\
[patch.crates-io]
gpui-pre-macos = { path = \"third_party/gpui-pre-macos\" }
ratex-parser = { git = \"https://github.com/wesleyel/RaTeX.git\", branch = \"feat/throw-on-error\" }
";
        let patched = parse_patched_crates_io(root_toml, Path::new("Cargo.toml")).unwrap();
        assert!(patched.contains("gpui-pre-macos"));
        assert!(patched.contains("ratex-parser"));

        let scrollmap_toml = "\
[dependencies]
gpui = { package = \"gpui-pre\", version = \"=0.3.14\" }
[target.'cfg(target_family = \"wasm\")'.dependencies]
web-time = \"1\"
";
        let scrollmap_deps = parse_direct_dep_packages(scrollmap_toml, Path::new("Cargo.toml")).unwrap();
        assert_eq!(scrollmap_deps, vec!["gpui-pre", "web-time"]);
        assert!(scrollmap_deps.iter().all(|d| !patched.contains(d)));

        let mathglyph_toml = "\
[dependencies]
ratex-parser = { version = \"0.1.16\", default-features = false }
ttf-parser = \"0.25\"
";
        let mathglyph_deps = parse_direct_dep_packages(mathglyph_toml, Path::new("Cargo.toml")).unwrap();
        assert!(mathglyph_deps.iter().any(|d| patched.contains(d)));
    }
}
