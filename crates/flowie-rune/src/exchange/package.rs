//! A package stays in the review sheet until one explicit decision succeeds.
//! Both hosts submit the exact bytes the user reviewed, never a reopened path.
use std::{collections::HashSet, sync::Weak};

use flowie_core::package::Package;
use flowie_doc::api::PackageInspection;

use super::{Arc, BlobInfo, Destination, State, Target, Tx, idle};
use crate::overlays::Panel;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Import,
    Copy,
    Update,
}

pub(super) struct Prepared {
    package: Arc<Package>,
    missing_images: bool,
}

impl Prepared {
    pub(super) fn read(bytes: &[u8]) -> Result<Self, flowie_core::package::PackageError> {
        let (package, missing_images) = Package::read_with_image_status(bytes)?;
        Ok(Self { package: Arc::new(package), missing_images })
    }
}

pub(crate) struct Review {
    origin: Target,
    tree: u64,
    package: Arc<Package>,
    pending: Option<Arc<()>>,
    pub(crate) inspection: PackageInspection,
    pub(crate) parent: Option<String>,
    pub(crate) keep_completion: bool,
    pub(crate) has_completed: bool,
    pub(crate) missing_images: bool,
    pub(crate) take_theirs: HashSet<String>,
    pub(crate) conflicts_page: usize,
    pub(crate) picking: bool,
    pub(crate) parents: Vec<flowie_doc::api::BulletView>,
    pub(crate) message: Option<String>,
}

impl Review {
    pub(crate) fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub(crate) fn description(&self) -> &str {
        self.package.manifest.description.trim()
    }

    pub(crate) fn exported_at(&self) -> &str {
        &self.package.manifest.exported_at
    }

    pub(crate) fn allows(&self, action: Action) -> bool {
        !self.busy()
            && !self.picking
            && match action {
                Action::Import => !self.inspection.already_imported,
                Action::Copy => self.inspection.already_imported,
                Action::Update => self.inspection.update.is_some() && !self.missing_images,
            }
    }
}

fn editor_saved(s: &State) -> bool {
    let Some(id) = s.editing.as_deref() else { return true };
    let Some(edit) = s.field_key.as_ref().and_then(|key| s.fields.get(key)) else { return false };
    !edit.is_composing() && s.raw(id, s.note_mode) == Some(edit.text.as_str())
}

pub(super) fn open(s: &mut State, origin: Target, incoming: Prepared, tx: &mut Tx) {
    if !editor_saved(s) {
        s.hint(s.tr("Finish editing before importing a package.", "请先完成当前编辑，再导入分享包。"));
        return;
    }
    let Prepared { package, missing_images } = incoming;
    let inspection = match s.doc.inspect_package(&package) {
        Ok(inspection) => inspection,
        Err(e) => {
            s.error = Some(e.to_string());
            return;
        }
    };
    let parent = origin.root.clone();
    s.open(Panel::Package, tx);
    tx.scroll_to_instant("package-scroll", 0., 0.);
    s.overlay.package = Some(Box::new(Review {
        origin,
        tree: s.doc.ws.tree.instance_id(),
        has_completed: package.outline.nodes.iter().any(|n| n.completed),
        missing_images,
        package,
        inspection,
        parent,
        keep_completion: true,
        take_theirs: HashSet::new(),
        conflicts_page: 0,
        pending: None,
        picking: false,
        parents: Vec::new(),
        message: None,
    }));
}

fn failed(s: &mut State, message: String, tx: &mut Tx) {
    if let Some(review) = s.overlay.package.as_mut() {
        review.pending = None;
        review.message = Some(message);
        tx.scroll_to_instant("package-scroll", 0., 0.);
    }
}

fn dismiss(s: &mut State, tx: &mut Tx) {
    s.close_panel(tx);
    s.hint(s.tr("The destination changed. Please reopen the package.", "导入目标已变化，请重新打开分享包。"));
}

/// Run before writing images and again before committing. A remote change to
/// the active field is held by the workspace until its edit is released.
fn ready(s: &mut State, action: Action, tx: &mut Tx) -> bool {
    let Some(review) = &s.overlay.package else { return false };
    if !idle(s)
        || !editor_saved(s)
        || !review.origin.ticket.ptr_eq(&Arc::downgrade(&s.transfers.import))
        || review.tree != s.doc.ws.tree.instance_id()
        || review.origin.root != s.root
        || review.origin.field != s.field_key
    {
        dismiss(s, tx);
        return false;
    }
    if let Some(previous) = s.doc.ws.editing() {
        let changed = !s.doc.ws.end_edit().is_empty();
        if s.doc.ws.tree.contains(previous) {
            s.doc.ws.begin_edit(previous);
        }
        if changed {
            s.refresh(true);
        }
    }
    let Some(review) = &s.overlay.package else { return false };
    if review.origin.root != s.root || review.origin.field != s.field_key {
        dismiss(s, tx);
        return false;
    }
    if action != Action::Update && review.parent.as_deref().is_some_and(|id| s.doc.bullet(id).is_err()) {
        let message = s.tr("Choose a destination that still exists.", "所选位置已不存在，请重新选择。");
        failed(s, message.into(), tx);
        return false;
    }
    let now = Destination::capture(s);
    if review.origin.revision == s.revision && review.origin.destination.as_ref() == Some(&now) {
        return true;
    }
    // Never apply a choice to a refreshed comparison, even if the changed
    // row looks unrelated or the number of conflicts stayed the same.
    let inspection = match s.doc.inspect_package(&review.package) {
        Ok(value) => value,
        Err(e) => {
            failed(s, e.to_string(), tx);
            return false;
        }
    };
    let msg = s.tr("The outline changed. Review the new comparison and confirm again.", "大纲已变更，请重新核对并确认。");
    if let Some(review) = s.overlay.package.as_mut() {
        review.origin.revision = s.revision;
        review.origin.destination = Some(now);
        review.inspection = inspection;
        review.take_theirs.clear();
        review.conflicts_page = 0;
    }
    failed(s, msg.into(), tx);
    false
}

#[derive(Clone)]
struct Request {
    transfer: Weak<()>,
    ticket: Weak<()>,
    action: Action,
}

impl Request {
    fn active(&self) -> bool {
        // Closing the sheet drops the decision ticket. Exiting the workspace
        // also invalidates the transfer even if the last view is still alive.
        self.transfer.strong_count() > 0 && self.ticket.strong_count() > 0
    }
}

fn start(s: &mut State, action: Action, tx: &mut Tx) -> Option<Request> {
    if !s.overlay.package.as_ref()?.allows(action) || !ready(s, action, tx) {
        return None;
    }
    let review = s.overlay.package.as_mut()?;
    review.message = None;
    let token = review.pending.insert(Arc::new(()));
    Some(Request { transfer: review.origin.ticket.clone(), ticket: Arc::downgrade(token), action })
}

pub(crate) fn confirm(s: &mut State, action: Action, tx: &mut Tx) {
    let Some(request) = start(s, action, tx) else { return };
    let Some(review) = &s.overlay.package else { return };
    if review.package.images.is_empty() {
        finish(s, request, Ok(Vec::new()), tx);
    } else {
        let package = review.package.clone();
        store(s, package, request, tx);
    }
}

fn finish(s: &mut State, request: Request, result: Result<Vec<BlobInfo>, String>, tx: &mut Tx) {
    if !request.active() {
        return;
    }
    let blobs = match result {
        Ok(blobs) => blobs,
        Err(message) => return failed(s, message, tx),
    };
    if !ready(s, request.action, tx) {
        return;
    }
    let Some(review) = &s.overlay.package else { return };
    if request.action == Action::Update {
        let Some(plan) = &review.inspection.update else { return };
        let take = review.take_theirs.iter().cloned().collect::<Vec<_>>();
        let result = s.doc.update_stored_package(&review.package, &take, blobs);
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(e) => return failed(s, e.to_string(), tx),
        };
        let changed = plan.changed as usize + take.len();
        let (added, removed) = (plan.added, plan.removed);
        s.overlay.close();
        s.clear_selection();
        s.finish_edit(Ok(outcome), tx);
        s.undo_notice(if s.prefs.zh {
            format!("已更新 {changed} 项，新增 {added} 项，移入回收站 {removed} 项")
        } else {
            format!("Updated {changed}, added {added}, moved {removed} to Trash")
        });
    } else {
        let parent = review.parent.clone();
        let result = s.doc.import_stored_package(&review.package, parent.as_deref(), review.keep_completion, blobs);
        let imported = match result {
            Ok(value) => value,
            Err(e) => return failed(s, e.to_string(), tx),
        };
        s.overlay.close();
        if parent != s.root {
            s.go(parent, tx);
        }
        s.import_result(Ok(imported), tx);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn store(s: &mut State, package: Arc<Package>, request: Request, tx: &mut Tx) {
    let Some(dir) = s.doc.ws.image_dir.clone() else {
        let message = s.tr("Image storage is unavailable.", "图片存储不可用。");
        return failed(s, message.into(), tx);
    };
    let token = request.clone();
    let write = move || {
        package
            .images
            .values()
            .map(|bytes| {
                if !token.active() {
                    return Err("Cancelled".to_owned());
                }
                dir.put(bytes).map_err(|e| e.to_string())
            })
            .collect()
    };
    if let Some(handle) = s.app_handle.clone() {
        if let Err(e) = rune::task::spawn("Flowie package attachments", move || {
            let result = write();
            handle.update(move |s, tx| finish(s, request, result, tx));
        }) {
            failed(s, e.to_string(), tx);
        }
    } else {
        finish(s, request, write(), tx);
    }
}

#[cfg(target_arch = "wasm32")]
fn store(s: &mut State, package: Arc<Package>, request: Request, tx: &mut Tx) {
    let Some(handle) = s.app_handle.clone() else {
        let message = s.tr("Image storage is unavailable.", "图片存储不可用。");
        return failed(s, message.into(), tx);
    };
    wasm_bindgen_futures::spawn_local(async move {
        if !request.active() {
            return;
        }
        let files = package.images.iter().map(|(name, bytes)| (Some(name.as_str()), bytes.as_slice()));
        let result = crate::web::images::keep(files).await;
        if request.active() {
            handle.update(move |s, tx| finish(s, request, result, tx));
        }
    });
}
