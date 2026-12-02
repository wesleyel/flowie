// - Record the commit hash for the About panel (release builds only; dev shows "dev").
// - Windows: embed the app icon and version resources.
fn repo_query(args: &[&str]) -> Option<String> {
    let o = std::process::Command::new("git").args(args).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn main() {
    // Dev builds don't look at the repository, so a commit never invalidates this crate (the
    // About panel and the feedback mail fall back to "dev"). Release builds, or
    // FLOWIE_EMBED_GIT=1, embed the hash.
    println!("cargo:rerun-if-env-changed=FLOWIE_EMBED_GIT");
    let embed =
        std::env::var("PROFILE").as_deref() == Ok("release") || std::env::var("FLOWIE_EMBED_GIT").is_ok_and(|v| !v.is_empty() && v != "0");
    if embed {
        if let Some(hash) = repo_query(&["rev-parse", "--short", "HEAD"]) {
            println!("cargo:rustc-env=FLOWIE_COMMIT={hash}");
        }
        // `--git-path` resolves the real location, also in a worktree where `.git` is a file.
        for p in ["HEAD", "refs/heads"] {
            if let Some(path) = repo_query(&["rev-parse", "--git-path", p]) {
                println!("cargo:rerun-if-changed={path}");
            }
        }
    }
    // flowie-cloudkit's Swift code needs the Swift runtime, which macOS keeps in /usr/lib/swift.
    // A dependency's link arguments don't reach this binary, so the search path is set here.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    }

    #[cfg(target_os = "windows")]
    {
        let ico = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/AppIcon.ico");
        println!("cargo:rerun-if-changed={}", ico.display());
        let mut res = winresource::WindowsResource::new();
        // GPUI's Windows backend loads resource ID 1 via LoadImageW(..., PCWSTR(1 as _), IMAGE_ICON, ...).
        res.set_icon_with_id(&ico.to_string_lossy(), "1");
        res.set("ProductName", "Flowie");
        res.set("FileDescription", "Flowie — a fast outliner for thinking in lists");
        res.compile().expect("embed Windows resources");
    }
}
