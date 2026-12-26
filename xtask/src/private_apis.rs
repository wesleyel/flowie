//! Regression guard ensuring Flowie's macOS builds and patched `gpui_platform_macos` source do
//! not reference non-public AppKit or CoreAnimation APIs (App Store Review Guideline 2.5.1).

use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};

/// Private Objective-C selectors and CoreAnimation class names stripped from
/// `third_party/gpui_platform_macos`.
pub const FORBIDDEN_PRIVATE_SYMBOLS: &[&str] = &[
    "_opaqueRectForWindowMoveWhenInTitlebar",
    "_windowRestorationOptions",
    "_zoomFill:",
    "_windowResizeNorthWestSouthEastCursor",
    "_windowResizeNorthEastSouthWestCursor",
    "CAChameleonLayer",
];

const PATCH_PATH: &str = "third_party/gpui_platform_macos";
const SOURCE_DIRS: &[&str] =
    &["third_party/gpui_platform_macos/src", "crates/flowie-ui/src", "crates/flowie-app/src", "crates/flowie-debug/src"];

/// Verifies the `[patch.crates-io]` wiring, patched source trees, and optionally a compiled binary.
pub fn run(root: &Path, binary: Option<&Path>) -> Result<()> {
    verify_sources(root)?;
    if let Some(binary) = binary {
        verify_binary(binary)?;
    }
    Ok(())
}

/// Checks `Cargo.toml` and Rust sources under the patched macOS backend and desktop UI crates.
pub fn verify_sources(root: &Path) -> Result<()> {
    verify_manifest_patch(root)?;
    let patch_src = root.join(PATCH_PATH).join("src");
    if !patch_src.is_dir() {
        bail!("missing patched gpui_platform_macos source directory: {}", patch_src.display());
    }

    let mut violations = Vec::new();
    for rel_dir in SOURCE_DIRS {
        let dir = root.join(rel_dir);
        if dir.is_dir() {
            scan_rs_dir(root, &dir, &mut violations)?;
        }
    }
    if !violations.is_empty() {
        bail!("found forbidden macOS private API references in source:\n{}", violations.join("\n"));
    }
    Ok(())
}

/// Checks a compiled desktop binary for embedded forbidden private selector or class names.
pub fn verify_binary(binary: &Path) -> Result<()> {
    let bytes = fs::read(binary).with_context(|| format!("reading binary {}", binary.display()))?;
    let hits = scan_binary_bytes(&bytes);
    if !hits.is_empty() {
        bail!("binary {} references forbidden macOS private API symbol(s): {}", binary.display(), hits.join(", "));
    }
    Ok(())
}

fn verify_manifest_patch(root: &Path) -> Result<()> {
    let manifest_path = root.join("Cargo.toml");
    let manifest = fs::read_to_string(&manifest_path).with_context(|| format!("reading {}", manifest_path.display()))?;
    let doc = toml_span::parse(&manifest).with_context(|| format!("parsing {}", manifest_path.display()))?;
    let actual = doc.pointer("/patch/crates-io/gpui_platform_macos/path").and_then(toml_span::Value::as_str);
    if actual != Some(PATCH_PATH) {
        bail!("Cargo.toml must patch `gpui_platform_macos` via `[patch.crates-io]` (`path = \"{PATCH_PATH}\"`), found: {actual:?}");
    }
    Ok(())
}

fn scan_rs_dir(root: &Path, dir: &Path, violations: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            scan_rs_dir(root, &path, violations)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let content = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
            let rel = path.strip_prefix(root).unwrap_or(&path);
            for (lineno, line) in content.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                for sym in FORBIDDEN_PRIVATE_SYMBOLS {
                    if code.contains(sym) {
                        violations.push(format!("  {}:{}: `{sym}`", rel.display(), lineno + 1));
                    }
                }
            }
        }
    }
    Ok(())
}

fn scan_binary_bytes(bytes: &[u8]) -> Vec<&'static str> {
    FORBIDDEN_PRIVATE_SYMBOLS.iter().copied().filter(|sym| bytes.windows(sym.len()).any(|window| window == sym.as_bytes())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repo_passes_private_api_source_guard() {
        let root = crate::repo_root();
        verify_sources(&root).unwrap();
    }

    #[test]
    fn binary_byte_scanner_catches_forbidden_symbols() {
        assert!(scan_binary_bytes(b"clean binary bytes").is_empty());
        assert_eq!(
            scan_binary_bytes(b"__TEXT\0_opaqueRectForWindowMoveWhenInTitlebar\0CAChameleonLayer\0"),
            vec!["_opaqueRectForWindowMoveWhenInTitlebar", "CAChameleonLayer"]
        );
    }
}
