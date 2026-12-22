//! Search and command palettes share the input, keyboard navigation and result layout.
//! Search calls the document's parser so tags, quoted strings, notes and predicates
//! have identical semantics on every host.
mod search;
#[cfg(test)]
mod workflows;

use flowie_core::{NodeId, template::TemplateEntry};
use flowie_doc::api::BulletView;
use rune::{Align, El, EnterKeyHint, InputMode, Key, KeyEvent, LiveRegion, TextHighlight, Tx, col, el, row, text_input};
use unicode_segmentation::UnicodeSegmentation;

use super::actions::{Action, COMMANDS};
use super::{
    Insertion, Palette, Panel, Placement, State, clickable, close_button, font, icon, icon_button, label, rule, scrollable, surface,
};

pub(super) const FIELD: &str = "palette-query";
const LIST: &str = "palette-results";
const LIMIT: usize = 80;

#[derive(Clone)]
enum Target {
    Bullet(String),
    Search(String),
    Command(Action),
    Destination(Placement, Option<NodeId>),
    Insert(Insertion, NodeId),
    EditTemplate(u64, TemplateEntry),
}

pub(super) struct ResultItem {
    key: String,
    title: String,
    detail: String,
    glyph: &'static str,
    target: Target,
}

pub(super) fn line(value: &str, fallback: &str) -> String {
    let first = value.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or(fallback);
    match first.grapheme_indices(true).nth(128) {
        Some((at, _)) => format!("{}…", &first[..at]),
        None => first.to_string(),
    }
}

fn bullet(s: &State, b: BulletView) -> ResultItem {
    let empty = s.tr("Untitled", "未命名");
    let mut detail = Vec::new();
    if b.path.is_empty() {
        detail.push(s.tr("Home", "首页").to_owned());
    } else if b.path.len() > 3 {
        detail.push("…".to_owned());
    }
    detail.extend(b.path.iter().skip(b.path.len().saturating_sub(3)).map(|crumb| line(&crumb.text, empty)));
    let glyph = if b.starred {
        "star-filled"
    } else if b.completed {
        "check"
    } else if b.has_children {
        "list-tree"
    } else {
        "file-text"
    };
    ResultItem {
        key: format!("palette-bullet-{}", b.id),
        title: line(&b.text, empty),
        detail: detail.join("   ›   "),
        glyph,
        target: Target::Bullet(b.id),
    }
}

fn destinations(s: &State, op: &Placement, query: &str) -> Vec<ResultItem> {
    let mut items = Vec::new();
    let home = ["", "/", "home", "root", "首页", "根目录"].iter().any(|name| query.eq_ignore_ascii_case(name));
    if home && op.allows(s, None) {
        items.push(ResultItem {
            key: "palette-home".into(),
            title: s.tr("Home", "首页").into(),
            detail: s.tr("Top level of the outline", "大纲根目录").into(),
            glyph: "house",
            target: Target::Destination(op.clone(), None),
        });
    }
    // Exclude the whole source subtree before ranking the remaining pages.
    // Leave an extra slot for the current parent if the row is already last.
    let candidates = s.doc.quick_find(query, &op.excluded(), (LIMIT + 1) as u32);
    for page in candidates {
        let Ok(id) = page.id.parse() else { continue };
        if op.allows(s, Some(id)) {
            items.push(ResultItem {
                key: format!("palette-parent-{id}"),
                target: Target::Destination(op.clone(), Some(id)),
                ..bullet(s, page)
            });
            if items.len() == LIMIT {
                break;
            }
        }
    }
    items
}

fn sources(s: &State, query: &str, insertion: Option<&Insertion>) -> Vec<ResultItem> {
    if let Some(op) = insertion.filter(|op| op.action == Action::InsertMirror) {
        return s
            .doc
            .quick_find(query, &[], (LIMIT + 1) as u32)
            .into_iter()
            .filter_map(|b| {
                let id = b.id.parse().ok()?;
                op.can_mirror(s, id).then(|| ResultItem {
                    key: format!("palette-source-{id}"),
                    target: Target::Insert(op.clone(), id),
                    ..bullet(s, b)
                })
            })
            .take(LIMIT)
            .collect();
    }
    s.matching_templates(query)
        .into_iter()
        .map(|item| {
            let entry = item.entry;
            ResultItem {
                key: format!("palette-template-{}", entry.id),
                title: item.title,
                detail: if entry.abbr.is_empty() { s.tr("Template", "模板").to_owned() } else { format!("/{}", entry.abbr) },
                glyph: "layout-template",
                target: match insertion {
                    Some(op) => Target::Insert(op.clone(), entry.id),
                    None => Target::EditTemplate(s.doc.ws.tree.instance_id(), entry),
                },
            }
        })
        .collect()
}

fn result_items(s: &State) -> &[ResultItem] {
    s.overlay.results.get_or_init(|| {
        let query = s.overlay.query.text.trim();
        if let Some(op) = s.overlay.placement() {
            return destinations(s, op, query);
        }
        if s.overlay.insertion().is_some() || matches!(s.overlay.panel, Some(Panel::Templates)) {
            return sources(s, query, s.overlay.insertion());
        }
        if matches!(s.overlay.panel, Some(Panel::Commands)) {
            let q = query.to_lowercase();
            return COMMANDS
                .iter()
                .filter(|a| a.available(s))
                .filter_map(|a| {
                    let item = a.item(s);
                    // Search both languages even if the UI is in Chinese.
                    let keys = a.shortcut_labels(s).collect::<Vec<_>>().join(" ");
                    let aliases = match a {
                        Action::Appearance => "preferences appearance 外观设置 语言 字号 强调色 跟随系统",
                        Action::ToggleDark => "theme switch theme dark mode light mode 切换主题 明暗切换 浅色模式 深色模式 夜间模式",
                        Action::Help => "keyboard shortcuts 键盘 快捷键 帮助",
                        _ => "",
                    };
                    let haystack = format!("{} {} {} {keys} {aliases}", item.en, item.zh, item.id).to_lowercase();
                    q.split_whitespace().all(|word| haystack.contains(word)).then(|| ResultItem {
                        key: format!("palette-cmd-{}", item.id),
                        title: item.label(s).into(),
                        detail: a.shortcut(s),
                        glyph: item.icon,
                        target: Target::Command(item.action),
                    })
                })
                .collect();
        }
        search::items(s, query)
    })
}

fn changed(s: &mut State, tx: &mut Tx) {
    s.overlay.results.take();
    s.overlay.cursor = 0;
    tx.scroll_to_instant(LIST, 0., 0.);
}

fn pick(target: &Target, s: &mut State, tx: &mut Tx) {
    if s.overlay.query.is_composing() {
        return;
    }
    match target {
        Target::Destination(op, parent) => op.commit(s, *parent, tx),
        Target::Insert(op, id) => op.commit(s, *id, tx),
        Target::EditTemplate(tree, entry) => {
            if matches!(s.overlay.panel, Some(Panel::Templates)) {
                s.open(Panel::EditTemplate(*tree, entry.clone()), tx);
            }
        }
        Target::Command(action) => action.run(s, tx),
        Target::Search(query) => s.search_outline(query.clone(), tx),
        Target::Bullet(id) => {
            let query = s.overlay.query.text.clone();
            s.close_panel(tx);
            if s.doc.bullet(id).is_ok() {
                s.remember_search(&query);
                s.go(Some(id.clone()), tx);
            }
        }
    }
}

fn submit(s: &mut State, tx: &mut Tx) {
    if s.overlay.query.is_composing() {
        return;
    }
    if let Some(target) = result_items(s).get(s.overlay.cursor).map(|r| r.target.clone()) {
        pick(&target, s, tx);
    }
}

fn step(key: &Key, cursor: usize, count: usize, page: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    Some(match key {
        Key::Up => cursor.checked_sub(1).unwrap_or(last),
        Key::Down => {
            if cursor >= last {
                0
            } else {
                cursor + 1
            }
        }
        Key::PageUp => cursor.saturating_sub(page),
        Key::PageDown => cursor.saturating_add(page).min(last),
        _ => return None,
    })
}

fn move_selection(s: &mut State, ev: &KeyEvent, page: usize) -> bool {
    if let Some(handled) = crate::edit::composing_key(&s.overlay.query, ev) {
        return handled;
    }
    if !ev.mods.is_empty() {
        return false;
    }
    let Some(next) = step(&ev.key, s.overlay.cursor, result_items(s).len(), page) else { return false };
    s.overlay.cursor = next;
    true
}

fn filter(s: &mut State, tx: &mut Tx) {
    let query = s.overlay.query.text.trim().to_owned();
    if !s.trash && !s.overlay.query.is_composing() && !query.is_empty() {
        s.close_panel(tx);
        s.apply_filter(query, tx);
    }
}

// ASCII folding preserves byte offsets into the displayed UTF-8 string. Non-ASCII
// words still match verbatim, including Chinese, without splitting the text run.
fn highlighted(title: &str, query: &str, selected: bool, p: Palette) -> El {
    let mut name = label(title, 15., if selected { 570. } else { 450. }, p.text).truncate();
    if !query.is_empty() {
        let folded = title.to_ascii_lowercase();
        for word in query.split_whitespace().take(8) {
            let word = word.trim_matches('"');
            if word.is_empty() || word.starts_with('-') {
                continue;
            }
            if let Some(at) = folded.find(&word.to_ascii_lowercase()) {
                name = name.text_highlight(TextHighlight::new(at..at + word.len(), p.accent.alpha(0.16)).radius(3.));
            }
        }
    }
    name
}

fn option(s: &State, p: Palette, item: &ResultItem, index: usize, height: f32, small: bool) -> El {
    let selected = index == s.overlay.cursor;
    let command = matches!(item.target, Target::Command(_));
    let action = item.target.clone();
    let mut result = row()
        .key(item.key.clone())
        .role("option")
        .label(item.title.clone())
        .description(item.detail.clone())
        .position_in_set(index + 1, result_items(s).len())
        .focus_selected(selected)
        .a11y_selected(selected)
        .preserve_focus_on_press(true)
        .cursor(rune::Cursor::Pointer)
        .w_full()
        .h(height)
        .px(12.)
        .radius(crate::styles::CONTROL_RADIUS)
        .center_y()
        .gap(11.)
        .fill(if selected { p.selected } else { rune::Color::TRANSPARENT })
        .hover_fill(if selected { p.selected } else { p.hover })
        .press_fill(p.tint)
        .on_press(move |s: &mut State, tx: &mut Tx| pick(&action, s, tx))
        .child(icon(item.glyph, 17., if selected { p.accent } else { p.muted }));
    let title = highlighted(&item.title, s.overlay.query.text.trim(), selected, p);
    if command {
        result = result.child(title.grow(1.));
        if !small && !item.detail.is_empty() {
            result = result.child(label(&item.detail, 12., 450., p.muted));
        }
    } else {
        result = result
            .child(col().grow(1.).shrink().min_w(0.).gap(2.).child(title).child(label(&item.detail, 13., 400., p.muted).truncate_head()));
        if let Target::Search(query) = &item.target {
            result = result.child(search::row_star(s, p, query, index, small));
        } else if selected && !small {
            result = result.child(icon("corner-down-left", 15., p.muted));
        }
    }
    result
}

fn mode_button(s: &State, p: Palette, small: bool, commands: bool) -> El {
    let other = if commands { Action::Search } else { Action::Commands };
    let item = other.item(s);
    let button = if small {
        icon_button("palette-switch", item.label(s), item.icon, p, true)
    } else {
        clickable(
            row()
                .key("palette-switch")
                .label(item.label(s))
                .role("button")
                .center_y()
                .h(32.)
                .gap(6.)
                .radius(crate::styles::CONTROL_RADIUS)
                .px(11.)
                .border(1., p.line),
            p,
        )
        .child(icon(item.icon, 14., p.muted))
        .child(label(s.tr(item.en, item.zh), 13., 500., p.text))
    };
    button.on_press(move |s: &mut State, tx: &mut Tx| other.run(s, tx))
}

pub(super) fn sheet(s: &State, p: Palette, w: f32, max_h: f32, narrow: bool) -> El {
    let commands = matches!(s.overlay.panel, Some(Panel::Commands));
    let searching = matches!(s.overlay.panel, Some(Panel::Search));
    let placing = s.overlay.placement();
    let picker = !commands && !searching;
    let templates =
        matches!(s.overlay.panel, Some(Panel::Templates)) || s.overlay.insertion().is_some_and(|op| op.action == Action::InsertTemplate);
    let (panel_key, title, hint, glyph) = if let Some(op) = placing {
        let action = op.action().item(s);
        ("destination-palette", action.label(s), s.tr("Find a page", "搜索页面"), action.icon)
    } else if picker {
        let action = s.overlay.insertion().map_or(Action::Templates, |op| op.action).item(s);
        let hint = if templates { s.tr("Name or abbreviation", "名称或缩写") } else { s.tr("Find a source", "搜索原条目") };
        ("source-palette", action.label(s), hint, action.icon)
    } else if commands {
        ("command-palette", s.tr("Command palette", "命令面板"), s.tr("Find a command", "查找命令"), "command")
    } else {
        ("search-palette", s.tr("Search outline", "搜索大纲"), s.tr("Search titles and notes", "搜索条目和备注"), "search")
    };
    let input = &s.overlay.query;
    let results = result_items(s);
    let small = w < 492.;
    let compact = max_h < 300.;
    let header_h = if compact { 50. } else { 54. };
    let footer_h = if compact { 0. } else { 38. };
    let option_h = if commands { if narrow { 46. } else { 36. } } else { 52. };
    let list_space = (max_h - header_h - footer_h - 17.).max(0.);
    let page_size = ((list_space / option_h).floor() as usize).clamp(1, 8);
    let visible = results.len().min(page_size);
    let list_h = if results.is_empty() { 86_f32.min(list_space) } else { (visible as f32 * option_h).min(list_space) };
    let mut field = text_input(input, font(16., 420.))
        .key(FIELD)
        .role("searchbox")
        .label(title)
        .controls(LIST)
        .input_mode(InputMode::Search)
        .enter_key_hint(EnterKeyHint::Go)
        .single_line()
        .autofocus()
        .spellcheck(false)
        .placeholder(hint, p.muted)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .h(40.)
        .align_y(Align::Center)
        .color(p.text)
        .caret(p.accent, p.tint)
        .on_edit_opt(|s: &mut State| s.overlay.panel.as_ref().is_some_and(Panel::is_palette).then_some(&mut s.overlay.query))
        .on_input_change(changed)
        .on_input_key(move |s: &mut State, ev: &KeyEvent, _| move_selection(s, ev, page_size))
        .on_submit(submit);
    if let Some(current) = results.get(s.overlay.cursor) {
        field = field.active_descendant(current.key.clone());
    }

    let mut header =
        row().w_full().h(header_h).center_y().pl(if small { 14. } else { 20. }).pr(8.).gap(if small { 4. } else { 10. }).child(icon(
            glyph,
            19.,
            if picker { p.accent } else { p.muted },
        ));
    if picker && (!small || placing.is_some()) {
        header = header.child(label(title.trim_end_matches('…'), 15., 560., p.text).mr(4.));
    }
    header = header.child(field);
    if searching && !input.text.trim().is_empty() && !input.is_composing() && !s.blocked {
        header = header.child(search::input_star(s, p, narrow));
    }
    if !input.text.is_empty() && (w >= 350. || picker) {
        header = header.child(
            icon_button("palette-clear", s.tr("Clear", "清空"), "circle-x", p, narrow).preserve_focus_on_press(true).on_press(
                |s: &mut State, tx: &mut Tx| {
                    s.overlay.query.replace_text("");
                    changed(s, tx);
                    tx.focus(FIELD, false);
                },
            ),
        );
    }
    if !picker {
        header = header.child(mode_button(s, p, small, commands));
    }
    header = header.child(close_button(s, p, narrow));

    let mut list = scrollable(LIST).h(list_h).role("listbox").label(title);
    if results.is_empty() {
        let empty = if placing.is_some() {
            s.tr("No available destinations", "没有可选的目标页")
        } else if templates && input.text.trim().is_empty() {
            s.tr("Save an item as a template from its menu", "在条目菜单中选择「设为模板」")
        } else if templates {
            s.tr("No matching templates", "没有匹配的模板")
        } else if picker {
            s.tr("No available sources", "没有可选的原条目")
        } else if commands {
            s.tr("No matching commands", "没有匹配的命令")
        } else if input.text.trim().is_empty() {
            s.tr("No bullets yet", "还没有条目")
        } else {
            s.tr("No matches found", "没有匹配的条目")
        };
        list = list.child(
            row().w_full().h(list_h).center().child(label(empty, 14., 450., p.muted).role("status").live_region(LiveRegion::Polite)),
        );
    } else {
        let mut stack =
            col().w_full().key("palette-options").growth(rune::GrowthSpec::default()).virtualize(option_h).reveal_selected(true);
        for (i, item) in results.iter().enumerate() {
            stack = stack.child(option(s, p, item, i, option_h, small));
        }
        list = list.child(stack);
    }
    let mut card =
        surface(panel_key, title, p, false).max_h(max_h).child(header).child(rule(p)).child(col().padding(8.).w_full().child(list));
    if let Some(op) = placing
        && s.selected.is_empty()
    {
        let key = s.field_key.clone().unwrap_or_else(|| format!("row-more-{}", op.row()));
        card = card.focus_return(key);
    }
    if !compact {
        let mut footer = row().w_full().h(footer_h).center_y().pl(20.).pr(10.).gap(8.);
        let count = if results.is_empty() {
            "0".into()
        } else if !commands && results.len() == LIMIT {
            format!("{} / {LIMIT}+", s.overlay.cursor + 1)
        } else {
            format!("{} / {}", s.overlay.cursor + 1, results.len())
        };
        footer = footer.child(label(count, 12., 480., p.muted).role("status").live_region(LiveRegion::Polite)).child(el().grow(1.));
        if let Some(op) = placing {
            if op.count() > 1 {
                let count = op.count();
                let title = if s.prefs.zh { format!("{count} 个分支") } else { format!("{count} branches") };
                footer = footer.child(label(title, 13., 440., p.muted).min_w(0.).shrink().truncate());
            } else if let Ok(source) = s.doc.bullet(&op.row()) {
                let title = line(&source.text, s.tr("Untitled", "未命名"));
                footer = footer.child(label(title, 13., 440., p.muted).min_w(0.).shrink().truncate());
            }
            if !small {
                footer = footer
                    .child(icon("corner-down-left", 14., p.accent).ml(6.))
                    .child(label(s.tr("Confirm", "确认"), 13., 500., p.accent).mr(8.));
            }
        } else if searching && !input.text.trim().is_empty() {
            footer = footer.child(search::global_button(s, p, small));
            if !s.trash {
                let name = s.tr("Filter this page", "在当前页筛选");
                footer = footer.child(
                    clickable(
                        row()
                            .key("palette-filter")
                            .role("button")
                            .label(name)
                            .h(36.)
                            .center_y()
                            .px(10.)
                            .gap(6.)
                            .radius(crate::styles::CONTROL_RADIUS),
                        p,
                    )
                    .child(icon("list-filter", 15., p.accent))
                    .child(label(name, 13., 500., p.accent))
                    .on_press(filter),
                );
            }
        } else if searching && !s.prefs.recent_searches.is_empty() && !s.blocked {
            footer = footer.child(search::clear_button(s, p));
        } else if small && searching {
            footer = footer.child(label("#tag   is:todo   has:note", 12., 400., p.muted).truncate());
        } else if !small {
            footer = footer
                .child(icon("arrow-up", 13., p.muted))
                .child(icon("arrow-down", 13., p.muted))
                .child(label(s.tr("Navigate", "选择"), 12., 400., p.muted))
                .child(icon("corner-down-left", 14., p.muted).ml(6.))
                .child(label(s.tr("Open", "打开"), 12., 400., p.muted).mr(8.));
        }
        card = card.child(footer);
    }
    card
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document() -> (State, String, String, String) {
        let mut doc = flowie_doc::api::Outline::in_memory();
        let project = doc.create(None, 0, "Project").unwrap().focus.unwrap().id;
        let draft = doc.create(Some(&project), 0, "原稿 draft").unwrap().focus.unwrap().id;
        doc.create(Some(&draft), 0, "Footnotes").unwrap();
        let archive = doc.create(None, 1, "Archive").unwrap().focus.unwrap().id;
        (State::new(Default::default(), doc, false), project, draft, archive)
    }

    fn choose(s: &mut State, tx: &mut Tx, row: &str, action: Action, query: &str) {
        s.open(Panel::Row(row.to_owned()), tx);
        action.run(s, tx);
        assert_eq!(s.overlay.placement().unwrap().action(), action);
        s.overlay.query.replace_text(query);
        changed(s, tx);
    }

    #[test]
    fn move_preserves_the_subtree_and_is_one_undo_step() {
        let (mut s, project, draft, archive) = document();
        let mut tx = Tx::default();
        choose(&mut s, &mut tx, &draft, Action::MoveTo, "");
        let options = result_items(&s);
        assert_eq!(options.len(), 2); // Home and Archive. Project is already its parent.
        assert_eq!(options[0].key, "palette-home");
        assert_eq!(options[1].title, "Archive");
        let down = KeyEvent { key: Key::Down, mods: Default::default() };
        assert!(move_selection(&mut s, &down, 4));
        submit(&mut s, &mut tx);
        assert!(!s.overlay.visible());
        assert_eq!(s.doc.bullet(&draft).unwrap().path[0].id, archive);
        assert_eq!(s.doc.quick_find("Footnotes", &[], 1)[0].path[1].id, draft);
        s.undo(&mut tx);
        assert_eq!(s.doc.bullet(&draft).unwrap().path[0].id, project);
        choose(&mut s, &mut tx, &draft, Action::MoveTo, "根目录");
        submit(&mut s, &mut tx);
        assert!(s.doc.bullet(&draft).unwrap().path.is_empty());
    }

    #[test]
    fn mirror_uses_the_source_and_excludes_direct_and_indirect_cycles() {
        let (mut s, _, draft, archive) = document();
        let mut tx = Tx::default();
        choose(&mut s, &mut tx, &draft, Action::MirrorTo, "ARCHive");
        assert_eq!(result_items(&s).len(), 1);
        submit(&mut s, &mut tx);
        let alias = s.rows.iter().find(|r| r.is_mirror && r.text == "原稿 draft").unwrap().id.clone();
        let tree = &s.doc.ws.tree;
        assert_eq!(tree.source(alias.parse().unwrap()).to_string(), draft);
        assert_eq!(tree.parent(alias.parse().unwrap()).to_string(), archive);
        for action in [Action::MoveTo, Action::MirrorTo] {
            // The source and its subtree cannot be targeted through the alias.
            choose(&mut s, &mut tx, &alias, action, "Footnotes");
            assert!(result_items(&s).is_empty());
            // Archive already contains a mirror of the draft.
            choose(&mut s, &mut tx, &archive, action, "draft");
            assert!(result_items(&s).is_empty());
        }
        choose(&mut s, &mut tx, &alias, Action::MirrorTo, "/");
        submit(&mut s, &mut tx);
        let tree = &s.doc.ws.tree;
        let home_alias = *tree.children(flowie_core::ROOT).last().unwrap();
        assert_eq!(tree.source(home_alias).to_string(), draft);
    }

    #[test]
    fn no_result_composition_or_stale_target_never_mutates_the_source() {
        let (mut s, project, draft, archive) = document();
        let mut tx = Tx::default();
        choose(&mut s, &mut tx, &draft, Action::MoveTo, "missing");
        submit(&mut s, &mut tx);
        assert!(s.overlay.visible());
        choose(&mut s, &mut tx, &draft, Action::MoveTo, "archive");
        assert_eq!(result_items(&s).len(), 1);
        s.overlay.query.ime(&rune::Ime::Preedit("shu".into(), None, vec![]));
        submit(&mut s, &mut tx);
        assert!(s.overlay.visible());
        s.overlay.query.cancel_composition();
        s.doc.delete(&archive).unwrap();
        submit(&mut s, &mut tx);
        assert!(!s.overlay.visible());
        assert!(s.toast.is_some());
        assert_eq!(s.doc.bullet(&draft).unwrap().path[0].id, project);
    }

    #[test]
    fn narrow_picker_fits_above_keyboard_and_escape_restores_selection() {
        use rune::{Cx, Env, Runtime};
        fn view(s: &State, cx: &mut Cx<State>) -> El {
            let (w, h) = cx.window_size();
            let key = s.field_key.clone().unwrap();
            let field = text_input(&s.fields[&key], font(17., 430.))
                .key(key.clone())
                .w_full()
                .on_edit_opt(move |s: &mut State| s.fields.get_mut(&key));
            col().w_full().h_full().child(field).child(crate::overlays::view(s, cx, Palette::new(&s.prefs), w, h, true))
        }
        let (mut s, _, draft, _) = document();
        let mut tx = Tx::default();
        s.prefs.zh = false;
        s.activate(&draft, false);
        let key = s.field_key.clone().unwrap();
        s.fields.get_mut(&key).unwrap().set_selection(0, 6);
        choose(&mut s, &mut tx, &draft, Action::MirrorTo, "archive");
        let mut rt = Runtime::new(s, view, (320., 220.), Env::new(true, 1.));
        rt.window_focus(true);
        rt.frame(0.);
        rt.frame(1. / 60.);
        assert!(rt.find("palette-switch").is_none());
        assert!(rt.find("palette-filter").is_none());
        for k in [FIELD, "palette-clear", "overlay-close", LIST] {
            let (x, y) = rt.find(k).unwrap_or_else(|| panic!("missing {k}"));
            assert!((0.0..320.).contains(&x) && (0.0..220.).contains(&y), "{k} outside the dialog: {x}, {y}");
        }
        rt.key(KeyEvent { key: Key::Escape, mods: Default::default() });
        rt.frame(1. / 60.);
        rt.frame(1. / 60.);
        assert!(!rt.state.overlay.visible());
        assert!(rt.state.fields[&key].focused);
        assert_eq!(rt.state.fields[&key].range(), (0, 6));
    }

    #[test]
    fn a_bilingual_command_search_only_runs_on_submit() {
        let mut s = State::new(Default::default(), flowie_doc::api::Outline::in_memory(), false);
        let mut tx = Tx::default();
        s.prefs.zh = false;
        s.open(Panel::Commands, &mut tx);
        s.overlay.query.replace_text("外观");
        changed(&mut s, &mut tx);
        assert_eq!(result_items(&s)[0].title, "Settings");
        s.overlay.query.replace_text("appearance");
        changed(&mut s, &mut tx);
        assert_eq!(result_items(&s)[0].title, "Settings");
        assert_eq!(s.overlay.panel, Some(Panel::Commands));
        submit(&mut s, &mut tx);
        assert_eq!(s.overlay.panel, Some(Panel::Appearance));
    }

    #[test]
    fn updates_invalidate_results_and_open_the_matching_node() {
        let mut s = State::new(Default::default(), flowie_doc::api::Outline::in_memory(), false);
        let mut tx = Tx::default();
        s.doc.import_text("- red\n- green\n- blue", None).unwrap();
        s.refresh(true);
        let id = s.tree[1].id.clone();
        s.recent = vec![id.clone(), id.clone()];
        s.open(Panel::Search, &mut tx);
        let matches = result_items(&s);
        assert_eq!(matches.iter().filter(|r| r.title == "green").count(), 1);
        s.overlay.cursor = 2;
        s.overlay.query.replace_text("green");
        changed(&mut s, &mut tx);
        assert_eq!(s.overlay.cursor, 0);
        assert_eq!(result_items(&s).len(), 1);
        submit(&mut s, &mut tx);
        assert_eq!(s.root.as_deref(), Some(id.as_str()));
        assert!(!s.overlay.visible());
    }

    #[test]
    fn no_selection_when_empty_and_page_keys_clamp() {
        assert_eq!(step(&Key::Down, 0, 0, 8), None);
        assert_eq!(step(&Key::Down, 2, 3, 8), Some(0));
        assert_eq!(step(&Key::Up, 0, 3, 8), Some(2));
        assert_eq!(step(&Key::PageDown, 3, 9, 8), Some(8));
        assert_eq!(step(&Key::PageUp, 4, 9, 8), Some(0));
        assert_eq!(step(&Key::Left, 2, 3, 8), None);
    }

    #[test]
    fn previews_preserve_composed_characters() {
        assert_eq!(line("\n  笔记 \nSecond", "Untitled"), "笔记");
        let word = "👨‍👩‍👧‍👧".repeat(128);
        assert_eq!(line(&format!("{word}x"), ""), format!("{word}…"));
    }
}
