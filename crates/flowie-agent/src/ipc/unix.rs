//! Unix half of the agent socket: a domain socket file guarded by a `flock`ed
//! lock file. `windows.rs` exposes the same items for named pipes.

use std::path::{Path, PathBuf};

use interprocess::local_socket::{prelude::*, ListenerOptions, Name};

use super::{hash_u32, wait_for_owner, Claim};

/// Socket file for the database at `db` (short path: Unix sockets allow ~100 bytes).
pub fn socket_path(db: &Path, container: Option<&Path>) -> PathBuf {
    // Screenshot builds: the script picks the socket.
    if super::shot_socket_enabled() {
        if let Ok(p) = std::env::var("FLOWIE_SHOT_SOCKET") {
            return PathBuf::from(p);
        }
    }
    // SAFETY: getuid has no preconditions and cannot fail.
    let uid = unsafe { libc::getuid() };
    let name = format!("flowie-{uid}-{:08x}.sock", hash_u32(db));
    // The sandbox can't use /tmp; its container has its own tmp.
    if let Some(data) = container {
        return data.join("tmp").join(name);
    }
    #[cfg(not(target_os = "macos"))]
    if let Some(dir) = runtime_dir(uid, &name, std::env::var_os("XDG_RUNTIME_DIR")) {
        return dir.join(name);
    }
    PathBuf::from("/tmp").join(name)
}

/// Linux and the other Unix desktops: the user's own runtime folder rather than the shared
/// `/tmp`. That is `$XDG_RUNTIME_DIR`, else `/run/user/<uid>` (what it normally names), so
/// the app and a `flowie mcp` started without the variable still meet at the same socket.
/// A candidate counts only if it is a folder this user owns and leaves the socket's path
/// short enough; with neither, the socket stays in `/tmp`.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn runtime_dir(uid: u32, name: &str, xdg_runtime_dir: Option<std::ffi::OsString>) -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    // A Unix socket's path is limited to 108 bytes on Linux, 104 on the BSDs.
    const MAX_SOCKET_PATH: usize = 100;
    let from_env = xdg_runtime_dir.filter(|d| !d.is_empty()).map(PathBuf::from);
    from_env.into_iter().chain([PathBuf::from(format!("/run/user/{uid}"))]).find(|dir| {
        dir.is_absolute()
            && dir.join(name).as_os_str().len() <= MAX_SOCKET_PATH
            && std::fs::metadata(dir).is_ok_and(|m| m.is_dir() && m.uid() == uid)
    })
}

/// The socket's name for the database at `db`.
pub fn socket_name(db: &Path, container: Option<&Path>) -> Result<Name<'static>, String> {
    use interprocess::local_socket::GenericFilePath;
    socket_path(db, container).to_fs_name::<GenericFilePath>().map(|n| n.into_owned()).map_err(|e| e.to_string())
}

/// The socket this process listens on. It also holds the database's lock
/// file, which keeps other launches out until this process exits.
pub struct Listener {
    pub(crate) inner: interprocess::local_socket::Listener,
    path: PathBuf,
    _lock: std::fs::File,
}

impl Listener {
    /// Remove the socket file. The lock file stays: removing it would race a new launch.
    pub fn socket_cleanup(&self) -> impl Fn() + 'static {
        let path = self.path.clone();
        move || {
            let _ = std::fs::remove_file(&path);
        }
    }

    /// Remove the socket and lock files (tests only; a real run leaves the lock).
    #[cfg(any(test, feature = "test-support"))]
    pub fn remove_files(&self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(self.path.with_extension("lock"));
    }
}

/// An exclusive `flock` on `<socket>.lock` decides ownership without
/// races; the owner then replaces whatever socket file a crashed run left.
pub fn claim_name(db: &Path, name: Name<'static>, container: Option<&Path>, handoff: bool) -> Claim {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    let path = socket_path(db, container);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        // /tmp is shared: never follow a link someone else planted there.
        .custom_flags(libc::O_NOFOLLOW)
        .open(path.with_extension("lock"));
    let lock = match lock {
        Ok(f) => f,
        Err(e) => return Claim::Unavailable(format!("lock file: {e}")),
    };
    // SAFETY: the descriptor is open for the duration of the call.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return if handoff { wait_for_owner(name) } else { Claim::Unresponsive };
    }
    // A Flowie from before the lock file may still be serving the socket.
    if let Ok(s) = LocalSocketStream::connect(name.clone()) {
        return Claim::Running(s);
    }
    match ListenerOptions::new().name(name).try_overwrite(true).create_sync() {
        Ok(inner) => {
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            Claim::Owner(Listener { inner, path, _lock: lock })
        }
        Err(e) => Claim::Unavailable(e.to_string()),
    }
}

/// Wake readers and writers when the notebook closes or its permissions change.
pub fn disconnect(stream: &LocalSocketStream) {
    let LocalSocketStream::UdSocket(socket) = stream;
    let _ = socket.inner().shutdown(std::net::Shutdown::Both);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_dir_takes_an_owned_folder_and_skips_bad_ones() {
        // SAFETY: getuid has no preconditions and cannot fail.
        let uid = unsafe { libc::getuid() };
        let name = "flowie-test.sock";
        let mine = std::env::temp_dir().join(format!("flowie-runtime-{}", std::process::id()));
        std::fs::create_dir_all(&mine).unwrap();
        let mine = mine.canonicalize().unwrap();
        let chosen = runtime_dir(uid, name, Some(mine.clone().into()));
        // A long temp folder is skipped for the socket's length limit; it's ours otherwise.
        if mine.join(name).as_os_str().len() <= 100 {
            assert_eq!(chosen.as_deref(), Some(mine.as_path()));
        }
        for bad in ["relative/dir", "/nonexistent/flowie-runtime", ""] {
            assert_ne!(runtime_dir(uid, name, Some(bad.into())), Some(bad.into()), "{bad:?}");
        }
        let long = mine.join("x".repeat(100));
        std::fs::create_dir_all(&long).unwrap();
        assert_ne!(runtime_dir(uid, name, Some(long.clone().into())), Some(long));
        std::fs::remove_dir_all(&mine).unwrap();
    }
}
