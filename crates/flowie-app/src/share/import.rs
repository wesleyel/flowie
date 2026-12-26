//! Standalone share-package import & update modal (`Entity<PackageImportModal>`).

use std::collections::HashSet;
use std::path::Path;

use flowie_core::package::UpdatePlan;
use flowie_core::package::{package_import_state, ImportComparison, ImportOptions, Package, EXTENSION};
use flowie_core::store::ImportState;
use flowie_core::{NodeId, ROOT};
use gpui::{prelude::*, Context, Entity, EventEmitter, FocusHandle, Render, ScrollHandle, SharedString, Window};

use crate::services::file_service::PreparedPackage;
use crate::services::session::{date_time, DocumentSession};
use crate::share::size_label;
use flowie_ui::components::package_modal::{
    PackageConflictView, PackageImportIntent, PackageImportView, PackageLayout, PackagePreviewLine, CONFLICTS_SHOWN, PREVIEW_LINES,
};
use flowie_ui::i18n::t;
use flowie_ui::ui::anim::EnterAnim;
use flowie_ui::ui::theme::ActiveTheme;

pub fn is_package(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

#[cfg_attr(target_family = "wasm", allow(dead_code))]
pub fn path_from_url(url: &str) -> Option<std::path::PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?, 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    Some(String::from_utf8(out).ok()?.into())
}

#[derive(Clone, Debug)]
pub enum PackageImportEvent {
    PickParent,
    Applied { parent: NodeId, highlight_nodes: Vec<NodeId>, reveal_node: Option<NodeId>, toast: String },
    Toast(String),
    Close,
}

pub struct PackageImportModal {
    session: Entity<DocumentSession>,
    pub comparison: ImportComparison,
    pub take_theirs: HashSet<NodeId>,
    scroll: ScrollHandle,
    pub package: Package,
    pub parent: NodeId,
    pub keep_completion: bool,
    has_completed: bool,
    bytes: usize,
    preview: Vec<(usize, String)>,
    more: usize,
    focus: FocusHandle,
    pub(crate) entrance: EnterAnim,
}

impl EventEmitter<PackageImportEvent> for PackageImportModal {}

impl PackageImportModal {
    pub fn update_mut(&mut self) -> Option<(&UpdatePlan, &mut HashSet<NodeId>)> {
        Some((self.comparison.update.as_ref()?, &mut self.take_theirs))
    }
}

impl PackageImportModal {
    pub fn new(prepared: PreparedPackage, session: Entity<DocumentSession>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let preview_items = prepared.package.preview_items(PREVIEW_LINES, 1);
        let has_completed = prepared.package.outline.nodes.iter().any(|n| n.completed);
        let mut preview = Vec::new();
        fn walk(items: &[flowie_core::Item], depth: usize, out: &mut Vec<(usize, String)>) {
            for it in items {
                if out.len() >= PREVIEW_LINES {
                    return;
                }
                out.push((depth, flowie_core::markup::plain_text(&it.text)));
                if depth < 1 {
                    walk(&it.children, depth + 1, out);
                }
            }
        }
        walk(&preview_items, 0, &mut preview);
        let more = prepared.package.outline.nodes.len().saturating_sub(preview.len());
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            session,
            comparison: prepared.comparison,
            take_theirs: HashSet::new(),
            scroll: ScrollHandle::new(),
            package: prepared.package,
            parent: ROOT,
            keep_completion: true,
            has_completed,
            bytes: prepared.bytes,
            preview,
            more,
            focus,
            entrance: EnterAnim::start(cx),
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.focus, cx);
    }

    pub fn focus_handle(&self) -> gpui::FocusHandle {
        self.focus.clone()
    }

    pub fn set_parent(&mut self, target: NodeId, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        self.parent = if s.ws.tree.contains(target) { s.ws.tree.source(target) } else { ROOT };
        cx.notify();
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        let update = self.comparison.update.as_ref().is_some_and(|plan| !plan.is_empty());
        if update {
            self.update_now(cx);
        } else {
            self.import_now(cx);
        }
    }

    fn prepare_apply(&mut self, cx: &mut Context<Self>) -> bool {
        let current_rev = self.session.read(cx).ws.tree.revision();
        if self.comparison.revision != current_rev {
            let refreshed = self.session.read(cx).compare_package(&self.package);
            match refreshed {
                Ok(comp) => {
                    self.comparison = comp;
                    self.take_theirs.clear();
                    cx.emit(PackageImportEvent::Toast(t!("package.import.outline_changed").to_string()));
                }
                Err(err) => cx.emit(PackageImportEvent::Toast(err)),
            }
            cx.notify();
            return false;
        }
        let pkg = &self.package;
        let res: Result<Vec<flowie_core::images::BlobInfo>, String> = self.session.update(cx, |s, _| match &s.ws.image_dir {
            Some(dir) => pkg.write_images(dir).map_err(crate::services::session::image_error),
            None if pkg.images.is_empty() => Ok(Vec::new()),
            None => pkg.images.values().map(|bytes| s.store_image_raw(bytes)).collect(),
        });
        match res {
            Ok(blobs) => {
                self.session.update(cx, |s, _| {
                    for blob in blobs {
                        s.ws.record_blob(blob);
                    }
                });
                true
            }
            Err(err) => {
                cx.emit(PackageImportEvent::Toast(err));
                cx.notify();
                false
            }
        }
    }

    pub fn import_now(&mut self, cx: &mut Context<Self>) {
        if !self.prepare_apply(cx) {
            return;
        }
        let already = self.comparison.already;
        let before_comp = self.comparison.before.clone();
        let keep = self.keep_completion;
        let mut parent = self.parent;
        let pkg = &self.package;
        let count = pkg.outline.nodes.len();
        let title = pkg.manifest.title.clone();

        let roots = self.session.update(cx, |s, cx| {
            parent = if s.ws.tree.contains(parent) { parent } else { ROOT };
            let index = s.ws.tree.children(parent).len();
            let opts = ImportOptions { fresh_ids: already, keep_completion: keep };
            let (roots, id_map) = pkg.insert_into_mapped(&mut s.ws.tree, parent, index, opts);
            s.ws.tree.set_collapsed(parent, false);
            let now = flowie_core::tree::now_millis();
            let before = if already { ImportState { roots: roots.clone(), ..Default::default() } } else { before_comp };
            let after = package_import_state(pkg, &id_map, now);
            s.commit_structure(None, None, Some((before, after)), true, false, cx);
            roots
        });

        let reveal_node = roots.first().copied();
        cx.emit(PackageImportEvent::Applied {
            parent,
            highlight_nodes: roots,
            reveal_node,
            toast: t!("toast.package_imported", count = count, title = title),
        });
    }

    pub fn update_now(&mut self, cx: &mut Context<Self>) {
        if !self.prepare_apply(cx) {
            return;
        }
        let Some(plan) = self.comparison.update.as_ref() else { return };
        let take_theirs = &self.take_theirs;
        let before_comp = self.comparison.before.clone();
        let pkg = &self.package;
        let title = pkg.manifest.title.clone();
        let taken = plan.conflicts.iter().filter(|id| take_theirs.contains(id)).count();
        let changed = plan.changed.len() + taken;
        let added = plan.added.len();
        let removed = plan.removed.len();

        let (touched, parent) = self.session.update(cx, |s, cx| {
            let mut touched = pkg.apply_update(&mut s.ws.tree, plan, take_theirs);
            for &id in &plan.removed {
                s.ws.tree.trash(id);
            }
            let after = package_import_state(pkg, plan.id_map(), flowie_core::tree::now_millis());
            s.commit_structure(None, None, Some((before_comp, after)), true, false, cx);
            touched.retain(|id| s.ws.tree.contains(*id));
            (touched, self.parent)
        });

        cx.emit(PackageImportEvent::Applied {
            parent,
            highlight_nodes: touched,
            reveal_node: None,
            toast: t!("package.update.done", title = title, changed = changed, added = added, removed = removed),
        });
    }

    fn on_intent(&mut self, intent: &PackageImportIntent, _window: &mut Window, cx: &mut Context<Self>) {
        match *intent {
            PackageImportIntent::PickParent => cx.emit(PackageImportEvent::PickParent),
            PackageImportIntent::ToggleKeepCompletion => {
                self.keep_completion = !self.keep_completion;
                cx.notify();
            }
            PackageImportIntent::SetConflict { index, take_theirs } => {
                if let Some(&id) = self.comparison.update.as_ref().and_then(|plan| plan.conflicts.get(index)) {
                    if take_theirs {
                        self.take_theirs.insert(id);
                    } else {
                        self.take_theirs.remove(&id);
                    }
                    cx.notify();
                }
            }
            PackageImportIntent::ImportCopy => self.import_now(cx),
            PackageImportIntent::Confirm => self.finish(cx),
            PackageImportIntent::Close => cx.emit(PackageImportEvent::Close),
        }
    }
}

impl Render for PackageImportModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let m = &self.package.manifest;
        let title: SharedString = if m.title.trim().is_empty() { t!("common.untitled").into() } else { m.title.clone().into() };
        let from: SharedString = t!(
            "package.import.from",
            name = if m.exported_by.name.is_empty() { "?" } else { &m.exported_by.name },
            date = date_time(m.exported_at_millis())
        )
        .into();
        let summary: SharedString =
            t!("package.export.summary", count = self.package.outline.nodes.len(), size = size_label(self.bytes)).into();
        let s = self.session.read(cx);
        let parent_label: SharedString =
            if s.ws.tree.contains(self.parent) { s.node_label(self.parent).into() } else { t!("common.home").into() };
        let update = self.comparison.update.as_ref();
        let can_update = update.is_some_and(|plan| !plan.is_empty());
        let layout = PackageLayout::measure(window.viewport_size(), theme.ui_scale, can_update);
        let description = (!m.description.trim().is_empty()).then(|| SharedString::from(m.description.clone()));
        let preview = self.preview.iter().map(|(depth, text)| PackagePreviewLine { depth: *depth, text: text.clone().into() }).collect();
        let note = self.comparison.already.then(|| match update {
            Some(plan) if plan.is_empty() => t!("package.update.nothing").into(),
            Some(plan) => t!(
                "package.update.summary",
                changed = plan.changed.len(),
                added = plan.added.len(),
                removed = plan.removed.len(),
                conflicts = plan.conflicts.len()
            )
            .into(),
            None => t!("package.import.already").into(),
        });
        let (conflicts, more_conflicts) = match update.filter(|plan| !plan.conflicts.is_empty()) {
            Some(plan) => {
                let items = plan
                    .conflicts
                    .iter()
                    .take(CONFLICTS_SHOWN)
                    .filter_map(|&id| {
                        let mine = flowie_core::markup::plain_text(&s.ws.tree.get(id)?.text);
                        let theirs = flowie_core::markup::plain_text(&self.package.update_conflict(plan, id)?.text);
                        Some(PackageConflictView {
                            key: id.as_usize(),
                            mine: mine.into(),
                            theirs: theirs.into(),
                            take_theirs: self.take_theirs.contains(&id),
                        })
                    })
                    .collect();
                (items, plan.conflicts.len().saturating_sub(CONFLICTS_SHOWN))
            }
            None => (Vec::new(), 0),
        };

        let view = PackageImportView {
            title,
            from,
            summary,
            description,
            preview,
            more_preview: self.more,
            parent_label,
            has_completed: self.has_completed,
            keep_completion: self.keep_completion,
            already: self.comparison.already,
            can_update,
            note,
            conflicts,
            more_conflicts,
        };
        let motion = self.entrance.sample(window, cx);
        view.paint_modal_with_motion(layout, &self.focus, &self.scroll, motion, cx, cx.listener(Self::on_intent))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_urls_become_paths() {
        assert_eq!(path_from_url("file:///Users/a/My%20Notes.flowie"), Some("/Users/a/My Notes.flowie".into()));
        assert_eq!(path_from_url("file:///tmp/%E7%AC%94%E8%AE%B0.flowie"), Some("/tmp/笔记.flowie".into()));
        assert_eq!(path_from_url("https://x.org/a.flowie"), None);
        assert!(is_package(Path::new("/a/b.FLOWIE")));
        assert!(!is_package(Path::new("/a/b.md")));
    }

    use flowie_ui::components::package_modal::ACTION_GAP;
    use gpui::{div, px, size};

    #[cfg(not(target_family = "wasm"))]
    #[gpui::test]
    fn package_preview_scrolls_above_actions_and_escape_only_closes(cx: &mut gpui::TestAppContext) {
        use flowie_core::{package::ExportMeta, Tree};
        use flowie_doc::Workspace;

        // Give the real, absolutely positioned scrim its normal containing block.
        struct Host(Entity<PackageImportModal>);
        impl Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().relative().size_full().child(self.0.clone())
            }
        }

        // Separate in-memory trees, no file dialog, store, image loader or apply action.
        let mut source = Tree::new();
        let root = source.create_at(ROOT, 0, "Notebook");
        for i in 0..=PREVIEW_LINES {
            let child = source.create_at(root, i, &format!("Part {i}"));
            source.set_completed(child, i == 0);
        }
        let meta = ExportMeta { title: "Notebook".into(), description: "Preview only".into(), ..Default::default() };
        let package = Package::export_with(&source, &[root], Default::default(), meta, |_| panic!("unexpected image request"));
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let revision = session.read_with(cx, |s, _| s.ws.tree.revision());
        let comparison = ImportComparison { revision, before: ImportState::default(), already: false, update: None };
        let prepared = PreparedPackage { bytes: package.manifest.stats.bytes as usize, package, comparison };
        let (host, cx) = cx.add_window_view(|window, cx| {
            let modal = cx.new(|cx| PackageImportModal::new(prepared, session.clone(), window, cx));
            Host(modal)
        });
        let modal = host.read_with(cx, |h, _| h.0.clone());
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let observed = events.clone();
        let _sub = cx.update(|_, cx| cx.subscribe(&modal, move |_, ev: &PackageImportEvent, _| observed.borrow_mut().push(ev.clone())));

        cx.simulate_resize(size(px(1280.), px(800.)));
        cx.run_until_parked();
        modal.read_with(cx, |m, _| {
            assert_eq!(m.preview.len(), PREVIEW_LINES);
            assert_eq!(m.preview[0], (0, "Notebook".to_string()));
            assert_eq!(m.preview[1], (1, "Part 0".to_string()));
            assert_eq!(m.more, 2);
            assert!(m.has_completed && m.keep_completion);
            assert!(m.scroll.bounds().size.width > px(300.));
        });

        let view = size(px(1280.), px(320.));
        cx.simulate_resize(view);
        cx.run_until_parked();
        modal.read_with(cx, |m, cx| {
            let layout = PackageLayout::measure(view, cx.theme().ui_scale, false);
            let bounds = m.scroll.bounds();
            assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
            assert!(bounds.left() >= px(8.) && bounds.right() <= view.width - px(8.));
            assert!(bounds.top() >= px(8.) && bounds.bottom() + layout.button + px(2. * ACTION_GAP + 1.) <= view.height - px(8.));
            assert!(m.scroll.max_offset().y > px(0.));
        });
        assert!(events.borrow().is_empty());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(matches!(events.borrow().as_slice(), [PackageImportEvent::Close]));
        session.read_with(cx, |s, _| {
            assert_eq!(s.ws.tree.revision(), revision);
            assert!(s.ws.tree.children(ROOT).is_empty());
        });
    }
}
