//! Optional desktop registration. The notebook owns the bindings, never the
//! scratch document. OS callbacks only request a presentation on a quiet frame.
use std::{
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

use crate::{State, overlays::Action};
use rune::{Chord, KeyPlatform, ShortcutId, Tx};

mod registry;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(crate) struct Global {
    started: bool,
    closed: bool,
    focused: bool,
    desired: Option<Vec<Chord>>,
    // Only this state owns a strong reference. Rebinding, shutting down or
    // dropping it instantly invalidates all queued handlers and portal replies.
    ticket: Arc<()>,
    installing: bool,
    ids: Vec<ShortcutId>,
    last_good: Vec<Chord>,
    issue: Option<Issue>,
    pending: Option<Activation>,
    last_local: Option<Instant>,
    last_global: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Issue {
    Missing,
    Unsafe(Chord),
    Conflict(Chord),
    Permission,
    Unsupported,
    Registration,
    Release,
    Restore,
}

struct Activation {
    document: u64,
    epoch: u64,
    was_open: bool,
    was_focused: bool,
    at: Instant,
}

impl Global {
    pub(crate) fn issue(&self) -> Option<Issue> {
        self.issue
    }

    pub(crate) fn pending(&self) -> bool {
        self.installing
    }

    pub(crate) fn focus(&mut self, focused: bool) {
        self.focused = focused;
    }

    pub(super) fn cancel_request(&mut self) {
        self.pending = None;
    }

    pub(crate) fn can_restore(&self) -> bool {
        self.issue.is_some() && !self.last_good.is_empty() && self.desired.as_ref().is_some_and(|keys| *keys != self.last_good)
    }

    fn active(&self) -> bool {
        !self.closed && !self.installing && self.issue.is_none() && self.desired.is_some() && !self.ids.is_empty()
    }

    fn invalidate(&mut self, desired: Option<Vec<Chord>>) {
        self.ticket = Arc::new(());
        self.desired = desired;
        self.issue = None;
        self.pending = None;
        self.last_local = None;
        self.last_global = None;
    }
}

pub(crate) fn restore(s: &mut State) {
    let global = &s.capture_global;
    if !global.can_restore() || global.closed {
        return;
    }
    // Another command may have taken these keys while the portal was open.
    if s.prefs.shortcuts.replace(Action::QuickCapture, KeyPlatform::current(), global.last_good.clone()).is_err() {
        s.capture_global.issue = Some(Issue::Restore);
        return;
    }
    s.save_preferences();
}

pub(crate) fn retry(s: &mut State) {
    if s.capture_global.issue.is_some() {
        configure(s, true);
    }
}

pub(crate) fn changed(s: &mut State) {
    configure(s, false);
}

fn configure(s: &mut State, retry: bool) {
    let global = &mut s.capture_global;
    if global.closed {
        return;
    }
    let desired = s.prefs.quick_capture_global.then(|| s.prefs.shortcuts.keys(Action::QuickCapture, KeyPlatform::current()));
    if !retry && global.desired == desired {
        return;
    }
    global.invalidate(desired);
    registry::start(s);
}

pub(crate) fn shutdown(s: &mut State) {
    if s.capture_global.closed {
        return;
    }
    s.capture_global.closed = true;
    s.capture_global.invalidate(None);
    registry::start(s);
}

// Some hosts deliver both an application key and a system activation for
// one press. A second local command is still allowed to dismiss the sheet.
fn recent(when: Option<Instant>) -> bool {
    when.is_some_and(|time| time.elapsed() < Duration::from_millis(300))
}

pub(super) fn local(s: &mut State) -> bool {
    let global = &mut s.capture_global;
    if global.closed {
        return false;
    }
    if !global.active() {
        return true;
    }
    global.pending = None;
    if recent(global.last_global) {
        return false;
    }
    global.last_local = Some(Instant::now());
    true
}

fn available(s: &State) -> bool {
    !s.capture.busy()
        && if s.overlay.capture_open() {
            super::active(s, s.capture.epoch) && super::clean(s)
        } else {
            !s.overlay.visible() && super::available(s)
        }
}

fn request(s: &mut State, tx: &mut Tx, ticket: &Weak<()>) {
    let global = &s.capture_global;
    if !Weak::ptr_eq(ticket, &Arc::downgrade(&global.ticket))
        || !global.active()
        || global.pending.is_some()
        || recent(global.last_local)
        || recent(global.last_global)
        || !available(s)
    {
        return;
    }
    s.capture_global.pending = Some(Activation {
        document: s.doc.ws.tree.instance_id(),
        epoch: s.capture.epoch,
        was_open: s.overlay.capture_open(),
        was_focused: global.focused,
        at: Instant::now(),
    });
    // A minimized window may have stopped producing frames. Use the portal
    // token while valid, then let the input queue settle before moving focus.
    if let Some(handle) = &s.app_handle {
        if let Some(token) = tx.activation_token() {
            handle.activate(token);
        } else {
            handle.open();
        }
    }
    tx.wake_after(Duration::ZERO);
}

fn present(s: &mut State, tx: &mut Tx) -> bool {
    let Some(pending) = &s.capture_global.pending else { return false };
    if pending.at.elapsed() > Duration::from_secs(2)
        || pending.document != s.doc.ws.tree.instance_id()
        || pending.epoch != s.capture.epoch
        || pending.was_open != s.overlay.capture_open()
        || !s.capture_global.active()
        || !available(s)
    {
        s.capture_global.pending = None;
        return false;
    }

    // Runtime::ime enqueues preedit. Poll can run both before and after the
    // input handlers in that frame, while State still contains the old text.
    if tx.input_waiting() {
        tx.wake_after(Duration::ZERO);
        return false;
    }
    let close = pending.was_open && pending.was_focused && s.capture_global.focused;
    s.capture_global.pending = None;
    s.capture_global.last_global = Some(Instant::now());
    if !s.overlay.capture_open() || close {
        super::present(s, tx);
        true
    } else {
        // Returning to an already open draft retains its caret, picker, clear
        // confirmation or pending storage retry. Rune restores window focus.
        false
    }
}

pub(crate) fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let sync = crate::sync::resume(s, now, tx);
    if !s.capture_global.started && !s.capture_global.closed {
        s.capture_global.started = true;
        changed(s);
    }
    present(s, tx) || sync
}
