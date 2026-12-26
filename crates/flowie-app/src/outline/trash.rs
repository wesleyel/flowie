//! The Trash page: independent `Page` entity listing deleted subtrees,
//! supporting restore (jumping to the restored bullet) and permanent purge.

use flowie_core::{markup, NodeId, Tree, ROOT};
use gpui::{prelude::*, px, AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Render, ScrollHandle, Window};
use unicode_segmentation::UnicodeSegmentation;

use crate::command_schema::{CommandArgs, CommandId, CommandState};
use crate::page::{
    render_auxiliary_header_with_sidebar, scroll_handle_edge, scroll_handle_page, Page, PageEvent, PageKeyContext, PageRoute,
    PageSidebarChrome, PageViewState,
};
use crate::services::config_store::{ConfigEvent, ConfigStore};
use crate::services::session::{ago, DocumentSession, SessionEvent};
use flowie_ui::components::trash::{TrashCopy, TrashIntent, TrashList, TrashRowView};
use flowie_ui::i18n::t;
use flowie_ui::ui::anim::{apply_enter_motion, EnterAnim, MotionAxis};
use flowie_ui::ui::theme::ActiveTheme;

#[derive(Clone, Debug)]
struct TrashEntry {
    root: NodeId,
    label: String,
    count: usize,
    deleted_at: i64,
}

pub struct TrashPage {
    session: Entity<DocumentSession>,
    config: Entity<ConfigStore>,
    pub(crate) sidebar_chrome: PageSidebarChrome,
    pub(crate) body_motion: EnterAnim,
    entries: Vec<TrashEntry>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    _subscriptions: Vec<gpui::Subscription>,
}

fn trash_label(tree: &Tree, id: NodeId) -> String {
    let node = tree.node(id);
    let shown = (node.mirror != ROOT).then(|| tree.record(node.mirror)).flatten().unwrap_or(node);
    trash_summary(&markup::plain_text(&shown.text))
}

/// Prefer whole words, but never replace an unspaced title with just an
/// ellipsis. The same label identifies the item in the confirmation prompt.
fn trash_summary(plain: &str) -> String {
    const LIMIT: usize = 240;
    let mut normalized = String::new();
    let mut chars = 0usize;
    let mut truncated = false;
    for word in plain.split_whitespace() {
        let wlen = word.chars().take(LIMIT + 1).count();
        let sep = usize::from(!normalized.is_empty());
        if chars + sep + wlen > LIMIT {
            if normalized.is_empty() {
                for cluster in word.graphemes(true) {
                    chars += cluster.chars().count();
                    if chars > LIMIT {
                        break;
                    }
                    normalized.push_str(cluster);
                }
            }
            truncated = true;
            break;
        }
        if sep > 0 {
            normalized.push(' ');
        }
        normalized.push_str(word);
        chars += sep + wlen;
    }
    if truncated {
        normalized.push('…');
    }
    normalized
}

impl TrashPage {
    pub fn new(session: Entity<DocumentSession>, config: Entity<ConfigStore>, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let sub_session = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| match event {
            SessionEvent::TreeChanged { .. } | SessionEvent::HistoryApplied { .. } | SessionEvent::WorkspaceReset => {
                this.refresh(cx);
            }
            _ => {}
        });
        let sub_config = cx.subscribe(&config, |_, _, event: &ConfigEvent, cx| {
            if matches!(event, ConfigEvent::Changed { .. } | ConfigEvent::ReloadedFromDisk) {
                cx.notify();
            }
        });
        let mut page = Self {
            session,
            config,
            sidebar_chrome: PageSidebarChrome::default(),
            body_motion: EnterAnim::settled(),
            entries: Vec::new(),
            scroll: ScrollHandle::new(),
            focus,
            _subscriptions: vec![sub_session, sub_config],
        };
        page.refresh(cx);
        page
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.session.update(cx, |s, _| {
            s.purge_expired();
        });
        let s = self.session.read(cx);
        let tree = &s.ws.tree;
        self.entries = tree
            .trashed()
            .into_iter()
            .map(|root| TrashEntry {
                root,
                label: trash_label(tree, root),
                count: tree.trashed_subtree(root).len(),
                deleted_at: tree.node(root).deleted_at.unwrap_or_default(),
            })
            .collect();
        cx.notify();
    }

    pub fn restore(&mut self, root: NodeId, cx: &mut Context<Self>) {
        let Some(name) = self.entries.iter().find(|e| e.root == root).map(|e| e.label.clone()) else {
            return;
        };
        let restored = self.session.update(cx, |s, cx| s.restore_trash(root, cx));
        let Some(parent) = restored else {
            return;
        };
        let display_name = if name.trim().is_empty() { t!("common.untitled").to_string() } else { name };
        cx.emit(PageEvent::Toast(t!("toast.restored", name = display_name)));
        cx.emit(PageEvent::FocusRestoreAndOpen { parent, focus_node: root });
    }

    pub fn confirm_purge(&mut self, root: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.entries.iter().find(|e| e.root == root) else {
            return;
        };
        let name = if entry.label.trim().is_empty() { t!("common.untitled").to_string() } else { entry.label.clone() };
        let detail = t!("trash.confirm_detail", count = entry.count);
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            &t!("trash.confirm_title", name = name),
            Some(&detail),
            &[gpui::PromptButton::cancel(t!("trash.cancel")), gpui::PromptButton::new(t!("trash.delete_forever"))],
            cx,
        );
        cx.spawn_in(window, async move |page, cx| {
            if matches!(answer.await, Ok(1)) {
                let _ = page.update(cx, |page, cx| page.purge(root, cx));
            }
        })
        .detach();
    }

    pub fn purge(&mut self, root: NodeId, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| s.purge_trash(root, cx));
        self.entries.retain(|e| e.root != root);
        cx.notify();
    }
}

impl EventEmitter<PageEvent> for TrashPage {}

impl Page for TrashPage {
    fn route(&self) -> PageRoute {
        PageRoute::Trash
    }

    fn title(&self, _session: &DocumentSession) -> String {
        t!("trash.title").to_string()
    }

    fn key_contexts(&self, _cx: &App) -> PageKeyContext {
        PageKeyContext::new(["Trash"]).with_var("Page", "Trash")
    }

    fn render_header(&mut self, can_back: bool, can_forward: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        render_auxiliary_header_with_sidebar(t!("trash.title"), self.sidebar_chrome, can_back, can_forward, &self.config, window, cx)
    }

    fn capture_view_state(&self, _cx: &App) -> PageViewState {
        PageViewState { scroll_y: -f32::from(self.scroll.offset().y), ..Default::default() }
    }

    fn restore_view_state(&mut self, state: &PageViewState, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll.set_offset(gpui::point(px(0.), px(-state.scroll_y)));
        self.focus_in(window, cx);
    }

    fn focus_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }

    fn command_state(&self, id: &CommandId, _args: &CommandArgs, _cx: &App) -> CommandState {
        match id.as_str() {
            "search.escape" | "nav.page_up" | "nav.page_down" | "nav.scroll_top" | "nav.scroll_bottom" => CommandState::default(),
            _ => CommandState { enabled: false, checked: false, label_override: None },
        }
    }

    fn handle_command(
        &mut self,
        id: &CommandId,
        _args: &CommandArgs,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool, String> {
        match id.as_str() {
            "search.escape" => {
                cx.emit(PageEvent::GoBack);
                Ok(true)
            }
            "nav.page_up" => {
                scroll_handle_page(&self.scroll, -1);
                Ok(true)
            }
            "nav.page_down" => {
                scroll_handle_page(&self.scroll, 1);
                Ok(true)
            }
            "nav.scroll_top" => {
                scroll_handle_edge(&self.scroll, false);
                Ok(true)
            }
            "nav.scroll_bottom" => {
                scroll_handle_edge(&self.scroll, true);
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

impl Render for TrashPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cfg = self.config.read(cx).config();
        let spacing = cfg.line_spacing;
        let max_width = cfg.content_width.max_px_for_theme(&cx.theme());
        let rows: Vec<TrashRowView> = self
            .entries
            .iter()
            .map(|e| TrashRowView {
                title: if e.label.trim().is_empty() { t!("common.untitled").into() } else { e.label.clone().into() },
                meta: t!("trash.entry", count = e.count, ago = ago(e.deleted_at)).into(),
            })
            .collect();

        let win_w = f32::from(window.viewport_size().width);
        let inset = if self.sidebar_chrome.desktop_sidebar_visible {
            self.sidebar_chrome.sidebar_visual_width.unwrap_or(self.sidebar_chrome.desktop_sidebar_width)
        } else {
            0.0
        };
        let avail_w = (win_w - inset).max(160.0);

        let body = TrashList {
            rows: &rows,
            copy: TrashCopy {
                retention: t!("trash.retention").into(),
                empty: t!("trash.empty").into(),
                restore: t!("trash.restore").into(),
                delete_forever: t!("trash.delete_forever").into(),
            },
            spacing,
            max_width,
        }
        .paint_page(
            avail_w,
            Some(t!("trash.title").into()),
            &self.scroll,
            &self.focus,
            cx,
            cx.listener(|this, intent: &TrashIntent, window, cx| match *intent {
                TrashIntent::Restore(ix) => {
                    if let Some(root) = this.entries.get(ix).map(|e| e.root) {
                        this.restore(root, cx);
                    }
                }
                TrashIntent::DeleteForever(ix) => {
                    if let Some(root) = this.entries.get(ix).map(|e| e.root) {
                        this.confirm_purge(root, window, cx);
                    }
                }
            }),
        );
        apply_enter_motion(body, self.body_motion.sample(window, cx), MotionAxis::None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trash_summary_keeps_unspaced_titles_identifiable_without_cutting_clusters() {
        let prefix = "题".repeat(239);
        assert_eq!(trash_summary(&format!("{prefix}e\u{301}结尾")), format!("{prefix}…"));
        assert_eq!(trash_summary(&"文".repeat(241)), format!("{}…", "文".repeat(240)));
        assert_eq!(trash_summary("  Quick  start\n Notes "), "Quick start Notes");
        assert_eq!(trash_summary("  "), "");
    }
}
