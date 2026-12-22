//! Desktop persistence is an explicit per-notebook choice. A preference
//! alone cannot grant access: a matching credential and the same remote
//! cursor are required before any automatic connection.
use std::sync::{Arc, Weak};

use flowie_core::NodeId;
use rune::Tx;
use serde::{Deserialize, Serialize};

use super::{State, connect};
use credentials::Login;

mod book;
mod controls;
mod credentials;
#[cfg(test)]
mod tests;

pub(crate) use book::Book;
pub(super) use controls::{choices, panel, saved_status};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Grant {
    id: NodeId,
    mode: Mode,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    // Neither transition authorizes startup. A crash between a keychain
    // write and a preference write leaves a removable, inert reference.
    Saving,
    Manual,
    Automatic,
    Removing,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Save { automatic: bool },
    Resume { automatic: bool, startup: bool },
    Pause,
    Forget,
}

impl Op {
    fn revoking(self) -> bool {
        matches!(self, Self::Pause | Self::Forget)
    }

    fn automatic(self) -> bool {
        matches!(self, Self::Save { automatic: true } | Self::Resume { automatic: true, .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    Unavailable,
    Unsupported,
    Denied,
    Vault,
    Invalid,
    Missing,
    Changed,
    Local,
    Removal,
    Pause,
    PauseLocal,
    PauseVault,
    Migration,
}

#[derive(Default)]
pub(super) struct Desktop {
    started: bool,
    pub(super) remember: bool,
    automatic: bool,
    once: bool,
    pending: Option<Pending>,
    // The preferences on disk may still request automatic startup. Only
    // a successful preferences write or a vault revocation clears this.
    unsafe_stop: bool,
    fault: Option<Fault>,
    pub(super) host: Option<String>,
}

struct Pending {
    ticket: Arc<()>,
    grant: Grant,
    document: u64,
    op: Op,
    cancelled: bool,
}

impl Desktop {
    pub(super) fn fallback(&self) -> bool {
        self.fault.is_some() || self.once
    }

    pub(super) fn prevent_restart(&mut self) {
        self.started = true;
    }

    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }
}

pub(super) fn host(input: &str) -> Option<String> {
    let url = url::Url::parse(&super::endpoint(input)?).ok()?;
    let host = url.host_str()?;
    Some(url.port().map_or_else(|| host.to_owned(), |port| format!("{host}:{port}")))
}

fn marker(s: &mut State, grant: Option<Grant>) -> bool {
    s.prefs.saved_sync = grant;
    s.store.save_prefs(&s.prefs).is_ok()
}

fn pause_local(s: &mut State) {
    let Some(grant) = s.prefs.saved_sync else { return };
    if grant.mode == Mode::Automatic || s.sync.desktop.unsafe_stop {
        s.sync.desktop.unsafe_stop = !marker(s, Some(Grant { mode: Mode::Manual, ..grant }));
        if s.sync.desktop.unsafe_stop {
            s.sync.desktop.fault = Some(Fault::Pause);
        }
    }
}

pub(super) fn can_close(s: &mut State) -> bool {
    if !s.sync.desktop.unsafe_stop {
        return true;
    }
    if s.prefs.saved_sync.is_some_and(|grant| grant.mode != Mode::Automatic) && s.store.save_prefs(&s.prefs).is_ok() {
        s.sync.desktop.unsafe_stop = false;
        return true;
    }
    s.hint(s.tr("Automatic sync may restart. Retry disabling it in sync settings.", "自动同步可能重新启动。请在同步设置中重试停用。"));
    false
}

fn retry_pause(s: &mut State, tx: &mut Tx) {
    if s.sync.visible && s.sync.review.is_none() && !s.sync.desktop.busy() && s.sync.session.is_none() {
        if s.sync.desktop.fault == Some(Fault::PauseLocal) {
            if s.store.save_prefs(&s.prefs).is_ok() {
                s.sync.desktop.fault = None;
            }
        } else {
            pause_local(s);
            begin(s, Op::Pause, None);
        }
        tx.focus("sync-close", false);
    }
}

pub(super) fn stop(s: &mut State) {
    s.sync.desktop.started = true;
    s.sync.desktop.host = None;
    s.sync.desktop.remember = false;
    s.sync.desktop.automatic = false;
    s.sync.desktop.once = false;
    let automatic = s.prefs.saved_sync.is_some_and(|grant| grant.mode == Mode::Automatic);
    if let Some(pending) = &mut s.sync.desktop.pending
        && !pending.op.revoking()
    {
        pending.cancelled = true;
    }
    pause_local(s);
    if automatic && !s.sync.desktop.busy() {
        begin(s, Op::Pause, None);
    }
}

pub(super) fn close(s: &mut State) {
    if s.sync.desktop.pending.as_ref().is_some_and(|job| !job.op.revoking()) {
        stop(s);
    }
    s.sync.desktop.remember = false;
    s.sync.desktop.automatic = false;
    if s.sync.session.is_none() {
        s.sync.desktop.once = false;
    }
    s.sync.server = rune::TextEdit::default().secure();
}

pub(super) fn startup(s: &mut State) {
    if s.sync.desktop.started {
        return;
    }
    s.sync.desktop.started = true;
    if !s.blocked && !s.sync.visible && s.sync.session.is_none() && s.prefs.saved_sync.is_some_and(|grant| grant.mode == Mode::Automatic) {
        begin(s, Op::Resume { automatic: true, startup: true }, None);
    }
}

/// Called only after a manual form submission passes the normal URL and
/// token checks. Returning true consumes the request, including failures.
pub(super) fn saving(s: &mut State, server: &str, token: &str, tx: &mut Tx) -> bool {
    s.sync.desktop.started = true;
    if s.sync.desktop.busy() || s.prefs.saved_sync.is_some() && !s.sync.desktop.once {
        return true;
    }
    s.sync.desktop.fault = None;
    if !s.sync.desktop.remember {
        return !bind(s, server);
    }
    let op = Op::Save { automatic: s.sync.desktop.automatic };
    begin(s, op, Some(Login { server: server.to_owned(), token: token.to_owned() }));
    tx.focus("sync-close", false);
    true
}

fn temporary(s: &mut State, tx: &mut Tx) {
    if s.sync.desktop.busy() || s.sync.session.is_some() || !s.sync.visible || s.sync.review.is_some() {
        return;
    }
    pause_local(s);
    if s.sync.desktop.fault == Some(Fault::Pause) {
        return;
    }
    s.sync.desktop.once = true;
    s.sync.desktop.remember = false;
    s.sync.desktop.automatic = false;
    tx.focus("sync-server", false);
}

fn reconnect(s: &mut State, tx: &mut Tx) {
    if s.sync.visible && s.sync.review.is_none() && s.sync.session.is_none() {
        begin(s, Op::Resume { automatic: s.sync.desktop.automatic, startup: false }, None);
        tx.focus("sync-close", false);
    }
}

fn forget(s: &mut State, tx: &mut Tx) {
    if !s.sync.visible || s.sync.review.is_some() || s.sync.desktop.busy() {
        return;
    }
    s.sync.session = None;
    s.sync.clear_token();
    s.sync.desktop.host = None;
    s.sync.desktop.automatic = false;
    tx.focus("sync-close", false);
    begin(s, Op::Forget, None);
}

fn begin(s: &mut State, op: Op, login: Option<Login>) {
    if s.blocked || s.sync.desktop.busy() || s.sync.session.is_some() {
        return;
    }
    let next = match (s.prefs.saved_sync, op) {
        (None, Op::Save { .. }) => Grant { id: NodeId::random(), mode: Mode::Saving },
        (Some(grant), Op::Forget) => Grant { mode: Mode::Removing, ..grant },
        (Some(grant), Op::Pause) if grant.mode == Mode::Manual => grant,
        (Some(grant), Op::Resume { .. }) if matches!(grant.mode, Mode::Manual | Mode::Automatic) => grant,
        _ => return,
    };
    s.sync.issue = None;
    s.sync.desktop.fault = None;
    if op == Op::Forget {
        // Attempt revocation even when the preferences file is read-only.
        let automatic = s.sync.desktop.unsafe_stop || s.prefs.saved_sync.is_some_and(|g| g.mode == Mode::Automatic);
        s.sync.desktop.unsafe_stop = !marker(s, Some(next)) && automatic;
    }
    if matches!(op, Op::Resume { .. } | Op::Pause)
        && (!s.store.sync_book.has_owner() || !credentials::valid_remote(s.store.sync_book.last.as_deref()))
    {
        return fail(s, op, Fault::Changed);
    }
    let Some(handle) = s.app_handle.clone().filter(|_| !crate::storage::preview()) else {
        return fail(s, op, Fault::Unavailable);
    };
    if s.store.sync_book.blocked && op != Op::Forget {
        return fail(s, op, Fault::Migration);
    }
    if !op.revoking() && s.doc.flush().is_err() {
        return fail(s, op, Fault::Local);
    }
    let Some(account) = s.store.database.as_deref().and_then(|path| s.store.sync_book.account(path, next.id)) else {
        return fail(s, op, Fault::Unavailable);
    };
    if matches!(op, Op::Save { .. }) && !marker(s, Some(next)) {
        s.prefs.saved_sync = None;
        return fail(s, op, Fault::Local);
    }
    let ticket = Arc::new(());
    let worker = Arc::downgrade(&ticket);
    let reply = worker.clone();
    let document = s.doc.ws.tree.instance_id();
    s.sync.desktop.pending = Some(Pending { ticket, grant: next, document, op, cancelled: false });
    let expected = s.store.sync_book.last.clone();
    if rune::task::spawn("Flowie sync credentials", move || {
        if worker.strong_count() == 0 && !op.revoking() {
            return;
        }
        let result = credentials::system().and_then(|vault| {
            let result = credentials::run(&vault, &account, op, login, expected.as_deref());
            if worker.strong_count() == 0 && matches!(op, Op::Save { .. }) && result.is_ok() {
                let _ = vault.delete_account(credentials::SERVICE, &account);
            }
            result
        });
        handle.update(move |s, tx| finish(s, tx, &worker, result, connect));
    })
    .is_err()
    {
        finish(s, &mut Tx::default(), &reply, Err(Fault::Vault), connect);
    }
}

fn fail(s: &mut State, op: Op, fault: Fault) {
    if matches!(op, Op::Save { .. }) {
        s.sync.desktop.remember = false;
        s.sync.desktop.automatic = false;
    }
    s.sync.desktop.fault = Some(match op {
        Op::Forget | Op::Pause if s.sync.desktop.unsafe_stop => Fault::Pause,
        Op::Forget => Fault::Removal,
        Op::Pause => Fault::PauseVault,
        _ => fault,
    });
    if matches!(op, Op::Resume { startup: true, .. }) {
        // A denied or missing credential must not prompt at every startup.
        // Reconnecting, and authorizing another attempt, is an explicit act.
        pause_local(s);
        if !s.sync.visible && s.toast.is_none() {
            s.hint(s.tr("Automatic sync paused. Check sync settings.", "自动同步已暂停，请检查同步设置。"));
        }
    }
}

fn bind(s: &mut State, server: &str) -> bool {
    if s.store.sync_book.blocked {
        s.sync.desktop.fault = Some(Fault::Migration);
        return false;
    }
    let key = book::remote(server);
    s.doc.ws.use_remote(&key);
    if s.doc.flush().is_err() {
        s.sync.desktop.fault = Some(Fault::Local);
        return false;
    }
    s.store.sync_book.last = Some(key);
    true
}

fn finish(
    s: &mut State,
    tx: &mut Tx,
    ticket: &Weak<()>,
    result: Result<Option<Login>, Fault>,
    start: impl FnOnce(&mut State, &mut Tx, String, &str),
) {
    let Some(job) = &s.sync.desktop.pending else { return };
    if !Weak::ptr_eq(ticket, &Arc::downgrade(&job.ticket)) {
        return;
    }
    let Some(job) = s.sync.desktop.pending.take() else { return };
    let op = job.op;
    if job.document != s.doc.ws.tree.instance_id() || s.prefs.saved_sync.is_none_or(|grant| grant.id != job.grant.id) {
        return;
    }
    if job.cancelled && matches!(op, Op::Resume { automatic: true, .. }) {
        // A late read may have enabled auto-start in the vault. Serialize
        // the revocation after it so the earlier operation cannot win.
        begin(s, Op::Pause, None);
        return;
    }
    if let Err(fault) = result {
        if matches!(op, Op::Save { .. }) {
            marker(s, None);
        }
        if !job.cancelled {
            fail(s, op, fault);
        }
        return;
    }
    if op == Op::Forget {
        s.sync.desktop.unsafe_stop = false;
        s.sync.desktop.fault = (!marker(s, None)).then_some(Fault::Local);
        return;
    }
    if op == Op::Pause {
        s.sync.desktop.fault = s.sync.desktop.unsafe_stop.then_some(Fault::PauseLocal);
        s.sync.desktop.unsafe_stop = false;
        return;
    }
    if job.cancelled || s.blocked || s.sync.session.is_some() || Some(job.grant) != s.prefs.saved_sync {
        if matches!(op, Op::Save { .. }) {
            begin(s, Op::Forget, None);
        }
        return;
    }
    let Ok(Some(login)) = result else {
        return fail(s, op, Fault::Invalid);
    };
    if matches!(op, Op::Resume { .. }) && s.store.sync_book.last.as_deref() != Some(book::remote(&login.server).as_str()) {
        return fail(s, op, Fault::Changed);
    }
    // Persist the migrated cursor and the user's authorization before
    // allowing any request. A stale callback cannot switch the remote.
    if !bind(s, &login.server) {
        let fault = s.sync.desktop.fault.unwrap_or(Fault::Local);
        fail(s, op, fault);
        return;
    }
    let mode = if op.automatic() { Mode::Automatic } else { Mode::Manual };
    let grant = Grant { mode, ..job.grant };
    if grant != job.grant && !marker(s, Some(grant)) {
        s.prefs.saved_sync = Some(job.grant);
        return fail(s, op, Fault::Local);
    }
    s.sync.desktop.remember = false;
    s.sync.desktop.automatic = false;
    start(s, tx, login.server, &login.token);
}
