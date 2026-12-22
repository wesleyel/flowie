//! Local stdio → private socket → Rune UI thread. A request always targets
//! the already open notebook. The bridge never opens a second SQLite writer.
use super::{Access, State, images, request};
use flowie_agent::{Reply, ipc, mcp};
use interprocess::local_socket::{ListenerNonblockingMode, prelude::*};
use rune::AppHandle;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const MAX_FRAME: usize = 10 * 1024 * 1024;
const MAX_CLIENTS: usize = 8;
const TIMEOUT: Duration = Duration::from_secs(30);

// Domain-separate the socket from GPUI. Preserve the file extension for
// custom database names and canonicalize so relative paths select the same UI.
fn endpoint(db: &Path) -> PathBuf {
    let db = db.canonicalize().unwrap_or_else(|_| db.to_owned());
    let mut name = db.into_os_string();
    name.push(".rune-mcp");
    name.into()
}

// The private handshake only asks the live, authorized notebook for
// instructions. The bridge never reads preferences or a database on disk.
// A closed or unavailable notebook can still advertise its public tools.
const INSTRUCTIONS: &str = "rune/user-instructions";

fn initialize(params: &Value, db: &Path) -> Value {
    let instructions = (|| {
        let name = ipc::socket_name(&endpoint(db), None).ok()?;
        let stream = LocalSocketStream::connect(name).ok()?;
        let _ = stream.set_recv_timeout(Some(Duration::from_secs(2)));
        ipc::call(&stream, INSTRUCTIONS, json!({})).ok()
    })();
    mcp::initialize_result(params, &mcp::compose_instructions(instructions.as_deref()))
}

pub(super) fn bridge(db: &Path) -> std::io::Result<()> {
    let mut link = mcp::Link::default();
    mcp::serve_stdio(
        std::io::stdin().lock(),
        std::io::stdout().lock(),
        |params| initialize(params, db),
        MAX_FRAME,
        |name, args| {
            link.call(name, args, || {
                let socket = ipc::socket_name(&endpoint(db), None)?;
                let stream = LocalSocketStream::connect(socket)
                    .map_err(|_| "Open this notebook in Flowie Rune and allow local MCP access in Settings.".to_string())?;
                let _ = stream.set_recv_timeout(Some(TIMEOUT + Duration::from_secs(5)));
                Ok(stream)
            })
        },
    )
}

pub(super) struct Server {
    active: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        // Only join the nonblocking listener. A client may still be reading
        // or waiting for the UI thread. Its old session is now invalid.
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

impl Server {
    pub(super) fn start(db: &Path, app: AppHandle<State>) -> Result<Self, String> {
        let listener = ipc::listen(&endpoint(db), None)?;
        let cleanup = listener.socket_cleanup();
        if let Err(e) = listener.inner().set_nonblocking(ListenerNonblockingMode::Accept) {
            cleanup();
            return Err(e.to_string());
        }
        let active = Arc::new(AtomicBool::new(true));
        let running = Arc::clone(&active);
        let cleanup_on_error = listener.socket_cleanup();
        let worker = thread::Builder::new()
            .name("Flowie MCP".into())
            .spawn(move || {
                let mut clients = Vec::<Arc<LocalSocketStream>>::new();
                while running.load(Ordering::Acquire) {
                    clients.retain(|stream| Arc::weak_count(stream) > 0);
                    match listener.inner().accept() {
                        Ok(stream) => {
                            if clients.len() >= MAX_CLIENTS {
                                continue;
                            }
                            let _ = stream.set_recv_timeout(Some(Duration::from_secs(300)));
                            let _ = stream.set_send_timeout(Some(TIMEOUT));
                            let stream = Arc::new(stream);
                            let peer = Peer(Arc::downgrade(&stream));
                            clients.push(stream);
                            let scope = Arc::clone(&running);
                            let handle = app.clone();
                            let _ = thread::Builder::new().name("Flowie MCP client".into()).spawn(move || {
                                serve(peer, &scope, &handle);
                            });
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => thread::park_timeout(Duration::from_millis(60)),
                    }
                }
                for stream in &clients {
                    ipc::disconnect(stream);
                }
                // Only an OS read/write can hold a strong reference here.
                // Never join a worker waiting for the UI or processing files.
                #[cfg(windows)]
                {
                    let deadline = Instant::now() + Duration::from_millis(50);
                    while clients.iter().any(|c| Arc::strong_count(c) > 1) && Instant::now() < deadline {
                        thread::yield_now();
                    }
                }
                drop(clients);
                cleanup();
            })
            .map_err(|e| {
                cleanup_on_error();
                e.to_string()
            })?;
        Ok(Self { active, worker: Some(worker) })
    }
}

/// The listener owns each connection. A worker awaiting a UI update must
/// release its socket so revoking access can free the endpoint immediately.
struct Peer(Weak<LocalSocketStream>);
impl Read for Peer {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        match self.0.upgrade() {
            Some(stream) => (&*stream).read(bytes),
            None => Ok(0),
        }
    }
}

fn serve(peer: Peer, active: &Arc<AtomicBool>, app: &AppHandle<State>) {
    let mut input = BufReader::new(peer);
    let mut line = Vec::new();
    while active.load(Ordering::Acquire) {
        line.clear();
        // Reject truncated and oversize frames without dispatching a prefix.
        if input.by_ref().take((MAX_FRAME + 2) as u64).read_until(b'\n', &mut line).is_err()
            || line.last() != Some(&b'\n')
            || line.len() > MAX_FRAME + 1
            || !active.load(Ordering::Acquire)
        {
            break;
        }
        let Ok(mut packet) = serde_json::from_slice::<Value>(&line) else { break };
        let Some(id) = packet.get_mut("id").map(Value::take) else { break };
        let args = packet.get_mut("params").map(Value::take).unwrap_or_else(|| json!({}));
        let Some(name) = packet["method"].as_str() else { break };
        let reply = dispatch(app, active, name, args);
        if !active.load(Ordering::Acquire) {
            break;
        }
        let packet = match reply {
            Ok(Reply::Plain(value)) => json!({"id":id, "result":value}),
            Ok(Reply::Content(blocks)) => json!({"id":id, "result":{"content":blocks}}),
            Err(error) => json!({"id":id, "error":error}),
        };
        let Ok(mut encoded) = serde_json::to_vec(&packet) else { break };
        encoded.push(b'\n');
        let Some(stream) = input.get_ref().0.upgrade() else { break };
        if !active.load(Ordering::Acquire) || (&*stream).write_all(&encoded).is_err() {
            break;
        }
    }
}

fn on_ui<T: Send + 'static>(
    app: &AppHandle<State>,
    active: &Arc<AtomicBool>,
    name: String,
    work: impl FnOnce(&mut State, &mut rune::Tx) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (send, reply) = mpsc::sync_channel(1);
    let scope = Arc::clone(active);
    let deadline = Instant::now() + TIMEOUT;
    app.update_if(move |state, tx| {
        if !scope.load(Ordering::Acquire) || Instant::now() >= deadline {
            let _ = send.send(Err("The active Flowie session changed.".into()));
            return false;
        }
        let result = Access::check(state, &name).and_then(|()| work(state, tx));
        let redraw = result.is_ok() && matches!(name.as_str(), "write" | "open" | "attach_image");
        let _ = send.send(result);
        redraw
    });
    reply.recv_timeout(TIMEOUT).map_err(|_| "No reply from Flowie. Check the outline before retrying.".to_string())?
}

fn dispatch(app: &AppHandle<State>, active: &Arc<AtomicBool>, name: &str, args: Value) -> Result<Reply, String> {
    if name == INSTRUCTIONS && args.as_object().is_some_and(serde_json::Map::is_empty) {
        return on_ui(app, active, name.to_owned(), |s, _| {
            Ok(Reply::Plain(mcp::normalized_agent_instructions(&s.prefs.agent.instructions).unwrap_or_default()))
        });
    }
    mcp::validate_call(name, &args)?;
    let method = name.to_string();
    if name == "read_image" {
        let (targets, opts) = on_ui(app, active, method, move |s, _| images::targets(s, &args))?;
        return flowie_agent::image_codec::build_read_image_blocks(&targets, opts).map(Reply::Content);
    }
    // Blocking IO and image decoding stay on this connection's worker.
    let (args, files) = if matches!(name, "write" | "attach_image") {
        let paths = images::requested(name, &args)?;
        if paths.is_empty() {
            (args, images::Files::default())
        } else {
            // Reject an invalid batch or stale revision before touching the
            // import folder. apply() checks again after blocking file IO.
            let batch = name == "write";
            let (args, source) = on_ui(app, active, method.clone(), move |s, _| {
                if batch {
                    flowie_agent::write::plan(&args, &s.doc.ws)?;
                }
                Ok((args, images::Source::new(s)?))
            })?;
            (args, source.prepare(paths, active)?)
        }
    } else {
        (args, images::Files::default())
    };
    on_ui(app, active, method.clone(), move |s, tx| request(s, &method, &args, files, tx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{agent, storage::Storage, tests::empty};
    use rune::{App, AppSpec, Env};

    #[test]
    fn local_stdio_to_rune_uses_the_live_session_and_shuts_down() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("共享笔记.sqlite");
        let (store, doc) = Storage::at(&path).unwrap();
        let size = (1000., 700.);
        let app = App::new(AppSpec::new("MCP test", size, empty, crate::view));
        let handle = app.handle();
        let mut rt = app.headless_runtime(size, Env::default());
        rt.state = State::new(store, doc, false);
        rt.state.app_handle = Some(handle);
        rt.state.prefs.agent.instructions = "  先阅读 Inbox。\nKeep the headings.  ".into();
        assert_eq!(initialize(&json!({}), &path)["instructions"], mcp::BUILTIN_INSTRUCTIONS);
        agent::configure(&mut rt.state, Access::ReadWrite, None);
        assert!(rt.state.agent.server.is_some(), "{:?}", rt.state.error);
        rt.frame(0.);
        let target = endpoint(&path);
        let notebook = path.clone();
        let client = thread::spawn(move || {
            let mut link = mcp::Link::default();
            let mut wire = Vec::new();
            let input = [
                json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
                json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"write","arguments":{"ops":[{"op":"create","markdown":"- 甲\n  - 乙"}]}}}),
                json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"read","arguments":{"depth":1}}})
            ].map(|v| v.to_string()).join("\n") + "\n";
            mcp::serve_stdio(
                input.as_bytes(),
                &mut wire,
                |p| initialize(p, &notebook),
                MAX_FRAME,
                |name, p| link.call(name, p, || LocalSocketStream::connect(ipc::socket_name(&target, None)?).map_err(|e| e.to_string())),
            )
            .unwrap();
            let packets: Vec<Value> = std::str::from_utf8(&wire).unwrap().lines().map(|raw| serde_json::from_str(raw).unwrap()).collect();
            assert_eq!(packets[0]["result"]["protocolVersion"], "2025-06-18");
            let instructions = packets[0]["result"]["instructions"].as_str().unwrap();
            assert!(instructions.starts_with(mcp::BUILTIN_INSTRUCTIONS));
            assert!(instructions.ends_with("先阅读 Inbox。\nKeep the headings."));
            for packet in &packets[1..] {
                assert_eq!(packet["result"]["isError"], false, "{packet}");
            }
            let rows: Value = serde_json::from_str(packets[2]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
            assert_eq!(rows["rows"][1]["text"], "乙");
            // Keep the stdio client open while the user changes permissions.
            link
        });
        let until = Instant::now() + Duration::from_secs(10);
        while !client.is_finished() {
            assert!(Instant::now() < until, "no response from local IPC");
            rt.frame(1. / 60.);
            thread::sleep(Duration::from_millis(5));
        }
        let mut link = client.join().unwrap();
        assert_eq!(rt.state.rows.len(), 2);
        assert_eq!(rt.state.rows[0].text, "甲");
        assert_eq!(rt.state.rows[1].depth, 1);
        agent::configure(&mut rt.state, Access::ReadOnly, None);
        assert!(rt.state.agent.server.is_some(), "{:?}", rt.state.error);
        let change = json!({"ops":[{"op":"create","markdown":"- forbidden"}]});
        assert!(link.call("write", change.clone(), || panic!("an old write must not be replayed")).is_err());
        let target = endpoint(&path);
        rt.state.prefs.agent.instructions = "只读规则".into();
        let check = thread::spawn(move || {
            let connect = || LocalSocketStream::connect(ipc::socket_name(&target, None)?).map_err(|e| e.to_string());
            let error = link.call("write", change, connect).unwrap_err();
            assert!(error.contains("read-only"), "{error}");
            let current = link.call("current", json!({}), connect).unwrap().into_text().unwrap();
            assert!(current.ends_with("User instructions:\n只读规则\n"));
            assert!(!current.contains("Keep the headings"));
            link
        });
        let until = Instant::now() + Duration::from_secs(10);
        while !check.is_finished() {
            assert!(Instant::now() < until, "permission change left the socket busy");
            rt.frame(1. / 60.);
            thread::sleep(Duration::from_millis(5));
        }
        let idle = check.join().unwrap();
        agent::configure(&mut rt.state, Access::Off, None);
        assert!(rt.state.agent.server.is_none());
        assert_eq!(initialize(&json!({}), &path)["instructions"], mcp::BUILTIN_INSTRUCTIONS);
        assert!(mcp::validate_call(INSTRUCTIONS, &json!({})).is_err());
        assert!(LocalSocketStream::connect(ipc::socket_name(&endpoint(&path), None).unwrap()).is_err());
        agent::configure(&mut rt.state, Access::ReadOnly, None);
        assert!(rt.state.agent.server.is_some(), "{:?}", rt.state.error);
        assert_eq!(rt.state.rows.len(), 2);
        drop(idle);
        rt.state.shutdown();
        drop(rt);
        let (_lease, mut reopened) = Storage::at(&path).unwrap();
        assert_eq!(reopened.page(None).unwrap()[1].text, "乙");
    }
}
