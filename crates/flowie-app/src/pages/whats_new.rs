//! What's New: a temporary editable page built from the release notes bundled into
//! `CHANGELOG.md` and `CHANGELOG.zh-CN.md`. Completely self-contained as a `Page` entity.

use std::cmp::Ordering;

use flowie_core::{flatten, BlockKind, Item, NodeId, Tree, ROOT};
use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Entity, EventEmitter, FocusHandle, FontWeight, MouseButton, MouseDownEvent, Render,
    ScrollHandle, StyledText, Window,
};

use crate::commands::schema::{CommandArgs, CommandId};
use crate::commands::CommandState;
use crate::components::{ScrollArea, TextField, TextFieldEvent};
use crate::config::{ConfigEvent, ConfigStore};
use crate::i18n::{self, t};
use crate::pages::{
    bullet_dot, bullet_row_with, in_content_column, indent_guides, render_auxiliary_header, render_auxiliary_title, row_metrics_with,
    scroll_handle_edge, scroll_handle_page, Page, PageEvent, PageKeyContext, PageRoute, PageViewState, INDENT, PAD_X,
};
use crate::platform;
use crate::services::session::DocumentSession;
use crate::text::rich::{self, Click, Piece, Style};
use crate::ui::styled::v_flex;
use crate::ui::theme::ActiveTheme;

const CHANGELOG: &str = include_str!("../../../../CHANGELOG.md");
const CHANGELOG_ZH: &str = include_str!("../../../../CHANGELOG.zh-CN.md");

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub date: String,
    pub body: String,
}

fn sections(md: &str) -> Vec<Release> {
    let mut out: Vec<Release> = Vec::new();
    for line in md.lines() {
        if let Some(rest) = line.strip_prefix("## [") {
            if let Some((version, after)) = rest.split_once(']') {
                let date = after.trim().trim_start_matches('-').trim().to_string();
                out.push(Release { version: version.to_string(), date, body: String::new() });
                continue;
            }
        }
        let Some(r) = out.last_mut() else { continue };
        if line.starts_with('[') && line.contains("]: ") {
            continue;
        }
        r.body.push_str(line);
        r.body.push('\n');
    }
    for r in &mut out {
        r.body = r.body.trim().to_string();
    }
    out
}

pub fn compare(a: &str, b: &str) -> Option<Ordering> {
    fn parse(v: &str) -> Option<([u64; 3], Option<Vec<String>>)> {
        let v = v.trim().trim_start_matches('v');
        let (core, pre) = match v.split_once('-') {
            Some((c, p)) => (c, Some(p.split('.').map(String::from).collect())),
            None => (v, None),
        };
        let mut nums = core.split('.').map(|n| n.parse::<u64>().ok());
        let out = [nums.next()??, nums.next()??, nums.next()??];
        Some((out, pre))
    }
    let (a, b) = (parse(a)?, parse(b)?);
    Some(a.0.cmp(&b.0).then_with(|| match (&a.1, &b.1) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => {
            for (p, q) in x.iter().zip(y) {
                let o = match (p.parse::<u64>(), q.parse::<u64>()) {
                    (Ok(m), Ok(n)) => m.cmp(&n),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => p.cmp(q),
                };
                if o != Ordering::Equal {
                    return o;
                }
            }
            x.len().cmp(&y.len())
        }
    }))
}

fn translation(code: &str) -> Option<&'static str> {
    (code == "zh-CN").then_some(CHANGELOG_ZH)
}

pub fn releases(code: &str) -> Vec<Release> {
    let local = translation(code).map(sections).unwrap_or_default();
    sections(CHANGELOG)
        .into_iter()
        .filter(|r| cfg!(debug_assertions) || compare(&r.version, "0.0.0").is_some())
        .map(|r| {
            local
                .iter()
                .find(|l| l.version == r.version && !l.body.is_empty())
                .cloned()
                .map_or(r.clone(), |l| Release { date: r.date.clone(), ..l })
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub enum OnLaunch {
    Show,
    Record,
}

pub fn on_launch(seen: Option<&str>, running: &str) -> OnLaunch {
    let Some(seen) = seen else { return OnLaunch::Record };
    if compare(running, seen) != Some(Ordering::Greater) {
        return OnLaunch::Record;
    }
    let notes = sections(CHANGELOG).into_iter().any(|r| {
        compare(&r.version, seen) == Some(Ordering::Greater)
            && compare(&r.version, running) != Some(Ordering::Greater)
            && !r.body.is_empty()
    });
    if notes {
        OnLaunch::Show
    } else {
        OnLaunch::Record
    }
}

pub fn running_version() -> &'static str {
    static VERSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    VERSION.get_or_init(|| release_for(env!("CARGO_PKG_VERSION"), CHANGELOG))
}

fn release_for(cargo: &str, changelog: &str) -> String {
    let core = |v: &str| v.split('-').next().unwrap_or(v).to_string();
    sections(changelog)
        .into_iter()
        .map(|r| r.version)
        .filter(|v| compare(v, "0.0.0").is_some() && core(v) == core(cargo))
        .max_by(|a, b| compare(a, b).unwrap_or(Ordering::Equal))
        .unwrap_or_else(|| cargo.to_string())
}

fn notes_tree(locale: &str, new_after: Option<&str>) -> Tree {
    let mut tree = Tree::new();
    for (index, release) in releases(locale).into_iter().enumerate() {
        let unreleased = release.version == "Unreleased";
        let is_new = unreleased || new_after.is_some_and(|seen| compare(&release.version, seen) == Some(Ordering::Greater));
        let mut title = if unreleased { t!("whats_new.unreleased").to_string() } else { release.version };
        if !release.date.is_empty() {
            title.push_str(&format!(" · {}", release.date));
        }
        if is_new {
            title.push_str(&format!(" · {}", t!("whats_new.new")));
        }
        let mut version = Item::new(&title);
        version.collapsed = index > 0 && !is_new;
        let mut group: Option<usize> = None;
        for block in blocks(&release.body) {
            match block {
                Block::Heading(text) => {
                    group = Some(version.children.len());
                    version.children.push(Item::new(&text));
                }
                Block::Para(text) | Block::Item(text) => {
                    let children = match group {
                        Some(idx) => &mut version.children[idx].children,
                        None => &mut version.children,
                    };
                    children.push(Item::new(&text));
                }
            }
        }
        tree.insert_items(ROOT, index, &[version]);
    }
    tree.take_journal();
    tree
}

pub struct WhatsNewPage {
    config: Entity<ConfigStore>,
    pub new_after: Option<String>,
    pub tree: Tree,
    locale: &'static str,
    scroll: ScrollHandle,
    focus: FocusHandle,
    editing: Option<(NodeId, Entity<TextField>, gpui::Subscription)>,
    _subscriptions: Vec<gpui::Subscription>,
}

impl WhatsNewPage {
    pub fn new(config: Entity<ConfigStore>, new_after: Option<String>, cx: &mut Context<Self>) -> Self {
        let locale = i18n::active();
        let tree = notes_tree(locale, new_after.as_deref());
        let focus = cx.focus_handle();
        let sub_config = cx.subscribe(&config, |this, _, event: &ConfigEvent, cx| {
            if matches!(event, ConfigEvent::Changed { .. } | ConfigEvent::ReloadedFromDisk) {
                let active_loc = i18n::active();
                if this.locale != active_loc {
                    this.locale = active_loc;
                    this.tree = notes_tree(active_loc, this.new_after.as_deref());
                    this.editing = None;
                }
                cx.notify();
            }
        });
        Self { config, new_after, tree, locale, scroll: ScrollHandle::new(), focus, editing: None, _subscriptions: vec![sub_config] }
    }

    pub fn set_new_after(&mut self, new_after: Option<String>, cx: &mut Context<Self>) {
        self.new_after = new_after;
        self.locale = i18n::active();
        self.tree = notes_tree(self.locale, self.new_after.as_deref());
        self.editing = None;
        cx.notify();
    }

    fn begin_scratch_edit(&mut self, id: NodeId, cursor: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tree.contains(id) {
            return;
        }
        let raw = self.tree.node(id).text.clone();
        let field = cx.new(|cx| TextField::new(cx).with_text(raw).with_cursor(cursor).with_embedded(true).with_rich(true));
        let sub = cx.subscribe(&field, move |this, entity, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Changed(next) => {
                if this.editing.as_ref().is_some_and(|(eid, _, _)| *eid == id) {
                    this.tree.set_text(id, next);
                    this.tree.take_journal();
                    cx.notify();
                }
            }
            TextFieldEvent::Submitted(_) | TextFieldEvent::Blurred | TextFieldEvent::Escape => {
                if this.editing.as_ref().is_some_and(|(eid, ef, _)| *eid == id && *ef == entity) {
                    this.editing = None;
                    cx.notify();
                }
            }
        });
        field.update(cx, |f, cx| f.focus(window, cx));
        self.editing = Some((id, field, sub));
        cx.notify();
    }

    fn render_row(&mut self, row: flowie_core::Row, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let id = row.id;
        let node = self.tree.node(id);
        let collapsed = node.collapsed;
        let kind = node.kind;
        let raw = node.text.clone();
        let has_children = self.tree.has_children(id);
        let spacing = self.config.read(cx).config().line_spacing;
        let (font_size, line_h, top_pad) = row_metrics_with(kind, spacing);
        let bottom_pad = 3.0 + spacing.extra_row_pad();

        let toggle = move |this: &mut WhatsNewPage, _: &gpui::ClickEvent, _: &mut Window, cx: &mut Context<WhatsNewPage>| {
            this.tree.set_collapsed(id, !collapsed);
            this.tree.take_journal();
            this.editing = None;
            cx.notify();
        };

        let marker = div()
            .id(("whats-new-marker", id.as_usize()))
            .w(px(18.))
            .h(px(line_h))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(bullet_dot(theme, collapsed, false, false))
            .when(has_children, |m| m.cursor_pointer().on_click(cx.listener(toggle)));

        let is_editing = self.editing.as_ref().is_some_and(|(eid, _, _)| *eid == id);
        let text_content = if let Some((_, field, _)) = self.editing.as_ref().filter(|(eid, _, _)| *eid == id) {
            field.clone().into_any_element()
        } else {
            let mut font = window.text_style().font();
            if matches!(kind, BlockKind::H1 | BlockKind::H2 | BlockKind::H3) {
                font.weight = FontWeight::BOLD;
            }
            let style = Style { theme: &theme, font, color: theme.text, completed: false, highlights: &[], code: kind == BlockKind::Code };
            let raw_len = raw.len();
            let pieces = rich::build(&raw, false, &style);
            match pieces.into_iter().next() {
                Some(Piece::Text { text, runs, map, clicks }) if !text.is_empty() => {
                    let styled = StyledText::new(text).with_runs(runs);
                    let layout = styled.layout().clone();
                    div()
                        .id(("whats-new-text", id.as_usize()))
                        .w_full()
                        .cursor_text()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                if let Ok(ix) = layout.index_for_position(ev.position) {
                                    if let Some((_, Click::Link(url))) = clicks.iter().find(|(r, _)| r.contains(&ix)) {
                                        if url.starts_with("https://") || url.starts_with("http://") {
                                            platform::host(cx).open_url(url, cx);
                                            return;
                                        }
                                    }
                                }
                                let caret = match crate::text::editor::caret_index_for_position(&layout, ev.position) {
                                    Ok(i) | Err(i) => i,
                                };
                                let raw_ix = rich::display_to_raw(&map, caret).min(raw_len);
                                this.begin_scratch_edit(id, raw_ix, window, cx);
                            }),
                        )
                        .child(styled)
                        .into_any_element()
                }
                _ => div()
                    .w_full()
                    .h(px(line_h))
                    .cursor_text()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.begin_scratch_edit(id, 0, window, cx);
                        }),
                    )
                    .into_any_element(),
            }
        };

        let heading = matches!(kind, BlockKind::H1 | BlockKind::H2 | BlockKind::H3);
        bullet_row_with(row.depth, top_pad, bottom_pad)
            .group("notes-row")
            .when(has_children, |row_el| {
                row_el.child(
                    div()
                        .id(("notes-fold", id.as_usize()))
                        .absolute()
                        .left(px(PAD_X + row.depth as f32 * INDENT - 20.))
                        .top(px(top_pad))
                        .w(px(18.))
                        .h(px(line_h))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .opacity(if collapsed { 1. } else { 0. })
                        .group_hover("notes-row", |style| style.opacity(1.))
                        .child(crate::ui::icons::icon(if collapsed { "chevron-right" } else { "chevron-down" }, 10., theme.muted))
                        .on_click(cx.listener(toggle)),
                )
            })
            .children(indent_guides(row.depth, theme))
            .when(is_editing, |r| r.bg(theme.row_selected.opacity(0.45)))
            .child(marker)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pl(px(6.))
                    .text_size(px(font_size))
                    .line_height(px(line_h))
                    .when(heading, |d| d.font_weight(FontWeight::BOLD))
                    .child(text_content),
            )
            .into_any_element()
    }
}

impl EventEmitter<PageEvent> for WhatsNewPage {}

impl Page for WhatsNewPage {
    fn route(&self) -> PageRoute {
        PageRoute::WhatsNew
    }

    fn title(&self, _session: &DocumentSession) -> String {
        t!("whats_new.title").to_string()
    }

    fn key_contexts(&self, _cx: &App) -> PageKeyContext {
        PageKeyContext::new(["WhatsNew"]).with_var("Page", "WhatsNew")
    }

    fn render_header(&mut self, can_back: bool, can_forward: bool, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let max_width = self.config.read(cx).config().content_width.max_px();
        render_auxiliary_header(t!("whats_new.title"), can_back, can_forward, max_width, cx)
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

    fn on_deactivate(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.editing = None;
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
                if self.editing.take().is_some() {
                    cx.notify();
                    return Ok(true);
                }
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

impl Render for WhatsNewPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = i18n::active();
        if self.locale != locale {
            self.locale = locale;
            self.tree = notes_tree(locale, self.new_after.as_deref());
            self.editing = None;
        }
        let max_width = self.config.read(cx).config().content_width.max_px();
        let rows = flatten(&self.tree, ROOT, &Default::default());
        let mut rendered_rows = Vec::with_capacity(rows.len());
        for row in rows {
            rendered_rows.push(self.render_row(row, window, cx));
        }

        let column = v_flex()
            .w_full()
            .child(div().px(px(PAD_X + 24.)).child(render_auxiliary_title(t!("whats_new.title"))))
            .child(div().pb_8().children(rendered_rows));

        let content = div()
            .id("whats-new")
            .track_focus(&self.focus)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(in_content_column(max_width, column.into_any_element()));

        ScrollArea::new("whats-new-bar", &self.scroll, content).size_full()
    }
}

#[derive(Debug, PartialEq)]
enum Block {
    Heading(String),
    Item(String),
    Para(String),
}

fn join(s: &mut String, next: &str) {
    let wide = |c: char| c as u32 >= 0x2E80;
    if !(s.chars().next_back().is_some_and(wide) && next.chars().next().is_some_and(wide)) {
        s.push(' ');
    }
    s.push_str(next);
}

fn blocks(body: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("### ") {
            out.push(Block::Heading(h.to_string()));
        } else if let Some(item) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            out.push(Block::Item(item.trim().to_string()));
        } else if line.starts_with(' ') {
            match out.last_mut() {
                Some(Block::Item(s) | Block::Para(s)) => join(s, trimmed),
                _ => out.push(Block::Para(trimmed.to_string())),
            }
        } else {
            match out.last_mut() {
                Some(Block::Para(s)) => join(s, trimmed),
                _ => out.push(Block::Para(trimmed.to_string())),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_order_like_semver() {
        assert_eq!(compare("1.0.0-rc.2", "1.0.0-rc.10"), Some(Ordering::Less));
        assert_eq!(compare("1.0.0-rc.4", "1.0.0"), Some(Ordering::Less));
        assert_eq!(compare("1.1.0", "1.0.9"), Some(Ordering::Greater));
        assert_eq!(compare("1.0.0", "1.0.0"), Some(Ordering::Equal));
        assert_eq!(compare("Unreleased", "1.0.0"), None);
    }

    #[test]
    fn the_changelog_parses() {
        let all = sections(CHANGELOG);
        assert!(all.iter().any(|r| r.version == "1.0.0-rc.1" && r.date == "2026-11-18" && r.body.contains("###")));
        assert!(all.iter().all(|r| !r.body.contains("]: https://github.com")));
        let released: Vec<&Release> = all.iter().filter(|r| compare(&r.version, "0.0.0").is_some()).collect();
        assert!(released.windows(2).all(|w| compare(&w[0].version, &w[1].version) == Some(Ordering::Greater)));
    }

    #[test]
    fn blocks_join_wrapped_items() {
        let b = blocks("### Added\n\n- One **thing**\n  that wraps.\n- Two\n\nA paragraph.");
        assert_eq!(
            b,
            [
                Block::Heading("Added".into()),
                Block::Item("One **thing** that wraps.".into()),
                Block::Item("Two".into()),
                Block::Para("A paragraph.".into())
            ]
        );
        assert_eq!(blocks("- 中文\n  换行"), [Block::Item("中文换行".into())]);
    }

    #[test]
    fn the_running_version_comes_from_the_changelog() {
        let md = "## [Unreleased]\n\n## [1.0.0-rc.3] - x\n- a\n## [1.0.0-rc.2] - x\n- b\n## [0.9.0] - x\n";
        assert_eq!(release_for("1.0.0", md), "1.0.0-rc.3");
        assert_eq!(release_for("1.1.0", md), "1.1.0");
        assert_eq!(release_for("1.0.0", &format!("## [1.0.0] - x\n{md}")), "1.0.0");
    }

    #[test]
    fn opens_only_after_a_real_update() {
        assert_eq!(on_launch(None, "1.0.0-rc.3"), OnLaunch::Record);
        assert_eq!(on_launch(Some("1.0.0-rc.3"), "1.0.0-rc.3"), OnLaunch::Record);
        assert_eq!(on_launch(Some("1.0.0-rc.3"), "1.0.0-rc.2"), OnLaunch::Record);
        assert_eq!(on_launch(Some("1.0.0-rc.1"), "1.0.0-rc.3"), OnLaunch::Show);
        assert_eq!(on_launch(Some("1.0.0-rc.3"), "1.0.0-rc.3.1"), OnLaunch::Record);
    }

    #[test]
    fn translations_fall_back_per_version() {
        assert_eq!(releases("zh-CN").len(), releases("en").len());
        assert_eq!(releases("xx").iter().map(|r| &r.body).collect::<Vec<_>>(), releases("en").iter().map(|r| &r.body).collect::<Vec<_>>());
        let headings = |md| sections(md).into_iter().map(|release| (release.version, release.date)).collect::<Vec<_>>();
        assert_eq!(headings(CHANGELOG), headings(CHANGELOG_ZH));
    }

    #[test]
    fn notes_tree_uses_regular_bullets_for_sections() {
        let tree = notes_tree("en", None);
        let first_release = tree.children(ROOT)[0];
        let sections = tree.children(first_release);
        assert!(!sections.is_empty());
        assert!(sections.iter().all(|&id| tree.node(id).kind == BlockKind::Bullet));
    }
}
