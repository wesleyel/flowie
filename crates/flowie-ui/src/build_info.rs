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

/// The running app version (matching the highest SemVer section in `CHANGELOG.md` for
/// `CARGO_PKG_VERSION`, e.g. `1.2.2-rc.1`, falling back to `CARGO_PKG_VERSION`).
pub fn running_version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| release_for(env!("CARGO_PKG_VERSION"), CHANGELOG))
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
    fn the_running_version_comes_from_the_changelog() {
        let md = "## [Unreleased]\n\n## [1.0.0-rc.3] - x\n- a\n## [1.0.0-rc.2] - x\n- b\n## [0.9.0] - x\n";
        assert_eq!(release_for("1.0.0", md), "1.0.0-rc.3");
        assert_eq!(release_for("1.1.0", md), "1.1.0");
        assert_eq!(release_for("1.0.0", &format!("## [1.0.0] - x\n{md}")), "1.0.0");
    }
}
