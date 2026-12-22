//! Driving sync from a desktop app: network calls run on
//! two threads of their own, one pushing and one pulling, so a pull waiting on the backend
//! (long polling) never holds up an edit going out. The engine and the workspace stay on the
//! thread that owns them: [`SyncDriver::pump`] takes what the threads finished and hands them
//! the next calls. The threads call a wake function when they finish one, for the app to
//! schedule a pump; the app also pumps after each edit it saves.

use std::collections::HashSet;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

use flowie_core::images::{BlobInfo, ImageDir};
use flowie_sync::{blob_name, Backend, ChangeBatch, Envelope};

use crate::sync_queue::{Answer, Call, SyncQueue, BATCH};

use crate::{SyncPhase, Workspace};

/// Upload the image files `saves` refer to that the backend doesn't have yet, before the
/// records that refer to them. A file missing here is left out: the
/// record still goes, and shows a missing image elsewhere.
fn upload_images(backend: &mut dyn Backend, images: &ImageDir, saves: &[Envelope], uploaded: &mut HashSet<String>) -> Result<(), String> {
    for name in saves.iter().filter_map(Envelope::image) {
        let remote = blob_name(&name);
        if uploaded.contains(&remote) || !images.has(&name) {
            continue;
        }
        if !backend.has_blob(&remote)? {
            let bytes = images.read(&name).map_err(|e| e.to_string())?;
            backend.put_blob(&remote, bytes)?;
        }
        uploaded.insert(remote);
    }
    Ok(())
}

/// Download the image files fetched records refer to and this device doesn't have, so a
/// record shows its image as soon as it arrives. One the backend doesn't have is skipped.
fn download_images(backend: &mut dyn Backend, images: &ImageDir, batch: &ChangeBatch) -> Result<Vec<BlobInfo>, String> {
    let mut got: Vec<BlobInfo> = Vec::new();
    for name in batch.records.iter().filter_map(Envelope::image) {
        if images.has(&name) || got.iter().any(|b| b.name == name) {
            continue;
        }
        let remote = blob_name(&name);
        let Some(bytes) = backend.get_blob(&remote)? else { continue };
        got.extend(crate::keep_image(images, &bytes, &remote)?);
    }
    Ok(got)
}

/// Sync with one backend for an open workspace.
pub struct SyncDriver {
    queue: SyncQueue,
    saves: Sender<(Duration, Call)>,
    fetches: Sender<(Duration, Call)>,
    answers: Receiver<Answer>,
    /// How long a fetch waits on the backend once caught up.
    pub long_poll: Duration,
}

fn spawn_lane(
    mut backend: Box<dyn Backend + Send>,
    images: Option<ImageDir>,
    answers: Sender<Answer>,
    wake: Arc<dyn Fn() + Send + Sync>,
) -> Sender<(Duration, Call)> {
    let (tx, rx) = channel::<(Duration, Call)>();
    std::thread::Builder::new()
        .name("flowie-sync".into())
        .spawn(move || {
            // Image files known to be on the backend.
            let mut uploaded = HashSet::new();
            // Ends when the driver is dropped (its sender goes) or nobody listens any more.
            while let Ok((delay, call)) = rx.recv() {
                std::thread::sleep(delay);
                let answer = match call {
                    Call::Save(saves) => {
                        let ids = saves.iter().map(|e| e.id.clone()).collect();
                        let ready = match &images {
                            Some(images) => upload_images(backend.as_mut(), images, &saves, &mut uploaded),
                            None => Ok(()),
                        };
                        Answer::Saved(ready.and_then(|()| backend.modify(saves)), ids)
                    }
                    Call::Fetch { cursor, wait } => {
                        backend.set_wait(wait);
                        let fetched = backend.changes(cursor.as_deref(), BATCH).and_then(|batch| {
                            let got = match &images {
                                Some(images) => download_images(backend.as_mut(), images, &batch)?,
                                None => Vec::new(),
                            };
                            Ok((batch, got))
                        });
                        Answer::Fetched(fetched)
                    }
                };
                if answers.send(answer).is_err() {
                    break;
                }
                wake();
            }
        })
        .expect("a thread for sync");
    tx
}

impl SyncDriver {
    /// Start syncing `ws` through backends from `connect` (one per thread). `wake` is called
    /// from those threads whenever an answer is ready to [`pump`](Self::pump).
    pub fn start(ws: &Workspace, connect: impl Fn() -> Box<dyn Backend + Send>, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let (answer_tx, answers) = channel();
        SyncDriver {
            queue: SyncQueue::default(),
            saves: spawn_lane(connect(), ws.image_dir.clone(), answer_tx.clone(), wake.clone()),
            fetches: spawn_lane(connect(), ws.image_dir.clone(), answer_tx, wake),
            answers,
            long_poll: Duration::from_secs(30),
        }
    }

    /// Take the answers that came in, then start the next save and fetch. Call it when woken,
    /// and after saving edits (`Workspace::persist`) so they go out at once. Returns whether
    /// anything from the backend changed the tree.
    pub fn pump(&mut self, ws: &mut Workspace) -> bool {
        let (saves, fetches) = (&self.saves, &self.fetches);
        self.queue.pump(ws, self.answers.try_iter(), self.long_poll, |delay, call| {
            let lane = match &call {
                Call::Save(_) => saves,
                Call::Fetch { .. } => fetches,
            };
            lane.send((delay, call)).is_ok()
        })
    }

    /// Send nothing until the first fetch has caught up with the backend and
    /// [`release_saves`](Self::release_saves) is called: for a first sync, which looks at what
    /// the backend has before deciding what to send (an untouched tutorial isn't).
    pub fn hold_saves(&mut self) {
        self.queue.hold_saves();
    }

    pub fn release_saves(&mut self) {
        self.queue.release_saves();
    }

    /// The last fetch had nothing more waiting after it.
    pub fn caught_up(&self) -> bool {
        self.queue.caught_up()
    }

    /// How many records came from the backend since the driver started.
    pub fn received(&self) -> usize {
        self.queue.received()
    }

    /// Where sync stands now.
    pub fn phase(&self, ws: &Workspace) -> SyncPhase {
        self.queue.phase(ws)
    }
}
