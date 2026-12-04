//! Reading files from a folder the user picked, across launches. The App Store build is
//! sandboxed: it may read the folder only while the open panel's grant lasts, so it keeps a
//! security-scoped bookmark and reopens the folder through it. Other builds keep the path.

use std::io::Read;
use std::path::{Path, PathBuf};

/// What to save after the user picks `folder` in an open panel: a bookmark to reopen it
/// later, empty where none is needed or macOS wouldn't make one (outside the sandbox).
pub fn bookmark(folder: &Path) -> Vec<u8> {
    #[cfg(target_os = "macos")]
    {
        mac::bookmark(folder).unwrap_or_default()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = folder;
        Vec::new()
    }
}

/// Read the regular file at `path` (absolute, or relative to `folder`) if it lies inside
/// `folder` once symlinks and `..` are resolved, and is at most `max` bytes. `bookmark`
/// is what [`bookmark`] saved for the folder. Blocks: call it off the UI thread.
pub fn read_file_in(folder: &Path, bookmark: &[u8], path: &str, max: usize) -> Result<Vec<u8>, String> {
    #[cfg(target_os = "macos")]
    let _scope = mac::Scope::open(bookmark);
    #[cfg(not(target_os = "macos"))]
    let _ = bookmark;
    // A denied read means the grant is gone (the bookmark went stale, or the folder moved or
    // lost its permissions), not that the agent asked for the wrong file: say how to fix it.
    let lost = || {
        format!(
            "Flowie can no longer read the image folder {}. The user can choose it again in Flowie → Settings → Agent → Image folder.",
            folder.display()
        )
    };
    let io = |e: std::io::Error| if e.kind() == std::io::ErrorKind::PermissionDenied { lost() } else { format!("{path}: {e}") };
    let root = folder.canonicalize().map_err(|_| lost())?;
    let wanted = Path::new(path);
    let wanted: PathBuf = if wanted.is_absolute() { wanted.into() } else { root.join(wanted) };
    let file = wanted.canonicalize().map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => lost(),
        _ => format!("there is no file at {path}"),
    })?;
    if !file.starts_with(&root) {
        return Err(format!("{path} is outside {}", root.display()));
    }
    let meta = std::fs::metadata(&file).map_err(io)?;
    if !meta.is_file() {
        return Err(format!("{path} is not a file"));
    }
    let too_large = || format!("{path} is larger than {} MB", max >> 20);
    if meta.len() > max as u64 {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    std::fs::File::open(&file).and_then(|f| f.take(max as u64 + 1).read_to_end(&mut bytes)).map_err(io)?;
    if bytes.len() > max {
        return Err(too_large());
    }
    Ok(bytes)
}

#[cfg(target_os = "macos")]
mod mac {
    use std::path::Path;

    use objc2::rc::Retained;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSData, NSString, NSURLBookmarkCreationOptions, NSURLBookmarkResolutionOptions, NSURL};

    pub fn bookmark(folder: &Path) -> Option<Vec<u8>> {
        let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(folder.to_str()?), true);
        let options = NSURLBookmarkCreationOptions::WithSecurityScope | NSURLBookmarkCreationOptions::SecurityScopeAllowOnlyReadAccess;
        let data = url.bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(options, None, None).ok()?;
        Some(data.to_vec())
    }

    /// Access to a bookmarked folder, from opening until drop. Without a bookmark (or
    /// outside the sandbox) it does nothing, and plain file access decides.
    pub struct Scope(Option<Retained<NSURL>>);

    impl Scope {
        pub fn open(bookmark: &[u8]) -> Self {
            if bookmark.is_empty() {
                return Self(None);
            }
            let data = NSData::with_bytes(bookmark);
            let mut stale = Bool::NO;
            // SAFETY: `stale` is a valid pointer for the call.
            let url = unsafe {
                NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(
                    &data,
                    NSURLBookmarkResolutionOptions::WithSecurityScope | NSURLBookmarkResolutionOptions::WithoutUI,
                    None,
                    &mut stale,
                )
            };
            // SAFETY: balanced by `stopAccessingSecurityScopedResource` in `drop`.
            Self(url.ok().filter(|url| unsafe { url.startAccessingSecurityScopedResource() }))
        }
    }

    impl Drop for Scope {
        fn drop(&mut self) {
            if let Some(url) = &self.0 {
                // SAFETY: only reached after a successful `startAccessingSecurityScopedResource`.
                unsafe { url.stopAccessingSecurityScopedResource() };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::read_file_in;

    #[test]
    fn reads_only_regular_files_inside_the_folder() {
        let base = std::env::temp_dir().join(format!("flowie-folder-access-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("images");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("sub/a.png"), b"png").unwrap();
        std::fs::write(base.join("secret.png"), b"no").unwrap();
        let root_s = root.to_str().unwrap().to_string();

        assert_eq!(read_file_in(&root, &[], "sub/a.png", 1 << 20).unwrap(), b"png");
        assert_eq!(read_file_in(&root, &[], &format!("{root_s}/sub/a.png"), 1 << 20).unwrap(), b"png");
        assert!(read_file_in(&root, &[], "../secret.png", 1 << 20).unwrap_err().contains("outside"));
        assert!(read_file_in(&root, &[], base.join("secret.png").to_str().unwrap(), 1 << 20).is_err());
        assert!(read_file_in(&root, &[], "sub", 1 << 20).unwrap_err().contains("not a file"));
        assert!(read_file_in(&root, &[], "missing.png", 1 << 20).unwrap_err().contains("no file"));
        assert!(read_file_in(&root, &[], "sub/a.png", 2).unwrap_err().contains("larger"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(base.join("secret.png"), root.join("link.png")).unwrap();
            assert!(read_file_in(&root, &[], "link.png", 1 << 20).unwrap_err().contains("outside"));
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A read the OS refuses, as the sandbox does once a folder's grant is gone, and a folder
    /// that has moved away both ask for the folder to be chosen again.
    #[test]
    fn a_lost_folder_says_to_choose_it_again() {
        let base = std::env::temp_dir().join(format!("flowie-folder-lost-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let again = "choose it again in Flowie → Settings → Agent → Image folder";

        #[cfg(unix)]
        if unsafe { libc::geteuid() } != 0 {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(base.join("locked.png"), b"png").unwrap();
            std::fs::set_permissions(base.join("locked.png"), std::fs::Permissions::from_mode(0o000)).unwrap();
            assert!(read_file_in(&base, &[], "locked.png", 1 << 20).unwrap_err().contains(again));
        }
        let _ = std::fs::remove_dir_all(&base);
        assert!(read_file_in(&base, &[], "a.png", 1 << 20).unwrap_err().contains(again));
    }
}
