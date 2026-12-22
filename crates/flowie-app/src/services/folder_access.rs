//! Controlled file reads inside the user-selected agent image folder.

use std::path::Path;

/// Read the regular file at `path` (absolute, or relative to `folder`) if it lies inside
/// `folder` once symlinks and `..` are resolved, and is at most `max` bytes. `bookmark`
/// is what `folder_access::bookmark` saved for the folder. Blocks: call it off the UI thread.
pub fn read_file_in(folder: &Path, bookmark: &[u8], path: &str, max: usize) -> Result<Vec<u8>, String> {
    let _scope = flowie_ui::platform::desktop::folder_access::Scope::open(bookmark);
    flowie_agent::folder::read_file_in(folder, path, max)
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
