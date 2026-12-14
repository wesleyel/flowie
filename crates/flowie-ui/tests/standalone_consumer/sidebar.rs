use std::collections::HashSet;

use gpui::{div, point, prelude::*, px, AnyElement, Context, Render, ScrollHandle, TestAppContext, Window};

use flowie_ui::components::sidebar::{Branch, GroupIntent, PageIntent, RailGroup, RailMarker, RailPage, SidebarRail};
use flowie_ui::components::ScrollArea;
use flowie_ui::ui::styled::v_flex;
use flowie_ui::ui::theme::Theme;

use crate::{click, click_and_draw, init_default_theme, mount_view, win};

#[derive(Clone, Copy)]
enum RecordedSidebarIntent {
    Group(GroupIntent),
    Page(usize, PageIntent),
}

// Note: `GroupIntent` and `PageIntent` do not derive `Debug`/`PartialEq` in `flowie-ui`,
// so our consumer maps/compares them explicitly via helper predicates.
fn same_group_intent(a: GroupIntent, b: GroupIntent) -> bool {
    matches!(
        (a, b),
        (GroupIntent::ToggleGroup, GroupIntent::ToggleGroup)
            | (GroupIntent::ExpandAll(true), GroupIntent::ExpandAll(true))
            | (GroupIntent::ExpandAll(false), GroupIntent::ExpandAll(false))
    )
}

fn same_page_intent(a: PageIntent, b: PageIntent) -> bool {
    matches!((a, b), (PageIntent::Open, PageIntent::Open) | (PageIntent::Toggle, PageIntent::Toggle))
}

#[derive(Clone)]
struct MemoryOutlineNode {
    id: usize,
    title: &'static str,
    starred: bool,
    children: Vec<MemoryOutlineNode>,
}

#[derive(Clone)]
enum ConsumerSidebarRow {
    GroupHeader { collapsed: bool },
    Home,
    Favourite { node_id: usize, title: &'static str },
    OutlineNode { node_id: usize, title: &'static str, depth: usize, expandable: bool, expanded: bool, starred: bool },
}

/// Pure in-memory sidebar host mirroring `OutlineSidebar::render` in `flowie-app`,
/// without `DocumentSession`, `Tree`, `NodeId`, or `ConfigStore`.
pub(crate) struct StandaloneSidebarConsumer {
    width: f32,
    theme: Theme,
    nodes: Vec<MemoryOutlineNode>,
    group_collapsed: bool,
    expanded: HashSet<usize>,
    active_node: usize, // 0 = Home
    cursor_row: Option<usize>,
    pub(crate) scroll: ScrollHandle,
    intents: Vec<RecordedSidebarIntent>,
}

impl StandaloneSidebarConsumer {
    pub(crate) fn new(theme: Theme, width: f32) -> Self {
        let nodes = vec![
            MemoryOutlineNode {
                id: 101,
                title: "Inbox",
                starred: true,
                children: vec![
                    MemoryOutlineNode {
                        id: 102,
                        title: "Triage",
                        starred: false,
                        children: vec![MemoryOutlineNode { id: 103, title: "Deep Leaf", starred: false, children: Vec::new() }],
                    },
                    MemoryOutlineNode { id: 104, title: "Weekly Review", starred: false, children: Vec::new() },
                ],
            },
            MemoryOutlineNode { id: 201, title: "Archive", starred: false, children: Vec::new() },
        ];
        Self {
            width,
            theme,
            nodes,
            group_collapsed: false,
            expanded: HashSet::new(),
            active_node: 0,
            cursor_row: Some(1),
            scroll: ScrollHandle::new(),
            intents: Vec::new(),
        }
    }

    fn visible_rows(&self) -> Vec<ConsumerSidebarRow> {
        fn push_tree(nodes: &[MemoryOutlineNode], depth: usize, expanded: &HashSet<usize>, out: &mut Vec<ConsumerSidebarRow>) {
            for node in nodes {
                let expandable = !node.children.is_empty();
                let is_expanded = expandable && expanded.contains(&node.id);
                out.push(ConsumerSidebarRow::OutlineNode {
                    node_id: node.id,
                    title: node.title,
                    depth,
                    expandable,
                    expanded: is_expanded,
                    starred: node.starred,
                });
                if is_expanded {
                    push_tree(&node.children, depth + 1, expanded, out);
                }
            }
        }

        let mut rows = vec![ConsumerSidebarRow::Favourite { node_id: 101, title: "Inbox" }];
        rows.push(ConsumerSidebarRow::GroupHeader { collapsed: self.group_collapsed });
        if !self.group_collapsed {
            rows.push(ConsumerSidebarRow::Home);
            push_tree(&self.nodes, 0, &self.expanded, &mut rows);
        }
        rows
    }

    fn expand_all(&mut self, expand: bool) {
        fn collect_expandable(nodes: &[MemoryOutlineNode], out: &mut HashSet<usize>) {
            for node in nodes {
                if !node.children.is_empty() {
                    out.insert(node.id);
                    collect_expandable(&node.children, out);
                }
            }
        }
        if expand {
            collect_expandable(&self.nodes, &mut self.expanded);
        } else {
            self.expanded.clear();
        }
    }

    fn item_height(&self) -> gpui::Pixels {
        let k = self.theme.ui_scale;
        self.theme.control.large + px(2. * k)
    }

    fn handle_group_intent(&mut self, intent: GroupIntent, cx: &mut Context<Self>) {
        self.intents.push(RecordedSidebarIntent::Group(intent));
        match intent {
            GroupIntent::ToggleGroup => self.group_collapsed = !self.group_collapsed,
            GroupIntent::ExpandAll(expand) => self.expand_all(expand),
        }
        cx.notify();
    }

    fn handle_page_intent(&mut self, node_id: usize, intent: PageIntent, cx: &mut Context<Self>) {
        self.intents.push(RecordedSidebarIntent::Page(node_id, intent));
        match intent {
            PageIntent::Toggle => {
                if !self.expanded.remove(&node_id) {
                    self.expanded.insert(node_id);
                }
            }
            PageIntent::Open => {
                self.active_node = node_id;
            }
        }
        cx.notify();
    }
}

impl Render for StandaloneSidebarConsumer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let k = theme.ui_scale;
        let item_h = self.item_height();
        let rail = SidebarRail::new(self.width, k);
        let rows = self.visible_rows();
        let total = rows.len();

        let mut list = v_flex().id("consumer-sidebar-list").overflow_y_scroll().track_scroll(&self.scroll).py(px(8. * k)).pl(px(8. * k));

        for (ix, row) in rows.iter().enumerate() {
            let el: AnyElement = match row {
                ConsumerSidebarRow::GroupHeader { collapsed } => {
                    let entity = cx.entity();
                    rail.group(
                        RailGroup {
                            id: "consumer-sidebar-outline-group",
                            title: "OUTLINE",
                            collapsed: *collapsed,
                            has_actions: true,
                            cursor: self.cursor_row == Some(ix),
                        },
                        item_h,
                        theme,
                        move |intent, cx| {
                            entity.update(cx, |this, cx| this.handle_group_intent(intent, cx));
                        },
                    )
                }
                ConsumerSidebarRow::Home => {
                    let entity = cx.entity();
                    rail.page(
                        RailPage {
                            key: "consumer-home".into(),
                            position: ix,
                            label: "Home".into(),
                            marker: RailMarker::Home,
                            current: self.active_node == 0,
                            ancestor: false,
                            cursor: self.cursor_row == Some(ix),
                        },
                        item_h,
                        theme,
                        move |intent, _, cx| {
                            entity.update(cx, |this, cx| this.handle_page_intent(0, intent, cx));
                        },
                    )
                }
                ConsumerSidebarRow::Favourite { node_id, title } => {
                    let id = *node_id;
                    let entity = cx.entity();
                    rail.page(
                        RailPage {
                            key: ("consumer-fav", id).into(),
                            position: ix,
                            label: (*title).into(),
                            marker: RailMarker::Favourite,
                            current: false,
                            ancestor: false,
                            cursor: self.cursor_row == Some(ix),
                        },
                        item_h,
                        theme,
                        move |intent, _, cx| {
                            entity.update(cx, |this, cx| this.handle_page_intent(id, intent, cx));
                        },
                    )
                }
                ConsumerSidebarRow::OutlineNode { node_id, title, depth, expandable, expanded, starred } => {
                    let id = *node_id;
                    let next_depth = match rows.get(ix + 1) {
                        Some(ConsumerSidebarRow::OutlineNode { depth: next, .. }) => *next,
                        _ => 0,
                    };
                    let entity = cx.entity();
                    rail.page(
                        RailPage {
                            key: ("consumer-node", id).into(),
                            position: ix,
                            label: (*title).into(),
                            marker: RailMarker::Tree(Branch {
                                depth: *depth,
                                next_depth,
                                expandable: *expandable,
                                expanded: *expanded,
                                starred: *starred,
                            }),
                            current: self.active_node == id,
                            ancestor: false,
                            cursor: self.cursor_row == Some(ix),
                        },
                        item_h,
                        theme,
                        move |intent, _, cx| {
                            entity.update(cx, |this, cx| this.handle_page_intent(id, intent, cx));
                        },
                    )
                }
            };
            list = list.child(el);
        }

        let _ = total;
        div().size_full().flex().child(
            div()
                .w(px(self.width))
                .h_full()
                .flex()
                .flex_col()
                .bg(theme.colors.input_bg)
                .font_family(theme.fonts.ui)
                .text_size(theme.font_size.body)
                .text_color(theme.colors.text)
                .child(ScrollArea::new("consumer-sidebar-scroll", &self.scroll, list).flex_1().min_h_0()),
        )
    }
}

#[gpui::test]
fn sidebar_consumer_renders_memory_tree_and_receives_intents(cx: &mut TestAppContext) {
    let theme = init_default_theme(cx);
    let k = theme.ui_scale;

    let width = 240. * k;
    let (view, cx) = mount_view(cx, win(800., 600.), |_, _| StandaloneSidebarConsumer::new(theme, width));

    // Initial rows: [0] Fav(Inbox), [1] Group(OUTLINE), [2] Home, [3] Inbox (collapsed), [4] Archive
    let (scroll, row_count) = view.read_with(cx, |v, _| (v.scroll.clone(), v.visible_rows().len()));
    assert_eq!(row_count, 5);

    // 1. Click "Expand all" action button on GroupHeader (row 1).
    let group_bounds = scroll.bounds_for_item(1).expect("group header bounds");
    let expand_all_pt = point(group_bounds.right() - px(14. * k) - theme.control.medium * 1.5, group_bounds.center().y);
    click_and_draw(cx, expand_all_pt);

    let row_count = view.read_with(cx, |v, _| v.visible_rows().len());
    assert_eq!(row_count, 8, "expanding all must reveal Triage, Deep Leaf, and Weekly Review");

    // 2. Click chevron on Inbox (row 3, depth 0) -> PageIntent::Toggle without opening Inbox.
    let inbox_bounds = scroll.bounds_for_item(3).expect("inbox row bounds");
    let chevron_pt = point(inbox_bounds.left() + px(8. * k + 6. * k + 10. * k), inbox_bounds.center().y);
    click_and_draw(cx, chevron_pt);

    view.read_with(cx, |v, _| {
        assert_eq!(v.active_node, 0, "clicking chevron must stop propagation and keep active_node at Home");
        assert_eq!(v.visible_rows().len(), 5, "toggling Inbox must collapse its subtree");
    });

    // 3. Click label on Archive (row 4) -> PageIntent::Open(201).
    let archive_bounds = scroll.bounds_for_item(4).expect("archive row bounds");
    let open_pt = point(archive_bounds.left() + px(8. * k + 6. * k + 28. * k), archive_bounds.center().y);
    click(cx, open_pt);

    // 4. Click GroupHeader title (row 1) -> GroupIntent::ToggleGroup.
    let group_title_pt = point(group_bounds.left() + px(8. * k + 20. * k), group_bounds.center().y);
    click(cx, group_title_pt);

    view.read_with(cx, |v, _| {
        assert_eq!(v.active_node, 201);
        assert!(v.group_collapsed);
        assert_eq!(v.visible_rows().len(), 2, "collapsed outline group leaves only Favourite + GroupHeader");
        assert_eq!(v.intents.len(), 4);
        assert!(matches!(v.intents[0], RecordedSidebarIntent::Group(g) if same_group_intent(g, GroupIntent::ExpandAll(true))));
        assert!(matches!(v.intents[1], RecordedSidebarIntent::Page(101, p) if same_page_intent(p, PageIntent::Toggle)));
        assert!(matches!(v.intents[2], RecordedSidebarIntent::Page(201, p) if same_page_intent(p, PageIntent::Open)));
        assert!(matches!(v.intents[3], RecordedSidebarIntent::Group(g) if same_group_intent(g, GroupIntent::ToggleGroup)));
    });
}
