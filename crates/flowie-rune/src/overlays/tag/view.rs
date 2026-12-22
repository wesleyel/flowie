use rune::{Align, El, EnterKeyHint, Key, KeyEvent, Side, Tx, col, el, row, text_input};

use super::{INPUT, Issue, State, accept, changed, copy, dismiss, protect};
use crate::{
    overlays::{clickable, font, icon_button, label, scrollable},
    styles::{CONTROL_RADIUS, Palette},
};

fn keys(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    if s.overlay.query.is_composing() {
        return false;
    }
    match e.key {
        Key::Escape => dismiss(s, tx),
        Key::Enter if tx.focused() == Some(INPUT) && (e.mods.cmd || e.mods.ctrl) => accept(s, true, tx),
        Key::Command('s') if e.mods.cmd || e.mods.ctrl => accept(s, false, tx),
        _ => return false,
    }
    true
}

fn field(s: &State, p: Palette, narrow: bool, invalid: bool) -> El {
    text_input(&s.overlay.query, font(15., 470.))
        .key(INPUT)
        .label(s.tr("Tag name", "标签名称"))
        .single_line()
        .autofocus()
        .spellcheck(false)
        .enter_key_hint(EnterKeyHint::Done)
        .color(p.text)
        .caret(p.accent, p.tint)
        .w_full()
        .h(if narrow { 44. } else { 36. })
        .px(9.)
        .align_y(Align::Center)
        .radius(CONTROL_RADIUS)
        .border(1., if invalid { p.danger } else { p.line })
        .on_edit_opt(|s: &mut State| {
            if s.overlay.tag.as_ref()?.read_only {
                return None;
            }
            Some(&mut s.overlay.query)
        })
        .on_input_key(|s: &mut State, ev, _| crate::edit::composing_key(&s.overlay.query, ev).unwrap_or(false))
        .on_input_change(changed)
        .on_submit(|s: &mut State, tx: &mut Tx| accept(s, false, tx))
}

fn usage(s: &State, (uses, rows): (usize, usize)) -> String {
    if s.prefs.zh {
        format!("{rows} 个条目中共引用 {uses} 次")
    } else if uses == 1 {
        "1 use in 1 item".into()
    } else if rows == 1 {
        format!("{uses} uses in 1 item")
    } else {
        format!("{uses} uses in {rows} items")
    }
}

pub(in crate::overlays) fn view(s: &State, p: Palette, narrow: bool) -> El {
    let Some(d) = &s.overlay.tag else { return el() };
    let title = if d.read_only { s.tr("Tag", "标签") } else { s.tr("Rename tag", "重命名标签") };
    let close = if d.read_only { s.tr("Close", "关闭") } else { s.tr("Cancel", "取消") };
    // Preedit changes neither the committed field text nor its selection.
    // Refresh the browser close guard without remounting the input.
    let heading = label(title, 15., 600., p.text)
        .key(if s.overlay.query.is_composing() { "tag-composing" } else { "tag-ready" })
        .on_mount(protect)
        .truncate()
        .grow(1.);
    let header = row().w_full().center_y().child(heading).child(icon_button("tag-dismiss", close, "x", p, narrow).on_press(dismiss));
    let name = if d.read_only {
        label(d.cap.plain_text(), 15., 500., p.text).w_full().wrap_anywhere().selectable(true)
    } else {
        field(s, p, narrow, d.issue.is_some())
    };
    let mut body = col().w_full().px(13.).py(9.).gap(6.).child(header).child(name);
    let hint = if let Some(issue) = d.issue {
        let warning = match issue {
            Issue::Invalid => s.tr("Use one tag without spaces, such as #work/notes.", "请输入不含空格的标签，例如 #工作/笔记。"),
            Issue::Stale => s.tr("This item changed. Copy your draft before cancelling.", "原条目已更改。请先复制草稿再取消。"),
            Issue::Unsaved => s.tr("Save or cancel this rename before closing.", "请先保存或取消重命名再关闭。"),
        };
        label(warning, 13., 450., p.danger).key("tag-error").role("alert")
    } else {
        label(usage(s, d.usage), 13., 440., p.muted).key("tag-count")
    };
    body = body.child(hint.w_full().wrap());
    let find = if d.dirty(&s.overlay.query) {
        s.tr("Rename and filter this page", "重命名并筛选当前页")
    } else {
        s.tr("Filter this page", "筛选当前页")
    };
    let mut actions = row()
        .w_full()
        .center_y()
        .gap(3.)
        .child(icon_button("tag-find", find, "search", p, narrow).on_press(|s: &mut State, tx: &mut Tx| accept(s, true, tx)))
        .child(icon_button("tag-copy", s.tr("Copy tag", "复制标签"), "copy", p, narrow).on_press(copy));
    if !d.read_only {
        let rename = s.tr("Rename all", "全部重命名");
        let apply = clickable(
            row()
                .key("tag-apply")
                .role("button")
                .label(rename)
                .h(if narrow { 44. } else { 32. })
                .min_w(0.)
                .shrink()
                .px(11.)
                .center()
                .radius(CONTROL_RADIUS)
                .fill(p.tint),
            p,
        )
        .child(label(rename, 14., 560., p.accent).truncate())
        .on_press(|s: &mut State, tx: &mut Tx| accept(s, false, tx));
        actions = actions.child(el().grow(1.)).child(apply);
    }
    let mut panel = p
        .floating(col(), narrow)
        .key("tag-editor")
        .role("dialog")
        .label(title)
        .modal_tx(true, |s: &mut State, tx| accept(s, false, tx))
        .on_escape(dismiss)
        .on_key_preview(keys)
        .child(scrollable("tag-form").child(body.child(actions)));
    if !narrow {
        panel = if let Some(rect) = d.anchor {
            panel.anchored_rect_fit(rect, Side::Bottom, Align::Start, 5.)
        } else {
            panel.anchored_fit(crate::edit::field(&d.cap.target.node().to_string(), d.note()), Side::Bottom, Align::Start, 5.)
        };
        panel = panel.anchored_in("overlay-backdrop").anchored_margin(9.);
    }
    panel
}
