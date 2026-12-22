//! Shortcut configuration is a mode of the help sheet. The modal owns
//! recording so even a combination that opens another panel is captured here.
use rune::{Align, Chord, ChordKey, ChordMod, El, InputMode, Key, KeyEvent, KeyPlatform, LiveRegion, Tx, col, el, row, text_input};

use super::{Action, Palette, Panel, State, clickable, font, heading_with_action, icon, icon_button, label, rule, scrollable, surface};
use crate::edit::keys::custom::{self, Rejection};

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
mod global;
#[cfg(test)]
mod tests;

const FILTER: &str = "shortcut-filter";
const LIST: &str = "shortcuts-scroll";
const RECORD: &str = "shortcut-recorder";

#[derive(Clone, Copy)]
pub(super) struct Recording {
    action: Action,
    id: &'static str,
    slot: Option<usize>,
    issue: Option<Rejection>,
}

fn begin(s: &mut State, record: Recording, tx: &mut Tx) {
    if s.overlay.query.is_composing() || s.overlay.panel != Some(Panel::Help) {
        return;
    }
    s.overlay.recording = Some(record);
    tx.focus(RECORD, true);
}

pub(super) fn cancel(s: &mut State, tx: &mut Tx) -> bool {
    let Some(record) = s.overlay.recording.take() else { return false };
    if s.overlay.query.text.trim().is_empty() {
        let key = format!("shortcut-{}", record.id);
        tx.focus(&key, true);
        tx.scroll_into_view_in(LIST, key);
    } else {
        tx.focus(FILTER, false);
    }
    true
}

fn save(s: &mut State, tx: &mut Tx, keys: Vec<Chord>) {
    let Some(record) = &mut s.overlay.recording else { return };
    match s.prefs.shortcuts.replace(record.action, tx.key_platform(), keys) {
        Ok(()) => {
            s.save_preferences();
            cancel(s, tx);
        }
        Err(error) => {
            record.issue = Some(error);
            tx.focus(RECORD, true);
        }
    }
}

fn remove(s: &mut State, tx: &mut Tx, index: usize) {
    let Some(record) = s.overlay.recording else { return };
    let mut keys = s.prefs.shortcuts.keys(record.action, tx.key_platform());
    if index < keys.len() {
        keys.remove(index);
        save(s, tx, keys);
    }
}

pub(super) fn key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(record) = s.overlay.recording else { return false };
    if tx.key_repeat() || matches!(ev.key, Key::Modifier { .. }) {
        return true;
    }
    if ev.key == Key::Escape {
        return cancel(s, tx);
    }
    if ev.key == Key::Tab
        || ev.mods.is_empty() && tx.focused() != Some(RECORD) && (ev.key == Key::Enter || matches!(&ev.key, Key::Text(t) if t == " "))
    {
        return false;
    }
    if ev.mods.is_empty() && matches!(ev.key, Key::Backspace | Key::Delete) {
        if let Some(index) = record.slot {
            remove(s, tx, index);
        }
        return true;
    }
    // Match the real layout too. Shifted punctuation may have two names,
    // and a non-Latin keyboard may also carry a physical shortcut key.
    let parsed = custom::record(ev, tx).and_then(|key| match Action::from_event(s, ev, tx) {
        Some(other) if other != record.action => Err(Rejection::Occupied(other)),
        _ => Ok(key),
    });
    match parsed {
        Ok(key) => {
            let mut keys = s.prefs.shortcuts.keys(record.action, tx.key_platform());
            if let Some(index) = record.slot.and_then(|i| keys.get_mut(i)) {
                *index = key;
            } else {
                keys.push(key);
            }
            save(s, tx, keys);
        }
        Err(error) => s.overlay.recording = Some(Recording { issue: Some(error), ..record }),
    }
    true
}

fn button(key: &str, title: &str, p: Palette) -> El {
    clickable(row().key(key.to_owned()).role("button").label(title.to_owned()).center().h(34.).px(9.).radius(5.), p)
        .child(label(title, 13., 490., p.muted))
}

fn editor(s: &State, p: Palette, record: Recording, narrow: bool) -> El {
    let platform = KeyPlatform::current();
    let keys = s.prefs.shortcuts.keys(record.action, platform);
    let message = match record.issue {
        Some(Rejection::Occupied(other)) => {
            let name = other.item(s).label(s);
            if s.prefs.zh {
                format!("此快捷键已用于“{name}”，请换一个。")
            } else {
                format!("Already used by “{name}”. Try another shortcut.")
            }
        }
        Some(Rejection::Typing) => s.tr("Choose a shortcut that won't interrupt typing.", "此按键会影响文字输入，请换一个。").into(),
        Some(Rejection::Reserved) => s.tr("This key is reserved or unsupported.", "此按键已保留或暂不支持。").into(),
        Some(Rejection::Duplicate) => s.tr("This command already uses that shortcut.", "该命令已使用此快捷键。").into(),
        None => s.tr("Press a new shortcut. Esc cancels.", "请按下新的组合键，Esc 取消。").into(),
    };
    let mut body =
        col().w_full().px(18.).pb(16.).gap(6.).child(label(record.action.item(s).label(s), 16., 560., p.text).w_full().wrap()).child(
            label(message, 14., 440., if record.issue.is_some() { p.danger } else { p.muted })
                .key(RECORD)
                .focusable(true)
                .role("status")
                .live_region(LiveRegion::Polite)
                .w_full()
                .wrap()
                .py(5.),
        );
    for (i, key) in keys.iter().enumerate() {
        let title = key.label_on(platform);
        let selected = record.slot == Some(i);
        let pick = clickable(
            row()
                .key(format!("shortcut-slot-{i}"))
                .role("button")
                .label(title.clone())
                .h(if narrow { 44. } else { 38. })
                .center_y()
                .grow(1.)
                .min_w(0.)
                .px(10.)
                .radius(6.)
                .fill(if selected { p.tint } else { p.rail }),
            p,
        )
        .child(label(title, 14., 510., if selected { p.accent } else { p.text }).truncate().grow(1.))
        .on_press(move |s: &mut State, tx: &mut Tx| begin(s, Recording { slot: Some(i), issue: None, ..record }, tx));
        let delete = clickable(
            row()
                .key(format!("shortcut-remove-{i}"))
                .role("button")
                .label(s.tr("Remove shortcut", "移除快捷键"))
                .size(38., 38.)
                .center()
                .radius(5.),
            p,
        )
        .child(icon("x", 15., p.muted))
        .on_press(move |s: &mut State, tx: &mut Tx| remove(s, tx, i));
        body = body.child(row().w_full().center_y().gap(6.).child(pick).child(delete));
    }
    let add = button("shortcut-add", s.tr("Add shortcut", "添加快捷键"), p)
        .on_press(move |s: &mut State, tx: &mut Tx| begin(s, Recording { slot: None, issue: None, ..record }, tx));
    body = body.child(if record.slot.is_none() { add.fill(p.tint) } else { add });
    let mut footer = row().w_full().center_y();
    if s.prefs.shortcuts.custom(record.action, platform).is_some() {
        footer = footer.child(
            button("shortcut-reset", s.tr("Restore default", "恢复默认"), p)
                .on_press(move |s: &mut State, tx: &mut Tx| save(s, tx, custom::defaults(record.action, platform))),
        );
    }
    body = body.child(rule(p).my(4.)).child(footer.child(el().grow(1.)).child(
        button("shortcut-cancel", s.tr("Cancel", "取消"), p).on_press(|s: &mut State, tx: &mut Tx| {
            cancel(s, tx);
        }),
    ));
    scrollable("shortcut-editor-scroll").child(body)
}

fn matches(query: &str, haystack: &str) -> bool {
    let haystack = haystack.to_lowercase();
    query.split_whitespace().all(|word| haystack.contains(word))
}

fn line(title: &str, keys: &str, p: Palette, w: f32, narrow: bool) -> El {
    let caption = label(title, 14., 450., p.text).min_w(0.).truncate();
    let cap = label(keys, 13., 470., p.muted).px(7.).py(3.).radius(5.).fill(p.rail);
    let base = if w < 350. || keys.chars().count() > 25 {
        col().gap(4.).child(caption).child(row().child(cap.shrink().min_w(0.).wrap()))
    } else {
        row().center_y().gap(6.).child(caption.grow(1.)).child(cap)
    };
    base.w_full().min_h(if narrow { 44. } else { 36. }).py(5.).px(6.).radius(5.)
}

fn list(s: &State, p: Palette, w: f32, narrow: bool) -> El {
    let platform = KeyPlatform::current();
    let query = s.overlay.query.text.trim().to_lowercase();
    let mut contents = col().w_full().px(12.).pb(16.);
    let section = |title: &'static str| label(title, 13., 560., p.muted).role("heading").level(3).mx(6.).mt(12.).mb(4.);
    let mut total = 0;
    for (title, commands) in [
        (s.tr("Navigation", "导航"), custom::NAVIGATION),
        (s.tr("Editing", "编辑"), custom::EDITING),
        (s.tr("Formatting", "格式"), custom::FORMATTING),
    ] {
        let mut first = true;
        for &(action, id) in commands {
            let item = action.item(s);
            let keys = s.prefs.shortcuts.keys(action, platform);
            let mut display = keys.iter().map(|k| k.label_on(platform)).collect::<Vec<_>>().join(" / ");
            if !query.is_empty() {
                let strokes = keys.iter().map(|&k| custom::stroke(k, platform)).collect::<Vec<_>>().join(" ");
                let extra = if cfg!(any(target_os = "windows", target_os = "macos", target_os = "linux")) && action == Action::QuickCapture
                {
                    "global hotkey 全局快捷键"
                } else {
                    ""
                };
                if !matches(&query, &format!("{} {} {id} {display} {strokes} {} {extra}", item.en, item.zh, strokes.replace('-', "+"))) {
                    continue;
                }
            }
            if first {
                first = false;
                contents = contents.child(section(title));
            }
            if display.is_empty() {
                display = s.tr("Unassigned", "未设置").to_owned();
            }
            let name = item.label(s);
            let record = Recording { action, id, slot: (!keys.is_empty()).then_some(0), issue: None };
            let row = clickable(
                line(name, &display, p, w, narrow)
                    .role("button")
                    .key(format!("shortcut-{id}"))
                    .label(format!("{name}  {display}"))
                    .help(s.tr("Change shortcut", "更改快捷键")),
                p,
            )
            .on_press(move |s: &mut State, tx: &mut Tx| begin(s, record, tx));
            contents = contents.child(row);
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            if action == Action::QuickCapture {
                contents = contents.child(global::controls(s, p, narrow));
            }
            total += 1;
        }
    }
    let mut first = true;
    let mut fixed = Vec::new();
    for &action in custom::FIXED {
        let item = action.item(s);
        fixed.push((item.en, item.zh, action.shortcut_labels(s).collect::<Vec<_>>().join(" / ")));
    }
    let shift = |key| Chord::new(key).with(ChordMod::Shift);
    let select = Action::SelectAll.shortcut(s);
    fixed.extend([
        ("Edit formula, link or tag at caret", "编辑光标处的公式、链接或标签", "F2".to_owned()),
        ("Edit note", "编辑备注", shift(ChordKey::Enter).with(ChordMod::Primary).label()),
        ("Extend selection", "扩展选区", format!("{} / ↓", shift(ChordKey::Up).label())),
        ("Extend by page", "按页扩展选区", format!("{} / PgDn", shift(ChordKey::PageUp).label())),
        ("Select all items", "全选条目", format!("{select}, {select}")),
        ("New line in item", "条目内换行", shift(ChordKey::Enter).label()),
    ]);
    for (en, zh, display) in fixed {
        if !query.is_empty() && !matches(&query, &format!("{en} {zh} {display}")) {
            continue;
        }
        if first {
            first = false;
            contents = contents.child(section(s.tr("Built-in keys · read-only", "固定按键 · 只读")));
        }
        contents = contents.child(line(s.tr(en, zh), &display, p, w, narrow));
        total += 1;
    }
    if total == 0 {
        contents = contents.child(
            label(s.tr("No matching shortcuts", "没有匹配的快捷键"), 14., 450., p.muted)
                .key("shortcut-empty")
                .role("status")
                .live_region(LiveRegion::Polite)
                .px(8.)
                .py(20.),
        );
    }
    scrollable(LIST).child(contents)
}

pub(super) fn sheet(s: &State, p: Palette, w: f32, narrow: bool) -> El {
    let title = Action::Help.item(s).label(s);
    // Reset applies to all commands, including those outside the current
    // search. Keep it in the header, separate from clearing the search field.
    let customized = s.prefs.shortcuts.customized(KeyPlatform::current());
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    let customized = customized || s.prefs.quick_capture_global;
    let reset = (s.overlay.recording.is_none() && customized).then(|| {
        button("shortcut-reset-all", s.tr("Reset all", "全部恢复"), p).w(82.).h(if narrow { 44. } else { 34. }).on_press(
            |s: &mut State, tx: &mut Tx| {
                s.prefs.shortcuts.reset(tx.key_platform());
                #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
                {
                    s.prefs.quick_capture_global = false;
                }
                s.save_preferences();
                tx.focus(FILTER, false);
            },
        )
    });
    let dialog = surface("shortcut-help", title, p, false).child(heading_with_action(s, p, title, narrow, reset));
    if let Some(record) = s.overlay.recording {
        return dialog.child(editor(s, p, record, narrow));
    }
    let hint = s.tr("Search commands or keys", "搜索命令或按键");
    let input = text_input(&s.overlay.query, font(15., 440.))
        .key(FILTER)
        .role("searchbox")
        .controls(LIST)
        .label(hint)
        .input_mode(InputMode::Search)
        .single_line()
        .spellcheck(false)
        .placeholder(hint, p.muted)
        .grow(1.)
        .min_w(0.)
        .shrink()
        .h(36.)
        .align_y(Align::Center)
        .color(p.text)
        .caret(p.accent, p.tint)
        .on_edit_opt(|s: &mut State| {
            (s.overlay.panel == Some(Panel::Help) && s.overlay.recording.is_none()).then_some(&mut s.overlay.query)
        })
        .on_input_change(|_: &mut State, tx: &mut Tx| tx.scroll_to_instant(LIST, 0., 0.));
    let input = if narrow { input } else { input.autofocus() };
    let mut controls = row().w_full().center_y().px(16.).gap(7.).pb(10.).child(icon("search", 15., p.muted)).child(input);
    if !s.overlay.query.text.is_empty() && !s.overlay.query.is_composing() {
        controls = controls.child(
            icon_button("shortcut-clear", s.tr("Clear search", "清空搜索"), "x", p, narrow).preserve_focus_on_press(true).on_press(
                |s: &mut State, tx: &mut Tx| {
                    s.overlay.query.replace_text("");
                    tx.focus(FILTER, false);
                    tx.scroll_to_instant(LIST, 0., 0.);
                },
            ),
        );
    }
    dialog.child(controls).child(rule(p)).child(list(s, p, w, narrow))
}
