//! What to send and fetch next, and how long to wait after a failure: the part of sync that
//! the desktop's worker threads and the browser's requests share. The host makes the calls
//! and brings back their answers; the queue stays on the thread that owns the workspace.

use std::collections::HashSet;
use std::time::Duration;

use flowie_core::images::BlobInfo;
use flowie_sync::{ChangeBatch, Engine, Envelope, SaveResult};

use crate::{SyncPhase, Workspace};

/// Records per save or fetch.
pub const BATCH: usize = 200;
/// The longest wait after a failed call, which doubles from a second up to this.
const MAX_BACKOFF: Duration = Duration::from_secs(60);

/// A network call for the host to make.
pub enum Call {
    Save(Vec<Envelope>),
    Fetch { cursor: Option<String>, wait: Duration },
}

/// What a call came to. A save comes with the ids it sent, and a fetch with the image files
/// it downloaded and kept.
pub enum Answer {
    Saved(Result<Vec<SaveResult>, String>, Vec<String>),
    Fetched(Result<(ChangeBatch, Vec<BlobInfo>), String>),
}

/// Sync with one backend: start a new queue for another one. Edits still to send are kept by
/// the workspace, not here.
#[derive(Default)]
pub struct SyncQueue {
    engine: Engine,
    saving: bool,
    fetching: bool,
    /// The last fetch had nothing more waiting after it, so the next one can wait.
    caught_up: bool,
    save_failures: u32,
    fetch_failures: u32,
    error: Option<String>,
    /// Saves wait until the first fetch has caught up (see `hold_saves`).
    holding: bool,
    /// Records fetched so far.
    received: usize,
}

/// The wait after `failures` failed calls in a row.
fn backoff(failures: u32) -> Duration {
    match failures {
        0 => Duration::ZERO,
        n => Duration::from_secs(1 << (n - 1).min(6)).min(MAX_BACKOFF),
    }
}

/// One result for each record in `ids`. A successful request need not mean every record was
/// answered: a record the reply left out counts as failed, so it is sent again rather than
/// staying in flight forever, and a repeated or unrelated result is dropped. The results that
/// are right still count, in whatever order they came.
fn reconcile(ids: Vec<String>, mut results: Vec<SaveResult>) -> Vec<SaveResult> {
    let mut waiting: HashSet<String> = ids.into_iter().collect();
    results.retain(|result| {
        waiting.remove(match result {
            SaveResult::Saved { id, .. } | SaveResult::Failed { id, .. } => id,
            SaveResult::Conflict { server } => &server.id,
        })
    });
    results.extend(waiting.into_iter().map(|id| SaveResult::Failed { id, error: "the server's answer left out a record".into() }));
    results
}

impl SyncQueue {
    /// Take the answers that came in, then `dispatch` the next save and fetch, at most one of
    /// each at a time. `dispatch` makes the call after the given delay, or returns false if it
    /// can't any more. Returns whether anything from the backend changed the tree or its images.
    pub fn pump(
        &mut self,
        ws: &mut Workspace,
        answers: impl IntoIterator<Item = Answer>,
        long_poll: Duration,
        mut dispatch: impl FnMut(Duration, Call) -> bool,
    ) -> bool {
        let revision = ws.tree.revision();
        let mut images = false;
        for answer in answers {
            match answer {
                Answer::Saved(reply, ids) => {
                    self.saving = false;
                    let results = match reply {
                        Ok(results) => reconcile(ids, results),
                        Err(error) => ids.into_iter().map(|id| SaveResult::Failed { id, error: error.clone() }).collect(),
                    };
                    if let Some(error) = results.iter().find_map(|r| match r {
                        SaveResult::Failed { error, .. } => Some(error),
                        _ => None,
                    }) {
                        self.save_failures = self.save_failures.saturating_add(1);
                        self.error = Some(error.clone());
                    } else {
                        self.save_failures = 0;
                    }
                    self.engine.on_saved(ws, results);
                }
                Answer::Fetched(Ok((batch, blobs))) => {
                    self.fetching = false;
                    self.fetch_failures = 0;
                    self.caught_up = !batch.more;
                    self.received += batch.records.len();
                    images |= !blobs.is_empty();
                    for blob in blobs {
                        ws.record_blob(blob);
                    }
                    // Ask for the next batch before merging this one, which leaves the cursor
                    // at `batch.cursor`, so the network overlaps the merge on a long catch-up.
                    if batch.more {
                        let call = Call::Fetch { cursor: Some(batch.cursor.clone()), wait: Duration::ZERO };
                        self.fetching = dispatch(Duration::ZERO, call);
                    }
                    self.engine.on_fetched(ws, batch);
                }
                Answer::Fetched(Err(error)) => {
                    self.fetching = false;
                    self.fetch_failures = self.fetch_failures.saturating_add(1);
                    self.error = Some(error);
                }
            }
        }
        if self.save_failures == 0 && self.fetch_failures == 0 {
            self.error = None;
        }
        if !self.saving && !self.holding {
            let saves = self.engine.next_saves(ws, BATCH);
            if !saves.is_empty() && dispatch(backoff(self.save_failures), Call::Save(saves)) {
                self.saving = true;
            }
        }
        if !self.fetching {
            let wait = if self.caught_up { long_poll } else { Duration::ZERO };
            let call = Call::Fetch { cursor: ws.cursor(), wait };
            if dispatch(backoff(self.fetch_failures), call) {
                self.fetching = true;
            }
        }
        images || ws.tree.revision() != revision
    }

    /// Send nothing until the first fetch has caught up with the backend and
    /// [`release_saves`](Self::release_saves) is called: for a first sync, which looks at what
    /// the backend has before deciding what to send (an untouched tutorial isn't).
    pub fn hold_saves(&mut self) {
        self.holding = true;
    }

    pub fn release_saves(&mut self) {
        self.holding = false;
    }

    /// The last fetch had nothing more waiting after it.
    pub fn caught_up(&self) -> bool {
        self.caught_up
    }

    /// How many records came from the backend since the driver started.
    pub fn received(&self) -> usize {
        self.received
    }

    /// Where sync stands now.
    pub fn phase(&self, ws: &Workspace) -> SyncPhase {
        match &self.error {
            Some(error) => SyncPhase::Offline(error.clone()),
            None if self.saving || self.holding || !self.caught_up || ws.sync.has_unsent() => SyncPhase::Syncing,
            None => SyncPhase::Synced,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Outline;
    use flowie_sync::{sync_once, MemoryServer};

    #[test]
    fn failed_calls_back_off_up_to_a_minute() {
        let waits: Vec<u64> = (0..10).map(|n| backoff(n).as_secs()).collect();
        assert_eq!(waits, [0, 1, 2, 4, 8, 16, 32, 60, 60, 60]);
    }

    fn step(queue: &mut SyncQueue, ws: &mut Workspace, answers: Vec<Answer>) -> Vec<(Duration, Call)> {
        let mut requests = Vec::new();
        queue.pump(ws, answers, Duration::from_secs(30), |delay, call| {
            requests.push((delay, call));
            true
        });
        requests
    }

    #[test]
    fn pull_all_pages_before_first_upload_and_allow_typing_during_long_poll() {
        let mut server = MemoryServer::new();
        let mut remote = Outline::in_memory();
        remote.create(None, 0, "remote one").unwrap();
        remote.create(None, 1, "remote two").unwrap();
        sync_once(&mut Engine::new(), &mut remote.ws, &mut server, BATCH).unwrap();
        let mut local = Outline::in_memory();
        local.create(None, 0, "local").unwrap();
        let mut queue = SyncQueue::default();
        queue.hold_saves();
        let mut requests = step(&mut queue, &mut local.ws, vec![]);
        let mut cursor = None;
        let mut received = 0;
        while !queue.caught_up() {
            assert_eq!(requests.len(), 1);
            let (delay, Call::Fetch { cursor: since, wait }) = requests.pop().unwrap() else { panic!("early upload") };
            assert_eq!((delay, since, wait), (Duration::ZERO, cursor.clone(), Duration::ZERO));
            let batch = server.changes(cursor.as_deref(), 1);
            cursor = Some(batch.cursor.clone());
            received += batch.records.len();
            requests = step(&mut queue, &mut local.ws, vec![Answer::Fetched(Ok((batch, vec![])))]);
            assert!(received < 10);
        }
        assert_eq!(queue.received(), received);
        assert_eq!(local.page(None).unwrap().len(), 3);
        assert_eq!(requests.len(), 1);
        let (_, Call::Fetch { wait, .. }) = requests.pop().unwrap() else { panic!("missing long poll") };
        assert_eq!(wait, Duration::from_secs(30));
        assert!(step(&mut queue, &mut local.ws, vec![]).is_empty());
        queue.release_saves();
        let mut requests = step(&mut queue, &mut local.ws, vec![]);
        let (_, Call::Save(saves)) = requests.pop().unwrap() else { panic!("save blocked by long poll") };
        assert_eq!(queue.phase(&local.ws), SyncPhase::Syncing);
        let ids = saves.iter().map(|save| save.id.clone()).collect();
        assert!(step(&mut queue, &mut local.ws, vec![Answer::Saved(Ok(server.modify(saves)), ids)]).is_empty());
        assert_eq!(queue.phase(&local.ws), SyncPhase::Synced);
        local.create(None, 0, "later").unwrap();
        assert!(matches!(step(&mut queue, &mut local.ws, vec![]).as_slice(), [(_, Call::Save(_))]));
    }

    #[test]
    fn partial_failures_wait_and_retry_only_the_rejected_record() {
        let mut doc = Outline::in_memory();
        doc.create(None, 0, "accepted").unwrap();
        let waiting = doc.create(None, 1, "retry later").unwrap().focus.unwrap().id;
        let mut queue = SyncQueue::default();
        let calls = step(&mut queue, &mut doc.ws, vec![]);
        let [(_, Call::Save(saves)), (_, Call::Fetch { .. })] = calls.as_slice() else { panic!("expected save and fetch") };
        assert!(saves.len() >= 2);
        let ids = saves.iter().map(|save| save.id.clone()).collect();
        let mut server = MemoryServer::new();
        let accepted = saves.iter().filter(|save| save.id != waiting).cloned().collect();
        let mut results = server.modify(accepted);
        let rejected = || SaveResult::Failed { id: waiting.clone(), error: "disk full".to_owned() };
        results.push(rejected());
        results.reverse();
        let mut retry = step(&mut queue, &mut doc.ws, vec![Answer::Saved(Ok(results), ids)]);
        for seconds in [1, 2] {
            assert_eq!(queue.phase(&doc.ws), SyncPhase::Offline("disk full".to_owned()));
            assert_eq!(retry.len(), 1);
            let (delay, Call::Save(records)) = retry.pop().unwrap() else { panic!("missing retry") };
            assert_eq!(delay.as_secs(), seconds);
            assert_eq!(records.len(), 1);
            assert_eq!(records[0].id, waiting);
            let reply = if seconds == 1 { vec![rejected()] } else { server.modify(records) };
            retry = step(&mut queue, &mut doc.ws, vec![Answer::Saved(Ok(reply), vec![waiting.clone()])]);
        }
        assert!(retry.is_empty() && !doc.ws.sync.has_unsent());
        assert_eq!(queue.save_failures, 0);
        let batch = server.changes(None, BATCH);
        step(&mut queue, &mut doc.ws, vec![Answer::Fetched(Ok((batch, vec![])))]);
        assert_eq!(queue.phase(&doc.ws), SyncPhase::Synced);
    }

    #[test]
    fn a_record_the_reply_leaves_out_is_sent_again_and_the_rest_count() {
        let mut doc = Outline::in_memory();
        doc.create(None, 0, "a").unwrap();
        doc.create(None, 1, "b").unwrap();
        let mut queue = SyncQueue::default();
        let calls = step(&mut queue, &mut doc.ws, vec![]);
        let [(_, Call::Save(saves)), (_, Call::Fetch { .. })] = calls.as_slice() else { panic!("expected save and fetch") };
        let ids: Vec<_> = saves.iter().map(|save| save.id.clone()).collect();
        assert!(ids.len() >= 2);
        let mut server = MemoryServer::new();
        let mut results = server.modify(saves.clone());
        // The first result is missing, the last came twice, and one is for a record never sent.
        results.remove(0);
        results.push(results.last().unwrap().clone());
        results.push(SaveResult::Failed { id: "unrelated".to_owned(), error: "?".to_owned() });
        let retry = step(&mut queue, &mut doc.ws, vec![Answer::Saved(Ok(results), ids.clone())]);
        let [(delay, Call::Save(records))] = retry.as_slice() else { panic!("missing retry") };
        assert_eq!(*delay, Duration::from_secs(1));
        assert_eq!(records.iter().map(|r| &r.id).collect::<Vec<_>>(), [&ids[0]]);
        // It had reached the server, so sending it again conflicts, and what comes of that is saved.
        let mut calls = retry;
        while let Some((_, Call::Save(records))) = calls.pop() {
            let ids = records.iter().map(|r| r.id.clone()).collect();
            calls = step(&mut queue, &mut doc.ws, vec![Answer::Saved(Ok(server.modify(records)), ids)]);
        }
        assert!(!doc.ws.sync.has_unsent());
        assert_eq!(queue.save_failures, 0);
    }

    #[test]
    fn one_outstanding_call_per_direction_and_failed_saves_can_retry() {
        let mut doc = Outline::in_memory();
        doc.create(None, 0, "writer").unwrap();
        let mut queue = SyncQueue::default();
        let calls = step(&mut queue, &mut doc.ws, vec![]);
        let [(_, Call::Save(saves)), (_, Call::Fetch { .. })] = calls.as_slice() else { panic!("expected save and fetch") };
        let ids: Vec<_> = saves.iter().map(|e| e.id.clone()).collect();
        assert!(!ids.is_empty());
        assert!(step(&mut queue, &mut doc.ws, vec![]).is_empty());
        let retry = step(&mut queue, &mut doc.ws, vec![Answer::Saved(Err("offline".to_owned()), ids.clone())]);
        let [(delay, Call::Save(records))] = retry.as_slice() else { panic!("only the save lane should retry") };
        assert_eq!(*delay, Duration::from_secs(1));
        assert_eq!(records.iter().map(|e| e.id.clone()).collect::<Vec<_>>(), ids);
        assert!(matches!(queue.phase(&doc.ws), SyncPhase::Offline(_)));
        let retry = step(&mut queue, &mut doc.ws, vec![Answer::Fetched(Err("offline".to_owned()))]);
        assert!(matches!(retry.as_slice(), [(delay,Call::Fetch{ .. })] if *delay == Duration::from_secs(1)));
    }
}
