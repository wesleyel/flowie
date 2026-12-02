// - Record the commit hash for the About panel (release builds only; dev shows "dev").
// - Embed every SVG in assets/icons (Lucide, ISC license) as `icons/<name>.svg`.
// - Embed every locales/<code>.json (English first: the source and fallback).
use std::fmt::Write;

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

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .expect("assets/icons")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".svg"))
        .collect();
    names.sort();
    let mut src = String::from("pub static ICONS: &[(&str, &[u8])] = &[\n");
    for n in &names {
        let path = dir.join(n);
        writeln!(src, "    (\"icons/{n}\", include_bytes!({:?})),", path.to_string_lossy()).unwrap();
    }
    src.push_str("];\n");
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("icons.rs");
    std::fs::write(out, src).unwrap();

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut codes: Vec<String> = std::fs::read_dir(&dir)
        .expect("locales")
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".json").map(String::from))
        .collect();
    codes.sort_by_key(|c| (c != "en", c.clone()));
    assert_eq!(codes.first().map(String::as_str), Some("en"), "locales/en.json is required");
    let mut src = String::from("pub static LOCALES: &[(&str, &str)] = &[\n");
    for c in &codes {
        let path = dir.join(format!("{c}.json"));
        writeln!(src, "    (\"{c}\", include_str!({:?})),", path.to_string_lossy()).unwrap();
    }
    src.push_str("];\n");
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("locales.rs");
    std::fs::write(out, src).unwrap();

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
