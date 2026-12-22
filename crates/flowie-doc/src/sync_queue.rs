//! Sync state shared by native worker threads and browser fetches.
//! Transport ownership and cancellation stay with the host. Only the workspace
//! thread touches the document and merge engine.
use std::time::Duration;

use flowie_core::images::BlobInfo;
use flowie_sync::{ChangeBatch, Engine, Envelope, SaveResult};

use crate::{SyncPhase, Workspace};

/// Records per save or fetch.
pub const BATCH: usize = 200;
/// The longest wait after a failed call, which doubles from a second up to this.
const MAX_BACKOFF: Duration = Duration::from_secs(60);

/// Work for the transport. A pull can wait while a save runs.
pub enum Call {
    Save(Vec<Envelope>),
    Fetch { cursor: Option<String>, wait: Duration },
}

/// One completed call. Supply attempted IDs even on success so the engine
/// can release missing acknowledgements. Only report durable image blobs.
pub enum Answer {
    Saved(Result<Vec<SaveResult>, String>, Vec<String>),
    Fetched(Result<(ChangeBatch, Vec<BlobInfo>), String>),
}

/// A single remote's progress. Drop the queue and its in-flight envelopes
/// when changing remotes. Pending document edits belong to the workspace.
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

/// A successful HTTP status need not mean every row was accepted. Never
/// leave an ID in flight if a reply omitted it, repeated it, or named an
/// unrelated row. A server may return valid acknowledgements out of order.
fn checked_results(ids: &[String], mut results: Vec<SaveResult>) -> Result<Vec<SaveResult>, String> {
    fn key(result: &SaveResult) -> &str {
        match result {
            SaveResult::Saved { id, .. } | SaveResult::Failed { id, .. } => id,
            SaveResult::Conflict { server } => &server.id,
        }
    }
    if !ids.iter().map(String::as_str).eq(results.iter().map(key)) {
        let mut pending: std::collections::HashSet<_> = ids.iter().map(String::as_str).collect();
        if !results.iter().all(|r| pending.remove(key(r))) || !pending.is_empty() {
            return Err("Invalid sync response".to_owned());
        }
    }
    // Neither the engine nor the status indicator needs a remote error body.
    for result in &mut results {
        if let SaveResult::Failed { error, .. } = result {
            *error = "Sync request failed".to_owned();
        }
    }
    Ok(results)
}

impl SyncQueue {
    /// Apply completed calls, then schedule at most one call per direction.
    /// The transport waits for the supplied delay before each request and
    /// returns false if it has shut down and can no longer deliver answers.
    /// Returns whether rows or image availability changed.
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
                    let results = match reply.and_then(|results| checked_results(&ids, results)) {
                        Ok(results) => results,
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

    #[test]
    fn failed_calls_back_off_up_to_a_minute() {
        let waits: Vec<u64> = (0..10).map(|n| backoff(n).as_secs()).collect();
        assert_eq!(waits, [0, 1, 2, 4, 8, 16, 32, 60, 60, 60]);
    }

    use crate::api::Outline;
    use flowie_sync::{sync_once, MemoryServer};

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
        let rejected = || SaveResult::Failed { id: waiting.clone(), error: "private server detail".to_owned() };
        results.push(rejected());
        results.reverse();
        let mut retry = step(&mut queue, &mut doc.ws, vec![Answer::Saved(Ok(results), ids)]);
        for seconds in [1, 2] {
            assert_eq!(queue.phase(&doc.ws), SyncPhase::Offline("Sync request failed".to_owned()));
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
    fn incomplete_or_duplicated_replies_cannot_leave_saves_stuck() {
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
        let in_order = results.clone();
        results.reverse();
        checked_results(&ids, results.clone()).unwrap();
        results[0] = results[1].clone();
        assert!(checked_results(&ids, results).is_err());
        let broken = Answer::Saved(Ok(in_order.into_iter().skip(1).collect()), ids.clone());
        let retry = step(&mut queue, &mut doc.ws, vec![broken]);
        let [(delay, Call::Save(records))] = retry.as_slice() else { panic!("missing retry") };
        assert_eq!(*delay, Duration::from_secs(1));
        assert_eq!(records.len(), ids.len());
        // The first write succeeded remotely, so the retry delivers conflicts.
        let conflicts = server.modify(records.clone());
        checked_results(&ids, conflicts.clone()).unwrap();
        // A conflict updates the base and merge result. Only the new
        // conditional save can clear the local dirty state.
        let followup = step(&mut queue, &mut doc.ws, vec![Answer::Saved(Ok(conflicts), ids)]);
        let [(delay, Call::Save(merged))] = followup.as_slice() else { panic!("merged records should be sent again") };
        assert!(delay.is_zero());
        assert!(merged.iter().all(|record| record.etag.is_some()));
        let ids = merged.iter().map(|record| record.id.clone()).collect();
        let saved = Answer::Saved(Ok(server.modify(merged.clone())), ids);
        assert!(step(&mut queue, &mut doc.ws, vec![saved]).is_empty());
        assert!(!doc.ws.sync.has_unsent());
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
