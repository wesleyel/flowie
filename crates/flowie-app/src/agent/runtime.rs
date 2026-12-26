use std::io::{BufRead, BufReader, Write};
use std::rc::Rc;
use std::time::Duration;

use futures::StreamExt;
use gpui::App;
use interprocess::local_socket::prelude::*;
use serde::Deserialize;
use serde_json::{json, Value};

pub use super::ipc::{claim, Claim, Listener};

/// Result of an agent request over the local IPC socket.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// Plain text reply (serialized as `"result": "..."` for backward compatibility).
    Plain(String),
    /// Structured MCP `content` blocks (serialized as `"result": {"content": [...]}`).
    Content(Vec<Value>),
}

impl Reply {
    pub fn into_text(self) -> Result<String, String> {
        match self {
            Reply::Plain(text) => Ok(text),
            Reply::Content(_) => Err("expected text reply, got structured content".into()),
        }
    }
}

/// Result produced off the UI thread by [`Prepare`].
pub enum Prepared {
    File(Vec<u8>),
    Reply(Reply),
}

#[derive(Debug, Deserialize)]
pub struct Request {
    #[serde(default)]
    pub id: Value,
    pub method: String,
    #[serde(default)]
    pub params: Value,
    /// A file the request names, read off the UI thread by [`Prepare`] before the handler runs.
    #[serde(skip)]
    pub file: Option<Vec<u8>>,
    /// A complete reply prepared off the UI thread by [`Prepare`] (e.g. `read_image`).
    #[serde(skip)]
    pub prepared_reply: Option<Reply>,
}

pub type Job = (Request, std::sync::mpsc::Sender<Result<Reply, String>>);

/// The app's own requests, which work whatever the agent mode: a second
/// launch sends `app.activate` to bring this window forward.
pub const APP_ACTIVATE: &str = "app.activate";
/// `app.open {path}`: a second launch hands over a share package to open.
pub const APP_OPEN: &str = "app.open";
/// `app.capture`: toggle the Quick Capture floating panel (`flowie --capture`).
pub const APP_CAPTURE: &str = "app.capture";

/// Hand over to the instance that already has the database open: bring its
/// window forward unless this launch was a background or `--capture` one.
pub fn hand_off(running: LocalSocketStream, background: bool, capture: bool, open: Option<&std::path::Path>) {
    let result = match open {
        Some(path) => super::ipc::call(&running, APP_OPEN, json!({ "path": path })),
        None if capture => super::ipc::call(&running, APP_CAPTURE, json!({})),
        None if background => return,
        None => super::ipc::call(&running, APP_ACTIVATE, json!({})),
    };
    if let Err(e) = result {
        eprintln!("flowie: the running Flowie did not come forward: {e}");
    }
}

/// Answers one request on the UI thread. The app supplies it, so this module stays
/// below the shell it drives.
pub type Handler = Rc<dyn Fn(&Request, &mut App) -> Result<Reply, String>>;

/// Blocking work a request needs before its handler, such as reading or encoding images:
/// run on the background executor, and its output populates `req.file` or `req.prepared_reply`.
pub type FileRead = Box<dyn FnOnce() -> Result<Prepared, String> + Send>;

/// Looks at a request on the UI thread and returns the [`FileRead`] it needs, if any.
pub type Prepare = Rc<dyn Fn(&Request, &mut App) -> Option<FileRead>>;

/// Answer requests on `listener` with `handler`, returning a job sender that additional
/// transports (such as the built-in MCP HTTP server) can also dispatch through.
pub fn start(listener: Listener, handler: Handler, prepare: Prepare, cx: &mut App) -> futures::channel::mpsc::UnboundedSender<Job> {
    let cleanup = listener.socket_cleanup();
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<Job>();
    let tx_out = tx.clone();
    std::thread::Builder::new()
        .name("flowie-agent".into())
        .spawn(move || {
            // The listener (and on Unix its lock) lives as long as this thread.
            let listener = listener;
            for stream in listener.inner.incoming().flatten() {
                let tx = tx.clone();
                std::thread::spawn(move || serve(stream, tx));
            }
        })
        .ok();
    cx.spawn(async move |cx| {
        while let Some((mut req, reply)) = rx.next().await {
            if let Some(read) = cx.update(|cx| prepare(&req, cx)) {
                match cx.background_executor().spawn(async move { read() }).await {
                    Ok(Prepared::File(bytes)) => req.file = Some(bytes),
                    Ok(Prepared::Reply(r)) => req.prepared_reply = Some(r),
                    Err(e) => {
                        let _ = reply.send(Err(e));
                        continue;
                    }
                }
            }
            let result = cx.update(|cx| handler(&req, cx));
            let _ = reply.send(result);
        }
    })
    .detach();
    // The process exits without unwinding the listener thread, so remove the
    // socket file here.
    cx.on_app_quit(move |_| {
        cleanup();
        async {}
    })
    .detach();
    tx_out
}

/// Spawn socket listener threads that forward incoming IPC jobs onto a synchronous channel
/// driven directly by the headless `HeadlessAppContext` main-thread loop.
pub fn start_sync(listener: Listener) -> (std::sync::mpsc::Receiver<Job>, impl Fn() + 'static) {
    let cleanup = listener.socket_cleanup();
    let (sync_tx, sync_rx) = std::sync::mpsc::channel::<Job>();
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<Job>();
    std::thread::Builder::new()
        .name("flowie-headless-ipc-bridge".into())
        .spawn(move || {
            while let Some(job) = futures::executor::block_on(rx.next()) {
                if sync_tx.send(job).is_err() {
                    break;
                }
            }
        })
        .ok();
    std::thread::Builder::new()
        .name("flowie-agent".into())
        .spawn(move || {
            let listener = listener;
            for stream in listener.inner.incoming().flatten() {
                let tx = tx.clone();
                std::thread::spawn(move || serve(stream, tx));
            }
        })
        .ok();
    (sync_rx, cleanup)
}

fn serve(stream: LocalSocketStream, tx: futures::channel::mpsc::UnboundedSender<Job>) {
    let reader = BufReader::new(&stream);
    let mut out = &stream;
    for line in reader.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<Request>(&line) {
            Ok(req) => {
                let id = req.id.clone();
                let (rtx, rrx) = std::sync::mpsc::channel();
                if tx.unbounded_send((req, rtx)).is_err() {
                    json!({"id": id, "error": "Flowie is not running"})
                } else {
                    match rrx.recv_timeout(Duration::from_secs(20)) {
                        Ok(Ok(Reply::Plain(text))) => json!({"id": id, "result": text}),
                        Ok(Ok(Reply::Content(blocks))) => json!({"id": id, "result": {"content": blocks}}),
                        Ok(Err(e)) => json!({"id": id, "error": e}),
                        Err(_) => json!({"id": id, "error": "Flowie did not answer in time"}),
                    }
                }
            }
            Err(e) => json!({"id": null, "error": format!("bad request: {e}")}),
        };
        if writeln!(out, "{resp}").is_err() || out.flush().is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_claim_finds_the_owner_and_talks_to_it() {
        let db = std::env::temp_dir().join(format!("flowie-ipc-test-{}.sqlite", std::process::id()));
        let Claim::Owner(listener) = claim(&db) else { panic!("first claim should own the socket") };
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Job>();
        let server = std::thread::spawn(move || {
            let stream = listener.inner.incoming().next().expect("incoming").expect("accept");
            serve(stream, tx);
            listener
        });
        let handler = std::thread::spawn(move || {
            let (req, reply) = futures::executor::block_on(rx.next()).expect("job");
            assert_eq!(req.method, APP_ACTIVATE);
            let _ = reply.send(Ok(Reply::Plain("ok".into())));
        });

        let Claim::Running(stream) = claim(&db) else { panic!("second claim should find the owner") };
        assert_eq!(super::super::ipc::call(&stream, APP_ACTIVATE, json!({})), Ok("ok".into()));
        drop(stream);

        handler.join().unwrap();
        let listener = server.join().unwrap();
        listener.remove_files();
        drop(listener);
    }
}
