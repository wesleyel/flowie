//! Standalone share-package import & update modal (`Entity<PackageImportModal>`).

use std::collections::HashSet;
use std::path::Path;

#[cfg(feature = "screenshots")]
use flowie_core::package::UpdatePlan;
use flowie_core::package::{package_import_state, ImportComparison, ImportOptions, Package, EXTENSION};
use flowie_core::store::ImportState;
use flowie_core::{NodeId, ROOT};
use gpui::{
    div, prelude::*, px, Context, Entity, EventEmitter, FocusHandle, FontWeight, MouseButton, Render, ScrollHandle, SharedString, Window,
};

use crate::i18n::t;
use crate::services::file_service::PreparedPackage;
use crate::services::session::{date_time, DocumentSession};
use crate::share::size_label;
use crate::ui::button::{button, Variant};
use crate::ui::theme::active_theme;

const CONFLICTS_SHOWN: usize = 6;
const PREVIEW_LINES: usize = 8;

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
}

impl EventEmitter<PackageImportEvent> for PackageImportModal {}

#[cfg(feature = "screenshots")]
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
}

impl Render for PackageImportModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = active_theme(cx);
        let m = &self.package.manifest;
        let title = if m.title.trim().is_empty() { t!("common.untitled").to_string() } else { m.title.clone() };
        let from = t!(
            "package.import.from",
            name = if m.exported_by.name.is_empty() { "?" } else { &m.exported_by.name },
            date = date_time(m.exported_at_millis())
        );
        let summary = t!("package.export.summary", count = self.package.outline.nodes.len(), size = size_label(self.bytes));
        let s = self.session.read(cx);
        let parent_label = if s.ws.tree.contains(self.parent) { s.node_label(self.parent) } else { t!("common.home").to_string() };
        let (keep, has_completed, already) = (self.keep_completion, self.has_completed, self.comparison.already);
        let update = self.comparison.update.as_ref();

        let lines = self.preview.iter().map(|(depth, text)| {
            div()
                .flex()
                .items_start()
                .gap_2()
                .pl(px(*depth as f32 * 16.))
                .child(div().flex_none().mt(px(9.)).size(px(4.)).rounded_full().bg(theme.faint))
                .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(text.clone()))
        });
        let more = (self.more > 0).then(|| div().pl(px(12.)).text_color(theme.muted).child(t!("package.import.more", count = self.more)));
        let preview = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p_3()
            .rounded(px(crate::ui::theme::R_MD))
            .bg(theme.input_bg)
            .border_1()
            .border_color(theme.border)
            .children(lines)
            .children(more);

        let description = (!m.description.trim().is_empty()).then(|| div().text_color(theme.text).child(m.description.clone()));
        let put_in = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().text_color(theme.muted).child(t!("package.import.put_in")))
            .child(div().font_weight(FontWeight::MEDIUM).child(parent_label))
            .child(
                button(theme, "package-put-in", Variant::Link)
                    .child(t!("package.import.change"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PackageImportEvent::PickParent))),
            );

        let completed = has_completed.then(|| {
            div()
                .id("package-keep-completion")
                .flex()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .child(crate::ui::controls::checkbox(theme, keep))
                .child(t!("package.import.keep_completion"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.keep_completion = !keep;
                    cx.notify();
                }))
        });

        let can_update = update.is_some_and(|plan| !plan.is_empty());
        let note = already.then(|| {
            let text = match update {
                Some(plan) if plan.is_empty() => t!("package.update.nothing").to_string(),
                Some(plan) => t!(
                    "package.update.summary",
                    changed = plan.changed.len(),
                    added = plan.added.len(),
                    removed = plan.removed.len(),
                    conflicts = plan.conflicts.len()
                ),
                None => t!("package.import.already").to_string(),
            };
            div().text_size(px(12.)).text_color(theme.muted).child(text)
        });

        let conflicts = update.filter(|plan| !plan.conflicts.is_empty()).map(|plan| {
            let rows: Vec<_> = plan
                .conflicts
                .iter()
                .take(CONFLICTS_SHOWN)
                .filter_map(|&id| {
                    let mine = flowie_core::markup::plain_text(&s.ws.tree.get(id)?.text);
                    let theirs = flowie_core::markup::plain_text(&self.package.update_conflict(plan, id)?.text);
                    let theirs_on = self.take_theirs.contains(&id);
                    let choice = |label: &'static str, on: bool, pick_theirs: bool| {
                        crate::ui::segmented::segment(theme, SharedString::from(format!("conflict-{id}-{pick_theirs}")), on)
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if pick_theirs {
                                    this.take_theirs.insert(id);
                                } else {
                                    this.take_theirs.remove(&id);
                                }
                                cx.notify();
                            }))
                    };
                    Some(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .py_1()
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(div().w(px(56.)).flex_none().text_color(theme.muted).child(t!("package.update.mine")))
                                    .child(div().min_w_0().child(mine)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(div().w(px(56.)).flex_none().text_color(theme.muted).child(t!("package.update.theirs")))
                                    .child(div().min_w_0().child(theirs)),
                            )
                            .child(
                                crate::ui::segmented::track(theme)
                                    .child(choice(t!("package.update.keep_mine"), !theirs_on, false))
                                    .child(choice(t!("package.update.take_theirs"), theirs_on, true)),
                            ),
                    )
                })
                .collect();
            let more = plan.conflicts.len().saturating_sub(CONFLICTS_SHOWN);
            div()
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .rounded(px(crate::ui::theme::R_MD))
                .border_1()
                .border_color(theme.border)
                .text_size(px(12.))
                .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.text).child(t!("package.update.conflicts_heading")))
                .children(rows)
                .children((more > 0).then(|| div().text_color(theme.muted).child(t!("package.update.more_conflicts", count = more))))
        });

        let buttons = div()
            .flex()
            .justify_end()
            .gap_2()
            .child(
                button(theme, "package-import-cancel", Variant::Secondary)
                    .child(t!("package.export.cancel"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PackageImportEvent::Close))),
            )
            .when(can_update, |d| {
                d.child(
                    button(theme, "package-import-copy", Variant::Secondary)
                        .child(t!("package.import.import_copy"))
                        .on_click(cx.listener(|this, _, _, cx| this.import_now(cx))),
                )
            })
            .child(
                button(theme, "package-import", Variant::Primary)
                    .child(if can_update {
                        t!("package.update.update")
                    } else if already {
                        t!("package.import.import_copy")
                    } else {
                        t!("package.import.import")
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.finish(cx))),
            );

        let content = div()
            .id("package-import-content")
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .max_h((window.viewport_size().height - px(110.)).max(px(80.)))
            .pr_2()
            .flex()
            .flex_col()
            .gap_3()
            .child(crate::ui::text::overline(theme, t!("package.import.heading")))
            .child(crate::ui::text::page_title(theme, title, Some(format!("{from} · {summary}").into())))
            .children(description)
            .child(preview)
            .child(put_in)
            .children(completed)
            .children(note)
            .children(conflicts);

        let card = crate::ui::surface::sheet(theme, "package-import-card")
            .w(px(460.))
            .max_w(gpui::relative(0.9))
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .child(crate::ui::scrollbar::area("package-import-scroll", &self.scroll, theme, content))
            .child(buttons.flex_none());

        crate::ui::surface::scrim(theme)
            .track_focus(&self.focus)
            .items_center()
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(PackageImportEvent::Close)))
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.modifiers.modified() {
                    return;
                }
                match ev.keystroke.key.as_str() {
                    "escape" => {
                        cx.stop_propagation();
                        cx.emit(PackageImportEvent::Close);
                    }
                    "enter" => {
                        cx.stop_propagation();
                        this.finish(cx);
                    }
                    _ => {}
                }
            }))
            .child(card)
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
}
