//! Layering and dependency-boundary constraints for `flowie-ui` and its
//! standalone consumer surface.
//!
//! Enforces that:
//! - `flowie-ui` stays a pure GPUI UI crate with no `app-host` feature and zero
//!   dependencies on domain, persistence, sync, or host/runtime crates;
//! - all of `crates/flowie-ui/src` (`components`, `ui`, `text`, `platform`, `config`,
//!   and top-level modules) has zero references to `flowie_core`, `flowie_doc`,
//!   `flowie_sync`, `sqlite`, `app-host`, `ConfigStore`, `AppConfig`, `SyncConfig`,
//!   `MacroSpec`, `SettingsTabId`, `FLOWIE_THEME`, or `FLOWIE_DB`;
//! - `tests/standalone_consumer/` uses only `flowie_ui` and `gpui`.

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DepSection {
    Normal,
    Dev,
    Build,
    Other,
}

#[derive(Debug, Clone)]
struct ManifestDep {
    section: DepSection,
    name: String,
}

fn manifest_dependencies(manifest: &str) -> Vec<ManifestDep> {
    let mut found = Vec::new();
    let mut section = DepSection::Other;
    for line in manifest.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            let table = t.trim_matches(|c| c == '[' || c == ']');
            section = if table == "dependencies" || (table.starts_with("target.") && table.ends_with(".dependencies")) {
                DepSection::Normal
            } else if table == "dev-dependencies" || (table.starts_with("target.") && table.ends_with(".dev-dependencies")) {
                DepSection::Dev
            } else if table == "build-dependencies" || (table.starts_with("target.") && table.ends_with(".build-dependencies")) {
                DepSection::Build
            } else {
                DepSection::Other
            };
        } else if matches!(section, DepSection::Normal | DepSection::Dev | DepSection::Build) && !t.starts_with('#') && t.contains('=') {
            let name: String = t.chars().take_while(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect();
            if !name.is_empty() {
                found.push(ManifestDep { section, name });
            }
        }
    }
    found
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Returns non-comment lines across the file (including unit tests, since `flowie-ui` has
/// no domain/DB/sync dependencies anywhere).
fn non_comment_lines(source: &str) -> Vec<(usize, &str)> {
    source.lines().enumerate().filter_map(|(idx, line)| (!line.trim().starts_with("//")).then_some((idx + 1, line))).collect()
}

/// Returns non-comment production lines outside `#[cfg(test)]` modules.
fn non_test_code_lines(source: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut in_cfg_test = false;
    let mut test_brace_depth: usize = 0;

    for (idx, line) in source.lines().enumerate() {
        let trimmed = line.trim();
        if !in_cfg_test {
            if trimmed.starts_with("#[cfg(test)]") {
                in_cfg_test = true;
                test_brace_depth = 0;
                continue;
            }
            if trimmed.starts_with("//") {
                continue;
            }
            out.push((idx + 1, line));
        } else {
            test_brace_depth += line.matches('{').count();
            test_brace_depth = test_brace_depth.saturating_sub(line.matches('}').count());
            if test_brace_depth == 0 && line.contains('}') {
                in_cfg_test = false;
            }
        }
    }
    out
}

fn contains_ident(line: &str, ident: &str) -> bool {
    let mut search = line;
    while let Some(pos) = search.find(ident) {
        let before_ok = pos == 0 || !search[..pos].chars().next_back().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        let after = &search[pos + ident.len()..];
        let after_ok = after.chars().next().is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_');
        if before_ok && after_ok {
            return true;
        }
        search = &search[pos + ident.len()..];
    }
    false
}

#[test]
fn flowie_ui_manifest_forbids_domain_db_sync_and_app_host() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let deps = manifest_dependencies(&manifest);

    // Higher-layer, host-runtime, domain, persistence, and sync crates must never enter flowie-ui.
    const FORBIDDEN_ALL: &[&str] = &[
        "flowie-core",
        "flowie-doc",
        "flowie-sync",
        "sqlite-wasm-rs",
        "rusqlite",
        "libsqlite3-sys",
        "midrank",
        "treeloom",
        "flowie-app",
        "flowie-debug",
        "flowie-editor",
        "flowie-cloudkit",
        "flowie-server",
        "flowie-ffi",
        "flowie-wasm",
        "flowie-bench-support",
        "gpui_platform",
        "gpui_web",
        "interprocess",
        "tokio",
        "axum",
        "uuid",
    ];
    let mut violations = Vec::new();
    for dep in &deps {
        if FORBIDDEN_ALL.contains(&dep.name.as_str()) {
            violations.push(format!("{:?}: forbidden dependency `{}`", dep.section, dep.name));
        }
    }

    assert!(!manifest.contains("app-host"), "flowie-ui/Cargo.toml must not define or reference `app-host`");

    let crates_dir = root.parent().unwrap();
    let workspace_manifest = fs::read_to_string(crates_dir.parent().unwrap().join("Cargo.toml")).unwrap();
    assert!(!workspace_manifest.contains("app-host"), "root Cargo.toml must not reference `app-host`");
    let mut in_workspace_deps = false;
    for line in workspace_manifest.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_workspace_deps = t == "[workspace.dependencies]";
        } else if in_workspace_deps && !t.starts_with('#') && t.contains('=') {
            let dep_name: String = t.chars().take_while(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect();
            assert_ne!(dep_name, "flowie-ui", "root Cargo.toml must not declare `flowie-ui` in [workspace.dependencies]");
        }
    }
    for consumer in ["flowie-app", "flowie-debug"] {
        let m = fs::read_to_string(crates_dir.join(consumer).join("Cargo.toml")).unwrap();
        assert!(!m.contains("app-host"), "{consumer}/Cargo.toml must not enable `app-host`");
    }

    assert!(violations.is_empty(), "flowie-ui manifest violations:\n{}", violations.join("\n"));
}

#[test]
fn flowie_ui_src_stays_pure_with_zero_domain_db_sync_or_host_refs() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for required_dir in ["components", "ui", "text", "platform", "config"] {
        assert!(src.join(required_dir).is_dir(), "expected src/{required_dir} directory");
    }

    let mut files = Vec::new();
    collect_rs_files(&src, &mut files);
    files.sort();

    const FORBIDDEN_IDENTS: &[&str] = &[
        "flowie_core",
        "flowie_doc",
        "flowie_sync",
        "flowie_app",
        "flowie_editor",
        "flowie_debug",
        "flowie_cloudkit",
        "flowie_server",
        "flowie_ffi",
        "flowie_wasm",
        "sqlite_wasm_rs",
        "rusqlite",
        "libsqlite3_sys",
        "midrank",
        "treeloom",
        "ConfigStore",
        "ConfigEvent",
        "GlobalConfig",
        "AppConfig",
        "SyncConfig",
        "AgentMode",
        "AgentFolder",
        "Author",
        "CloseAction",
        "CloseDecision",
        "decide_close",
        "ParagraphEnter",
        "has_shortcut_overrides",
        "shortcut_overrides_map",
        "default_quick_capture_hotkey",
        "KeybindingRule",
        "TriggerChord",
        "CommandCapability",
        "CommandUndoPolicy",
        "MacroErrorPolicy",
        "UndoGroupPolicy",
        "MacroStep",
        "MacroSpec",
        "ScriptInvocation",
        "MouseNavButton",
        "ContextLayer",
        "WhenExpr",
        "ContextSnapshot",
        "CommandState",
        "SettingsTabId",
        "CommandArgs",
        "FLOWIE_DB",
        "FLOWIE_THEME",
    ];
    const FORBIDDEN_PROD_HOST_TYPES: &[&str] = &["DocumentSession", "AppShell", "PageHost", "Workspace"];
    const FORBIDDEN_SUBSTRINGS: &[&str] = &["app-host", "app_host", "sqlite", "FLOWIE_DB", "FLOWIE_THEME"];

    let mut violations = Vec::new();
    for path in files {
        let rel = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        let content = fs::read_to_string(&path).unwrap();
        for (lineno, line) in non_comment_lines(&content) {
            let lower = line.to_ascii_lowercase();
            for sub in FORBIDDEN_SUBSTRINGS {
                if lower.contains(&sub.to_ascii_lowercase()) {
                    violations.push(format!("{rel}:{lineno}: forbidden `{sub}` reference"));
                }
            }
            for sym in FORBIDDEN_IDENTS {
                if contains_ident(line, sym) {
                    violations.push(format!("{rel}:{lineno}: forbidden reference `{sym}`"));
                }
            }
        }
        for (lineno, line) in non_test_code_lines(&content) {
            for sym in FORBIDDEN_PROD_HOST_TYPES {
                if contains_ident(line, sym) {
                    violations.push(format!("{rel}:{lineno}: forbidden host type `{sym}`"));
                }
            }
        }
    }

    assert!(violations.is_empty(), "flowie-ui/src purity violations:\n{}", violations.join("\n"));
}

#[test]
fn flowie_ui_image_stays_display_only_without_tree_ops() {
    let image_rs = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/image.rs")).unwrap();
    const FORBIDDEN_IN_IMAGE: &[&str] = &["Tree", "NodeId", "BlockKind", "BlobInfo", "image_slot_for", "insert_image_nodes"];
    let mut violations = Vec::new();
    for (lineno, line) in non_comment_lines(&image_rs) {
        for sym in FORBIDDEN_IN_IMAGE {
            if contains_ident(line, sym) {
                violations.push(format!("src/image.rs:{lineno}: forbidden domain/tree symbol `{sym}`"));
            }
        }
    }
    assert!(violations.is_empty(), "flowie-ui image.rs must stay purely display-only:\n{}", violations.join("\n"));
}

#[test]
fn flowie_ui_command_schema_stays_free_of_domain_and_overlay_state() {
    let schema_rs = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/command_schema.rs")).unwrap();
    const FORBIDDEN_IN_SCHEMA: &[&str] = &["Tree", "NodeId", "OverlayRequest", "PaletteRequest", "FormatMenuAllowsFormatting"];
    let mut violations = Vec::new();
    for (lineno, line) in non_comment_lines(&schema_rs) {
        for sym in FORBIDDEN_IN_SCHEMA {
            if contains_ident(line, sym) {
                violations.push(format!("src/command_schema.rs:{lineno}: forbidden domain/host symbol `{sym}`"));
            }
        }
    }
    assert!(violations.is_empty(), "flowie-ui command_schema.rs violations:\n{}", violations.join("\n"));
}

#[test]
fn flowie_ui_config_and_text_stay_free_of_tree_and_node_ids() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs_files(&src.join("config"), &mut files);
    collect_rs_files(&src.join("text"), &mut files);
    files.sort();
    const FORBIDDEN: &[&str] = &["Tree", "NodeId"];
    let mut violations = Vec::new();
    for path in files {
        let rel = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        let content = fs::read_to_string(&path).unwrap();
        for (lineno, line) in non_comment_lines(&content) {
            for sym in FORBIDDEN {
                if contains_ident(line, sym) {
                    violations.push(format!("{rel}:{lineno}: forbidden domain symbol `{sym}`"));
                }
            }
        }
    }
    assert!(violations.is_empty(), "flowie-ui config/text violations:\n{}", violations.join("\n"));
}

#[test]
fn consumer_tests_import_only_ui_and_gpui() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let consumer_dir = manifest_dir.join("tests/standalone_consumer");
    assert!(consumer_dir.is_dir(), "expected tests/standalone_consumer directory");
    let mut files = Vec::new();
    collect_rs_files(&consumer_dir, &mut files);
    files.sort();
    assert!(!files.is_empty(), "expected at least one .rs file in tests/standalone_consumer");

    const FORBIDDEN_IN_CONSUMER: &[&str] = &[
        "flowie_core",
        "flowie_doc",
        "flowie_sync",
        "flowie_app",
        "flowie_editor",
        "flowie_debug",
        "rusqlite",
        "sqlite_wasm_rs",
        "midrank",
        "treeloom",
        "DocumentSession",
        "Workspace",
        "AppShell",
        "install_platform",
        "AppConfig",
        "SyncConfig",
        "AgentMode",
        "AgentFolder",
        "CloseAction",
        "CloseDecision",
        "ParagraphEnter",
        "KeybindingRule",
        "TriggerChord",
        "CommandCapability",
        "CommandUndoPolicy",
        "MacroErrorPolicy",
        "UndoGroupPolicy",
        "MacroStep",
        "MacroSpec",
        "ScriptInvocation",
        "MouseNavButton",
        "ContextLayer",
        "WhenExpr",
        "ContextSnapshot",
        "CommandState",
        "SettingsTabId",
        "CommandArgs",
    ];
    let mut violations = Vec::new();
    for path in files {
        let rel = path.strip_prefix(manifest_dir).unwrap().to_string_lossy().replace('\\', "/");
        let test_src = fs::read_to_string(&path).unwrap();
        for (lineno, line) in non_comment_lines(&test_src) {
            if line.contains("app-host") {
                violations.push(format!("{rel}:{lineno}: forbidden `app-host` reference"));
            }
            for sym in FORBIDDEN_IN_CONSUMER {
                if contains_ident(line, sym) {
                    violations.push(format!("{rel}:{lineno}: forbidden symbol `{sym}`"));
                }
            }
        }
    }
    assert!(violations.is_empty(), "standalone consumer tests must only use flowie_ui + gpui:\n{}", violations.join("\n"));
}
