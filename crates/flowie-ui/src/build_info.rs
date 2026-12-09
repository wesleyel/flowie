//! Facts about the build that only the final binary crate knows. The commit hash is embedded by
//! `flowie-app`'s build script (release builds only), so lower crates read it here at run time
//! instead of each needing a build script of their own.

use std::sync::OnceLock;

static COMMIT: OnceLock<&'static str> = OnceLock::new();

/// Record the commit this binary was built from; the first call wins.
pub fn set_commit(commit: &'static str) {
    let _ = COMMIT.set(commit);
}

/// The short commit hash of a release build, or `"dev"`.
pub fn commit() -> &'static str {
    COMMIT.get().copied().unwrap_or("dev")
}
