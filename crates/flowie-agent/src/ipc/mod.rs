//! The local socket that belongs to the Flowie instance holding a database:
//! a Unix domain socket (owner-only, in `/tmp`, the sandbox's tmp or, on
//! Linux, the user's runtime folder) or a named pipe on Windows. Claiming it is also how Flowie stays a single
//! instance per database: a second launch finds the first one here and
//! hands over instead of opening the same database twice.
//!
//! What differs between the two lives in `unix.rs` and `windows.rs`: the socket's
//! name, how ownership is decided (`claim_name`), and the [`Listener`] with its cleanup.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use interprocess::local_socket::{prelude::*, Name};
use serde_json::{json, Value};

#[cfg(unix)]
#[path = "unix.rs"]
mod host;
#[cfg(windows)]
#[path = "windows.rs"]
mod host;

pub use host::{disconnect, socket_name, Listener};

impl Listener {
    pub fn inner(&self) -> &interprocess::local_socket::Listener {
        &self.inner
    }
}

static ALLOW_SHOT_SOCKET: AtomicBool = AtomicBool::new(false);

/// Allow `FLOWIE_SHOT_SOCKET` to override the socket path (installed by `flowie-debug`).
pub fn enable_shot_socket() {
    ALLOW_SHOT_SOCKET.store(true, Ordering::Relaxed);
}

pub(crate) fn shot_socket_enabled() -> bool {
    ALLOW_SHOT_SOCKET.load(Ordering::Relaxed)
}

/// How long a second launch waits for the instance that holds the database
/// to answer (it may still be starting).
const OWNER_WAIT: Duration = Duration::from_secs(10);

fn hash_u32(v: impl std::hash::Hash) -> u32 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish() as u32
}

/// What a launch finds at the database's socket.
pub enum Claim {
    /// Nobody else has the database open; this process now owns the socket.
    Owner(Listener),
    /// Another Flowie has the database open and answers on this connection.
    Running(LocalSocketStream),
    /// Another Flowie has the database open but doesn't answer.
    Unresponsive,
    /// The socket can't be set up here (e.g. an unwritable temp folder):
    /// run on your own, without the agent interface.
    Unavailable(String),
}

/// Claim the socket for the database at `db`, or find who holds it.
pub fn claim(db: &Path, container: Option<&Path>) -> Claim {
    bind(db, container, true)
}

/// A host with its own document lease needs only the listener. Never wait
/// on the UI thread for a hand-off to a different process.
pub fn listen(db: &Path, container: Option<&Path>) -> Result<Listener, String> {
    match bind(db, container, false) {
        Claim::Owner(listener) => Ok(listener),
        Claim::Unavailable(reason) => Err(reason),
        _ => Err("This notebook already has a running MCP server.".into()),
    }
}

fn bind(db: &Path, container: Option<&Path>, handoff: bool) -> Claim {
    let name = match socket_name(db, container) {
        Ok(n) => n,
        Err(e) => return Claim::Unavailable(e),
    };
    host::claim_name(db, name, container, handoff)
}

/// The database is taken: connect to its owner, which may still be binding
/// or may have every pipe instance busy for a moment.
fn wait_for_owner(name: Name<'static>) -> Claim {
    let deadline = Instant::now() + OWNER_WAIT;
    loop {
        if let Ok(s) = LocalSocketStream::connect(name.clone()) {
            return Claim::Running(s);
        }
        if Instant::now() >= deadline {
            return Claim::Unresponsive;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Send one request on `stream` and wait for its answer.
pub fn call(stream: &LocalSocketStream, method: &str, params: Value) -> Result<String, String> {
    let mut w = stream;
    let req = json!({"id": 0, "method": method, "params": params});
    writeln!(w, "{req}").and_then(|_| w.flush()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).map_err(|e| e.to_string())?;
    let resp: Value = serde_json::from_str(&line).map_err(|e| format!("bad answer: {e}"))?;
    match (resp.get("result"), resp.get("error")) {
        (Some(r), _) => Ok(r.as_str().unwrap_or_default().to_string()),
        (_, Some(e)) => Err(e.as_str().unwrap_or("error").to_string()),
        _ => Err("bad answer".into()),
    }
}
