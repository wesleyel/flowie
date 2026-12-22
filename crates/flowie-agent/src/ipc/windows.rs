//! Windows half of the agent socket: a machine-wide named pipe. `unix.rs`
//! exposes the same items for domain sockets.

use std::path::Path;

use interprocess::local_socket::{prelude::*, ListenerOptions, Name};

use super::{hash_u32, wait_for_owner, Claim};

/// The socket's name for the database at `db`. Named pipes live in one
/// namespace for the whole machine, so the name carries the signed-in
/// account (domain and user) as well as the database.
pub fn socket_name(db: &Path, _container: Option<&Path>) -> Result<Name<'static>, String> {
    use interprocess::local_socket::GenericNamespaced;
    if super::shot_socket_enabled() {
        if let Ok(p) = std::env::var("FLOWIE_SHOT_SOCKET") {
            return p.to_ns_name::<GenericNamespaced>().map(|n| n.into_owned()).map_err(|e| e.to_string());
        }
    }
    let var = |k| std::env::var(k).unwrap_or_default();
    let account = format!("{}\\{}", var("USERDOMAIN"), var("USERNAME"));
    let name = format!("flowie-{:08x}-{:08x}.sock", hash_u32(account), hash_u32(db));
    name.to_ns_name::<GenericNamespaced>().map(|n| n.into_owned()).map_err(|e| e.to_string())
}

/// The pipe this process listens on.
pub struct Listener {
    pub(crate) inner: interprocess::local_socket::Listener,
}

impl Listener {
    /// A pipe leaves nothing behind to remove.
    pub fn socket_cleanup(&self) -> impl Fn() + 'static {
        || {}
    }

    /// Nothing to remove (tests only).
    #[cfg(any(test, feature = "test-support"))]
    pub fn remove_files(&self) {}
}

/// The first pipe instance is created with `FILE_FLAG_FIRST_PIPE_INSTANCE`,
/// so creating it fails with access denied while another process owns the name.
pub fn claim_name(_db: &Path, name: Name<'static>, _container: Option<&Path>, handoff: bool) -> Claim {
    match ListenerOptions::new().name(name.clone()).create_sync() {
        Ok(inner) => Claim::Owner(Listener { inner }),
        Err(e) if handoff && matches!(e.kind(), std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::AddrInUse) => {
            wait_for_owner(name)
        }
        Err(e) => Claim::Unavailable(e.to_string()),
    }
}

/// Named pipes have no receive timeout. Revoke the server end even if a
/// client is waiting at a partial frame or has stopped reading its reply.
pub fn disconnect(stream: &LocalSocketStream) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::{Pipes::DisconnectNamedPipe, IO::CancelIoEx};
    let LocalSocketStream::NamedPipe(socket) = stream;
    let pipe = socket.inner();
    let handle = pipe.as_raw_handle();
    // SAFETY: the borrowed server stream owns this valid handle for both
    // calls. Null requests cancellation of all outstanding IO on this end.
    unsafe {
        CancelIoEx(handle, std::ptr::null());
        DisconnectNamedPipe(handle);
    }
    // After revocation no buffered response should prolong the pipe lifetime.
    pipe.assume_flushed();
}
