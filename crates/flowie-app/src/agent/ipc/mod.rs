//! Preserve the GPUI app's sandbox and debug socket configuration.
use std::path::Path;

pub use flowie_agent::ipc::{call, enable_shot_socket, Claim, Listener};
use flowie_ui::platform::desktop::sandbox_container;

pub fn socket_name(db: &Path) -> Result<interprocess::local_socket::Name<'static>, String> {
    flowie_agent::ipc::socket_name(db, sandbox_container().as_deref())
}

pub fn claim(db: &Path) -> Claim {
    flowie_agent::ipc::claim(db, sandbox_container().as_deref())
}
