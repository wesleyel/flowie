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

/// Badge colors: the pick for each platform stands out, alternatives stay neutral.
const BADGE_PRIMARY: &str = "1e6b8c";
const BADGE_SECONDARY: &str = "6b7280";

struct Badge<'a> {
    label: &'a str,
    message: &'a str,
    /// Simple Icons slug understood by shields.io; empty when there is none (Windows has no icon there).
    logo: &'a str,
    url: String,
}

impl Badge<'_> {
    fn render(&self, color: &str) -> String {
        let logo = if self.logo.is_empty() { String::new() } else { format!("&logo={}&logoColor=white", self.logo) };
        format!(
            "[![{label} {message}](https://img.shields.io/badge/{l}-{m}-{color}?style=for-the-badge{logo})]({url})",
            label = self.label,
            message = self.message,
            l = shields_escape(self.label),
            m = shields_escape(self.message),
            url = self.url,
        )
    }
}

/// Escapes text for a shields.io static badge path segment (`-`, `_` and spaces are special there).
fn shields_escape(text: &str) -> String {
    text.replace('-', "--").replace('_', "__").replace(' ', "_")
}

/// Renders the downloads table shown at the top of a GitHub release: one row per platform, one recommended badge each.
fn render_downloads(version: &str, github_repository: &str) -> String {
    let base = format!("https://github.com/{github_repository}/releases/download/v{version}");
    let file = |suffix: &str| format!("{base}/Flowie-{version}-{suffix}");
    let badge = |label, message, logo, url| Badge { label, message, logo, url };
    let app_store = || "https://apps.apple.com/app/id6835913837".to_owned();
    // The App Store and the browser app only carry stable versions.
    let stable = !version.contains('-');

    let mut mac_other = Vec::new();
    if stable {
        mac_other.push(badge("Mac", "App Store", "appstore", app_store()));
    }
    mac_other.push(badge("Homebrew", "cask", "homebrew", "https://flowie.org/download/#macos".to_owned()));

    let mut rows = vec![
        (
            "**macOS** 13+",
            vec![badge("Apple silicon", ".dmg", "apple", file("macos-arm64.dmg")), badge("Intel", ".dmg", "apple", file("macos-x64.dmg"))],
            mac_other,
        ),
        (
            "**Windows** 10 / 11<br>Preview / 预览",
            vec![badge("Windows x64", "Installer", "", file("windows-x64-setup.exe"))],
            vec![badge("Portable", ".zip", "", file("windows-x64.zip"))],
        ),
        (
            "**Linux** glibc 2.35+<br>Preview / 预览",
            vec![badge("x86_64", "AppImage", "linux", file("linux-x86_64.AppImage"))],
            vec![badge("x86_64", ".tar.gz", "linux", file("linux-x86_64.tar.gz"))],
        ),
    ];
    if stable {
        rows.push(("**iPhone & iPad**", vec![badge("iOS", "App Store", "appstore", app_store())], vec![]));
        rows.push((
            "**Browser / 浏览器**<br>Preview / 预览",
            vec![badge("Web", "Open", "webassembly", "https://flowie.org/app/".to_owned())],
            vec![],
        ));
    }

    let cell = |badges: &[Badge], color: &str| badges.iter().map(|b| b.render(color)).collect::<Vec<_>>().join(" ");
    let mut out =
        String::from("## Downloads / 下载\n\n| Platform / 平台 | Recommended / 推荐 | Other options / 其他方式 |\n|:--|:--|:--|\n");
    for (platform, primary, other) in &rows {
        out.push_str(&format!("| {platform} | {} | {} |\n", cell(primary, BADGE_PRIMARY), cell(other, BADGE_SECONDARY)));
    }
    out.push_str(&format!(
        "\n[Installation help / 安装说明](https://flowie.org/download/) · \
         [Checksums / 校验文件 (SHA256SUMS.txt)]({base}/SHA256SUMS.txt) · \
         [All versions / 全部版本](https://flowie.org/download/#versions)\n"
    ));
    out
}

pub fn render_notes(version: &str, english: &str, chinese: &str, github: bool, github_repository: &str) -> String {
    if github {
        format!(
            "{}\n## What's changed / 更新日志\n\n{}\n{}",
            render_downloads(version, github_repository),
            collapsed("English", english),
            collapsed("中文", chinese)
        )
    } else {
        format!("{english}\n\n---\n\n## 中文更新日志\n\n{chinese}\n")
    }
}

/// A section GitHub shows folded. Markdown inside it only renders after a blank line.
fn collapsed(summary: &str, body: &str) -> String {
    format!("<details>\n<summary><b>{summary}</b></summary>\n\n{body}\n\n</details>\n")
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
    fn renders_download_badges_above_the_notes() {
        let rendered = render_notes("1.2.3", "EN", "ZH", true, "wesleyel/flowie");
        assert!(rendered.starts_with("## Downloads / 下载"));
        assert!(rendered.find("SHA256SUMS.txt").unwrap() < rendered.find("\nEN\n").unwrap());
        for suffix in
            ["macos-arm64.dmg", "macos-x64.dmg", "windows-x64-setup.exe", "windows-x64.zip", "linux-x86_64.AppImage", "linux-x86_64.tar.gz"]
        {
            let link = format!("](https://github.com/wesleyel/flowie/releases/download/v1.2.3/Flowie-1.2.3-{suffix})");
            assert_eq!(rendered.matches(&link).count(), 1, "{suffix}");
        }
        assert!(rendered.contains("badge/x86__64-AppImage-1e6b8c"));
        assert!(!rendered.contains(".sha256)"));
        // Every table row keeps the same three columns.
        for row in rendered.lines().filter(|line| line.starts_with('|')) {
            assert_eq!(row.matches('|').count(), 4, "{row}");
        }
    }

    #[test]
    fn github_notes_fold_each_language() {
        let rendered = render_notes("1.2.3", "### Added", "### 新增", true, "wesleyel/flowie");
        assert!(rendered.ends_with(
            "## What's changed / 更新日志\n\n\
             <details>\n<summary><b>English</b></summary>\n\n### Added\n\n</details>\n\n\
             <details>\n<summary><b>中文</b></summary>\n\n### 新增\n\n</details>\n"
        ));
        assert!(!rendered.contains("<details open"));
    }

    #[test]
    fn candidate_downloads_skip_stable_only_channels() {
        let rendered = render_notes("1.3.0-rc.1", "EN", "ZH", true, "wesleyel/flowie");
        assert!(rendered.contains("Flowie-1.3.0-rc.1-macos-arm64.dmg"));
        assert!(!rendered.contains("apps.apple.com"));
        assert!(!rendered.contains("flowie.org/app/"));
    }

    #[test]
    fn plain_notes_have_no_downloads() {
        assert_eq!(render_notes("1.2.3", "EN", "ZH", false, "wesleyel/flowie"), "EN\n\n---\n\n## 中文更新日志\n\nZH\n");
    }
}
