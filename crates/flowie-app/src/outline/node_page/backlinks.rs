//! Shared backlinks grouping, multi-line rich footer rendering with collapse/hover,
//! and link-centered snippets for the references popover.

use std::collections::HashSet;

use flowie_core::{BlockKind, NodeId, ROOT};
use flowie_editor::backlinks::{backlink_source_raw, extract_snippet, group_by_parent, Snippet};
use gpui::{AnyElement, Context, Window};

use crate::page::{note_metrics, title_inset};
use flowie_ui::components::outline::backlinks::{
    can_disclose, outline_backlink_footer_header, outline_backlink_group, outline_backlink_row_with_text_decorator,
    render_backlink_snippet, render_footer_backlink_body, BacklinkRowIntent, BacklinkRowProps, BacklinkSnippet, FooterBacklinkBodyProps,
    ReferenceGrid,
};
use flowie_ui::i18n::t;
use flowie_ui::ui::theme::{ActiveTheme, ContentMetrics, Theme, DEFAULT_CONTENT_SIZE};

use super::popover::PopoverKind;
use super::{NodePage, HEAD};

pub(super) const POPOVER_SNIPPET_CHARS: usize = 180;

#[derive(Clone, Copy)]
pub(super) struct BacklinkListOpts {
    pub target: Option<NodeId>,
    pub mirror: bool,
    pub max_chars: usize,
    pub path_width: f32,
    pub content_width: f32,
    pub popovers: bool,
    pub in_popover: bool,
}

impl NodePage {
    /// Toggle inline child expansion for `id` inside backlinks without mutating `Tree`.
    pub fn toggle_backlink_expanded(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if !self.expanded_backlinks.remove(&id) {
            let has_kids = {
                let s = self.session.read(cx);
                s.ws.tree.contains(id) && s.ws.tree.has_children(s.ws.tree.source(id))
            };
            if has_kids {
                self.expanded_backlinks.insert(id);
            }
        }
        self.invalidate_footer_height();
        cx.notify();
    }

    /// Toggle multi-line text expansion for a long backlink item in the page footer.
    pub fn toggle_backlink_text_expanded(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if !self.expanded_backlink_texts.remove(&id) && self.session.read(cx).ws.tree.contains(id) {
            self.expanded_backlink_texts.insert(id);
        }
        self.invalidate_footer_height();
        cx.notify();
    }

    pub(super) fn invalidate_footer_height(&mut self) {
        self.heights.edges.1 = None;
        self.heights.bounds_stale = true;
        let footer_ix = self.model.display.len() + HEAD;
        if footer_ix < self.list.item_count() {
            self.list.remeasure_items(footer_ix..footer_ix + 1);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_footer_backlink_body(
        &self,
        src_id: NodeId,
        raw: &str,
        code: bool,
        completed: bool,
        target: Option<NodeId>,
        avail_w: f32,
        metrics: (f32, f32),
        text_expanded: bool,
        popovers: bool,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, bool) {
        let target_id = target.map(|id| id.to_string());
        let (font_size, line_h) = metrics;
        render_footer_backlink_body(
            FooterBacklinkBodyProps {
                raw,
                code,
                completed,
                highlights: &self.model.highlight_terms,
                target_link_id: target_id.as_deref(),
                avail_width: avail_w,
                font_size,
                line_h,
                text_expanded,
                untitled_label: t!("common.untitled"),
            },
            theme,
            window,
            |math| {
                self.render_math_warning_badge(
                    ("backlink-math-warn", src_id.as_usize() ^ math.raw_range.start),
                    Some(src_id),
                    math.source.clone(),
                    math.display,
                    math.diagnostics.clone(),
                    math.hard_error.clone(),
                    popovers,
                    cx,
                )
            },
        )
    }

    pub(super) fn render_backlink_groups(
        &self,
        ids: &[NodeId],
        opts: BacklinkListOpts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = cx.theme();
        let groups = {
            let s = self.session.read(cx);
            group_by_parent(&s.ws.tree, ids)
        };
        let mut out = Vec::with_capacity(groups.len());
        for group in groups {
            let header = if opts.in_popover {
                self.annotation_path(&self.session, group.parent, true, opts.path_width, cx)
            } else {
                let path = self.render_parent_path(group.parent, opts.path_width, opts.popovers, theme.font_size.caption, window, cx);
                outline_backlink_footer_header(title_inset(opts.content_width, &theme.content), path)
            };
            let mut rows = Vec::with_capacity(group.items.len());
            for id in group.items {
                let mut visited = HashSet::new();
                rows.push(self.render_backlink_item(id, 0, opts, &mut visited, window, cx));
            }
            out.push(outline_backlink_group(header, rows));
        }
        out
    }

    fn render_backlink_item(
        &self,
        id: NodeId,
        depth: usize,
        opts: BacklinkListOpts,
        visited: &mut HashSet<NodeId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (src_id, source_raw, snippet, is_code, is_mirror, completed, can_expand, folded_kids, children) = {
            let s = self.session.read(cx);
            let node = s.ws.tree.node(id);
            let src_id = s.ws.tree.source(id);
            let src = s.ws.tree.node(src_id);
            #[cfg(test)]
            use tests::read_raw as backlink_source_raw;
            // Only the rich footer needs the whole source. The snippet already resolves note-only links.
            let (source_raw, snippet) = if opts.in_popover {
                (String::new(), extract_snippet(&src.text, &src.note, opts.target, opts.max_chars))
            } else {
                let raw = backlink_source_raw(&src.text, &src.note, opts.target);
                (raw.to_string(), Snippet { text: String::new(), highlight: None })
            };
            #[cfg(test)]
            if opts.in_popover {
                tests::record_row(id, depth, &snippet);
            }
            let has_kids = s.ws.tree.has_children(src_id);
            let folded_kids = node.collapsed && has_kids;
            let can_expand = can_disclose(has_kids, depth, visited.contains(&src_id));
            let children =
                if can_expand && self.expanded_backlinks.contains(&id) { s.ws.tree.children(src_id).to_vec() } else { Vec::new() };
            (
                src_id,
                source_raw,
                snippet,
                src.kind == BlockKind::Code,
                (depth == 0 && opts.mirror) || node.mirror != ROOT,
                src.completed,
                can_expand,
                folded_kids,
                children,
            )
        };
        let is_expanded = !children.is_empty();
        let grid = ReferenceGrid::at(opts.content_width, &theme.content, depth);
        let spacing = self.config.read(cx).config().line_spacing;
        let content = if opts.in_popover { ContentMetrics::from_base(DEFAULT_CONTENT_SIZE) } else { theme.content };
        let (size, line_h) = if opts.in_popover { (content.note.size, content.note.line_height) } else { note_metrics(spacing, &content) };
        let is_text_expanded = self.expanded_backlink_texts.contains(&id);
        let id_salt = id.as_usize().wrapping_mul(31).wrapping_add(depth).wrapping_add(if opts.mirror { 1_000 } else { 0 });

        let (body_el, overflows) = if opts.in_popover {
            (
                render_backlink_snippet(
                    BacklinkSnippet { text: snippet.text, highlight: snippet.highlight },
                    t!("common.untitled"),
                    theme,
                    window,
                ),
                false,
            )
        } else {
            self.render_footer_backlink_body(
                src_id,
                &source_raw,
                is_code,
                completed,
                opts.target,
                grid.text_width,
                (size, line_h),
                is_text_expanded,
                opts.popovers,
                theme,
                window,
                cx,
            )
        };

        let child_els = if children.is_empty() || !visited.insert(src_id) {
            Vec::new()
        } else {
            let els: Vec<AnyElement> =
                children.into_iter().map(|child_id| self.render_backlink_item(child_id, depth + 1, opts, visited, window, cx)).collect();
            visited.remove(&src_id);
            els
        };

        outline_backlink_row_with_text_decorator(
            theme,
            BacklinkRowProps {
                id_salt,
                depth,
                content_width: opts.content_width,
                in_popover: opts.in_popover,
                can_expand,
                is_expanded,
                folded_kids,
                is_mirror,
                completed,
                overflows,
                is_text_expanded,
                spacing,
                expand_label: t!("menu.outline.expand"),
                collapse_label: t!("menu.outline.collapse"),
                show_more_label: t!("outline.show_more"),
                show_less_label: t!("outline.show_less"),
            },
            body_el,
            child_els,
            cx.listener(move |this, intent: &BacklinkRowIntent, window, cx| match intent {
                BacklinkRowIntent::ToggleExpand => this.toggle_backlink_expanded(id, cx),
                BacklinkRowIntent::ZoomTo => this.zoom_to(id, window, cx),
                BacklinkRowIntent::Locate => this.locate_node(id, window, cx),
                BacklinkRowIntent::ToggleTextExpand => this.toggle_backlink_text_expanded(id, cx),
            }),
            |text_btn| {
                if opts.popovers {
                    self.popover_anchor(text_btn, PopoverKind::Link(src_id), false, cx)
                } else {
                    text_btn
                }
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::{NodeId, NodePage, PopoverKind, Snippet, ROOT};
    use crate::config::AppConfig;
    use crate::services::config_store::ConfigStore;
    use crate::services::session::DocumentSession;
    use flowie_core::Tree;
    use flowie_doc::Workspace;
    use flowie_editor::Target;
    use gpui::{point, px, size, AppContext as _, Context, TestAppContext};

    #[derive(Default)]
    struct Projection {
        raw_reads: usize,
        raw_bytes: usize,
        rows: Vec<(NodeId, usize, String)>,
    }

    thread_local! {
        static TRACE: RefCell<Option<Projection>> = const { RefCell::new(None) };
    }

    // Count the full source reads that feed .to_string(), independently of the snippet parser.
    pub(super) fn read_raw<'a>(text: &'a str, note: &'a str, target: Option<NodeId>) -> &'a str {
        let raw = super::backlink_source_raw(text, note, target);
        TRACE.with_borrow_mut(|trace| {
            if let Some(trace) = trace {
                trace.raw_reads += 1;
                trace.raw_bytes += raw.len();
            }
        });
        raw
    }

    pub(super) fn record_row(id: NodeId, depth: usize, snippet: &Snippet) {
        TRACE.with_borrow_mut(|trace| {
            if let Some(trace) = trace {
                let label = snippet.highlight.clone().map_or(snippet.text.as_str(), |span| &snippet.text[span]);
                trace.rows.push((id, depth, label.to_owned()));
            }
        });
    }

    #[gpui::test]
    fn reference_popover_projects_live_snippets_without_copying_footer_sources(cx: &mut TestAppContext) {
        cx.update(|cx| flowie_ui::platform::install_platform(flowie_ui::platform::create_host(), cx));
        let mut tree = Tree::new();
        let page_id = tree.create_at(ROOT, 0, "Page");
        let draft = "保留中文选区";
        let editor = tree.create_at(page_id, 0, draft);
        let target = tree.create_at(page_id, 1, "Target");
        let mut expected = Vec::new();
        let mut group = ROOT;
        let long = "复习要点，".repeat(64);
        for i in 0..120 {
            if i % 10 == 0 {
                group = tree.create_at(ROOT, 1 + i / 10, &format!("Group {}", i / 10));
            }
            let label = format!("命中{i}");
            let raw = format!("{long}[{label}](flowie:{target}){long}");
            let id = tree.create_at(group, i % 10, if i % 2 == 0 { &raw } else { "正文" });
            if i % 2 != 0 {
                tree.set_note(id, &raw);
            }
            expected.push((id, 0, label));
        }
        let extra = tree.create_at(group, 10, "Replacement");
        let first = expected[0].0;
        let child = tree.create_at(first, 0, "子项");
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, page_id, Default::default(), cx));
        cx.simulate_resize(size(px(1280.), px(800.)));
        cx.run_until_parked();
        page.update_in(cx, |p, window, cx| {
            p.start_edit(Target::Text(editor), draft.len(), window, cx);
            p.move_caret("保留".len(), true, cx);
            p.popover.shot_open(PopoverKind::References(target), point(px(250.), px(160.)));
            let mut paint = |p: &mut NodePage, cx: &mut Context<NodePage>, rows: &[(NodeId, usize, String)]| {
                TRACE.set(Some(Projection::default()));
                let shown = p.render_popover(window, cx).is_some();
                let trace = TRACE.take().unwrap();
                assert!(shown && p.popover.is_open(&PopoverKind::References(target)));
                assert_eq!(trace.rows, rows);
                assert!(p.focus.is_focused(window));
                let edit = p.edit.as_ref().unwrap();
                assert!(edit.reversed && edit.sel == ("保留".len()..draft.len()));
                assert_eq!(p.edit_text(cx), draft);
                (trace.raw_reads, trace.raw_bytes)
            };
            let cold = paint(p, cx, &expected);
            let repeated = paint(p, cx, &expected);
            p.toggle_backlink_expanded(first, cx);
            expected.insert(1, (child, 1, "子项".to_string()));
            let expanded = paint(p, cx, &expected);
            p.toggle_backlink_expanded(first, cx);
            expected.remove(1);
            let last = expected.pop().unwrap().0;
            session.update(cx, |s, _| {
                s.ws.tree.set_text(first, &format!("[新标题](flowie:{target})"));
                s.ws.tree.set_note(last, "");
                s.ws.tree.set_note(extra, &format!("[替换](flowie:{target})"));
            });
            expected[0].2 = "新标题".to_string();
            expected.push((extra, 0, "替换".to_string()));
            let replaced = paint(p, cx, &expected);
            assert_eq!([cold, repeated, expanded, replaced], [(0, 0); 4]);
        });
    }
}
