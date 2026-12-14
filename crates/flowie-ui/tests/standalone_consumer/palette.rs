use std::collections::BTreeMap;

use gpui::{
    point, prelude::*, px, uniform_list, Context, Entity, EntityInputHandler, MouseButton, Render, ScrollHandle, TestAppContext,
    UniformListScrollHandle, Window,
};

use flowie_ui::command_schema::CommandId;
use flowie_ui::components::palette::{CommandLine, LineKind, PaletteIntent, PaletteLayout, PaletteRow, PaletteSheet};
use flowie_ui::components::search::{SearchResultKind, SearchResultRow};
use flowie_ui::components::{Scrim, ScrollArea, TextField, TextFieldEvent, VisualIcon};
use flowie_ui::ui::theme::{ActiveTheme, ThemeOptions};

use crate::{click, click_and_draw, draw, focus_and_type, init_default_theme, mount_view, replace_field_text, set_window_theme, win};

#[derive(Clone)]
struct MemoryPaletteEntry {
    id: usize,
    label: &'static str,
    detail: &'static str,
    starred: bool,
    command: bool,
    shortcut: Option<&'static str>,
}

/// Pure in-memory palette consumer mirroring `PaletteModal` (`overlays/palette/{mod,sheet,index}.rs`),
/// without `DocumentSession`, `CommandRegistry`, `Tree`, or `AppShell`.
pub(crate) struct StandalonePaletteConsumer {
    query_field: Entity<TextField>,
    catalog: Vec<MemoryPaletteEntry>,
    visible: Vec<MemoryPaletteEntry>,
    command_mode: bool,
    selected: usize,
    revision: u64,
    dismissed: bool,
    focused_count: usize,
    picked_ids: Vec<usize>,
    intents: Vec<PaletteIntent>,
    list_scroll: UniformListScrollHandle,
    pub(crate) scroll: ScrollHandle,
}

impl StandalonePaletteConsumer {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let host = cx.weak_entity();
        let query_field = cx.new(|cx| {
            TextField::new(cx).with_placeholder("Search or type >").on_change(move |text, _, cx| {
                let owned = text.to_owned();
                let _ = host.update(cx, |this, cx| this.apply_query(&owned, cx));
            })
        });
        let list_scroll = UniformListScrollHandle::new();
        let scroll = list_scroll.0.borrow().base_handle.clone();
        let catalog = vec![
            MemoryPaletteEntry {
                id: 1,
                label: "Alpha Architecture Notes",
                detail: "Engineering › Desktop",
                starred: true,
                command: false,
                shortcut: None,
            },
            MemoryPaletteEntry {
                id: 2,
                label: "Alpha Launch Checklist",
                detail: "Product › Q4",
                starred: false,
                command: false,
                shortcut: None,
            },
            MemoryPaletteEntry { id: 3, label: "Beta Research", detail: "Home", starred: false, command: false, shortcut: None },
            MemoryPaletteEntry { id: 4, label: "Toggle Sidebar", detail: "View", starred: false, command: true, shortcut: Some("cmd-\\") },
        ];
        let mut this = Self {
            query_field,
            catalog,
            visible: Vec::new(),
            command_mode: false,
            selected: 0,
            revision: 0,
            dismissed: false,
            focused_count: 0,
            picked_ids: Vec::new(),
            intents: Vec::new(),
            list_scroll,
            scroll,
        };
        this.rebuild_visible("");
        this
    }

    fn rebuild_visible(&mut self, query: &str) {
        let q = query.trim().to_ascii_lowercase();
        self.visible = self
            .catalog
            .iter()
            .filter(|e| e.command == self.command_mode)
            .filter(|e| q.is_empty() || e.label.to_ascii_lowercase().contains(&q) || e.detail.to_ascii_lowercase().contains(&q))
            .cloned()
            .collect();
        self.selected = 0;
    }

    fn apply_query(&mut self, query: &str, cx: &mut Context<Self>) {
        self.revision = self.revision.wrapping_add(1);
        self.rebuild_visible(query);
        cx.notify();
    }

    fn on_palette_intent(&mut self, intent: &PaletteIntent, window: &mut Window, cx: &mut Context<Self>) {
        self.intents.push(*intent);
        match *intent {
            PaletteIntent::Pick { position, revision } => {
                if revision == self.revision {
                    if let Some(entry) = self.visible.get(position) {
                        self.selected = position;
                        self.picked_ids.push(entry.id);
                    }
                }
            }
            PaletteIntent::Switch => {
                self.command_mode = !self.command_mode;
                self.revision = self.revision.wrapping_add(1);
                let q = self.query_field.read(cx).text().to_owned();
                self.rebuild_visible(&q);
                cx.notify();
            }
            PaletteIntent::Dismiss => {
                self.dismissed = true;
                cx.notify();
            }
            PaletteIntent::Focus => {
                self.focused_count += 1;
                self.query_field.update(cx, |f, cx| f.focus(window, cx));
            }
            PaletteIntent::ToggleSaveSearch | PaletteIntent::ToggleSavedSearchRow { .. } => {}
        }
    }
}

impl Render for StandalonePaletteConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let layout = PaletteLayout::measure(window.viewport_size(), theme.ui_scale);
        let count = self.visible.len();
        let height = layout.results_height(count);
        let view = cx.entity();

        let list = uniform_list("consumer-palette-list", count.max(1), move |range, _, cx| {
            if count == 0 {
                return range.map(|_| layout.status_line("No matches", cx)).collect();
            }
            view.update(cx, |this, cx| {
                range
                    .filter_map(|position| {
                        let entry = this.visible.get(position)?;
                        let kind = if entry.command { LineKind::Caption } else { LineKind::Path { starred: entry.starred } };
                        let line = CommandLine {
                            position,
                            revision: this.revision,
                            active: this.selected == position,
                            disabled: false,
                            checked: false,
                            kind,
                            icon: if entry.command {
                                VisualIcon::Svg("command")
                            } else if entry.starred {
                                VisualIcon::Svg("star")
                            } else {
                                VisualIcon::Svg("file-text")
                            },
                            label: entry.label,
                            detail: entry.detail,
                            shortcut: entry.shortcut,
                        };
                        Some(line.paint(layout, cx, cx.listener(Self::on_palette_intent)))
                    })
                    .collect()
            })
        })
        .absolute()
        .inset_0()
        .track_scroll(&self.list_scroll);

        let results = ScrollArea::new("consumer-palette-scroll", &self.scroll, list).flex_none().h(height);
        let sheet = PaletteSheet {
            title: if self.command_mode { "Commands" } else { "Jump" },
            switch_label: Some(if self.command_mode { "Bullets" } else { "Commands" }),
            input_icon: VisualIcon::Svg(if self.command_mode { "command" } else { "search" }),
            save_search: None,
            selected: self.selected,
            count,
        }
        .paint(layout, self.query_field.clone(), results, cx, cx.listener(Self::on_palette_intent));

        Scrim::new().items_start().child(sheet)
    }
}

#[gpui::test]
fn palette_consumer_filters_memory_entries_and_receives_intents(cx: &mut TestAppContext) {
    let theme = init_default_theme(cx);

    let (view, cx) = mount_view(cx, win(900., 720.), |_, cx| StandalonePaletteConsumer::new(cx));

    // Focus TextField and type "alpha" -> filters 3 jump entries down to 2 and bumps revision to 1.
    let field = view.read_with(cx, |v, _| v.query_field.clone());
    focus_and_type(cx, &field, "alpha");

    let (results_bounds, row_h, count, rev) = view.read_with(cx, |v, _| {
        let measured = v.list_scroll.0.borrow().last_item_size.expect("uniform_list measured");
        let count = v.visible.len();
        let row_h = f32::from(measured.contents.height) / count.max(1) as f32;
        (v.scroll.bounds(), row_h, count, v.revision)
    });
    assert_eq!(count, 2);
    assert_eq!(rev, 1);
    assert!(row_h > 0.);

    // Click row 1 ("Alpha Launch Checklist", id = 2) -> PaletteIntent::Pick { position: 1, revision: 1 }.
    click(cx, point(results_bounds.center().x, results_bounds.top() + px(1.5 * row_h)));

    // Filter to 0 matches -> status_line renders cleanly without panicking.
    replace_field_text(cx, &field, "nonexistent");
    view.read_with(cx, |v, _| assert_eq!(v.visible.len(), 0));

    // Clear query and click mode switch button ("Commands") + dismiss button ("x") in header.
    replace_field_text(cx, &field, "");

    // Read updated results bounds after clearing query so header button coordinates are layout-derived.
    let results_bounds = view.read_with(cx, |v, _| v.scroll.bounds());
    let k = theme.ui_scale;
    // PaletteLayout::measure(900x720, scale=1): bar=29, input=42, divider(1)+mb(4)=5 above `results`.
    let header_center_y = results_bounds.top() - px(5. * k + 42. * k + 14.5 * k);
    let dismiss_pt = point(results_bounds.right() - theme.control.large * 0.5, header_center_y);
    let switch_pt = point(results_bounds.right() - theme.control.large - px(24. * k), header_center_y);

    click_and_draw(cx, switch_pt);
    click(cx, dismiss_pt);

    view.read_with(cx, |v, _| {
        assert_eq!(v.picked_ids, vec![2]);
        assert!(v.command_mode, "Switch intent must toggle into command mode");
        assert_eq!(v.visible.len(), 1, "command mode shows Toggle Sidebar");
        assert!(v.dismissed, "Dismiss intent must reach consumer");
        assert_eq!(v.intents, vec![PaletteIntent::Pick { position: 1, revision: 1 }, PaletteIntent::Switch, PaletteIntent::Dismiss,]);
    });

    // Verify TextField event emission works standalone too.
    let changed_events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = changed_events.clone();
    let _sub = cx.update(|_, cx| {
        cx.subscribe(&field, move |_, ev: &TextFieldEvent, _| {
            if let TextFieldEvent::Changed(s) = ev {
                sink.borrow_mut().push(s.clone());
            }
        })
    });
    cx.update(|window, cx| field.update(cx, |f, cx| f.replace_text_in_range(None, "cmd", window, cx)));
    assert_eq!(*changed_events.borrow(), vec!["cmd".to_string()]);
}

#[derive(Clone, PartialEq, Eq)]
enum MemorySearchEntryKind {
    Node { starred: bool, ancestors: Vec<String> },
    SavedSearch,
    Action,
    Command,
}

#[derive(Clone)]
struct MemorySearchEntry {
    id: usize,
    kind: MemorySearchEntryKind,
    label: String,
    detail: String,
    shortcut: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RenderedPaletteRowKind {
    SearchResult,
    CommandLine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PickedSearchEntry {
    SearchNode(usize),
    SavedSearch(usize),
    Action(usize),
    Command(usize),
}

/// Pure in-memory search & command palette host mirroring `PaletteModal::paint_index`,
/// rendering search items through real `SearchResultRow` and command items through
/// `CommandLine` with revision-checked pick intents.
struct StandaloneSearchConsumer {
    query_field: Entity<TextField>,
    catalog: Vec<MemorySearchEntry>,
    visible: Vec<MemorySearchEntry>,
    highlight_terms: Vec<String>,
    command_mode: bool,
    selected: usize,
    revision: u64,
    intents: Vec<PaletteIntent>,
    picked: Vec<PickedSearchEntry>,
    rendered_rows: BTreeMap<usize, RenderedPaletteRowKind>,
    list_scroll: UniformListScrollHandle,
    scroll: ScrollHandle,
}

impl StandaloneSearchConsumer {
    fn new(cx: &mut Context<Self>) -> Self {
        let host = cx.weak_entity();
        let key_host = host.clone();
        let query_field = cx.new(|cx| {
            TextField::new(cx)
                .with_placeholder("搜索大纲或输入 > 执行命令")
                .on_change(move |text, _, cx| {
                    let owned = text.to_owned();
                    let _ = host.update(cx, |this, cx| this.apply_query(&owned, cx));
                })
                .on_key_intercept(move |ev, _, cx| {
                    let ks = &ev.keystroke;
                    if !ks.modifiers.platform && !ks.modifiers.control && !ks.modifiers.alt {
                        match ks.key.as_str() {
                            "down" => {
                                let _ = key_host.update(cx, |this, cx| this.move_selection(1, cx));
                                return true;
                            }
                            "up" => {
                                let _ = key_host.update(cx, |this, cx| this.move_selection(-1, cx));
                                return true;
                            }
                            _ => {}
                        }
                    }
                    false
                })
        });
        let list_scroll = UniformListScrollHandle::new();
        let scroll = list_scroll.0.borrow().base_handle.clone();
        let catalog = vec![
            MemorySearchEntry {
                id: 10,
                kind: MemorySearchEntryKind::Node {
                    starred: true,
                    ancestors: vec![
                        "知识库总览".to_owned(),
                        "产品架构与体验设计".to_owned(),
                        "桌面端纸面视觉重构".to_owned(),
                        "全局快速搜索面板".to_owned(),
                        "中文多级祖先路径结果行".to_owned(),
                    ],
                },
                label: "桌面端全局搜索结果行与长中文祖先路径压缩方案".to_owned(),
                detail: String::new(),
                shortcut: None,
            },
            MemorySearchEntry {
                id: 11,
                kind: MemorySearchEntryKind::Node {
                    starred: false,
                    ancestors: vec![
                        "研发项目文档".to_owned(),
                        "跨端同步与离线缓存".to_owned(),
                        "端到端回归验证矩阵".to_owned(),
                        "中文路径二级目录节点".to_owned(),
                        "长路径高亮边界节点".to_owned(),
                    ],
                },
                label: "关于搜索高亮与长中文祖先路径的边界验证".to_owned(),
                detail: String::new(),
                shortcut: None,
            },
            MemorySearchEntry {
                id: 12,
                kind: MemorySearchEntryKind::SavedSearch,
                label: "已保存搜索：未完成的高优先级重构任务".to_owned(),
                detail: "is:todo is:open #重构".to_owned(),
                shortcut: None,
            },
            MemorySearchEntry {
                id: 13,
                kind: MemorySearchEntryKind::Action,
                label: "全局搜索当前关键词".to_owned(),
                detail: "在当前大纲中展开匹配结果".to_owned(),
                shortcut: Some("cmd-f"),
            },
            MemorySearchEntry {
                id: 20,
                kind: MemorySearchEntryKind::Command,
                label: "切换侧边栏显示".to_owned(),
                detail: "视图".to_owned(),
                shortcut: Some("cmd-\\"),
            },
            MemorySearchEntry {
                id: 21,
                kind: MemorySearchEntryKind::Command,
                label: "切换并聚焦全局搜索".to_owned(),
                detail: "导航".to_owned(),
                shortcut: Some("cmd-shift-t"),
            },
        ];
        let mut this = Self {
            query_field,
            catalog,
            visible: Vec::new(),
            highlight_terms: Vec::new(),
            command_mode: false,
            selected: 0,
            revision: 0,
            intents: Vec::new(),
            picked: Vec::new(),
            rendered_rows: BTreeMap::new(),
            list_scroll,
            scroll,
        };
        this.rebuild_visible("");
        this
    }

    fn is_command_query<'a>(&self, query: &'a str) -> Option<&'a str> {
        if self.command_mode {
            Some(query.trim_start().strip_prefix('>').unwrap_or(query))
        } else {
            query.trim_start().strip_prefix('>')
        }
    }

    fn rebuild_visible(&mut self, query: &str) {
        let cmd_term = self.is_command_query(query);
        let in_commands = cmd_term.is_some();
        let needle = cmd_term.unwrap_or(query).trim().to_lowercase();
        self.highlight_terms = if in_commands { Vec::new() } else { needle.split_whitespace().map(str::to_owned).collect() };
        self.visible = self
            .catalog
            .iter()
            .filter(|e| matches!(e.kind, MemorySearchEntryKind::Command) == in_commands)
            .filter(|e| {
                if needle.is_empty() {
                    return true;
                }
                if e.label.to_lowercase().contains(&needle) || e.detail.to_lowercase().contains(&needle) {
                    return true;
                }
                match &e.kind {
                    MemorySearchEntryKind::Node { ancestors, .. } => ancestors.iter().any(|seg| seg.to_lowercase().contains(&needle)),
                    _ => false,
                }
            })
            .cloned()
            .collect();
        self.selected = 0;
    }

    fn apply_query(&mut self, query: &str, cx: &mut Context<Self>) {
        self.revision = self.revision.wrapping_add(1);
        self.rebuild_visible(query);
        cx.notify();
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if !self.visible.is_empty() {
            let last = self.visible.len() - 1;
            self.selected = self.selected.saturating_add_signed(delta).min(last);
            cx.notify();
        }
    }

    fn on_palette_intent(&mut self, intent: &PaletteIntent, window: &mut Window, cx: &mut Context<Self>) {
        self.intents.push(*intent);
        match *intent {
            PaletteIntent::Pick { position, revision } => {
                if revision == self.revision {
                    if let Some(entry) = self.visible.get(position) {
                        self.selected = position;
                        let picked = match entry.kind {
                            MemorySearchEntryKind::Node { .. } => PickedSearchEntry::SearchNode(entry.id),
                            MemorySearchEntryKind::SavedSearch => PickedSearchEntry::SavedSearch(entry.id),
                            MemorySearchEntryKind::Action => PickedSearchEntry::Action(entry.id),
                            MemorySearchEntryKind::Command => PickedSearchEntry::Command(entry.id),
                        };
                        self.picked.push(picked);
                        cx.notify();
                    }
                }
            }
            PaletteIntent::Switch => {
                let current_query = self.query_field.read(cx).text().to_owned();
                if let Some(rest) = current_query.trim_start().strip_prefix('>') {
                    self.command_mode = false;
                    let stripped = rest.to_owned();
                    self.query_field.update(cx, |f, cx| f.set_text(stripped.clone(), false, cx));
                    self.apply_query(&stripped, cx);
                } else {
                    self.command_mode = !self.command_mode;
                    self.apply_query(&current_query, cx);
                }
            }
            PaletteIntent::Dismiss => cx.notify(),
            PaletteIntent::Focus => self.query_field.update(cx, |f, cx| f.focus(window, cx)),
            PaletteIntent::ToggleSaveSearch | PaletteIntent::ToggleSavedSearchRow { .. } => {}
        }
    }
}

impl Render for StandaloneSearchConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let layout = PaletteLayout::measure(window.viewport_size(), theme.ui_scale);
        let commands = self.is_command_query(self.query_field.read(cx).text()).is_some();
        let count = self.visible.len();
        let height = layout.results_height(count);
        self.rendered_rows.clear();
        let view = cx.entity();

        let list = uniform_list("consumer-search-list", count.max(1), move |range, _, cx| {
            if count == 0 {
                return range.map(|_| layout.status_line("无匹配结果", cx)).collect();
            }
            view.update(cx, |this, cx| {
                range
                    .filter_map(|position| {
                        let entry = this.visible.get(position)?;
                        if commands || matches!(entry.kind, MemorySearchEntryKind::Command) {
                            this.rendered_rows.insert(position, RenderedPaletteRowKind::CommandLine);
                            let line = CommandLine {
                                position,
                                revision: this.revision,
                                active: this.selected == position,
                                disabled: false,
                                checked: false,
                                kind: LineKind::Caption,
                                icon: VisualIcon::Svg("command"),
                                label: &entry.label,
                                detail: &entry.detail,
                                shortcut: entry.shortcut,
                            };
                            return Some(line.paint(layout, cx, cx.listener(Self::on_palette_intent)));
                        }
                        this.rendered_rows.insert(position, RenderedPaletteRowKind::SearchResult);
                        let (kind, icon, ancestors): (SearchResultKind, VisualIcon, &[String]) = match &entry.kind {
                            MemorySearchEntryKind::Node { starred, ancestors } => (
                                SearchResultKind::Node { starred: *starred },
                                if *starred { VisualIcon::Svg("star") } else { VisualIcon::Svg("file-text") },
                                ancestors.as_slice(),
                            ),
                            MemorySearchEntryKind::SavedSearch => (SearchResultKind::SavedSearch, VisualIcon::Svg("search"), &[]),
                            MemorySearchEntryKind::Action => (SearchResultKind::Action, VisualIcon::Svg("arrow-right"), &[]),
                            MemorySearchEntryKind::Command => unreachable!(),
                        };
                        let row = SearchResultRow {
                            position,
                            revision: this.revision,
                            active: this.selected == position,
                            disabled: false,
                            checked: false,
                            kind,
                            icon,
                            label: &entry.label,
                            detail: &entry.detail,
                            ancestors,
                            highlight_terms: &this.highlight_terms,
                            shortcut: entry.shortcut,
                            save_star: None,
                        };
                        Some(row.paint(layout, cx, cx.listener(Self::on_palette_intent)))
                    })
                    .collect()
            })
        })
        .absolute()
        .inset_0()
        .track_scroll(&self.list_scroll);

        let results = ScrollArea::new("consumer-search-scroll", &self.scroll, list).flex_none().h(height);
        let sheet = PaletteSheet {
            title: if commands { "Commands" } else { "Jump" },
            switch_label: Some(if commands { "Bullets" } else { "Commands" }),
            input_icon: VisualIcon::Svg(if commands { "command" } else { "search" }),
            save_search: None,
            selected: self.selected,
            count,
        }
        .paint(layout, self.query_field.clone(), results, cx, cx.listener(Self::on_palette_intent));

        Scrim::new().items_start().child(sheet)
    }
}

#[gpui::test]
fn search_result_row_consumer_renders_cjk_ancestors_selection_pick_and_command_distinction(cx: &mut TestAppContext) {
    let light = init_default_theme(cx);

    let (view, cx) = mount_view(cx, win(1280., 800.), |_, cx| StandaloneSearchConsumer::new(cx));

    // 1. Initial wide search mode renders all 4 entries via real `SearchResultRow` (0 `CommandLine`).
    view.read_with(cx, |v, _| {
        assert_eq!(v.visible.len(), 4);
        assert_eq!(v.selected, 0);
        assert_eq!(v.rendered_rows.len(), 4);
        assert!(v.rendered_rows.iter().all(|(_, kind)| *kind == RenderedPaletteRowKind::SearchResult));
    });

    // Move selection via keyboard down on the focused `TextField` and redraw to verify active `SearchResultRow` state.
    let field = view.read_with(cx, |v, _| v.query_field.clone());
    cx.update(|window, cx| field.update(cx, |f, cx| f.focus(window, cx)));
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |v, _| assert_eq!(v.selected, 1));

    // 2. Type Chinese query "路径" -> bumps revision to 1, sets highlight_terms, filters to 2 long-CJK-ancestor nodes.
    focus_and_type(cx, &field, "路径");

    let (results_bounds, row_h) = view.read_with(cx, |v, _| {
        assert_eq!(v.revision, 1);
        assert_eq!(v.highlight_terms, vec!["路径".to_owned()]);
        assert_eq!(v.visible.len(), 2);
        assert!(v.rendered_rows.iter().all(|(_, kind)| *kind == RenderedPaletteRowKind::SearchResult));
        let measured = v.list_scroll.0.borrow().last_item_size.expect("search uniform_list measured");
        let row_h = f32::from(measured.contents.height) / v.visible.len() as f32;
        (v.scroll.bounds(), row_h)
    });
    assert!(row_h > 0.);

    // Click position 1 at revision 1 -> Pick { position: 1, revision: 1 } -> SearchNode(11).
    click(cx, point(results_bounds.center().x, results_bounds.top() + px(1.5 * row_h)));

    view.read_with(cx, |v, _| {
        assert_eq!(v.selected, 1);
        assert_eq!(v.intents, vec![PaletteIntent::Pick { position: 1, revision: 1 }]);
        assert_eq!(v.picked, vec![PickedSearchEntry::SearchNode(11)]);
    });

    // 3. Revision guard: press mouse_down at revision 1, replace query to "重构" (revision 2) + redraw BEFORE mouse_up.
    // Because `SearchResultRow` encodes `revision` in its element id (`srch` + revision + position),
    // the stale release must NOT trigger a pick for revision 1 or 2.
    let row0_pt = point(results_bounds.center().x, results_bounds.top() + px(0.5 * row_h));
    cx.simulate_mouse_down(row0_pt, MouseButton::Left, Default::default());
    replace_field_text(cx, &field, "重构");
    cx.simulate_mouse_up(row0_pt, MouseButton::Left, Default::default());
    cx.run_until_parked();

    view.read_with(cx, |v, _| {
        assert_eq!(v.revision, 2);
        assert_eq!(v.intents.len(), 1, "releasing a press from revision 1 after redraw at revision 2 must not fire a stale Pick");
    });

    // Fresh click on position 0 at revision 2 -> Pick { position: 0, revision: 2 } -> SearchNode(10).
    let rev2_bounds = view.read_with(cx, |v, _| v.scroll.bounds());
    click(cx, point(rev2_bounds.center().x, rev2_bounds.top() + px(0.5 * row_h)));

    view.read_with(cx, |v, _| {
        assert_eq!(v.intents, vec![PaletteIntent::Pick { position: 1, revision: 1 }, PaletteIntent::Pick { position: 0, revision: 2 }]);
        assert_eq!(v.picked, vec![PickedSearchEntry::SearchNode(11), PickedSearchEntry::SearchNode(10)]);
    });

    // 4. Command-line distinction: prefix query with `>` -> renders via `CommandLine` instead of `SearchResultRow`.
    replace_field_text(cx, &field, ">切换");

    let cmd_bounds = view.read_with(cx, |v, _| {
        assert_eq!(v.revision, 3);
        assert_eq!(v.visible.len(), 2);
        assert!(v.highlight_terms.is_empty(), "command mode must not apply search-result highlight terms");
        assert_eq!(v.rendered_rows.len(), 2);
        assert!(
            v.rendered_rows.iter().all(|(_, kind)| *kind == RenderedPaletteRowKind::CommandLine),
            "command mode must render CommandLine rows rather than SearchResultRow"
        );
        v.scroll.bounds()
    });

    click(cx, point(cmd_bounds.center().x, cmd_bounds.top() + px(1.5 * row_h)));

    view.read_with(cx, |v, _| {
        assert_eq!(v.intents.last(), Some(&PaletteIntent::Pick { position: 1, revision: 3 }));
        assert_eq!(v.picked.last(), Some(&PickedSearchEntry::Command(21)));
    });

    // Switch query to ">搜索" (still CommandLine) and click header mode switch ("Bullets") ->
    // `PaletteIntent::Switch` strips `>` and returns non-empty `SearchResultRow` rows for "搜索".
    replace_field_text(cx, &field, ">搜索");

    let cmd_search_bounds = view.read_with(cx, |v, _| {
        assert_eq!(v.revision, 4);
        assert_eq!(v.rendered_rows.len(), 1);
        assert!(v.rendered_rows.values().all(|kind| *kind == RenderedPaletteRowKind::CommandLine));
        v.scroll.bounds()
    });

    let k = light.ui_scale;
    let header_center_y = cmd_search_bounds.top() - px(5. * k + 42. * k + 14.5 * k);
    let switch_pt = point(cmd_search_bounds.right() - light.control.large - px(24. * k), header_center_y);
    click_and_draw(cx, switch_pt);

    view.read_with(cx, |v, _| {
        assert_eq!(v.intents.last(), Some(&PaletteIntent::Switch));
        assert_eq!(v.revision, 5);
        assert!(!v.command_mode);
        assert_eq!(v.rendered_rows.len(), 4, "switching back to search mode must render all matching SearchResultRow entries");
        assert!(v.rendered_rows.values().all(|kind| *kind == RenderedPaletteRowKind::SearchResult));
    });

    // 5. Render both `SearchResultRow` (long CJK ancestors + active selection + narrow shortcut) and
    //    `CommandLine` across light/dark themes and wide/narrow viewport widths.
    for (dark, ui_size, win_size, expect_stacked) in [
        (false, 13, win(1280., 800.), false),
        (false, 13, win(360., 640.), true),
        (true, 18, win(1280., 800.), false),
        (true, 18, win(360., 640.), true),
    ] {
        let theme = set_window_theme(cx, ThemeOptions { dark, ui_size, ..Default::default() });
        let layout = PaletteLayout::measure(win_size, theme.ui_scale);
        assert_eq!(layout.is_stacked(), expect_stacked);
        cx.simulate_resize(win_size);

        // Search mode: long CJK ancestors + highlights + active row 1 + action shortcut row.
        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                let len_utf16 = f.text().encode_utf16().count();
                f.replace_text_in_range(Some(0..len_utf16), "搜索", window, cx);
            });
        });
        view.update(cx, |v, cx| v.move_selection(1, cx));
        cx.run_until_parked();
        draw(cx);

        view.read_with(cx, |v, _| {
            let b = v.scroll.bounds();
            assert!(b.size.width > px(0.) && b.size.width <= win_size.width, "search bounds overflowed {win_size:?}: {b:?}");
            assert!(b.size.height > px(0.));
            assert!(!v.rendered_rows.is_empty());
            assert!(v.rendered_rows.iter().all(|(_, kind)| *kind == RenderedPaletteRowKind::SearchResult));
        });

        // Command mode under the same theme and width.
        replace_field_text(cx, &field, ">切换");

        view.read_with(cx, |v, _| {
            let b = v.scroll.bounds();
            assert!(b.size.width > px(0.) && b.size.width <= win_size.width, "command bounds overflowed {win_size:?}: {b:?}");
            assert!(b.size.height > px(0.));
            assert!(!v.rendered_rows.is_empty());
            assert!(v.rendered_rows.iter().all(|(_, kind)| *kind == RenderedPaletteRowKind::CommandLine));
        });
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ConsumerBindingTarget {
    Command { id: CommandId },
    Macro { name: Option<String>, steps: Vec<CommandId> },
}

impl ConsumerBindingTarget {
    fn simple(id: impl Into<String>) -> Self {
        Self::Command { id: CommandId::new(id) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ConsumerCommandState {
    enabled: bool,
    checked: bool,
    label_override: Option<String>,
}

impl Default for ConsumerCommandState {
    fn default() -> Self {
        Self { enabled: true, checked: false, label_override: None }
    }
}

#[derive(Clone)]
struct ProjectedCommandItem {
    target: ConsumerBindingTarget,
    label: String,
    group: &'static str,
    icon: VisualIcon,
    shortcut: Option<&'static str>,
    state: ConsumerCommandState,
}

/// Standalone command-palette consumer verifying pure-UI palette projection
/// (`CommandId`, `PaletteLayout::results_list`, `PaletteRow::Command`) with zero domain crates.
struct StandaloneCommandProjectionConsumer {
    query_field: Entity<TextField>,
    commands: Vec<ProjectedCommandItem>,
    visible: Vec<usize>,
    selected: usize,
    revision: u64,
    dispatched: Vec<ConsumerBindingTarget>,
    list_scroll: UniformListScrollHandle,
    scroll: ScrollHandle,
}

impl StandaloneCommandProjectionConsumer {
    fn new(cx: &mut Context<Self>) -> Self {
        let host = cx.weak_entity();
        let query_field = cx.new(|cx| {
            TextField::new(cx).with_placeholder("Type a command…").on_change(move |text, _, cx| {
                let q = text.to_owned();
                let _ = host.update(cx, |this, cx| this.filter(&q, cx));
            })
        });
        let list_scroll = UniformListScrollHandle::new();
        let scroll = list_scroll.0.borrow().base_handle.clone();
        let commands = vec![
            ProjectedCommandItem {
                target: ConsumerBindingTarget::simple("nav.toggle_sidebar"),
                label: "Hide Sidebar".to_owned(),
                group: "View",
                icon: VisualIcon::Svg("panel-left"),
                shortcut: Some("cmd-\\"),
                state: ConsumerCommandState { enabled: true, checked: true, label_override: Some("Hide Sidebar".to_owned()) },
            },
            ProjectedCommandItem {
                target: ConsumerBindingTarget::Macro { name: Some("Daily Review".to_owned()), steps: vec![CommandId::new("nav.today")] },
                label: "Daily Review".to_owned(),
                group: "Custom",
                icon: VisualIcon::Svg("command"),
                shortcut: Some("cmd-alt-d"),
                state: ConsumerCommandState::default(),
            },
            ProjectedCommandItem {
                target: ConsumerBindingTarget::simple("outline.mirror"),
                label: "Mirror Bullet…".to_owned(),
                group: "Outline",
                icon: VisualIcon::Svg("copy"),
                shortcut: None,
                state: ConsumerCommandState { enabled: false, checked: false, label_override: None },
            },
        ];
        let visible = (0..commands.len()).collect();
        Self { query_field, commands, visible, selected: 0, revision: 0, dispatched: Vec::new(), list_scroll, scroll }
    }

    fn filter(&mut self, query: &str, cx: &mut Context<Self>) {
        let needle = query.trim().to_ascii_lowercase();
        self.revision = self.revision.wrapping_add(1);
        self.visible = self
            .commands
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                needle.is_empty() || item.label.to_ascii_lowercase().contains(&needle) || item.group.to_ascii_lowercase().contains(&needle)
            })
            .map(|(ix, _)| ix)
            .collect();
        self.selected = 0;
        cx.notify();
    }

    fn on_intent(&mut self, intent: &PaletteIntent, window: &mut Window, cx: &mut Context<Self>) {
        match *intent {
            PaletteIntent::Pick { position, revision } if revision == self.revision => {
                if let Some(&cmd_ix) = self.visible.get(position) {
                    let cmd = &self.commands[cmd_ix];
                    if cmd.state.enabled {
                        self.selected = position;
                        self.dispatched.push(cmd.target.clone());
                        cx.notify();
                    }
                }
            }
            PaletteIntent::Focus => self.query_field.update(cx, |f, cx| f.focus(window, cx)),
            PaletteIntent::Pick { .. }
            | PaletteIntent::Switch
            | PaletteIntent::Dismiss
            | PaletteIntent::ToggleSaveSearch
            | PaletteIntent::ToggleSavedSearchRow { .. } => {}
        }
    }
}

impl Render for StandaloneCommandProjectionConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let layout = PaletteLayout::measure(window.viewport_size(), theme.ui_scale);
        let count = self.visible.len();
        let status = (count == 0).then_some("No matching commands");
        let view = cx.entity();
        let results = layout.results_list(
            "consumer-cmd-projection-list",
            "consumer-cmd-projection-scroll",
            count,
            status,
            &self.list_scroll,
            &self.scroll,
            move |range, layout, _, cx| {
                view.update(cx, |this, cx| {
                    range
                        .filter_map(|position| {
                            let &cmd_ix = this.visible.get(position)?;
                            let item = &this.commands[cmd_ix];
                            let row = PaletteRow::Command(CommandLine {
                                position,
                                revision: this.revision,
                                active: this.selected == position,
                                disabled: !item.state.enabled,
                                checked: item.state.checked,
                                kind: LineKind::Caption,
                                icon: item.icon,
                                label: &item.label,
                                detail: item.group,
                                shortcut: item.shortcut,
                            });
                            Some(row.paint(layout, cx, cx.listener(Self::on_intent)))
                        })
                        .collect()
                })
            },
        );
        let sheet = PaletteSheet {
            title: "Commands",
            switch_label: None,
            input_icon: VisualIcon::Svg("command"),
            save_search: None,
            selected: self.selected,
            count,
        }
        .paint(layout, self.query_field.clone(), results, cx, cx.listener(Self::on_intent));
        Scrim::new().items_start().child(sheet)
    }
}

#[gpui::test]
fn command_palette_projection_consumer_renders_checked_disabled_and_macro_commands(cx: &mut TestAppContext) {
    init_default_theme(cx);

    let (view, cx) = mount_view(cx, win(880., 640.), |_, cx| StandaloneCommandProjectionConsumer::new(cx));

    let (bounds, row_h) = view.read_with(cx, |v, _| {
        let measured = v.list_scroll.0.borrow().last_item_size.expect("command list measured");
        (v.scroll.bounds(), f32::from(measured.contents.height) / v.visible.len() as f32)
    });

    // Disabled row 2 ("Mirror Bullet…") ignores clicks via PaperRow::disabled.
    click(cx, point(bounds.center().x, bounds.top() + px(2.5 * row_h)));
    view.read_with(cx, |v, _| assert!(v.dispatched.is_empty(), "disabled command row must not dispatch"));

    // Macro row 1 ("Daily Review") dispatches its macro entry.
    click(cx, point(bounds.center().x, bounds.top() + px(1.5 * row_h)));
    view.read_with(cx, |v, _| {
        assert_eq!(v.dispatched.len(), 1);
        assert!(matches!(&v.dispatched[0], ConsumerBindingTarget::Macro { name, .. } if name.as_deref() == Some("Daily Review")));
    });
}
