//! Reference-count chip and the page footer (backlinks and ghost row).

use std::cell::Cell;
use std::num::NonZeroUsize;
use std::rc::Rc;

use flowie_core::{NodeId, Tree, ROOT};
use flowie_doc::summary::RowSummary;
use gpui::{prelude::*, AnyElement, Context, MouseButton, Window};

use super::rows::{MarkLayout, RowMarks};
use crate::page::{title_inset, OverlayRequest, PageEvent, PAD_X};
pub(super) use flowie_ui::components::outline::footer::footer_min_height;
use flowie_ui::components::outline::footer::{
    outline_reference_chip, outline_row_marks_with_source, outline_row_summary, outline_row_template_badge, outline_title_template_badge,
    FooterSectionKind, FooterSectionView, OutlineFooter, OutlineFooterIntent, ReferenceChipProps, RowSummaryProps, RowTemplateBadgeProps,
    SummaryCount, TemplateBadgeIntent, TitleTemplateBadgeProps,
};
use flowie_ui::i18n::t;
use flowie_ui::ui::theme::{ActiveTheme, Theme};

use super::backlinks::BacklinkListOpts;
use super::popover::PopoverKind;
use super::NodePage;

/// Backlinks and mirrors the footer lists at first, and adds on each "Show more": each one
/// lays out a path and a snippet every frame the footer is on screen.
pub(crate) const FOOTER_PAGE: usize = 50;

/// Local view state only. Paging one section must not lay out another
/// batch of rich rows in the other section, even when both are present.
pub(crate) struct FooterPages {
    links: usize,
    mirrors: usize,
    /// The title and collapsed bar share one count without evicting the hot rows or sorting the footer.
    title_count: Option<(FooterKey, usize)>,
    #[cfg(test)]
    pub(super) title_walks: Cell<usize>,
    #[cfg(test)]
    pub(super) bar: (Option<usize>, bool),
}

impl Default for FooterPages {
    fn default() -> Self {
        Self {
            links: FOOTER_PAGE,
            mirrors: FOOTER_PAGE,
            title_count: None,
            #[cfg(test)]
            title_walks: Cell::default(),
            #[cfg(test)]
            bar: Default::default(),
        }
    }
}

/// Only ordered ids and counts: paths, labels, snippets and layout still use the live tree.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct FooterKey {
    src: NodeId,
    tree: u64,
    structure_rev: u64,
    reference_rev: u64,
}

impl FooterKey {
    fn new(tree: &Tree, src: NodeId) -> Self {
        Self { src, tree: tree.instance_id(), structure_rev: tree.structure_rev(), reference_rev: tree.reference_rev() }
    }

    fn same_revision(self, other: Self) -> bool {
        self.tree == other.tree && self.structure_rev == other.structure_rev && self.reference_rev == other.reference_rev
    }
}

/// Repeated key → prediction lookups include zeros. Keep the two most
/// recently counted *linked* sources as well: interleaved mirrors should
/// not have to walk their incoming links again after every plain row.
#[derive(Default)]
pub(super) struct RowLinkCounts {
    last: Cell<Option<(FooterKey, usize)>>,
    linked: [Cell<Option<(NodeId, NonZeroUsize)>>; 2],
}

impl RowLinkCounts {
    fn get_or_count(&self, key: FooterKey, count: impl FnOnce() -> usize) -> usize {
        if let Some((prior, n)) = self.last.get() {
            if prior == key {
                return n;
            }
            // Both slots share the last lookup's tree and revisions.
            if prior.same_revision(key) {
                for slot in &self.linked {
                    let Some((src, value)) = slot.get() else { break };
                    if src == key.src {
                        self.last.set(Some((key, value.get())));
                        return value.get();
                    }
                }
            } else {
                self.linked[0].set(None);
                self.linked[1].set(None);
            }
        }
        let n = count();
        if let Some(value) = NonZeroUsize::new(n) {
            self.linked[1].set(self.linked[0].replace(Some((key.src, value))));
        }
        self.last.set(Some((key, n)));
        n
    }
}

/// The bullets linking to the page and the page's mirrors, in outline order.
#[derive(Default)]
pub(crate) struct FooterRefs {
    pub links: Vec<NodeId>,
    pub mirrors: Vec<NodeId>,
}

impl NodePage {
    /// Only changes to membership or structure require sorting the same source again.
    fn footer_refs(&mut self, cx: &Context<Self>) -> (NodeId, Rc<FooterRefs>) {
        let tree = &self.session.read(cx).ws.tree;
        if self.model.zoom == ROOT {
            return (ROOT, Rc::default());
        }
        let src = tree.source(self.model.zoom);
        let key = FooterKey::new(tree, src);
        if let Some((cached, refs)) = &self.footer_refs {
            if *cached == key {
                return (src, Rc::clone(refs));
            }
        }
        let refs = Rc::new(FooterRefs { links: tree.backlinks(src), mirrors: tree.mirrors_of(src) });
        self.footer_refs = Some((key, Rc::clone(&refs)));
        (src, refs)
    }

    #[cfg(test)]
    pub(crate) fn show_more_footer_refs(&mut self, cx: &mut Context<Self>) {
        self.show_more_footer_group(false, cx);
    }

    fn show_more_footer_group(&mut self, mirror: bool, cx: &mut Context<Self>) {
        let limit = if mirror { &mut self.footer_shown.mirrors } else { &mut self.footer_shown.links };
        *limit = limit.saturating_add(FOOTER_PAGE);
        self.invalidate_footer_height();
        cx.notify();
    }

    /// How many backlinks and mirrors the footer lists right now.
    #[cfg(test)]
    pub(crate) fn footer_listed(&mut self, cx: &Context<Self>) -> (usize, usize, Rc<FooterRefs>) {
        let (_, refs) = self.footer_refs(cx);
        (refs.links.len().min(self.footer_shown.links), refs.mirrors.len().min(self.footer_shown.mirrors), refs)
    }

    pub(super) fn row_marks(&self, id: NodeId, cx: &gpui::App) -> RowMarks {
        let session = self.session.read(cx);
        let tree = &session.ws.tree;
        let Some(node) = tree.get(id) else {
            return RowMarks::default();
        };
        let src = tree.source(id);
        if src == ROOT || !tree.contains(src) {
            return RowMarks::default();
        }
        let template = self.heights.template_slot(src, &session.templates);
        let references = self.heights.link_counts.get_or_count(FooterKey::new(tree, src), || tree.link_count(src));
        let mirror_source = (node.mirror != ROOT).then(|| self.mirror_source(id, cx)).flatten();
        RowMarks { template, references, mirror_source }
    }

    /// What the row of `id` says about the bullets below it. Quick capture and search results
    /// show only part of a branch, so its numbers would be wrong there.
    pub(super) fn row_summary(&self, id: NodeId, depth: u16, cx: &gpui::App) -> Option<SummaryCount> {
        if self.compact_capture || !self.model.query.is_empty() {
            return None;
        }
        let session = self.session.read(cx);
        let tree = &session.ws.tree;
        let node = tree.get(id)?;
        let collapsed = self.link_fold_override().unwrap_or(node.collapsed);
        match RowSummary::of(tree, id, depth, collapsed, session.hide_completed) {
            RowSummary::None => None,
            RowSummary::Children(n) => Some(SummaryCount::Children(n)),
            RowSummary::Todos(count) => Some(SummaryCount::Todos { done: count.done, total: count.total }),
        }
    }

    /// The marks of a row and the room they leave its text. `caption`: the row's line
    /// belongs to a picture or a query, which keep their full width.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn row_layout(
        &self,
        id: NodeId,
        depth: u16,
        width: f32,
        theme: &Theme,
        line_h: f32,
        caption: bool,
        cx: &gpui::App,
    ) -> (RowMarks, Option<SummaryCount>, MarkLayout) {
        let marks = self.row_marks(id, cx);
        let mut layout = marks.layout(width, theme, line_h, caption);
        let summary = (!caption).then(|| self.row_summary(id, depth, cx)).flatten();
        if let Some(count) = summary {
            layout = layout.with_summary(count, theme);
        }
        (marks, summary.filter(|_| layout.summary > 0.), layout)
    }

    pub(super) fn render_row_summary(
        &self,
        id: NodeId,
        count: SummaryCount,
        layout: MarkLayout,
        line_h: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let label = match count {
            SummaryCount::Children(n) => t!("outline.show_children", count = n),
            SummaryCount::Todos { done, total } => t!("outline.todo_progress", done = done, total = total),
        };
        let el = outline_row_summary(
            &theme,
            RowSummaryProps { id: ("row-summary", id.as_usize()).into(), count, layout, line_h, label: label.into() },
        )
        .debug_selector(move || format!("row-summary-{}", id.as_usize()));
        match count {
            SummaryCount::Children(_) => el
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.click_fold_arrow(id, window, cx);
                    }),
                )
                .into_any_element(),
            SummaryCount::Todos { .. } => el.into_any_element(),
        }
    }

    pub(super) fn render_row_marks(&self, id: NodeId, marks: RowMarks, layout: MarkLayout, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !marks.present() {
            return None;
        }
        let theme = cx.theme();
        let (src, template) = {
            let session = self.session.read(cx);
            let src = session.ws.tree.source(id);
            let entry = marks.template.and_then(|i| session.templates.get(i)).filter(|item| item.id == src);
            (src, entry.map(|item| (item.id, item.abbr.clone())))
        };
        let template_badge = template.map(|(target, abbr)| {
            outline_row_template_badge(
                &theme,
                RowTemplateBadgeProps {
                    id: ("template-badge", id.as_usize()).into(),
                    title: t!("outline.template_badge").into(),
                    abbr: (!abbr.is_empty()).then(|| abbr.into()),
                    width: layout.template,
                    line_h: layout.line,
                },
                cx.listener(move |_, intent: &TemplateBadgeIntent, _, cx| match intent {
                    TemplateBadgeIntent::Open => {
                        cx.emit(PageEvent::OpenOverlay(OverlayRequest::Templates(Some(target))));
                    }
                }),
            )
        });
        let reference_chip = (marks.references > 0).then(|| self.reference_badge(src, marks.references, Some(layout), cx));
        let source = marks.mirror_source.map(|target| self.render_mirror_source(id, target, layout, cx));
        Some(outline_row_marks_with_source(&theme, layout, template_badge, reference_chip, source))
    }

    pub(super) fn render_template_badge(&self, id: NodeId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let entry = self.session.read(cx).template_entry(id)?.clone();
        let theme = cx.theme();
        let label = if entry.abbr.is_empty() {
            t!("outline.template_badge").to_string()
        } else {
            format!("{} · /{}", t!("outline.template_badge"), entry.abbr)
        };
        let target_id = entry.id;
        Some(outline_title_template_badge(
            &theme,
            TitleTemplateBadgeProps { id: ("template-badge", id.as_usize()).into(), label: label.into() },
            cx.listener(move |_, intent: &TemplateBadgeIntent, _, cx| match intent {
                TemplateBadgeIntent::Open => {
                    cx.emit(PageEvent::OpenOverlay(OverlayRequest::Templates(Some(target_id))));
                }
            }),
        ))
    }

    pub(super) fn title_references(&mut self, cx: &gpui::App) -> Option<(NodeId, usize)> {
        let tree = &self.session.read(cx).ws.tree;
        let src = tree.source(self.model.zoom);
        let key = FooterKey::new(tree, src);
        let count = if let Some((_, refs)) = self.footer_refs.as_ref().filter(|(cached, _)| *cached == key) {
            refs.links.len()
        } else if let Some((_, n)) = self.footer_shown.title_count.filter(|(cached, _)| *cached == key) {
            n
        } else {
            #[cfg(test)]
            self.footer_shown.title_walks.set(self.footer_shown.title_walks.get() + 1);
            let n = tree.link_count(src);
            self.footer_shown.title_count = Some((key, n));
            n
        };
        (count > 0).then_some((src, count))
    }

    pub(super) fn reference_badge(&self, src_id: NodeId, count: usize, layout: Option<MarkLayout>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let kind = PopoverKind::References(src_id);
        let open = self.popover.is_open(&kind);
        let badge =
            outline_reference_chip(&theme, ReferenceChipProps { id: ("reference-count", src_id.as_usize()).into(), count, open, layout });
        self.popover_anchor(badge, kind, true, cx).into_any_element()
    }

    pub(super) fn render_footer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        if self.compact_capture {
            return OutlineFooter { sections: Vec::new(), inset: 0., min_height: 16., compact_capture: true }.paint(
                &theme,
                cx.listener(|this, intent: &OutlineFooterIntent, window, cx| {
                    if matches!(intent, OutlineFooterIntent::AppendAndEdit) && !this.reading_mode {
                        this.append_child_and_edit(window, cx);
                    }
                }),
            );
        }
        let (target_src, refs) = self.footer_refs(cx);
        let col_w = self.content_width(window, cx);
        let inset = title_inset(col_w, &theme.content);
        // The first breadcrumb has its own 4px hit padding. Its text,
        // the section title and the first reference share one margin.
        let path_w = (col_w - (inset - 4.) - PAD_X).max(0.);
        let mut sections = Vec::new();
        for (kind, mirror, title, ids) in [
            (FooterSectionKind::Links, false, t!("outline.linked_from"), &refs.links),
            (FooterSectionKind::Mirrors, true, t!("outline.mirrored_in"), &refs.mirrors),
        ] {
            if ids.is_empty() {
                continue;
            }
            let limit = if mirror { self.footer_shown.mirrors } else { self.footer_shown.links };
            let shown = &ids[..ids.len().min(limit)];
            let groups = self.render_backlink_groups(
                shown,
                BacklinkListOpts {
                    target: (!mirror).then_some(target_src),
                    mirror,
                    max_chars: 0,
                    path_width: path_w,
                    content_width: col_w,
                    popovers: true,
                    in_popover: false,
                },
                window,
                cx,
            );
            let show_more_label = (shown.len() < ids.len()).then(|| {
                let more = (ids.len() - shown.len()).min(FOOTER_PAGE);
                t!("outline.footer_show_more", count = more).into()
            });
            sections.push(FooterSectionView { kind, title: title.into(), total_count: ids.len(), show_more_label, groups });
        }
        let typewriter = self.config.read(cx).config().typewriter_mode;
        let min_h = footer_min_height(f32::from(window.viewport_size().height), self.model.display.is_empty(), typewriter);
        OutlineFooter { sections, inset, min_height: min_h, compact_capture: false }.paint_with_hint(
            &theme,
            (!self.reading_mode && self.model.query.is_empty()).then(|| t!("outline.append_hint").into()),
            cx.listener(|this, intent: &OutlineFooterIntent, window, cx| match *intent {
                OutlineFooterIntent::ShowMore(kind) => {
                    this.show_more_footer_group(kind == FooterSectionKind::Mirrors, cx);
                }
                OutlineFooterIntent::AppendAndEdit => {
                    if !this.reading_mode {
                        this.append_child_and_edit(window, cx);
                    }
                }
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::super::heights::Heights;
    use super::{FooterKey, NodePage, RowLinkCounts, FOOTER_PAGE};
    use crate::config::AppConfig;
    use crate::services::config_store::ConfigStore;
    use crate::services::session::DocumentSession;
    use flowie_core::{NodeId, Tree, ROOT};
    use flowie_doc::Workspace;
    use gpui::{AppContext as _, Context, IntoElement, Render, TestAppContext, Window};

    #[test]
    fn row_link_counts_walk_each_hot_source_once_between_plain_rows() {
        let mut tree = Tree::new();
        let a = tree.create_at(ROOT, 0, "A");
        let b = tree.create_at(ROOT, 1, "B");
        let ma = tree.create_mirror(a, ROOT, 2).unwrap();
        let mb = tree.create_mirror(b, ROOT, 3).unwrap();
        let both = format!("[A](flowie:{a}) [B](flowie:{b})");
        let only_a = format!("[A](flowie:{a})");
        // These rows have no incoming links, even the ones pointing at A or B.
        let plain: Vec<_> = (0..1024)
            .map(|i| {
                let text = match i {
                    0..64 => both.as_str(),
                    64..128 => only_a.as_str(),
                    _ => "",
                };
                tree.create_at(ROOT, 4 + i, text)
            })
            .collect();
        let cache = RowLinkCounts::default();
        let mut calls = [0; 3];
        let mut count = |id| {
            let src = tree.source(id);
            cache.get_or_count(FooterKey::new(&tree, src), || {
                let slot = if src == a {
                    0
                } else if src == b {
                    1
                } else {
                    2
                };
                calls[slot] += 1;
                tree.link_count(src)
            })
        };
        for (i, row) in plain.iter().copied().enumerate() {
            assert_eq!(count(if i % 2 == 0 { a } else { ma }), 128);
            assert_eq!(count(row), 0);
            assert_eq!(count(row), 0);
            assert_eq!(count(if i % 2 == 0 { mb } else { b }), 64);
        }
        assert_eq!(calls, [1, 1, 1024]);

        let counts = |tree: &Tree| [a, b].map(|src| cache.get_or_count(FooterKey::new(tree, src), || tree.link_count(src)));
        tree.set_text(plain[0], "no links");
        assert_eq!(counts(&tree), [127, 63]);
        tree.trash(plain[1]);
        assert_eq!(counts(&tree), [126, 62]);
    }

    #[test]
    fn row_link_counts_never_reuse_a_different_generation_or_a_reset() {
        let mut heights = Heights::default();
        let (a, b) = (NodeId(1), NodeId(2));
        let mut key = FooterKey { src: a, tree: 1, structure_rev: 7, reference_rev: 9 };
        let mut calls = 0;
        // Isolate all three key components, including structure alone.
        for step in 0..5 {
            match step {
                1 => key.reference_rev += 1,
                2 => key.structure_rev += 1,
                3 => key.tree += 1,
                4 => heights.sync_template_slots(&[]),
                _ => {}
            }
            for (src, value) in [(a, step + 1), (b, step + 9), (a, step + 1)] {
                let n = heights.link_counts.get_or_count(FooterKey { src, ..key }, || {
                    calls += 1;
                    value
                });
                assert_eq!(n, value);
            }
            assert_eq!(calls, (step + 1) * 2);
        }
    }

    #[test]
    fn row_link_counts_evict_the_oldest_positive_on_three_way_rotation() {
        let cache = RowLinkCounts::default();
        let mut calls = 0;
        for i in 0..96 {
            let n = i % 3 + 1;
            let key = FooterKey { src: NodeId(n as u128), tree: 1, structure_rev: 7, reference_rev: 9 };
            assert_eq!(
                cache.get_or_count(key, || {
                    calls += 1;
                    n
                }),
                n
            );
            assert_eq!(cache.get_or_count(key, || panic!("consecutive hit recounted")), n);
        }
        assert_eq!(calls, 96);
    }

    struct Root;
    impl Render for Root {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            gpui::Empty
        }
    }

    #[gpui::test]
    fn header_reference_walks_follow_membership_not_frames(cx: &mut TestAppContext) {
        use gpui::{px, size, ListOffset};

        cx.update(|cx| flowie_ui::platform::install_platform(flowie_ui::platform::create_host(), cx));
        let walks = [1440., 320.].map(|width| {
            let mut tree = Tree::new();
            let target = tree.create_at(ROOT, 0, "Target");
            let group = tree.create_at(ROOT, 1, "Backlinks");
            let link = format!("[Target](flowie:{target})");
            for i in 0..99 {
                tree.create_at(target, i, "Body");
                tree.create_at(group, i, &link);
            }
            let extra = tree.create_at(group, 99, "Note");
            let hot = [tree.children(target)[0], tree.children(target)[1]];
            tree.create_at(ROOT, 2, &format!("[A](flowie:{}) [B](flowie:{})", hot[0], hot[1]));
            let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
            let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
            let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, target, Default::default(), cx));
            cx.simulate_resize(size(px(width), px(600.)));
            cx.run_until_parked();
            page.update(cx, |p, cx| {
                p.list.scroll_to(ListOffset { item_ix: 21, offset_in_item: px(0.) });
                cx.notify();
            });
            cx.run_until_parked();
            page.update_in(cx, |p, window, cx| {
                assert!(p.title_collapse(cx) >= 0.5);
                p.footer_shown = Default::default();
                p.footer_refs = None;
                // The shell and list ask for these separately; count actual walks, not the time a test machine takes.
                let mut paint = |p: &mut NodePage, cx: &mut Context<NodePage>, n| {
                    let _ = p.render_outline_top_bar_with_history(Some((true, false)), window, cx);
                    assert_eq!(p.footer_shown.bar, ((n > 0).then_some(n), n > 0 && width == 1440.));
                    let top = p.footer_shown.title_walks.replace(0);
                    assert!(p.render_title(window, cx).is_some());
                    (top, p.footer_shown.title_walks.replace(0))
                };
                for id in hot {
                    assert_eq!(p.row_marks(id, cx).references, 1);
                }
                let first = paint(p, cx, 99);
                let again = paint(p, cx, 99);
                session.update(cx, |s, _| s.ws.tree.set_text(group, "Renamed"));
                let renamed = paint(p, cx, 99);
                for id in hot {
                    let key = FooterKey::new(&session.read(cx).ws.tree, id);
                    p.heights.link_counts.get_or_count(key, || panic!("header evicted a hot row"));
                }
                session.update(cx, |s, _| s.ws.tree.set_note(extra, &link));
                let added = paint(p, cx, 100);
                let undo = session.update(cx, |s, _| {
                    s.ws.tree.take_journal();
                    s.ws.tree.trash(group);
                    s.ws.tree.take_journal()
                });
                let empty = paint(p, cx, 0);
                let still_empty = paint(p, cx, 0);
                session.update(cx, |s, _| s.ws.tree.revert(&undo));
                let restored = paint(p, cx, 100);
                assert!(p.footer_refs.is_none(), "a header must not sort its offscreen footer");
                session.update(cx, |s, _| s.ws.tree.set_note(extra, ""));
                assert_eq!(p.footer_listed(cx).2.links.len(), 99);
                let listed = paint(p, cx, 99);
                [first, again, renamed, added, empty, still_empty, restored, listed]
            })
        });
        assert_eq!(walks, [[(1, 0), (0, 0), (0, 0), (1, 0), (1, 0), (0, 0), (1, 0), (0, 0)]; 2]);
    }

    #[gpui::test]
    fn footer_pages_links_and_mirrors_independently_and_resets_both_on_zoom(cx: &mut TestAppContext) {
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let (target, other) = session.update(cx, |s, cx| {
            let target = s.ws.tree.create_at(ROOT, 0, "Target");
            let other = s.ws.tree.create_at(ROOT, 1, "References");
            for i in 0..=FOOTER_PAGE {
                s.ws.tree.create_at(other, i * 2, &format!("[Target](flowie:{target})"));
                s.ws.tree.create_mirror(target, other, i * 2 + 1).unwrap();
            }
            s.commit_structure(None, None, None, false, false, cx);
            (target, other)
        });
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let page = cx.new(|cx| NodePage::new(session, config, target, Default::default(), cx));
        let window = cx.add_window(|_, _| Root);
        cx.run_until_parked();
        let n = FOOTER_PAGE;
        for mirror in [false, true] {
            page.update(cx, |p, cx| {
                let (links, mirrors, refs) = p.footer_listed(cx);
                assert_eq!((links, mirrors), (n, n));
                p.show_more_footer_group(mirror, cx);
                let (links, mirrors, after) = p.footer_listed(cx);
                assert_eq!((links, mirrors), if mirror { (n, n + 1) } else { (n + 1, n) });
                assert!(Rc::ptr_eq(&refs, &after));
                p.show_more_footer_group(!mirror, cx);
                let (links, mirrors, _) = p.footer_listed(cx);
                assert_eq!((links, mirrors), (n + 1, n + 1));
            });
            for id in [other, target] {
                window.update(cx, |_, window, cx| page.update(cx, |p, cx| p.open_zoom(id, false, window, cx))).unwrap();
            }
        }
        page.update(cx, |p, cx| {
            let (links, mirrors, _) = p.footer_listed(cx);
            assert_eq!((links, mirrors), (n, n));
        });
    }
}
