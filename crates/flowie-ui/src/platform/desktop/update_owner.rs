//! Package managers must never have their installed files replaced by Flowie's updater.
//! Direct DMG, ZIP, tarball and AppImage installs retain the in-app updater.

#[cfg(any(target_os = "macos", all(test, unix)))]
use std::path::Path;

pub(super) fn package_managed() -> bool {
    // Distributors that build from source can embed the opt-out. Launchers for binary
    // packages can set it; Windows/portable package installers can leave a sibling marker.
    if option_env!("FLOWIE_PACKAGE_MANAGED") == Some("1") || std::env::var("FLOWIE_PACKAGE_MANAGED").as_deref() == Ok("1") {
        return true;
    }
    #[cfg(target_os = "linux")]
    if std::path::Path::new("/.flatpak-info").is_file() || std::env::var_os("SNAP").is_some() {
        return true;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    #[cfg(target_os = "macos")]
    {
        exe.with_file_name("flowie.package-managed").is_file() || homebrew_owns_app(&exe)
    }
    #[cfg(not(target_os = "macos"))]
    {
        exe.with_file_name("flowie.package-managed").is_file()
    }
}

#[cfg(target_os = "macos")]
fn homebrew_owns_app(exe: &Path) -> bool {
    use std::path::PathBuf;

    let Some(app) = exe.ancestors().nth(3).filter(|app| app.extension().is_some_and(|extension| extension == "app")) else {
        return false;
    };
    let Ok(app) = app.canonicalize() else {
        return false;
    };
    let mut caskrooms = vec![PathBuf::from("/opt/homebrew/Caskroom"), PathBuf::from("/usr/local/Caskroom")];
    if let Some(room) = std::env::var_os("HOMEBREW_CASKROOM") {
        caskrooms.push(PathBuf::from(room));
    }
    if let Some(prefix) = std::env::var_os("HOMEBREW_PREFIX") {
        caskrooms.push(PathBuf::from(prefix).join("Caskroom"));
    }
    caskrooms.iter().any(|room| caskroom_owns_app(room, &app))
}

/// Homebrew's app artifact leaves a symlink from Caskroom/<token>/<version>/Flowie.app
/// to the exact installed .app. A cask receipt by itself is not evidence that this copy
/// is managed (for example, a separately downloaded app in another directory).
#[cfg(any(target_os = "macos", all(test, unix)))]
fn caskroom_owns_app(room: &Path, app: &Path) -> bool {
    ["flowie", "flowie@rc", "flowie@beta"].iter().any(|token| {
        std::fs::read_dir(room.join(token)).is_ok_and(|versions| {
            versions.flatten().any(|version| {
                let link = version.path().join("Flowie.app");
                link.is_symlink() && link.canonicalize().is_ok_and(|target| target == app)
            })
        })
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn cask_ownership_links_to_exact_app_and_both_tokens() {
        let temp = std::env::temp_dir().join(format!("flowie-cask-owner-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        let app = temp.join("Applications/Flowie.app");
        let manual_app = temp.join("Downloads/Flowie.app");
        fs::create_dir_all(&app).unwrap();
        fs::create_dir_all(&manual_app).unwrap();
        let app = app.canonicalize().unwrap();
        let manual_app = manual_app.canonicalize().unwrap();
        let room = temp.join("Caskroom");
        assert!(!caskroom_owns_app(&room, &app));
        for token in ["flowie", "flowie@rc", "flowie@beta"] {
            let version = room.join(token).join("1.3.0");
            fs::create_dir_all(&version).unwrap();
            std::os::unix::fs::symlink(&app, version.join("Flowie.app")).unwrap();
            assert!(caskroom_owns_app(&room, &app));
            assert!(!caskroom_owns_app(&room, &manual_app));
            fs::remove_dir_all(room.join(token)).unwrap();
        }
        assert!(!caskroom_owns_app(&room, &app));
        fs::remove_dir_all(temp).unwrap();
    }
}
