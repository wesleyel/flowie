//! The same navigation surface is a rail on desktop and a drawer on small screens.
//! Disclosure state belongs to this view. It never changes a fold in the document.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use flowie_core::markup::plain_text;
use rune::{Color, Current, Cursor, Cx, El, GrowthSpec, Key, KeyEvent, KeyPlatform, ScrollSpec, Tx, col, el, row, spacer, text};
use serde::{Deserialize, Serialize};

use crate::{
    NavItem, State, calendar,
    overlays::Panel,
    reorder,
    styles::{Palette, font, icon},
    window::{Frame, HEADER_HEIGHT},
};

mod dock;
mod landscape;

#[cfg(test)]
mod drop_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Section {
    Saved,
    Starred,
    Recent,
    Pages,
}

impl Section {
    const ALL: [Self; 4] = [Self::Pages, Self::Starred, Self::Recent, Self::Saved];

    fn key(self) -> &'static str {
        match self {
            Self::Saved => "nav-saved",
            Self::Starred => "nav-starred",
            Self::Recent => "nav-recent",
            Self::Pages => "nav-tree",
        }
    }

    fn label(self, s: &State) -> &'static str {
        match self {
            Self::Saved => s.tr("Saved searches", "收藏的搜索"),
            Self::Starred => s.tr("Starred", "收藏"),
            Self::Recent => s.tr("Recent", "最近"),
            Self::Pages => s.tr("Pages", "页面"),
        }
    }
}

/// Persist only disclosure choices, never the modal, cursor or temporary rows.
#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SidebarPrefs {
    expanded: Vec<String>,
    folded: Vec<String>,
}

#[derive(Default, Debug, Clone)]
pub(crate) struct SidebarState {
    expanded: HashSet<String>,
    visible_rows: OnceCell<Rc<Vec<usize>>>,
    tree_epoch: u64,
    branch_summary: OnceCell<(bool, bool)>,
    shortcuts: RefCell<Option<ShortcutCache>>,
    folded: HashSet<Section>,
    twilight: Cell<Option<landscape::Twilight>>,
    pub(crate) calendar: Option<calendar::Calendar>,
}

impl SidebarState {
    pub(crate) fn invalidate(&mut self) {
        self.visible_rows.take();
        self.branch_summary.take();
        self.shortcuts.get_mut().take();
        self.tree_epoch = self.tree_epoch.wrapping_add(1);
    }
    pub(crate) fn snapshot(&self) -> SidebarPrefs {
        // Stable ordering makes an unchanged save byte-identical across launches.
        let mut expanded: Vec<_> = self.expanded.iter().cloned().collect();
        expanded.sort_unstable();
        let folded =
            Section::ALL.into_iter().filter(|section| self.folded.contains(section)).map(|section| section.key().to_owned()).collect();
        SidebarPrefs { expanded, folded }
    }

    pub(crate) fn restore(&mut self, prefs: &SidebarPrefs, tree: &[NavItem]) {
        self.invalidate();
        let saved: HashSet<_> = prefs.expanded.iter().map(String::as_str).collect();
        self.expanded =
            tree.iter().filter(|item| item.has_children && saved.contains(item.id.as_str())).map(|item| item.id.clone()).collect();
        self.folded = Section::ALL.into_iter().filter(|section| prefs.folded.iter().any(|key| key == section.key())).collect();
    }

    pub(crate) fn reveal(&mut self, tree: &[NavItem], id: &str) {
        let Some(i) = tree.iter().position(|item| item.id == id) else { return };
        self.invalidate();
        self.folded.remove(&Section::Pages);
        // In preorder the nearest preceding row one level up is the parent.
        let mut depth = tree[i].depth;
        for item in tree[..i].iter().rev() {
            if depth == 0 {
                break;
            }
            if item.depth < depth {
                self.expanded.insert(item.id.clone());
                depth = item.depth;
            }
        }
    }

    fn visible(&self, tree: &[NavItem]) -> Vec<usize> {
        if self.folded.contains(&Section::Pages) {
            return Vec::new();
        }
        let mut visible = Vec::new();
        let mut depth = 0;
        for (i, item) in tree.iter().enumerate() {
            if item.depth <= depth {
                visible.push(i);
                depth = item.depth + usize::from(item.has_children && self.expanded.contains(&item.id));
            }
        }
        visible
    }

    pub(crate) fn expand(&mut self, id: &str) {
        if self.expanded.insert(id.to_owned()) {
            self.invalidate();
        }
    }

    fn toggle(&mut self, id: &str) {
        if !self.expanded.remove(id) {
            self.expanded.insert(id.to_owned());
        }
        self.invalidate();
    }

    /// Open a branch on the first Right, descend on the next. Left performs the reverse.
    fn horizontal<'a>(&mut self, tree: &'a [NavItem], i: usize, right: bool) -> Option<&'a str> {
        let item = tree.get(i)?;
        let id = item.id.as_str();
        if right {
            let child = tree.get(i + 1).filter(|next| next.depth > item.depth)?;
            if self.expanded.contains(id) {
                return Some(&child.id);
            }
            self.expand(id);
        } else if self.expanded.remove(id) {
            self.invalidate();
        } else {
            return tree[..i].iter().rev().find(|item| item.depth < tree[i].depth).map(|parent| parent.id.as_str());
        }
        None
    }
}

#[derive(Clone, Copy)]
struct Rail {
    colors: Palette,
    width: f32,
    touch: bool,
    narrow: bool,
    row_h: f32,
}

impl Rail {
    fn control(self, label: &str, active: bool) -> El {
        let p = self.colors;
        let item = row()
            .role("button")
            .label(label)
            .focusable(true)
            .focus_on_press()
            .press_on_return()
            .focus_ring(1.5, -1.5, p.accent)
            .center_y()
            .radius(crate::styles::CONTROL_RADIUS)
            .cursor(Cursor::Pointer)
            .fill(if active { p.accent.alpha(if p.dark { 0.20 } else { 0.115 }) } else { Color::TRANSPARENT })
            .hover_fill(if active { p.accent.alpha(if p.dark { 0.25 } else { 0.15 }) } else { p.hover })
            .press_fill(p.selected);
        if active {
            item.current(Current::Page)
                .child(el().key("nav-active").pin(Some(2.), Some(9.), None, Some(9.)).w(3.).radius(2.).fill(p.accent))
        } else {
            item
        }
    }

    fn icon_button(self, key: &'static str, glyph: &'static str, label: &'static str) -> El {
        let size = if self.touch { 44. } else { 32. };
        self.control(label, false).key(key).help(label).size(size, size).center().child(icon(glyph, 17., self.colors.muted))
    }

    fn header(self, s: &State, frame: Frame) -> El {
        let p = self.colors;
        let space = frame.available(self.width);
        let tight = space < if self.narrow { 200. } else { 144. };
        let button = |key: &'static str, title: &'static str, label: &'static str, color: Color| {
            self.control(label, false)
                .key(key)
                .help(label)
                .center()
                .h(if self.touch { 44. } else { 32. })
                .px(10.)
                .radius(crate::styles::CONTROL_RADIUS)
                .child(text(title).font(font(if self.touch { 15. } else { 14. }, 550.)).color(color))
        };
        let add = s.tr("New page", "新建页面");
        let new_page =
            if tight { self.icon_button("nav-new", "plus", add) } else { button("nav-new", s.tr("New", "新建"), add, p.accent) };
        let height = if frame.desktop() {
            HEADER_HEIGHT
        } else if self.touch {
            68.
        } else {
            64.
        };
        let mut bar = row().w_full().h(height).pl(if space < self.width { 8. } else { 21. }).pr(12.).center_y();
        if !tight {
            bar = bar.child(text("Flowie").font(font(19., 660.)).color(p.text).min_w(0.).shrink().truncate());
        }
        bar = bar.child(spacer()).child(new_page.hover_fill(p.tint).on_press(State::new_page));
        if self.narrow {
            let hide = s.tr("Hide sidebar", "收起侧栏");
            let close =
                if tight { self.icon_button("nav-close", "x", hide) } else { button("nav-close", s.tr("Close", "收起"), hide, p.muted) };
            bar = bar.child(close.on_press(State::toggle_sidebar));
        }
        frame.header("sidebar-window-bar", bar)
    }

    fn search(self, s: &State) -> El {
        let p = self.colors;
        let label = s.tr("Search outlines", "搜索大纲");
        let title = if !self.touch && self.width < 252. { s.tr("Search", "搜索大纲") } else { label };
        let mut button = self
            .control(label, false)
            .key("nav-search")
            .w_full()
            .h(if self.touch { 44. } else { 34. })
            .pl(11.)
            .pr(8.)
            .gap(9.)
            .fill(p.paper)
            .border(1., p.line)
            .hover_fill(p.paper)
            .hover_border(p.faint)
            .child(icon("search", 16., p.muted))
            .child(text(title).font(font(if self.touch { 16. } else { 14.5 }, 450.)).color(p.muted).grow(1.).min_w(0.).truncate())
            .on_press(|s: &mut State, tx: &mut Tx| s.open(Panel::Search, tx));
        if !self.touch {
            let hint = if KeyPlatform::current().mac() { "⌘ K" } else { "Ctrl K" };
            button =
                button.child(el().h(21.).px(6.).radius(5.).fill(p.rail).center().child(text(hint).font(font(11.5, 500.)).color(p.muted)));
        }
        button
    }

    fn primary(self, s: &State) -> El {
        let p = self.colors;
        let link = |key: &'static str, glyph: &'static str, label: &'static str, current: bool| {
            self.control(label, current)
                .key(key)
                .h(self.row_h)
                .px(10.)
                .gap(10.)
                .child(icon(glyph, 17., if current { p.accent } else { p.muted }))
                .child(
                    text(label)
                        .font(font(if self.touch { 16. } else { 14. }, if current { 610. } else { 480. }))
                        .color(if current { p.accent } else { p.text })
                        .truncate(),
                )
        };
        let home = link("nav-home", "layers-2", s.tr("All outlines", "所有大纲"), !s.trash && s.root.is_none() && s.filter.is_empty())
            .w_full()
            .on_press(|s: &mut State, tx: &mut Tx| s.go(None, tx));
        let journal =
            link("nav-today", "notebook-pen", s.tr("Today's journal", "今日日记"), false).min_w(0.).grow(1.).on_press(State::today);
        let calendar = self
            .icon_button(calendar::TRIGGER, "calendar-days", s.tr("Journal calendar", "日记日历"))
            .expanded(s.sidebar.calendar.is_some())
            .on_press(calendar::open);
        col().w_full().gap(2.).child(reorder::page_target(home, s, None, p)).child(row().w_full().center_y().child(journal).child(calendar))
    }

    fn section(self, s: &State, section: Section, body: impl FnOnce() -> El) -> El {
        let p = self.colors;
        let label = section.label(s);
        let folded = s.sidebar.folded.contains(&section);
        let toggle = self
            .control(label, false)
            .key(format!("{}-toggle", section.key()))
            .expanded(!folded)
            .grow(1.)
            .min_w(0.)
            .h(if self.touch { 44. } else { 30. })
            .px(10.)
            .gap(5.)
            .child(text(label).font(font(13.5, 600.)).color(p.muted).truncate())
            .child(icon(if folded { "chevron-right" } else { "chevron-down" }, 12., p.faint))
            .on_press(move |s: &mut State| {
                if section == Section::Pages {
                    s.sidebar.invalidate();
                }
                if !s.sidebar.folded.remove(&section) {
                    s.sidebar.folded.insert(section);
                }
                s.save_preferences();
            });
        let mut header = row().w_full().center_y().child(toggle);
        let &(branches, any_open) = s.sidebar.branch_summary.get_or_init(|| {
            let mut branches = false;
            for item in s.tree.iter().filter(|item| item.has_children) {
                branches = true;
                if s.sidebar.expanded.contains(&item.id) {
                    return (true, true);
                }
            }
            (branches, false)
        });
        if section == Section::Pages && !folded && branches {
            let expand = !any_open;
            let (glyph, hint) = if expand {
                ("list-chevrons-up-down", s.tr("Expand all pages", "展开所有页面"))
            } else {
                ("list-chevrons-down-up", s.tr("Collapse all pages", "收起所有页面"))
            };
            header = header.child(self.icon_button("nav-pages-all", glyph, hint).on_press(move |s: &mut State| {
                s.sidebar.invalidate();
                s.sidebar.expanded.clear();
                if expand {
                    s.sidebar.expanded.extend(s.tree.iter().filter(|item| item.has_children).map(|item| item.id.clone()));
                }
                s.save_preferences();
            }));
        }
        let mut group = col().key(format!("{}-group", section.key())).w_full().pt(12.).child(header);
        if !folded {
            group = group.child(body());
        }
        group
    }

    fn page_link(self, s: &State, id: &str, title: &str, current: bool, marker: El) -> El {
        let title = title.trim().lines().next().unwrap_or_else(|| s.tr("Untitled", "未命名"));
        let destination = id.to_owned();
        let link = self
            .control(title, current)
            .w_full()
            .h(self.row_h)
            .pr(10.)
            .child(marker)
            .child(
                text(title)
                    .grow(1.)
                    .min_w(0.)
                    .font(font(if self.touch { 16. } else { 14. }, if current { 620. } else { 440. }))
                    .color(if current { self.colors.accent } else { self.colors.text })
                    .truncate()
                    .help_when_truncated(title),
            )
            .on_press(move |s: &mut State, tx: &mut Tx| s.go(Some(destination.clone()), tx));
        reorder::page_target(link, s, Some(id), self.colors)
    }

    fn shortcuts(self, s: &State, section: Section, pages: Rc<Vec<(String, String)>>, current: Option<&str>) -> El {
        self.section(s, section, || {
            let glyph = if section == Section::Starred { "star" } else { "clock" };
            let current = current.map(str::to_owned);
            let keys = Rc::clone(&pages);
            col().key(section.key()).role("list").label(section.label(s)).focus_group().w_full().growth(GrowthSpec::default()).virtual_rows(
                pages.len(),
                self.row_h,
                move |_: &State, i| format!("{}-{}", section.key(), keys[i].0).into(),
                move |s: &State, i| {
                    let (id, title) = &pages[i];
                    let marker = el().size(36., self.row_h).center().child(icon(glyph, 15., self.colors.muted));
                    self.page_link(s, id, title, current.as_deref() == Some(id.as_str()), marker)
                },
            )
        })
    }

    fn searches(self, s: &State, queries: Vec<String>) -> El {
        let section = Section::Saved;
        let p = self.colors;
        let active = if !s.trash && s.root.is_none() { queries.iter().position(|q| q.trim() == s.filter) } else { None };
        self.section(s, section, || {
            col().key(section.key()).role("list").label(section.label(s)).focus_group().w_full().growth(GrowthSpec::default()).virtual_rows(
                queries.len(),
                self.row_h,
                |_: &State, i| format!("nav-saved-{i}").into(),
                move |_: &State, i| {
                    let query = queries[i].trim().to_owned();
                    let selected = Some(i) == active;
                    self.control(&query, selected)
                        .w_full()
                        .h(self.row_h)
                        .pr(10.)
                        .child(el().size(36., self.row_h).center().child(icon("search", 15., if selected { p.accent } else { p.muted })))
                        .child(
                            text(query.clone())
                                .grow(1.)
                                .min_w(0.)
                                .truncate()
                                .help_when_truncated(&query)
                                .font(font(if self.touch { 16. } else { 14. }, if selected { 610. } else { 440. }))
                                .color(if selected { p.accent } else { p.text }),
                        )
                        .on_press(move |s: &mut State, tx: &mut Tx| s.search_outline(query.clone(), tx))
                },
            )
        })
    }

    fn page_tree(self, s: &State, visible: Rc<Vec<usize>>, current: Option<&str>, stars: Rc<HashSet<String>>) -> El {
        self.section(s, Section::Pages, || {
            let keys = Rc::clone(&visible);
            let labels = Rc::clone(&visible);
            let selected = current.map(|id| format!("nav-page-{id}"));
            col()
                .key(Section::Pages.key())
                .role("tree")
                .label(Section::Pages.label(s))
                .focus_group()
                .no_focus_follows()
                .w_full()
                .growth(GrowthSpec::default())
                .virtual_rows(
                    visible.len(),
                    self.row_h,
                    move |s: &State, i| format!("nav-page-{}", s.tree[keys[i]].id).into(),
                    move |s: &State, i| {
                        let item = &s.tree[visible[i]];
                        self.tree_row(s, item, stars.contains(&item.id))
                    },
                )
                .virtual_rows_version(s.sidebar.tree_epoch)
                .virtual_row_labels(move |s: &State, i| s.tree[labels[i]].title.as_str().into())
                .reveal_selected(true)
                .virtual_selected_row(selected.as_deref())
        })
    }

    fn tree_row(self, s: &State, item: &NavItem, starred: bool) -> El {
        let current = !s.trash && s.root.as_deref() == Some(item.id.as_str());
        let expanded = s.sidebar.expanded.contains(&item.id);
        let p = self.colors;
        let step = 18.;
        let extent = if self.touch { 44. } else { 36. };
        let depth = item.depth.min(((self.width - 166.) / step) as usize);
        let mut guide = row().w(step * depth as f32).h(self.row_h);
        for level in 0..depth {
            let x = extent * 0.5 + step * level as f32;
            guide = guide.child(el().pin(Some(x), Some(0.), None, Some(0.)).w(1.).fill(p.muted.alpha(0.16)));
        }
        let ink = if current { p.accent } else { p.muted };
        let marker = el().size(extent, self.row_h).center();
        let marker = if item.has_children {
            let id = item.id.clone();
            marker
                .key("disclosure")
                .role("button")
                .focusable(false)
                .expanded(expanded)
                .label(if expanded { s.tr("Collapse", "收起") } else { s.tr("Expand", "展开") })
                .radius(crate::styles::CONTROL_RADIUS)
                .hover_fill(self.colors.hover)
                .press_fill(self.colors.selected)
                .cursor(Cursor::Pointer)
                .child(icon(if expanded { "chevron-down" } else { "chevron-right" }, 15., ink))
                .on_press(move |s: &mut State| {
                    s.sidebar.toggle(&id);
                    s.save_preferences();
                })
        } else if item.depth == 0 {
            marker.child(icon("file-text", 15., ink))
        } else {
            marker.child(el().size(5., 5.).radius(2.5).fill(if current { ink } else { p.faint }))
        };
        let id = item.id.clone();
        let marker = row().center_y().child(guide).child(marker);
        let mut link = self
            .page_link(s, &item.id, &item.title, current, marker)
            .hover_group()
            .role("treeitem")
            .level(item.depth as u32 + 1)
            .focus_selected(current)
            .on_key(move |s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                if matches!(&ev.key, Key::Text(ch) if ch == "*") && !ev.mods.alt && !ev.mods.cmd {
                    s.toggle_star(&id);
                    return true;
                }
                if !ev.mods.is_empty() || !matches!(ev.key, Key::Left | Key::Right) {
                    return false;
                }
                let was_open = s.sidebar.expanded.contains(&id);
                let Some(&i) = s.nav_by_id.get(&id) else {
                    return false;
                };
                if let Some(target) = s.sidebar.horizontal(&s.tree, i, ev.key == Key::Right) {
                    let key = format!("nav-page-{target}");
                    tx.scroll_into_view_in("nav-scroll", &key);
                    tx.focus_when_shown_in(Section::Pages.key(), key, true);
                } else if s.sidebar.expanded.contains(&id) != was_open {
                    s.save_preferences();
                }
                true
            });
        if item.has_children {
            link = link.expanded(expanded);
        }
        // Touch has no hover state. Show a star on the current page or on a
        // saved page, leaving the rest of the row available for navigation.
        if !self.touch || current || starred {
            let (glyph, color, label) = if starred {
                ("star-filled", Color::srgb(if p.dark { 0xf4c778 } else { 0xc58722 }), s.tr("Remove from starred", "取消收藏"))
            } else {
                ("star", p.muted, s.tr("Star this page", "收藏页面"))
            };
            let id = item.id.clone();
            let mut star = el()
                .key("nav-star")
                .role("button")
                .label(label)
                .help(label)
                .focusable(false)
                .cursor(Cursor::Pointer)
                .size(if self.touch { 44. } else { 30. }, self.row_h)
                .radius(crate::styles::CONTROL_RADIUS)
                .center()
                .hover_fill(p.paper)
                .press_fill(p.selected)
                .child(icon(glyph, 14., color))
                .on_press(move |s: &mut State| s.toggle_star(&id));
            if !starred && !self.touch {
                star = star.group_opacity(0., 1.);
            }
            link = link.pr(2.).child(star);
        }
        // Preserve touch scrolling in the drawer. The full page label is
        // draggable with a mouse. A normal click still navigates.
        if self.touch { link } else { reorder::page_grip(link, s, &item.id, p) }
    }
}

#[derive(Clone, Debug)]
struct ShortcutCache {
    revision: u64,
    history: Vec<String>,
    rows: Shortcuts,
}

#[derive(Clone, Debug)]
struct Shortcuts {
    starred: Rc<HashSet<String>>,
    stars: Rc<Vec<(String, String)>>,
    recent: Rc<Vec<(String, String)>>,
}

impl Shortcuts {
    fn cached(s: &State, visible: &[usize]) -> Self {
        let revision = s.doc.ws.tree.revision();
        let mut cache = s.sidebar.shortcuts.borrow_mut();
        if let Some(entry) = cache.as_ref()
            && entry.revision == revision
            && entry.history == s.recent
        {
            return entry.rows.clone();
        }
        let rows = Self::collect(s, visible);
        *cache = Some(ShortcutCache { revision, history: s.recent.clone(), rows: rows.clone() });
        rows
    }

    fn collect(s: &State, visible: &[usize]) -> Self {
        // A row visible in the tree already has a star affordance. Look up
        // the few candidates in the sorted visible index, never scan the
        // entire outline whenever the pointer moves to another destination.
        let shown = |id: &str| s.nav_by_id.get(id).is_some_and(|i| visible.binary_search(i).is_ok());
        let entry = |id: &str| {
            if let Some(&i) = s.nav_by_id.get(id) {
                Some((id.to_owned(), s.tree[i].title.clone()))
            } else {
                // A recent virtual page under a mirror has no physical nav row.
                s.doc.bullet(id).ok().map(|b| (b.id, plain_text(b.text.lines().next().unwrap_or_default())))
            }
        };
        let mut starred = HashSet::new();
        let mut stars = Vec::new();
        for node in s.doc.ws.tree.starred() {
            let id = node.to_string();
            if !shown(&id)
                && let Some(item) = entry(&id)
            {
                stars.push(item);
            }
            starred.insert(id);
        }
        let mut seen = HashSet::new();
        let recent = s
            .recent
            .iter()
            .filter(|id| !starred.contains(*id) && !shown(id) && seen.insert(id.as_str()))
            .filter_map(|id| entry(id))
            .take(6)
            .collect();
        Self { starred: Rc::new(starred), stars: Rc::new(stars), recent: Rc::new(recent) }
    }
}

pub(crate) fn sidebar(s: &State, cx: &mut Cx<State>, p: Palette, width: f32, narrow: bool, frame: Frame) -> El {
    let touch = narrow || cx.touch_controls();
    let row_h = if touch {
        44.
    } else if s.prefs.compact {
        29.
    } else {
        34.
    };
    let rail = Rail { colors: p, width, touch, narrow, row_h };
    let visible = Rc::clone(s.sidebar.visible_rows.get_or_init(|| Rc::new(s.sidebar.visible(&s.tree))));
    let current = s.root.as_deref().filter(|_| !s.trash);
    let tree_current = current.filter(|id| s.nav_by_id.get(*id).is_some_and(|i| visible.binary_search(i).is_ok()));
    let Shortcuts { starred, stars, recent } = Shortcuts::cached(s, &visible);
    let mut scroll = col()
        .key("nav-scroll")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .pt(12.)
        .pb(14.)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(rail.primary(s));
    let saved = s.doc.saved_searches();
    if !saved.is_empty() {
        scroll = scroll.child(rail.searches(s, saved));
    }
    if !s.tree.is_empty() {
        scroll = scroll.child(rail.page_tree(s, visible, tree_current, starred));
    }
    if !stars.is_empty() {
        scroll = scroll.child(rail.shortcuts(s, Section::Starred, stars, current));
    }
    if !recent.is_empty() {
        scroll = scroll.child(rail.shortcuts(s, Section::Recent, recent, current));
    }
    col()
        .key("sidebar")
        .role("navigation")
        .label(s.tr("Sidebar", "侧栏"))
        .w(width)
        .h_full()
        .min_h(0.)
        .fill(p.rail)
        .child(rail.header(s, frame))
        .child(col().w_full().grow(1.).min_h(0.).px(12.).child(rail.search(s)).child(scroll))
        .child(dock::footer(rail, s, cx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_search_is_a_single_navigation_step_from_a_page_or_drawer() {
        use crate::tests::{click, empty, frame, window};
        for width in [1100., 390.] {
            let mut s = empty();
            s.doc.import_text("- 工作\n  - 待办 #本周\n- 家庭\n  - 看展 #本周", None).unwrap();
            s.refresh(true);
            let page = s.rows[0].id.clone();
            s.go(Some(page.clone()), &mut Tx::default());
            s.toggle_saved_search("#本周");
            s.drawer = width < 760.;
            let mut rt = window(s, (width, 740.));
            click(&mut rt, "nav-saved-toggle");
            assert!(rt.state.sidebar.snapshot().folded.contains(&"nav-saved".to_owned()));
            assert!(rt.find("nav-saved-0").is_none());
            click(&mut rt, "nav-saved-toggle");
            click(&mut rt, "nav-saved-0");
            assert!(!rt.state.drawer);
            assert!(rt.state.root.is_none());
            assert_eq!(rt.state.filter, "#本周");
            assert!(rt.state.rows.iter().any(|r| r.text.contains("看展")));
            rt.update(|s, tx| s.move_history(true, tx));
            frame(&mut rt);
            assert_eq!(rt.state.root.as_ref(), Some(&page));
            assert!(rt.state.filter.is_empty());
        }
    }

    fn tree() -> Vec<NavItem> {
        [("a", 0, true), ("b", 1, true), ("c", 2, false), ("d", 1, false), ("e", 0, false)]
            .into_iter()
            .map(|(id, depth, has_children)| NavItem { id: id.to_owned(), title: id.to_owned(), depth, has_children })
            .collect()
    }

    #[test]
    fn navigation_reveals_only_the_ancestors_and_remembers_nested_disclosures() {
        let tree = tree();
        let mut state = SidebarState::default();
        assert_eq!(state.visible(&tree), [0, 4]);
        state.folded.insert(Section::Pages);
        state.reveal(&tree, "missing");
        assert!(state.visible(&tree).is_empty());
        state.reveal(&tree, "c");
        assert_eq!(state.visible(&tree), [0, 1, 2, 3, 4]);
        assert_eq!(state.expanded.len(), 2);
        state.toggle("a");
        assert_eq!(state.visible(&tree), [0, 4]);
        state.toggle("a");
        assert_eq!(state.visible(&tree), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn preferences_keep_collapsed_sections_and_skip_removed_pages() {
        let tree = tree();
        let mut state = SidebarState::default();
        state.expand("b");
        state.expand("a");
        state.folded.extend([Section::Recent, Section::Pages]);
        let prefs = state.snapshot();
        assert_eq!(prefs.expanded, ["a", "b"]);
        let mut saved: SidebarPrefs = serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
        saved.expanded.extend(["removed".to_owned(), "c".to_owned()]);
        saved.folded.push("unknown-section".to_owned());
        let mut restored = SidebarState::default();
        restored.restore(&saved, &tree);
        assert_eq!(restored.snapshot(), prefs);
        assert!(restored.visible(&tree).is_empty());
        restored.folded.remove(&Section::Pages);
        assert_eq!(restored.visible(&tree), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn tree_arrows_open_descend_return_and_close_without_entering_siblings() {
        let tree = tree();
        let mut state = SidebarState::default();
        assert_eq!(state.horizontal(&tree, 0, true), None);
        assert_eq!(state.visible(&tree), [0, 1, 3, 4]);
        assert_eq!(state.horizontal(&tree, 0, true), Some("b"));
        assert_eq!(state.horizontal(&tree, 3, false), Some("a"));
        assert_eq!(state.horizontal(&tree, 3, true), None);
        assert_eq!(state.horizontal(&tree, 0, false), None);
        assert_eq!(state.visible(&tree), [0, 4]);
    }

    #[test]
    fn visible_pages_and_starred_history_appear_once() {
        let mut s = State::demo();
        let id = s.tree.first().unwrap().id.clone();
        if !s.doc.bullet(&id).unwrap().starred {
            s.toggle_star(&id);
        }
        s.recent = vec![id.clone(), id.clone()];
        let visible = Shortcuts::collect(&s, &[0]);
        assert!(visible.starred.contains(&id));
        assert!(visible.stars.iter().all(|(key, _)| key != &id));
        assert!(visible.recent.is_empty());
        let hidden = Shortcuts::collect(&s, &[]);
        assert_eq!(hidden.stars.iter().filter(|(key, _)| key == &id).count(), 1);
        assert!(hidden.recent.is_empty());
        s.toggle_star(&id);
        let hidden = Shortcuts::collect(&s, &[]);
        assert_eq!(hidden.recent.len(), 1);
    }
}
