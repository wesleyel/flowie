//! Server sessions are opt-in. On desktop only the opaque remote identity
//! goes to SQLite. Remembering credentials requires a separate opt-in.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(not(target_family = "wasm"))]
use flowie_doc::SyncDriver;
#[cfg(not(target_family = "wasm"))]
use flowie_sync::http::HttpBackend;
use rune::{TextEdit, Tx};
use url::Url;
#[cfg(target_family = "wasm")]
use web::SyncDriver;

use crate::State;

#[cfg(target_os = "android")]
mod android;
#[cfg(not(target_family = "wasm"))]
mod backend;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
mod desktop;
mod dialog;
mod lost;
#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
mod tutorial;
#[cfg(target_family = "wasm")]
mod web;

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub(crate) use desktop::{Book, Grant};
pub(crate) use dialog::view;

const ZONE: &str = "outline";

pub(crate) struct Sync {
    visible: bool,
    server: TextEdit,
    token: TextEdit,
    issue: Option<Issue>,
    session: Option<Session>,
    review: Option<Arc<lost::Review>>,
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    desktop: desktop::Desktop,
}

impl Default for Sync {
    fn default() -> Self {
        let server = TextEdit::default();
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        let server = server.secure();
        Self {
            visible: false,
            server,
            token: TextEdit::default().secure(),
            issue: None,
            session: None,
            review: None,
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            desktop: Default::default(),
        }
    }
}

impl Sync {
    pub(crate) fn visible(&self) -> bool {
        self.visible
    }

    fn clear_token(&mut self) {
        // Replacing the edit also discards its selection, composition and undo state.
        self.token = TextEdit::default().secure();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Issue {
    Address,
    Token,
    Storage,
    Unavailable,
    #[cfg(target_os = "android")]
    Trust,
}

struct Session {
    driver: SyncDriver,
    live: Arc<AtomicBool>,
    initial_pull: bool,
    pending: bool,
    tutorial: Option<String>,
}

impl Drop for Session {
    fn drop(&mut self) {
        // A worker may still be in retry backoff. Prevent any new requests after Stop.
        self.live.store(false, Ordering::Release);
    }
}

fn endpoint(input: &str) -> Option<String> {
    let raw = input.trim_matches(' ');
    if raw.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return None;
    }
    let (scheme, rest) = raw.split_once("://")?;
    let authority = rest.split('/').next()?;
    if authority.is_empty() || authority.contains('@') || authority.ends_with(':') {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    if !scheme.eq_ignore_ascii_case(url.scheme())
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.port() == Some(0)
    {
        return None;
    }
    let host = url.host_str()?;
    // Reject shortened, numeric and encoded aliases that a URL parser can turn into loopback.
    let literal = authority.eq_ignore_ascii_case(host)
        || authority.rsplit_once(':').is_some_and(|(name, port)| name.eq_ignore_ascii_case(host) && port.parse::<u16>().is_ok());
    let local = literal && matches!(host, "127.0.0.1" | "[::1]" | "localhost");
    if url.scheme() != "https" && !(url.scheme() == "http" && local) {
        return None;
    }
    Some(url.as_str().trim_end_matches('/').to_owned())
}

#[cfg(any(test, target_family = "wasm"))]
fn changes_path(cursor: Option<&str>, limit: usize, wait: std::time::Duration) -> String {
    // Treat a continuation as one opaque parameter, including +, & and UTF-8.
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query.append_pair("limit", &limit.to_string()).append_pair("wait", &wait.as_secs().to_string());
    if let Some(cursor) = cursor {
        query.append_pair("since", cursor);
    }
    format!("/v1/zones/{ZONE}/changes?{}", query.finish())
}

fn valid_token(token: &str) -> bool {
    !token.is_empty() && token.bytes().all(|b| b.is_ascii_graphic())
}

pub(crate) fn open(s: &mut State, tx: &mut Tx) {
    if s.blocked || s.sync.visible {
        return;
    }
    s.drawer = false;
    s.overlay.close();
    s.slash = None;
    s.toast = None;
    s.sync.visible = true;
    s.sync.issue = None;
    // Do not summon a mobile keyboard before the user has read the consent text.
    tx.focus("sync-close", false);
}

fn close(s: &mut State, tx: &mut Tx) {
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    desktop::close(s);
    s.sync.visible = false;
    s.sync.review = None;
    s.sync.issue = None;
    s.sync.clear_token();
    s.restore_focus(tx);
}

fn stop(s: &mut State, tx: &mut Tx) {
    if s.sync.review.is_some() {
        return;
    }
    s.sync.session = None;
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    desktop::stop(s);
    s.sync.clear_token();
    s.sync.issue = None;
    tx.focus("sync-close", false);
}

pub(crate) fn shutdown(s: &mut State) {
    s.sync = Sync::default();
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    s.sync.desktop.prevent_restart();
}

pub(crate) fn can_close(s: &mut State) -> bool {
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    {
        desktop::can_close(s)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = s;
        true
    }
}

fn start(s: &mut State, tx: &mut Tx) {
    if !s.sync.visible
        || s.blocked
        || s.sync.review.is_some()
        || s.sync.session.is_some()
        || s.sync.server.is_composing()
        || s.sync.token.is_composing()
    {
        return;
    }
    let Some(server) = endpoint(&s.sync.server.text) else {
        s.sync.issue = Some(Issue::Address);
        tx.focus("sync-server", false);
        return;
    };
    let token = s.sync.token.text.trim_matches(' ');
    if !valid_token(token) {
        s.sync.issue = Some(Issue::Token);
        tx.focus("sync-token", false);
        return;
    }
    if s.app_handle.is_none() {
        s.sync.issue = Some(Issue::Unavailable);
        return;
    }
    if s.doc.flush().is_err() {
        s.sync.issue = Some(Issue::Storage);
        return;
    }
    let token = token.to_owned();
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    if desktop::saving(s, &server, &token, tx) {
        return;
    }
    connect(s, tx, server, &token);
}

fn connect(s: &mut State, tx: &mut Tx, server: String, token: &str) {
    let Some(handle) = s.app_handle.clone() else {
        s.sync.issue = Some(Issue::Unavailable);
        return;
    };
    #[cfg(target_os = "android")]
    let client = if server.starts_with("https://") {
        let Some(client) = android::issuers().and_then(|roots| HttpBackend::new_android_no_redirects(&server, ZONE, token, roots)) else {
            s.sync.issue = Some(Issue::Trust);
            return;
        };
        client
    } else {
        // Only the explicit loopback URLs accepted by endpoint() can reach this branch.
        HttpBackend::new_no_redirects(&server, ZONE, token)
    };
    #[cfg(target_os = "android")]
    let connect = || client.clone();
    #[cfg(not(any(target_family = "wasm", target_os = "android")))]
    let connect = || HttpBackend::new_no_redirects(&server, ZONE, token);

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    s.doc.ws.use_remote(&format!("{server}#{ZONE}"));
    let live = Arc::new(AtomicBool::new(true));
    #[cfg(target_family = "wasm")]
    let driver = SyncDriver::start(&server, token, live.clone(), handle);
    #[cfg(not(target_family = "wasm"))]
    let driver = {
        let wake = live.clone();
        SyncDriver::start(
            &s.doc.ws,
            || Box::new(backend::Guarded::new(connect(), live.clone())),
            move || {
                let wake = wake.clone();
                handle.update(move |s, _| {
                    if wake.load(Ordering::Acquire) {
                        pump(s);
                    }
                });
            },
        )
    };
    s.sync.clear_token();
    s.sync.issue = None;
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        s.sync.server = TextEdit::new(server);
    }
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    {
        s.sync.desktop.host = desktop::host(&server);
        s.sync.server = TextEdit::default().secure();
    }
    if s.sync.visible && s.sync.review.is_none() {
        tx.focus("sync-stop", false);
    }
    attach(s, driver, live);
}

fn attach(s: &mut State, mut driver: SyncDriver, live: Arc<AtomicBool>) {
    let tutorial = if s.doc.ws.cursor().is_none() { s.doc.untouched_tutorial() } else { None };
    // Require a successful first read before posting any local notes or image data.
    driver.hold_saves();
    s.sync.session = Some(Session { driver, live, initial_pull: true, pending: false, tutorial });
    pump(s);
}

fn composing(s: &State) -> bool {
    s.fields.values().any(TextEdit::is_composing) || s.math.as_ref().is_some_and(crate::formula::Draft::is_composing)
}

/// Cancelling an IME need not write to the document. Rune polls after input,
/// so a completed fetch can resume without waiting for a subsequent edit.
pub(crate) fn resume(s: &mut State, _: f64, _: &mut Tx) -> bool {
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    desktop::startup(s);
    let Some(session) = &s.sync.session else { return false };
    if !session.pending || composing(s) || (s.math.is_some() && session.tutorial.is_some()) {
        return false;
    }
    pump(s);
    true
}

/// Called on the application thread after local writes and by the two driver's wake callbacks.
pub(crate) fn pump(s: &mut State) {
    if s.sync.session.is_none() {
        return;
    }
    // Workspace holds changes to the edited record itself. An ancestor being
    // moved or a mirror being retargeted can still unmount a live composition.
    let paused = composing(s);
    let Some(session) = s.sync.session.as_mut() else { return };
    session.pending = paused;
    if paused {
        return;
    }
    let before = s.doc.ws.sync.prefs_revision();
    let mut changed = session.driver.pump(&mut s.doc.ws);
    if session.initial_pull && session.driver.caught_up() {
        // Never discard a freshly seeded tutorial under a formula draft that
        // has not reached the document yet.
        if session.tutorial.is_some() && s.math.is_some() && session.driver.received() != 0 {
            session.pending = true;
        } else {
            if let Some(id) = session.tutorial.take()
                && session.driver.received() != 0
                && tutorial::matches_seed(&s.doc, s.prefs.zh, &id)
            {
                changed |= s.doc.discard_tutorial(&id);
            }
            session.initial_pull = false;
            session.driver.release_saves();
            changed |= session.driver.pump(&mut s.doc.ws);
        }
    }
    if changed || before != s.doc.ws.sync.prefs_revision() {
        refresh(s);
    }
}

/// Incoming edits to the actively edited record are held by Workspace::begin_edit.
/// Keep its Rune buffer so unrelated remote changes cannot reset composition or the caret.
pub(crate) fn refresh(s: &mut State) {
    s.refresh(true);
}
