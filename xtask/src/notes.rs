//! Bilingual release-notes validation and GitHub release body formatting.

use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};

use crate::{workspace_version, SemVer};

#[derive(Debug, Clone)]
pub enum NotesMode {
    /// Print the workspace marketing version (`[workspace.package].version`).
    PrintVersion,
    /// Validate bilingual entries for the current version (or its latest `-rc.N` section).
    Check,
    /// Print bilingual notes for a specific version, optionally with the GitHub downloads table.
    Render { version: String, github: bool },
}

pub fn run(root: &Path, mode: NotesMode) -> Result<()> {
    let marketing = workspace_version(root)?;
    match mode {
        NotesMode::PrintVersion => {
            println!("{marketing}");
            Ok(())
        }
        NotesMode::Check => {
            let en = read_changelog(root, "CHANGELOG.md")?;
            let zh = read_changelog(root, "CHANGELOG.zh-CN.md")?;
            let resolved = resolve_check_version(&marketing, &en)?;
            validate_version(&marketing, &resolved)?;
            let _ = extract_section(&en, &resolved, "CHANGELOG.md")?;
            let _ = extract_section(&zh, &resolved, "CHANGELOG.zh-CN.md")?;
            Ok(())
        }
        NotesMode::Render { version, github } => {
            let en = read_changelog(root, "CHANGELOG.md")?;
            let zh = read_changelog(root, "CHANGELOG.zh-CN.md")?;
            validate_version(&marketing, &version)?;
            let english = extract_section(&en, &version, "CHANGELOG.md")?;
            let chinese = extract_section(&zh, &version, "CHANGELOG.zh-CN.md")?;
            let repo = std::env::var("GITHUB_REPOSITORY").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "wesleyel/flowie".to_owned());
            print!("{}", render_notes(&version, &english, &chinese, github, &repo));
            Ok(())
        }
    }
}

fn read_changelog(root: &Path, filename: &str) -> Result<String> {
    let path = root.join(filename);
    fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))
}

fn validate_version(marketing: &str, version: &str) -> Result<()> {
    let parsed = SemVer::parse(version).ok().filter(|parsed| !version.starts_with('v') && parsed.base_string() == marketing);
    if parsed.is_none() {
        bail!("Expected changelog notes matching Cargo.toml ({marketing}); got '{version}'");
    }
    Ok(())
}

fn resolve_check_version(marketing: &str, english_changelog: &str) -> Result<String> {
    if extract_section(english_changelog, marketing, "CHANGELOG.md").is_ok() {
        return Ok(marketing.to_owned());
    }
    let rc_prefix = format!("## [{marketing}-rc.");
    for line in english_changelog.lines() {
        if line.starts_with(&rc_prefix) {
            if let Some(rest) = line.strip_prefix("## [") {
                if let Some((ver, _)) = rest.split_once(']') {
                    return Ok(ver.to_owned());
                }
            }
        }
    }
    Ok(marketing.to_owned())
}

/// Extracts the non-empty section body under `## [<version>]` from a changelog, omitting
/// Markdown link reference definitions (`[label]: url`) and leading blank lines.
pub fn extract_section(changelog: &str, version: &str, filename: &str) -> Result<String> {
    let heading_prefix = format!("## [{version}]");
    let mut found = false;
    let mut collected: Vec<&str> = Vec::new();

    for line in changelog.lines() {
        if line.starts_with("## [") {
            if found {
                break;
            }
            if line.starts_with(&heading_prefix) {
                found = true;
                continue;
            }
        }
        if is_markdown_ref_link(line) {
            continue;
        }
        if found {
            collected.push(line);
        }
    }

    let first_non_empty = collected.iter().position(|line| !line.is_empty());
    let last_non_empty = collected.iter().rposition(|line| !line.is_empty());
    let body = match (first_non_empty, last_non_empty) {
        (Some(start), Some(end)) if start <= end => collected[start..=end].join("\n"),
        _ => String::new(),
    };
    if body.trim().is_empty() {
        bail!("{filename} has no entry for {version}");
    }
    Ok(body)
}

fn is_markdown_ref_link(line: &str) -> bool {
    let Some(rest) = line.strip_prefix('[') else {
        return false;
    };
    let Some((label, _after)) = rest.split_once("]: ") else {
        return false;
    };
    !label.is_empty() && !label.contains(']')
}

pub fn render_notes(version: &str, english: &str, chinese: &str, github: bool, github_repository: &str) -> String {
    let mut out = format!("{english}\n\n---\n\n## 中文更新日志\n\n{chinese}\n");
    if github {
        let base = format!("https://github.com/{github_repository}/releases/download/v{version}");
        out.push_str("\n## Downloads / 下载\n\n| Platform / 平台 | Download / 下载 |\n|---|---|\n");
        let rows = [
            ("macOS 13+ (Apple silicon)", "macos-arm64.dmg", " · [Mac App Store](https://apps.apple.com/app/id6835913837)"),
            ("macOS 13+ (Intel)", "macos-x64.dmg", ""),
            ("Windows 10/11 x64 (preview / 预览)", "windows-x64.zip", ""),
            ("Linux x86_64, AppImage (preview / 预览; glibc 2.35+)", "linux-x86_64.AppImage", ""),
            ("Linux x86_64, tar.gz (preview / 预览; glibc 2.35+)", "linux-x86_64.tar.gz", ""),
        ];
        for (platform, suffix, extra) in rows {
            let file = format!("Flowie-{version}-{suffix}");
            out.push_str(&format!("| {platform} | [{file}]({base}/{file}){extra} |\n"));
        }
        out.push_str(&format!(
            "\n[Checksums / 校验文件 (SHA256SUMS.txt)]({base}/SHA256SUMS.txt) · \
             [Installation and upgrading from a release candidate / 安装与候选版升级说明](https://flowie.org/download/) · \
             [All versions / 全部版本](https://flowie.org/download/#versions)\n"
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_EN: &str = "\
# Changelog

## [Unreleased]

## [1.2.4-rc.1] - 2026-12-11

### Fixed

- **UI**: Polish.

## [1.2.3] - 2026-12-10

### Added

- **Updates**: Auto-check.

[Unreleased]: https://example.com/compare
";

    #[test]
    fn extracts_section_and_strips_ref_links() {
        let body = extract_section(SAMPLE_EN, "1.2.3", "CHANGELOG.md").unwrap();
        assert_eq!(body, "### Added\n\n- **Updates**: Auto-check.");
        assert!(!body.contains("[Unreleased]:"));
    }

    #[test]
    fn resolves_rc_fallback_when_final_missing() {
        let resolved = resolve_check_version("1.2.4", SAMPLE_EN).unwrap();
        assert_eq!(resolved, "1.2.4-rc.1");
    }

    #[test]
    fn renders_github_downloads_with_sha256sums() {
        let rendered = render_notes("1.2.3", "EN", "ZH", true, "wesleyel/flowie");
        assert!(rendered.contains("Flowie-1.2.3-macos-arm64.dmg"));
        assert!(rendered.contains("Flowie-1.2.3-macos-x64.dmg"));
        assert!(rendered.contains("SHA256SUMS.txt"));
        assert!(!rendered.contains(".sha256)"));
    }
}
