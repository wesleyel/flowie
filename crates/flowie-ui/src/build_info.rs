//! Facts about the build that only the final binary crate knows (or that come from the
//! workspace manifest/changelog). The commit hash is embedded by `flowie-app`'s build script
//! (release builds only), so lower crates read it here at run time instead of each needing a
//! build script of their own.

use std::cmp::Ordering;
use std::sync::OnceLock;

const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");

static COMMIT: OnceLock<&'static str> = OnceLock::new();

/// Record the commit this binary was built from; the first call wins.
pub fn set_commit(commit: &'static str) {
    let _ = COMMIT.set(commit);
}

/// The short commit hash of a release build, or `"dev"`.
pub fn commit() -> &'static str {
    COMMIT.get().copied().unwrap_or("dev")
}

/// Compare two SemVer strings (with optional `v` prefix and `-pre.N` prerelease tag).
pub fn compare_semver(a: &str, b: &str) -> Option<Ordering> {
    fn parse(v: &str) -> Option<([u64; 3], Option<Vec<String>>)> {
        let v = v.trim().trim_start_matches('v');
        let (core, pre) = match v.split_once('-') {
            Some((c, p)) => (c, Some(p.split('.').map(String::from).collect())),
            None => (v, None),
        };
        let mut nums = core.split('.').map(|n| n.parse::<u64>().ok());
        let out = [nums.next()??, nums.next()??, nums.next()??];
        Some((out, pre))
    }
    let (a, b) = (parse(a)?, parse(b)?);
    Some(a.0.cmp(&b.0).then_with(|| match (&a.1, &b.1) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => {
            for (p, q) in x.iter().zip(y) {
                let o = match (p.parse::<u64>(), q.parse::<u64>()) {
                    (Ok(m), Ok(n)) => m.cmp(&n),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => p.cmp(q),
                };
                if o != Ordering::Equal {
                    return o;
                }
            }
            x.len().cmp(&y.len())
        }
    }))
}

/// Channel preference for direct desktop installations, independent of the package tag.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum UpdateChannel {
    #[default]
    Stable,
    Rc,
    Nightly,
}

fn canonical_number(value: &str) -> Option<u64> {
    if value.is_empty() || (value.len() > 1 && value.starts_with('0')) || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

fn release_core(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.split('.');
    let core = [canonical_number(parts.next()?)?, canonical_number(parts.next()?)?, canonical_number(parts.next()?)?];
    parts.next().is_none().then_some(core)
}

/// Validate only the officially supported release forms; true denotes RC.
pub fn official_prerelease(version: &str) -> Option<bool> {
    let version = version.trim().strip_prefix('v').unwrap_or(version.trim());
    if let Some((core, rc)) = version.split_once("-rc.") {
        release_core(core)?;
        canonical_number(rc)?;
        Some(true)
    } else {
        release_core(version).map(|_| false)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NightlyBuild {
    pub core: [u64; 3],
    pub date: u64,
    pub run_number: u64,
    pub run_attempt: u64,
}

/// Nightlies are staged from main. Order by CI run number and attempt, not SemVer
/// prerelease labels or timestamp (a rerun of an older job may be later in UTC).
pub fn nightly_build(version: &str) -> Option<NightlyBuild> {
    let (core, suffix) = version.trim().split_once("-nightly.")?;
    let core = release_core(core)?;
    let mut parts = suffix.split('.');
    let date = parts.next()?;
    if date.len() != 8 {
        return None;
    }
    let date = canonical_number(date)?;
    let run_number = canonical_number(parts.next()?)?;
    let run_attempt = canonical_number(parts.next()?)?;
    let (year, month, day) = (date / 10000, (date / 100) % 100, date % 100);
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => 29,
        2 => 28,
        _ => return None,
    };
    if parts.next().is_some() || year < 2000 || day == 0 || day > days_in_month || run_number == 0 || run_attempt == 0 {
        return None;
    }
    Some(NightlyBuild { core, date, run_number, run_attempt })
}

impl NightlyBuild {
    pub fn newer_than(self, installed: Self) -> bool {
        self.core >= installed.core && (self.run_number, self.run_attempt) > (installed.run_number, installed.run_attempt)
    }
}

/// Prefer the actual version embedded by the package workflow; dev builds use the changelog.
pub fn running_version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| packaged_release_for(env!("CARGO_PKG_VERSION"), CHANGELOG, option_env!("FLOWIE_VERSION")))
}

fn packaged_release_for(cargo: &str, changelog: &str, embedded: Option<&str>) -> String {
    if let Some(version) = embedded {
        let valid = official_prerelease(version).is_some() || nightly_build(version).is_some();
        if valid && version.split('-').next() == Some(cargo) {
            return version.to_string();
        }
    }
    release_for(cargo, changelog)
}

fn release_for(cargo: &str, changelog: &str) -> String {
    let core = |v: &str| v.split('-').next().unwrap_or(v).to_string();
    changelog
        .lines()
        .filter_map(|line| line.strip_prefix("## [").and_then(|rest| rest.split_once(']').map(|(v, _)| v.to_string())))
        .filter(|v| compare_semver(v, "0.0.0").is_some() && core(v) == core(cargo))
        .max_by(|a, b| compare_semver(a, b).unwrap_or(Ordering::Equal))
        .unwrap_or_else(|| cargo.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_ordering_handles_rc_and_final() {
        assert_eq!(compare_semver("1.2.3", "1.2.2"), Some(Ordering::Greater));
        assert_eq!(compare_semver("v1.2.3", "1.2.3"), Some(Ordering::Equal));
        assert_eq!(compare_semver("1.2.3", "1.2.3-rc.2"), Some(Ordering::Greater));
        assert_eq!(compare_semver("1.2.3-rc.2", "1.2.3-rc.1"), Some(Ordering::Greater));
        assert_eq!(compare_semver("1.2.3-rc.10", "1.2.3-rc.2"), Some(Ordering::Greater));
    }

    #[test]
    fn nightly_run_order_is_numeric_and_does_not_roll_back() {
        let old = nightly_build("1.4.0-nightly.20270102.10.1").unwrap();
        let rerun_older = nightly_build("1.4.0-nightly.20270103.2.10").unwrap();
        let retry = nightly_build("1.4.0-nightly.20270102.10.2").unwrap();
        let next = nightly_build("1.4.0-nightly.20270103.11.1").unwrap();
        assert!(!rerun_older.newer_than(old));
        assert!(!old.newer_than(old));
        assert!(retry.newer_than(old));
        assert!(next.newer_than(retry));
        assert!(!nightly_build("1.3.0-nightly.20270103.12.1").unwrap().newer_than(next));
        assert!(nightly_build("1.4.0-nightly.20270103.01.1").is_none());
        assert!(nightly_build("1.4.0-nightly.20270229.1.1").is_none());
        assert!(nightly_build("1.4.0-nightly.20280229.1.1").is_some());
        assert_eq!(official_prerelease("1.4.1"), Some(false));
        assert_eq!(official_prerelease("1.4.1-rc.10"), Some(true));
        assert_eq!(official_prerelease("1.4.1-beta.1"), None);
        assert_eq!(official_prerelease("1.4.0-nightly.20270102.10.1"), None);
    }

    #[test]
    fn exact_packaged_nightly_version_overrides_stable_changelog() {
        let md = "## [1.3.0] - x\n- final\n";
        let version = "1.3.0-nightly.20270102.2.1";
        assert_eq!(packaged_release_for("1.3.0", md, Some(version)), version);
        assert_eq!(packaged_release_for("1.3.0", md, Some("1.3.1-nightly.20270102.2.1")), "1.3.0");
        assert_eq!(packaged_release_for("1.3.0", md, Some("1.3.0-test.ffff")), "1.3.0");
    }

    #[test]
    fn the_running_version_comes_from_the_changelog() {
        let md = "## [Unreleased]\n\n## [1.0.0-rc.3] - x\n- a\n## [1.0.0-rc.2] - x\n- b\n## [0.9.0] - x\n";
        assert_eq!(release_for("1.0.0", md), "1.0.0-rc.3");
        assert_eq!(release_for("1.1.0", md), "1.1.0");
        assert_eq!(release_for("1.0.0", &format!("## [1.0.0] - x\n{md}")), "1.0.0");
    }
}
