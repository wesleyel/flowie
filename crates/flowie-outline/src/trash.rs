//! The Trash page: independent `Page` entity listing deleted subtrees,
//! supporting restore (jumping to the restored bullet) and permanent purge.

use flowie_core::{markup, NodeId, Tree, ROOT};
use gpui::{div, prelude::*, px, AnyElement, App, Context, EventEmitter, FocusHandle, Render, ScrollHandle, Window};

use crate::{
    header_side_pad, in_content_column, render_auxiliary_header, scroll_handle_edge, scroll_handle_page, Page, PageEvent, PageKeyContext,
    PageRoute, PageViewState,
};
use flowie_commands::CommandState;
use flowie_services::session::{ago, DocumentSession, SessionEvent};
use flowie_ui::command_schema::{CommandArgs, CommandId};
use flowie_ui::components::{Button, ScrollArea};
use flowie_ui::config::{ConfigEvent, ConfigStore};
use flowie_ui::i18n::t;
use flowie_ui::ui::styled::{h_flex, v_flex};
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
    entries: Vec<TrashEntry>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    _subscriptions: Vec<gpui::Subscription>,
}

use gpui::Entity;

fn trash_label(tree: &Tree, id: NodeId) -> String {
    let node = tree.node(id);
    let shown = (node.mirror != ROOT).then(|| tree.record(node.mirror)).flatten().unwrap_or(node);
    let plain = markup::plain_text(&shown.text);
    // Keep up to 240 single-line chars so GPUI's `.truncate_line()` supplies the responsive `…`
    // ellipsis at the column edge rather than hard-clipping mid-word at 80 characters.
    let mut normalized = String::new();
    let mut chars = 0usize;
    let mut truncated = false;
    for word in plain.split_whitespace() {
        let wlen = word.chars().count();
        let sep = usize::from(!normalized.is_empty());
        if chars + sep + wlen > 240 {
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

    fn render_header(&mut self, _can_back: bool, _can_forward: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let max_width = self.config.read(cx).config().content_width.max_px();
        let side_pad = header_side_pad(max_width, window);
        render_auxiliary_header(t!("trash.title"), side_pad, side_pad, max_width, cx)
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
        let theme = cx.theme();
        let spacing = self.config.read(cx).config().line_spacing;
        let max_width = self.config.read(cx).config().content_width.max_px();
        let side_pad = header_side_pad(max_width, window);
        let row_line_h = spacing.line_h();
        let meta_line_h = spacing.scale_line_h(18.);
        let row_pad_y = 6. + spacing.extra_row_pad();

        let rows = self.entries.iter().enumerate().map(|(ix, e)| {
            let root = e.root;
            div().border_b_1().border_color(theme.colors.divider).py(px(2.)).child(
                h_flex()
                    .gap_3()
                    .px_2()
                    .py(px(row_pad_y))
                    .rounded(theme.radius.md)
                    .hover(|s| s.bg(theme.colors.hover))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .line_height(px(row_line_h))
                            .child(if e.label.trim().is_empty() { t!("common.untitled").to_string() } else { e.label.clone() }),
                    )
                    .child(
                        div()
                            .text_size(theme.font_size.caption)
                            .line_height(px(meta_line_h))
                            .text_color(theme.colors.muted)
                            .whitespace_nowrap()
                            .child(t!("trash.entry", count = e.count, ago = ago(e.deleted_at))),
                    )
                    .child(
                        Button::secondary(("restore", ix), t!("trash.restore"))
                            .icon("rotate-ccw")
                            .on_click(cx.listener(move |this, _, _, cx| this.restore(root, cx))),
                    )
                    .child(
                        Button::destructive(("purge", ix), t!("trash.delete_forever"))
                            .icon("trash-2")
                            .on_click(cx.listener(move |this, _, window, cx| this.confirm_purge(root, window, cx))),
                    ),
            )
        });

        let column = v_flex()
            .w_full()
            .px(px(side_pad))
            .pt_4()
            .pb_8()
            .child(
                div()
                    .text_size(theme.font_size.caption)
                    .line_height(px(meta_line_h))
                    .text_color(theme.colors.muted)
                    .pb_2()
                    .child(t!("trash.retention")),
            )
            .when(self.entries.is_empty(), |d| {
                d.child(div().py_4().line_height(px(row_line_h)).text_color(theme.colors.muted).child(t!("trash.empty")))
            })
            .children(rows);

        let page = div()
            .id("trash")
            .track_focus(&self.focus)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(in_content_column(max_width, column.into_any_element()));

        ScrollArea::new("trash-bar", &self.scroll, page).size_full()
    }
}
