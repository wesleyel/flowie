use std::fs;
use std::path::Path;
use std::process::Command;

use xtask::TempDirGuard;

fn create_workspace(root: &Path, version: &str, icon_bytes: &[u8]) {
    fs::create_dir_all(root.join("xtask")).unwrap();
    fs::create_dir_all(root.join("crates/flowie-core")).unwrap();
    fs::create_dir_all(root.join("crates/flowie-app/src")).unwrap();
    fs::create_dir_all(root.join("assets")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        format!(
            "[workspace]\nmembers = [\"crates/flowie-core\", \"crates/flowie-app\", \"xtask\"]\n\n[workspace.package]\nversion = \"{version}\"\n"
        ),
    )
    .unwrap();
    fs::write(root.join("xtask/Cargo.toml"), "[package]\nname = \"xtask\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(root.join("crates/flowie-core/Cargo.toml"), "[package]\nname = \"flowie-core\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(root.join("crates/flowie-app/Cargo.toml"), "[package]\nname = \"flowie-app\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(root.join("assets/AppIcon.icns"), icon_bytes).unwrap();
}

#[test]
fn reused_xtask_binary_bundles_caller_workspace_assets_and_rejects_unrelated_dirs() {
    let tmp = TempDirGuard::new("flowie-xtask-bin-repo-root").unwrap();
    let ws_a = tmp.path.join("ws-a");
    let ws_b = tmp.path.join("ws-b");
    let unrelated = tmp.path.join("unrelated");
    let other_rust_ws = tmp.path.join("other-rust-ws");
    let out_a = tmp.path.join("out-a");
    let out_b = tmp.path.join("out-b");
    let out_unrelated = tmp.path.join("out-unrelated");

    create_workspace(&ws_a, "8.1.0", b"ICNS-WORKSPACE-A");
    create_workspace(&ws_b, "8.2.0", b"ICNS-WORKSPACE-B");
    fs::create_dir_all(&unrelated).unwrap();
    fs::create_dir_all(other_rust_ws.join("xtask")).unwrap();
    fs::write(other_rust_ws.join("Cargo.toml"), "[workspace]\nmembers = [\"xtask\"]\n").unwrap();
    fs::write(other_rust_ws.join("xtask/Cargo.toml"), "[package]\nname = \"xtask\"\nversion = \"0.1.0\"\n").unwrap();

    let dummy_bin = tmp.path.join("dummy-flowie");
    fs::write(&dummy_bin, b"#!/bin/sh\nexit 0\n").unwrap();
    xtask::set_mode(&dummy_bin, 0o755).unwrap();

    let xtask_bin = env!("CARGO_BIN_EXE_xtask");

    // 1. Run from workspace A root with CARGO_MANIFEST_DIR pointing elsewhere.
    let status_a = Command::new(xtask_bin)
        .args(["bundle-macos", dummy_bin.to_str().unwrap(), "Flowie", "flowie.spokey.cn", out_a.to_str().unwrap()])
        .current_dir(&ws_a)
        .env("CARGO_MANIFEST_DIR", ws_b.join("xtask"))
        .status()
        .unwrap();
    assert!(status_a.success(), "bundle-macos failed in ws-a");
    assert_eq!(fs::read(out_a.join("Flowie.app/Contents/Resources/AppIcon.icns")).unwrap(), b"ICNS-WORKSPACE-A");
    assert!(fs::read_to_string(out_a.join("Flowie.app/Contents/Info.plist")).unwrap().contains("<string>8.1.0</string>"));

    // 2. Reuse the exact same binary from a subdirectory of workspace B while CARGO_MANIFEST_DIR still points to A.
    let status_b = Command::new(xtask_bin)
        .args(["bundle-macos", dummy_bin.to_str().unwrap(), "Flowie", "flowie.spokey.cn", out_b.to_str().unwrap()])
        .current_dir(ws_b.join("crates/flowie-app/src"))
        .env("CARGO_MANIFEST_DIR", ws_a.join("xtask"))
        .status()
        .unwrap();
    assert!(status_b.success(), "bundle-macos failed in ws-b subdir");
    assert_eq!(fs::read(out_b.join("Flowie.app/Contents/Resources/AppIcon.icns")).unwrap(), b"ICNS-WORKSPACE-B");
    assert!(fs::read_to_string(out_b.join("Flowie.app/Contents/Info.plist")).unwrap().contains("<string>8.2.0</string>"));

    // 3. Running from an unrelated directory or unrelated Rust workspace must fail without bundling anything.
    for bad_dir in [&unrelated, &other_rust_ws] {
        let out = Command::new(xtask_bin)
            .args(["bundle-macos", dummy_bin.to_str().unwrap(), "Flowie", "flowie.spokey.cn", out_unrelated.to_str().unwrap()])
            .current_dir(bad_dir)
            .env("CARGO_MANIFEST_DIR", ws_a.join("xtask"))
            .output()
            .unwrap();
        assert!(!out.status.success(), "expected failure in {}", bad_dir.display());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("could not locate Flowie workspace root"), "unexpected stderr in {}: {stderr}", bad_dir.display());
        assert!(!out_unrelated.exists(), "should not create output in unrelated dir");
    }
}
