//! SQLite format snapshot and SemVer compatibility checks.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::{git_checked, git_output, workspace_version, SemVer};

const FORMATS_DIR: &str = "crates/flowie-core/src/store/formats";
/// Frozen at 1.0 (docs/dev/versioning.md); the oldest snapshot must be this one.
const BASELINE: u64 = 5;
const FORMAT_BEFORE_SNAPSHOTS: u64 = BASELINE;

/// Directories whose code writes the outline database (`flowie-server` keeps its own schema).
const STORE_WRITERS: &[&str] = &[
    "crates/flowie-core/src",
    "crates/flowie-doc/src",
    "crates/flowie-sync/src",
    "crates/flowie-ffi/src",
    "crates/flowie-wasm/src",
    "crates/flowie-app/src",
    "crates/flowie-ui/src",
    "crates/flowie-debug/src",
];

#[derive(Debug, Clone)]
struct Tag {
    name: String,
    version: SemVer,
}

pub fn run(root: &Path, target_arg: Option<&str>) -> Result<()> {
    let target = match target_arg.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(SemVer::parse(raw)?),
        None => None,
    };

    let snapshots = working_snapshots(&root.join(FORMATS_DIR))?;
    let current = check_contiguous(&snapshots)?;
    check_no_row_replacing_writes(root)?;

    let mut prior = Vec::new();
    for tag in released_tags(root)? {
        if target.is_none_or(|t| tag.version < t) {
            prior.push(tag);
        }
    }
    check_released_unchanged(root, &prior, &snapshots)?;

    let Some(previous) = prior.last() else {
        println!("formats ok: format {current} (no prior 1.0+ tag)");
        return Ok(());
    };
    let previous_format = format_at(root, &previous.name)?;
    if current < previous_format {
        bail!("database format decreased from {previous_format} ({}) to {current}", previous.name);
    }
    if current - previous_format > 1 {
        bail!(
            "database format jumped from {previous_format} ({}) to {current}; \
             at most one new format is allowed per minor version",
            previous.name
        );
    }

    let mode = match target {
        Some(t) => {
            check_release(t, previous, current, previous_format)?;
            format!("release {t}")
        }
        None => {
            let cargo = cargo_version(root)?;
            check_main(cargo, previous, current, previous_format)?;
            "CI".to_owned()
        }
    };
    println!("formats ok ({mode}): format {current} (previous {} was {previous_format})", previous.name);
    Ok(())
}

fn snapshot_version(file_name: &str) -> Option<u64> {
    let rest = file_name.strip_prefix('v')?.strip_suffix(".sql")?;
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    rest.parse().ok()
}

fn working_snapshots(formats_dir: &Path) -> Result<BTreeMap<u64, PathBuf>> {
    if !formats_dir.is_dir() {
        bail!("missing snapshot directory {FORMATS_DIR}");
    }
    let mut entries: Vec<_> =
        fs::read_dir(formats_dir).with_context(|| format!("reading {}", formats_dir.display()))?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|e| e.file_name());

    let mut snapshots = BTreeMap::new();
    for entry in entries {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let path = entry.path();
        let Some(version) = snapshot_version(&name_str) else {
            bail!("unexpected entry in {FORMATS_DIR}: {name_str}");
        };
        if !path.is_file() {
            bail!("unexpected entry in {FORMATS_DIR}: {name_str}");
        }
        snapshots.insert(version, path);
    }
    Ok(snapshots)
}

fn check_contiguous(snapshots: &BTreeMap<u64, PathBuf>) -> Result<u64> {
    let Some(&current) = snapshots.keys().next_back() else {
        bail!("{FORMATS_DIR} holds no snapshots");
    };
    for version in BASELINE..=current {
        if !snapshots.contains_key(&version) {
            bail!("{FORMATS_DIR} must contain v{BASELINE}.sql..v{current}.sql (v{version}.sql is missing)");
        }
    }
    for &version in snapshots.keys() {
        if version < BASELINE {
            bail!("{FORMATS_DIR}/v{version}.sql is older than BASELINE {BASELINE}");
        }
    }
    Ok(current)
}

fn check_no_row_replacing_writes(root: &Path) -> Result<()> {
    let mut found = Vec::new();
    for folder in STORE_WRITERS {
        let dir = root.join(folder);
        if !dir.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        collect_source_files(&dir, &mut files)?;
        files.sort();
        for path in files {
            let text = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
            let rel = path.strip_prefix(root).unwrap_or(&path);
            for (idx, line) in text.lines().enumerate() {
                let trimmed = line.trim_start();
                if trimmed.starts_with("//") || trimmed.starts_with("--") {
                    continue;
                }
                if contains_row_replacing_sql(line) {
                    found.push(format!("  {}:{}: {}", rel.display(), idx + 1, line.trim()));
                }
            }
        }
    }
    if !found.is_empty() {
        bail!(
            "these writes replace whole rows and would wipe columns a newer format added; \
             use INSERT … ON CONFLICT … DO UPDATE SET <known columns>:\n{}",
            found.join("\n")
        );
    }
    Ok(())
}

fn collect_source_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_source_files(&path, out)?;
        } else if path.is_file() && matches!(path.extension().and_then(|s| s.to_str()), Some("rs" | "sql")) {
            out.push(path);
        }
    }
    Ok(())
}

/// Matches uppercase `INSERT OR REPLACE` or `REPLACE INTO` across arbitrary ASCII whitespace
/// with word boundaries, avoiding false matches on lowercase prose comments.
fn contains_row_replacing_sql(line: &str) -> bool {
    contains_keyword_seq(line, &["INSERT", "OR", "REPLACE"]) || contains_keyword_seq(line, &["REPLACE", "INTO"])
}

fn contains_keyword_seq(line: &str, words: &[&str]) -> bool {
    let bytes = line.as_bytes();
    let first = words[0].as_bytes();
    let mut i = 0;
    while i + first.len() <= bytes.len() {
        if &bytes[i..i + first.len()] == first && (i == 0 || !is_word_byte(bytes[i - 1])) {
            let mut pos = i + first.len();
            let mut matched = true;
            for word in &words[1..] {
                let ws_start = pos;
                while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
                    pos += 1;
                }
                if pos == ws_start || pos + word.len() > bytes.len() {
                    matched = false;
                    break;
                }
                if &bytes[pos..pos + word.len()] != word.as_bytes() {
                    matched = false;
                    break;
                }
                pos += word.len();
            }
            if matched && (pos == bytes.len() || !is_word_byte(bytes[pos])) {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn released_tags(root: &Path) -> Result<Vec<Tag>> {
    let stdout = git_checked(root, &["tag", "-l", "v*"])?;
    let text = String::from_utf8_lossy(&stdout);
    let mut tags = Vec::new();
    for line in text.lines() {
        let name = line.trim();
        let Ok(version) = SemVer::parse(name) else {
            continue;
        };
        if !name.starts_with('v') || version.major < 1 {
            continue;
        }
        if version.base() == (1, 0, 0) && version.rc.is_some() {
            continue;
        }
        tags.push(Tag { name: name.to_owned(), version });
    }
    tags.sort_by_key(|t| t.version);
    Ok(tags)
}

fn tag_snapshots(root: &Path, tag: &str) -> Result<BTreeMap<u64, String>> {
    let dir_arg = format!("{FORMATS_DIR}/");
    let out = git_output(root, &["ls-tree", "--name-only", tag, &dir_arg])?;
    let mut snapshots = BTreeMap::new();
    if !out.status.success() {
        return Ok(snapshots);
    }
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let path = line.trim();
        if let Some(name) = Path::new(path).file_name().and_then(|s| s.to_str()) {
            if let Some(version) = snapshot_version(name) {
                snapshots.insert(version, path.to_owned());
            }
        }
    }
    Ok(snapshots)
}

fn format_at(root: &Path, tag: &str) -> Result<u64> {
    let snapshots = tag_snapshots(root, tag)?;
    Ok(snapshots.keys().next_back().copied().unwrap_or(FORMAT_BEFORE_SNAPSHOTS))
}

fn check_released_unchanged(root: &Path, tags: &[Tag], snapshots: &BTreeMap<u64, PathBuf>) -> Result<()> {
    for tag in tags {
        for (version, rel_path) in tag_snapshots(root, &tag.name)? {
            let Some(local_path) = snapshots.get(&version) else {
                bail!("released snapshot {rel_path} (from {}) was deleted", tag.name);
            };
            let released = git_checked(root, &["show", &format!("{}:{rel_path}", tag.name)])?;
            let current = fs::read(local_path).with_context(|| format!("reading {}", local_path.display()))?;
            if current != released {
                bail!("released snapshot {rel_path} (from {}) was modified; never edit published formats", tag.name);
            }
        }
    }
    Ok(())
}

fn cargo_version(root: &Path) -> Result<SemVer> {
    let text = workspace_version(root)?;
    let version = SemVer::parse(&text)?;
    if version.rc.is_some() {
        bail!("Cargo.toml version {text} should not carry -rc.N; release candidates are tags");
    }
    Ok(version)
}

fn check_release(target: SemVer, previous: &Tag, current: u64, previous_format: u64) -> Result<()> {
    let changed = current != previous_format;
    if target.patch > 0 && changed {
        bail!(
            "patch release {target} must keep database format {previous_format} \
             (from {}), found {current}; bump the minor version instead",
            previous.name
        );
    }
    if target.rc.is_some_and(|rc| rc >= 2) && changed {
        bail!(
            "release candidate {target} cannot change database format after rc.1 \
             ({} is format {previous_format}, current is {current})",
            previous.name
        );
    }
    let finishes_candidates = previous.version.rc.is_some() && previous.version.base() == target.base();
    if target.rc.is_none() && finishes_candidates && changed {
        bail!("final release {target} must keep the database format frozen by {} ({previous_format}), found {current}", previous.name);
    }
    Ok(())
}

fn check_main(cargo: SemVer, previous: &Tag, current: u64, previous_format: u64) -> Result<()> {
    let changed = current != previous_format;
    let in_candidates = previous.version.rc.is_some() && previous.version.base() == cargo.base();
    if in_candidates && changed {
        bail!("database format is frozen for {cargo} after {} (format {previous_format}), found {current}", previous.name);
    }
    if cargo.patch > 0 && cargo.base() > previous.version.base() && changed {
        bail!(
            "Cargo.toml patch version {cargo} must keep database format {previous_format} \
             (from {}), found {current}; bump the minor version instead",
            previous.name
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_row_replacing_sql_accurately() {
        assert!(contains_row_replacing_sql(r#"conn.execute("INSERT OR REPLACE INTO nodes VALUES (?1)")"#));
        assert!(contains_row_replacing_sql("REPLACE  INTO settings (k, v) VALUES (?1, ?2)"));
        assert!(!contains_row_replacing_sql("insert or replace a node in prose"));
        assert!(!contains_row_replacing_sql("INSERT INTO nodes ON CONFLICT(id) DO UPDATE SET body = excluded.body"));
        assert!(!contains_row_replacing_sql("XREPLACE INTO foo"));
    }

    #[test]
    fn enforces_patch_and_rc_freeze_rules() {
        let prev = Tag { name: "v1.3.0-rc.1".to_owned(), version: SemVer::parse("1.3.0-rc.1").unwrap() };
        assert!(check_release(SemVer::parse("1.3.0-rc.2").unwrap(), &prev, 8, 7).is_err());
        assert!(check_release(SemVer::parse("1.3.0").unwrap(), &prev, 8, 7).is_err());
        assert!(check_release(SemVer::parse("1.3.0").unwrap(), &prev, 7, 7).is_ok());

        let prev_final = Tag { name: "v1.2.0".to_owned(), version: SemVer::parse("1.2.0").unwrap() };
        assert!(check_release(SemVer::parse("1.2.1").unwrap(), &prev_final, 8, 7).is_err());
        assert!(check_release(SemVer::parse("1.2.1").unwrap(), &prev_final, 7, 7).is_ok());
    }
}
