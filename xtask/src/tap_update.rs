//! Homebrew tap cask updater (`Casks/flowie.rb`).

use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::checksum::find_sha256_in_sums;
use crate::{SemVer, TempDirGuard};

/// Updates `Casks/<cask>.rb` in `$FLOWIE_TAP_REPO` from `SHA256SUMS.txt` and pushes to `main`.
pub fn run(version: &str, sums_file: &Path, cask: &str) -> Result<()> {
    let incoming = validate_cask_channel(version, cask)?;
    let tap_repo =
        std::env::var("FLOWIE_TAP_REPO").ok().filter(|s| !s.is_empty()).context("FLOWIE_TAP_REPO is not set (expected owner/repo)")?;
    let gh_token = std::env::var("GH_TOKEN").ok().filter(|s| !s.is_empty()).context("GH_TOKEN is not set")?;
    if !sums_file.is_file() {
        bail!("checksum file not found: {}", sums_file.display());
    }

    let sums = fs::read_to_string(sums_file).with_context(|| format!("reading {}", sums_file.display()))?;
    let sha_arm64 = find_sha256_in_sums(&sums, &format!("Flowie-{version}-macos-arm64.dmg"))
        .with_context(|| format!("no arm64 sha256 in {}", sums_file.display()))?;
    let sha_x64 = find_sha256_in_sums(&sums, &format!("Flowie-{version}-macos-x64.dmg"))
        .with_context(|| format!("no x64 sha256 in {}", sums_file.display()))?;

    let tmp_dir = TempDirGuard::new("flowie-tap")?;
    let remote = format!("https://x-access-token:{gh_token}@github.com/{tap_repo}.git");
    run_git(&tmp_dir.path, &["clone", "--quiet", "--depth", "1", &remote, "."])?;

    let cask_path = tmp_dir.path.join("Casks").join(format!("{cask}.rb"));
    if !cask_path.is_file() {
        bail!("{tap_repo} has no Casks/{cask}.rb");
    }

    let old_text = fs::read_to_string(&cask_path).with_context(|| format!("reading {}", cask_path.display()))?;
    let current = cask_version(&old_text)?;
    if incoming < current {
        bail!("refusing to downgrade {cask} from {current} to {incoming}; migrate the cask explicitly");
    }
    let new_text = render_updated_cask(&old_text, version, &sha_arm64, &sha_x64)?;
    if new_text == old_text {
        println!("{cask} is already at {version} ({sha_arm64} / {sha_x64})");
        return Ok(());
    }

    fs::write(&cask_path, new_text).with_context(|| format!("writing {}", cask_path.display()))?;

    run_git(
        &tmp_dir.path,
        &[
            "-c",
            "user.name=github-actions[bot]",
            "-c",
            "user.email=41898282+github-actions[bot]@users.noreply.github.com",
            "commit",
            "--quiet",
            "-am",
            &format!("{cask} {version}"),
        ],
    )?;

    for attempt in 1..=3 {
        let status = Command::new("git")
            .args(["push", "--quiet", "origin", "HEAD:main"])
            .current_dir(&tmp_dir.path)
            .status()
            .context("running git push")?;
        if status.success() {
            println!("pushed {cask} {version}");
            return Ok(());
        }
        if attempt < 3 {
            run_git(&tmp_dir.path, &["pull", "--quiet", "--rebase", "origin", "main"])?;
        }
    }
    bail!("could not push {cask}");
}

fn validate_cask_channel(version: &str, cask: &str) -> Result<SemVer> {
    let parsed = SemVer::parse(version)?;
    if parsed.to_string() != version {
        bail!("expected canonical version X.Y.Z or X.Y.Z-rc.N, got {version}");
    }
    if cask == "flowie" && parsed.rc.is_some() {
        bail!("refusing to publish a prerelease to the Stable flowie cask; use flowie@rc");
    }
    Ok(parsed)
}

fn cask_version(text: &str) -> Result<SemVer> {
    let version = text.lines().find_map(|line| line.strip_prefix("  version \"")?.strip_suffix('"')).context("missing version stanza")?;
    SemVer::parse(version)
}

/// Rewrites `arch`, `version`, `sha256`, and `url` stanzas in a Homebrew Cask file for dual-arch DMGs.
pub fn render_updated_cask(text: &str, version: &str, sha_arm64: &str, sha_x64: &str) -> Result<String> {
    let lines: Vec<&str> = text.lines().collect();
    let had_trailing_newline = text.ends_with('\n');
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + 2);

    let mut has_arch = lines.iter().any(|l| l.starts_with("  arch "));
    let mut saw_version = false;
    let mut saw_sha256 = false;
    let mut saw_url = false;
    let mut skip_intel_line = false;

    for line in &lines {
        if skip_intel_line {
            skip_intel_line = false;
            continue;
        }
        if line.starts_with("  arch ") {
            out.push("  arch arm: \"arm64\", intel: \"x64\"".to_owned());
            has_arch = true;
            continue;
        }
        if !has_arch && line.starts_with("cask \"") && line.ends_with("\" do") {
            out.push((*line).to_owned());
            out.push("  arch arm: \"arm64\", intel: \"x64\"".to_owned());
            out.push(String::new());
            has_arch = true;
            continue;
        }
        if line.starts_with("  version \"") {
            out.push(format!("  version \"{version}\""));
            saw_version = true;
            continue;
        }
        if line.starts_with("  sha256 arm:") {
            out.push(format!("  sha256 arm:   \"{sha_arm64}\","));
            out.push(format!("         intel: \"{sha_x64}\""));
            saw_sha256 = true;
            skip_intel_line = true;
            continue;
        }
        if line.starts_with("  sha256 \"") {
            out.push(format!("  sha256 arm:   \"{sha_arm64}\","));
            out.push(format!("         intel: \"{sha_x64}\""));
            saw_sha256 = true;
            continue;
        }
        if line.starts_with("  url \"") {
            out.push(
                "  url \"https://github.com/wesleyel/flowie/releases/download/v#{version}/Flowie-#{version}-macos-#{arch}.dmg\"".to_owned(),
            );
            saw_url = true;
            continue;
        }
        out.push((*line).to_owned());
    }

    if !has_arch {
        bail!("missing cask header or arch stanza");
    }
    if !saw_version {
        bail!("missing version stanza");
    }
    if !saw_sha256 {
        bail!("missing sha256 stanza");
    }
    if !saw_url {
        bail!("missing url stanza");
    }

    let mut rendered = out.join("\n");
    if had_trailing_newline {
        rendered.push('\n');
    }
    Ok(rendered)
}

fn run_git(dir: &Path, args: &[&str]) -> Result<()> {
    let status = Command::new("git").args(args).current_dir(dir).status().with_context(|| format!("running git {}", args.join(" ")))?;
    if !status.success() {
        bail!("git {} failed with {status}", args.join(" "));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_cask_rejects_prereleases_and_noncanonical_versions() {
        assert!(validate_cask_channel("1.4.0-rc.1", "flowie").is_err());
        assert!(validate_cask_channel("1.04.0", "flowie").is_err());
        assert!(validate_cask_channel("1.4.0-rc.01", "flowie@rc").is_err());
        assert!(validate_cask_channel("1.4.0-rc.1", "flowie@rc").is_ok());
        assert!(validate_cask_channel("1.4.0", "flowie").is_ok());
        assert!(validate_cask_channel("1.4.0", "flowie@rc").is_ok());
        let current = cask_version("cask \"flowie@rc\" do\n  version \"1.4.0-rc.10\"\nend").unwrap();
        assert!(validate_cask_channel("1.4.0-rc.2", "flowie@rc").unwrap() < current);
        assert!(validate_cask_channel("1.4.0", "flowie@rc").unwrap() > current);
    }

    #[test]
    fn converts_legacy_universal_cask_and_updates_dual_arch_cask() {
        let legacy = "\
cask \"flowie\" do
  version \"1.2.3\"
  sha256 \"4c0dd85b78286ade3311fe9de7d20ee1b915f77fee1f3c80caf611452aa87ab3\"

  url \"https://github.com/wesleyel/flowie/releases/download/v#{version}/Flowie-#{version}-macos.zip\"
  name \"Flowie\"
end
";
        let arm = "a".repeat(64);
        let x64 = "b".repeat(64);
        let updated = render_updated_cask(legacy, "1.2.4", &arm, &x64).unwrap();
        assert!(updated.contains("  arch arm: \"arm64\", intel: \"x64\"\n"));
        assert!(updated.contains("  version \"1.2.4\"\n"));
        assert!(updated.contains(&format!("  sha256 arm:   \"{arm}\",\n         intel: \"{x64}\"\n")));
        assert!(updated.contains("Flowie-#{version}-macos-#{arch}.dmg"));

        let arm2 = "c".repeat(64);
        let x64_2 = "d".repeat(64);
        let updated2 = render_updated_cask(&updated, "1.2.5", &arm2, &x64_2).unwrap();
        assert!(updated2.contains("  version \"1.2.5\"\n"));
        assert!(updated2.contains(&format!("  sha256 arm:   \"{arm2}\",\n         intel: \"{x64_2}\"\n")));
        assert!(!updated2.contains(&arm));
    }
}
