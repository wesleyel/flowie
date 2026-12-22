//! Package review uses the common modal and keeps the action row outside the
//! scrolling preview, including when a phone's keyboard is visible.
use rune::{EnterKeyHint, InputMode, text_input};

use super::{
    Align, El, Palette, State, TextEdit, Tx, clickable, col, el, font, heading, icon, icon_button, label, palette::line, row, rule,
    scrollable, surface,
};
use crate::{
    exchange::package::{self, Action, Review},
    styles::CONTROL_RADIUS,
};

const PER_PAGE: usize = 4;
const LOOKUP: &str = "package-lookup";

fn button(key: &'static str, title: &'static str, primary: bool, p: Palette) -> El {
    let base = row().key(key).role("button").label(title).h(44.).min_w(0.).shrink().center().radius(CONTROL_RADIUS);
    clickable(if primary { base.fill(p.tint) } else { base }, p)
        .child(label(title, 14., if primary { 620. } else { 480. }, if primary { p.accent } else { p.text }).truncate())
}

fn footer(s: &State, r: &Review, p: Palette, width: f32, short: bool) -> El {
    let action = |key, title, primary| button(key, title, primary, p).px(if width < 300. { 6. } else { 10. });
    let cancel = action("package-cancel", s.tr("Cancel", "取消"), false).on_press(|s: &mut State, tx: &mut Tx| s.close_panel(tx));
    let mut actions = row()
        .w_full()
        .center_y()
        .gap(4.)
        .py(if short { 2. } else { 8. })
        .px(if width < 350. { 6. } else { 12. })
        .child(cancel)
        .child(el().grow(1.));
    if r.busy() {
        return actions.child(label(s.tr("Saving images…", "正在保存图片…"), 14., 500., p.muted).mr(8.).role("status"));
    }
    let copy = s.tr("Import copy", "导入副本");
    let (name, decision) = if r.allows(Action::Update) {
        actions =
            actions.child(action("package-copy", copy, false).on_press(|s: &mut State, tx: &mut Tx| package::confirm(s, Action::Copy, tx)));
        (s.tr("Update", "应用更新"), Action::Update)
    } else if r.inspection.already_imported {
        (copy, Action::Copy)
    } else {
        (s.tr("Import", "导入"), Action::Import)
    };
    actions.child(action("package-confirm", name, true).on_press(move |s: &mut State, tx: &mut Tx| package::confirm(s, decision, tx)))
}

fn metadata(s: &State, r: &Review, p: Palette) -> El {
    let info = &r.inspection;
    let title = line(&info.title, s.tr("Untitled", "未命名"));
    let mut parts = Vec::new();
    if !info.author.trim().is_empty() {
        parts.push(line(&info.author, ""));
    }
    if let Ok(date) = chrono::DateTime::parse_from_rfc3339(r.exported_at()) {
        parts.push(date.format("%Y-%m-%d").to_string());
    }
    let (rows, images) = (info.node_count, info.image_count);
    let counts = if s.prefs.zh { format!("{rows} 个条目 · {images} 张图片") } else { format!("{rows} items · {images} images") };
    let mut view =
        col().w_full().gap(4.).child(label(title, 16., 580., p.text).truncate()).child(label(counts, 13., 450., p.muted).truncate());
    if !parts.is_empty() {
        view = view.child(label(parts.join(" · "), 13., 430., p.muted).truncate());
    }
    if !r.description().is_empty() {
        view = view.child(label(line(r.description(), ""), 14., 430., p.text).w_full().wrap());
    }
    if r.missing_images {
        let warning = s.tr("Some images are missing or invalid. Importing will omit them.", "部分图片缺失或损坏，导入时将跳过这些图片。");
        view = view.child(label(warning, 14., 460., p.danger).w_full().wrap());
    }
    view
}

fn choices(s: &State, r: &Review, p: Palette, index: usize, conflict: &flowie_doc::api::PackageConflictView) -> El {
    let selected = r.take_theirs.contains(&conflict.id);
    let choice = |theirs: bool| {
        let on = selected == theirs;
        let (which, title, value) = if theirs {
            ("theirs", s.tr("Use incoming", "采用传入"), &conflict.theirs)
        } else {
            ("mine", s.tr("Keep local", "保留本地"), &conflict.mine)
        };
        let excerpt = line(value, s.tr("Untitled", "未命名"));
        let base = row()
            .key(format!("package-{which}-{index}"))
            .role("radio")
            .label(format!("{title}  {excerpt}"))
            .checked(on)
            .focus_selected(on)
            .w_full()
            .min_h(44.)
            .py(6.)
            .px(8.)
            .gap(8.)
            .center_y()
            .radius(CONTROL_RADIUS);
        let id = conflict.id.clone();
        clickable(if on { base.fill(p.tint) } else { base }, p)
            .disabled(r.busy())
            .child(label(title, 13., 520., if on { p.accent } else { p.muted }))
            .child(label(excerpt, 14., 430., p.text).w(0.).grow(1.).min_w(0.).wrap())
            .child(icon("check", 15., p.accent).opacity(if on { 1. } else { 0. }))
            .on_press(move |s: &mut State| {
                let Some(review) = s.overlay.package.as_mut() else { return };
                if !review.allows(Action::Update)
                    || !review.inspection.update.as_ref().and_then(|v| v.conflicts.get(index)).is_some_and(|c| c.id == id)
                {
                    return;
                }
                if theirs {
                    review.take_theirs.insert(id.clone());
                } else {
                    review.take_theirs.remove(&id);
                }
            })
    };
    let name = if s.prefs.zh { format!("冲突 {}", index + 1) } else { format!("Conflict {}", index + 1) };
    let mut group = col()
        .key(format!("package-conflict-{index}"))
        .w_full()
        .role("radiogroup")
        .label(name)
        .focus_group()
        .tab_always(true)
        .child(choice(false))
        .child(choice(true));
    if conflict.mine == conflict.theirs {
        let hint = s.tr("The note, formatting, image or position may differ.", "文字相同，备注、格式、图片或位置可能不同。");
        group = group.child(label(hint, 13., 430., p.muted).w_full().wrap());
    }
    group
}

fn comparison(s: &State, r: &Review, p: Palette) -> El {
    let Some(plan) = r.inspection.update.as_ref().filter(|_| !r.missing_images) else {
        return label(
            s.tr("Already imported. Only a separate copy can be added.", "已导入过此分享包，当前只能导入独立副本。"),
            14.,
            450.,
            p.muted,
        )
        .w_full()
        .wrap();
    };
    let (changed, added, removed, conflicts) = (plan.changed, plan.added, plan.removed, plan.conflicts.len());
    let summary = if s.prefs.zh {
        format!("更新原条目将修改 {changed} 项，新增 {added} 项，移入回收站 {removed} 项。")
    } else {
        format!("Updating will change {changed} items, add {added} and move {removed} to Trash.")
    };
    let mut body = col().w_full().gap(6.).child(label(summary, 14., 480., p.text).w_full().wrap());
    if plan.deleted_here != 0 {
        let n = plan.deleted_here;
        let message = if s.prefs.zh { format!("保留本地删除的 {n} 项。") } else { format!("{n} local deletions will be kept.") };
        body = body.child(label(message, 13., 440., p.muted).w_full().wrap());
    }
    if conflicts == 0 {
        return body;
    }
    let title = if s.prefs.zh { format!("{conflicts} 处冲突") } else { format!("Conflicts ({conflicts})") };
    let mut bar = row().w_full().key("package-conflicts").center_y().child(label(title, 14., 550., p.text).grow(1.).truncate());
    let pages = conflicts.div_ceil(PER_PAGE);
    let page = r.conflicts_page.min(pages - 1);
    if pages > 1 {
        let step = |next| {
            let (key, name, glyph) = if next {
                ("package-next", s.tr("Next conflicts", "下一组冲突"), "chevron-right")
            } else {
                ("package-prev", s.tr("Previous conflicts", "上一组冲突"), "chevron-left")
            };
            let disabled = r.busy() || if next { page + 1 >= pages } else { page == 0 };
            icon_button(key, name, glyph, p, true).disabled(disabled).opacity(if disabled { 0.4 } else { 1. }).on_press(
                move |s: &mut State, tx: &mut Tx| {
                    if let Some(review) = s.overlay.package.as_mut()
                        && review.allows(Action::Update)
                    {
                        review.conflicts_page = if next { (page + 1).min(pages - 1) } else { page.saturating_sub(1) };
                        tx.scroll_into_view_in("package-scroll", "package-conflicts");
                    }
                },
            )
        };
        bar = bar.child(step(false)).child(label(format!("{} / {pages}", page + 1), 13., 480., p.muted)).child(step(true));
    }
    body = body.child(bar);
    for (index, conflict) in plan.conflicts.iter().enumerate().skip(page * PER_PAGE).take(PER_PAGE) {
        body = body.child(choices(s, r, p, index, conflict));
    }
    body
}

fn refresh_parents(s: &mut State) {
    if let Some(review) = s.overlay.package.as_mut()
        && review.picking
    {
        review.parents = s.doc.quick_find(s.overlay.query.text.trim(), &[], 24);
    }
}

fn begin_pick(s: &mut State, tx: &mut Tx) {
    let Some(review) = s.overlay.package.as_mut() else { return };
    if !review.busy() {
        review.picking = true;
        s.overlay.query = TextEdit::default();
        refresh_parents(s);
        tx.focus(LOOKUP, false);
    }
}

fn back(s: &mut State, tx: &mut Tx) {
    if let Some(review) = s.overlay.package.as_mut() {
        review.picking = false;
        review.parents.clear();
        s.overlay.query = TextEdit::default();
        tx.focus("package-parent", true);
    }
}

fn select_parent(s: &mut State, id: Option<String>, tx: &mut Tx) {
    let Some(review) = s.overlay.package.as_mut() else { return };
    if !review.picking || s.overlay.query.is_composing() {
        return;
    }
    if id.as_deref().is_some_and(|raw| s.doc.bullet(raw).is_err()) {
        refresh_parents(s);
        return;
    }
    review.parent = id;
    back(s, tx);
}

fn picker(s: &State, r: &Review, p: Palette, narrow: bool, short: bool) -> El {
    let title = s.tr("Choose destination", "选择导入位置");
    let field = text_input(&s.overlay.query, font(15., 440.))
        .key(LOOKUP)
        .role("searchbox")
        .label(title)
        .input_mode(InputMode::Search)
        .enter_key_hint(EnterKeyHint::Go)
        .single_line()
        .autofocus()
        .spellcheck(false)
        .color(p.text)
        .caret(p.accent, p.tint)
        .placeholder(if short { title } else { s.tr("Find a page", "搜索页面") }, p.muted)
        .grow(1.)
        .min_w(0.)
        .h(44.)
        .align_y(Align::Center)
        .on_edit_opt(|s: &mut State| s.overlay.package.as_ref().is_some_and(|r| r.picking).then_some(&mut s.overlay.query))
        .on_input_change(|s: &mut State, tx: &mut Tx| {
            refresh_parents(s);
            tx.scroll_to_instant("package-pages", 0., 0.);
        })
        .on_input_key(|s: &mut State, ev, _| crate::edit::composing_key(&s.overlay.query, ev).unwrap_or(false))
        .on_submit(|s: &mut State, tx: &mut Tx| {
            let Some(review) = &s.overlay.package else { return };
            if let Some(first) = review.parents.first() {
                let id = first.id.clone();
                select_parent(s, Some(id), tx);
            }
        });
    let header = row()
        .w_full()
        .gap(8.)
        .px(10.)
        .center_y()
        .child(icon_button("package-back", s.tr("Back", "返回"), "chevron-left", p, true).on_press(back))
        .child(field);
    let mut results = col().w_full().px(12.).py(8.);
    let home = s.tr("Home", "首页");
    let empty = s.tr("Untitled", "未命名");
    let entry = |key: String, name: String, detail: Option<String>, id: Option<String>| {
        let mut item = col()
            .key(key)
            .role("button")
            .label(name.clone())
            .w_full()
            .min_h(44.)
            .px(8.)
            .py(6.)
            .justify_center()
            .radius(CONTROL_RADIUS)
            .child(label(name, 15., 470., p.text).truncate());
        if let Some(path) = detail {
            item = item.child(label(path, 12., 430., p.muted).truncate());
        }
        clickable(item, p).on_press(move |s: &mut State, tx: &mut Tx| select_parent(s, id.clone(), tx))
    };
    results = results.child(entry("package-home".into(), home.into(), None, None));
    if s.root.is_some() {
        results = results.child(entry(
            "package-current".into(),
            line(&s.title(), empty),
            Some(s.tr("Current page", "当前页").into()),
            s.root.clone(),
        ));
    }
    for item in &r.parents {
        if Some(&item.id) == s.root.as_ref() {
            continue;
        }
        let detail = item.path.last().map_or_else(|| home.to_owned(), |c| line(&c.text, empty));
        results = results.child(entry(format!("package-page-{}", item.id), line(&item.text, empty), Some(detail), Some(item.id.clone())));
    }
    if r.parents.is_empty() && !s.overlay.query.text.is_empty() {
        results = results.child(label(s.tr("No matching pages", "没有匹配页面"), 14., 430., p.muted).px(8.).py(12.));
    }
    let mut dialog = surface("package-picker", title, p, false).on_escape(back);
    if !short {
        dialog = dialog.child(heading(s, p, title, narrow));
    }
    dialog.child(header).child(rule(p)).child(scrollable("package-pages").child(results))
}

fn options(s: &State, r: &Review, p: Palette) -> El {
    let name = match &r.parent {
        None => s.tr("Home", "首页").to_owned(),
        Some(id) => s
            .doc
            .bullet(id)
            .map(|b| line(&b.text, s.tr("Untitled", "未命名")))
            .unwrap_or_else(|_| s.tr("Choose a page", "请选择页面").into()),
    };
    let copying = r.inspection.already_imported;
    let title = if copying { s.tr("Copy to", "副本位置") } else { s.tr("Import to", "导入到") };
    let parent = clickable(
        row()
            .key("package-parent")
            .role("button")
            .label(format!("{title} {name}"))
            .w_full()
            .h(44.)
            .center_y()
            .px(6.)
            .gap(8.)
            .radius(CONTROL_RADIUS),
        p,
    )
    .disabled(r.busy())
    .child(label(title, 14., 440., p.muted))
    .child(el().grow(1.))
    .child(label(name, 14., 490., p.text).shrink().min_w(0.).truncate())
    .child(icon("chevron-right", 15., p.muted))
    .on_press(begin_pick);
    let mut items = col().w_full().child(parent);
    if r.has_completed {
        let name = if copying {
            s.tr("Keep completion in copy", "副本保留完成状态")
        } else {
            s.tr("Keep completion", "保留完成状态")
        };
        let checked = r.keep_completion;
        items = items.child(
            clickable(
                row()
                    .key("package-completion")
                    .role("checkbox")
                    .label(name)
                    .checked(checked)
                    .w_full()
                    .h(44.)
                    .center_y()
                    .px(6.)
                    .gap(10.)
                    .radius(CONTROL_RADIUS),
                p,
            )
            .disabled(r.busy())
            .child(label(name, 14., 460., p.text).grow(1.).truncate())
            .child(
                el().size(18., 18.)
                    .center()
                    .radius(4.)
                    .border(1., if checked { p.accent } else { p.faint })
                    .child(icon("check", 14., p.accent).opacity(if checked { 1. } else { 0. })),
            )
            .on_press(|s: &mut State| {
                if let Some(review) = s.overlay.package.as_mut()
                    && !review.busy()
                {
                    review.keep_completion = !review.keep_completion;
                }
            }),
        );
    }
    items
}

pub(super) fn sheet(s: &State, p: Palette, width: f32, max_h: f32, narrow: bool) -> El {
    let Some(r) = s.overlay.package.as_deref() else { return el() };
    let short = max_h < 260.;
    if r.picking {
        return picker(s, r, p, narrow, short);
    }
    let header = s.tr("Import package", "导入分享包");
    let mut body = col().w_full().px(if narrow { 15. } else { 21. }).gap(10.).pb(6.).child(metadata(s, r, p));
    if r.inspection.already_imported {
        body = body.child(rule(p)).child(comparison(s, r, p));
    }
    let mut preview = col().w_full().gap(4.);
    for item in r.inspection.preview.iter().take(8) {
        let title = line(&item.text, s.tr("Untitled", "未命名"));
        preview = preview.child(
            row()
                .w_full()
                .pl(5. + 16. * item.depth as f32)
                .center_y()
                .gap(9.)
                .child(el().size(5., 5.).radius(2.5).fill(p.muted))
                .child(label(title, 14., 440., p.text).grow(1.).min_w(0.).truncate()),
        );
    }
    let more = r.inspection.node_count.saturating_sub(r.inspection.preview.len().min(8) as u32);
    if more > 0 {
        let tail = if s.prefs.zh { format!("另有 {more} 个条目") } else { format!("{more} more items") };
        preview = preview.child(label(tail, 13., 430., p.muted).pl(19.));
    }
    body = body.child(rule(p)).child(preview).child(rule(p)).child(options(s, r, p));
    let mut dialog = surface("package-review", header, p, false);
    let mut scroll = scrollable("package-scroll");
    let title = heading(s, p, header, narrow);
    if short {
        scroll = scroll.child(title);
    } else {
        dialog = dialog.child(title);
    }
    if let Some(message) = &r.message {
        scroll =
            scroll.child(label(line(message, ""), 13., 490., p.danger).key("package-message").role("alert").w_full().wrap().px(16.).py(5.));
    }
    dialog.child(scroll.child(body)).child(rule(p)).child(footer(s, r, p, width, short))
}
