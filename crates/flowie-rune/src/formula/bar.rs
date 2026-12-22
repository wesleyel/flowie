//! The source field is a sibling of the scrolling page. Rune keeps the IME,
//! selection, wrapped caret, and scroll viewport together as the window shrinks.
use rune::{Cx, El, Family, InputCause, Tx, auto_grow, col, el, row, text, text_input};

use super::session::{self, INPUT, Issue, Origin, Write};
use crate::{
    State,
    chrome::{Metrics, action, control},
    styles::{Palette, font},
};

fn warning(s: &State, issue: Issue) -> &'static str {
    match issue {
        Issue::Empty => s.tr("Enter a formula or cancel.", "请输入公式或取消。"),
        Issue::Delimiter => s.tr("Remove the extra $ or escape it.", "请移除多余的 $，或在前面加反斜杠。"),
        Issue::Layout => s.tr("Preview incomplete. Enter keeps the source.", "暂时无法预览，按回车可保留源码。"),
        Issue::Stale => s.tr("The original changed. Copy the source before cancelling.", "原文已变化，请先复制源码再取消。"),
        Issue::Unsaved => s.tr("Save or cancel the formula before leaving.", "请先保存或取消公式，再离开。"),
        #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios", test))]
        Issue::Interrupted => s.tr("Check the highlighted input before saving.", "输入法曾中断，请核对选中的文字后再保存。"),
    }
}

fn changed(s: &mut State, tx: &mut Tx) {
    let Some(d) = &mut s.math else { return };
    if d.is_composing() {
        return;
    }
    if d.edit.text == "$"
        && !d.display
        && d.last_valid.is_none()
        && matches!(tx.input_cause(), Some(InputCause::Typed | InputCause::ImeCommit))
    {
        d.edit.clear();
        d.toggle();
    } else {
        d.refresh();
    }
    session::protect(s, tx);
}

fn options(s: &State, p: Palette, m: Metrics) -> Option<El> {
    let draft = s.math.as_ref().filter(|d| d.menu)?;
    let h = if m.touch { 44. } else { 30. };
    let item = |key: &'static str, label: &'static str| {
        action(row().key(key).center().px(9.).h(h).radius(5.), label, p)
            .preserve_focus_on_press(true)
            .child(text(label).font(font(13., 470.)).color(p.muted))
    };
    let copy = item("math-copy", s.tr("Copy LaTeX", "复制 LaTeX")).on_press(|s: &mut State, tx: &mut Tx| {
        if let Some(d) = &mut s.math {
            tx.copy(d.edit.text.clone());
            d.menu = false;
        }
    });
    let (how, label) = if draft.origin == Origin::Dollar {
        (Write::Literal, s.tr("Keep literal $", "保留美元符号"))
    } else {
        (Write::Plain, s.tr("Plain text", "转为纯文本"))
    };
    let convert = item("math-plain", label)
        .disabled(!draft.matches(s) || draft.edit.is_composing())
        .on_press(move |s: &mut State, tx: &mut Tx| session::commit(s, how, tx));
    Some(row().w_full().center().child(copy).child(convert))
}

pub(crate) fn bar(s: &State, _: &Cx<State>, p: Palette, m: Metrics) -> Option<El> {
    let d = s.math.as_ref()?;
    let valid = d.matches(s);
    let issue = if valid { d.issue } else { Some(Issue::Stale) };
    let mode = if d.display { "$$" } else { "$" };
    let switch = if d.display {
        s.tr("Switch to inline math", "切换为行内公式")
    } else {
        s.tr("Switch to display math", "切换为块级公式")
    };
    let label = s.tr("LaTeX source", "LaTeX 源码");
    let size = s.prefs.font_size.clamp(13., 17.);
    let height = if m.touch { 44. } else { 33. };
    let style = font(size, 430.).family(Family::Mono);
    let input = text_input(&d.edit, style)
        .key(INPUT)
        .label(label)
        .placeholder(label, p.faint)
        .w_full()
        .color(p.text)
        .caret_color(p.accent)
        .wrap_anywhere()
        .return_inserts_newline(false)
        .on_edit_opt(|s: &mut State| s.math.as_mut().map(|d| &mut d.edit))
        .on_input_change(changed)
        .on_submit(|s: &mut State, tx: &mut Tx| session::commit(s, Write::Formula, tx));
    // A preedit changes neither the text nor the selection. Observe entry,
    // exit, and restored drafts without remounting the focused input.
    let mode_label = text(mode)
        .key(if d.is_composing() { "math-composing" } else { "math-ready" })
        .on_mount(session::protect)
        .font(font(15., 590.).family(Family::Mono))
        .color(p.accent);
    let mode_button = action(el().key("math-mode").size(height, height).center().radius(5.), switch, p)
        .preserve_focus_on_press(true)
        .disabled(d.edit.is_composing())
        .child(mode_label)
        .on_press(|s: &mut State, tx: &mut Tx| {
            if let Some(d) = &mut s.math {
                d.toggle();
                session::protect(s, tx);
                tx.focus(INPUT, false);
            }
        });
    let extra = control("math-more", s.tr("Formula actions", "公式操作"), "more", p, m.touch).preserve_focus_on_press(true).on_press(
        |s: &mut State| {
            if let Some(d) = &mut s.math {
                d.menu = !d.menu
            }
        },
    );
    let cancel =
        control("math-cancel", s.tr("Cancel formula", "取消公式"), "x", p, m.touch).preserve_focus_on_press(true).on_press(session::cancel);
    let apply = control("math-apply", s.tr("Save formula", "保存公式"), "check", p, m.touch)
        .preserve_focus_on_press(true)
        .disabled(!valid || d.edit.is_composing())
        .on_press(|s: &mut State, tx: &mut Tx| session::commit(s, Write::Formula, tx));

    // Use fixed-pitch columns only to choose how much room to offer. Rune
    // shapes each line and owns the actual height and the overflow scroller.
    let columns = d
        .edit
        .text
        .lines()
        .map(|line| line.chars().take(128).map(|ch| if ch.is_ascii() { 1 } else { 2 }).sum::<usize>())
        .max()
        .unwrap_or_default();
    let desired = (columns as f32 * size * 0.65 + 4. * height + 52.).max(if issue.is_some() { 412. } else { 354. });
    let width = desired.min(m.reading).min((m.width - 12.).max(0.));
    let lines = ((m.height * 0.23 / style.line_height).floor() as usize).clamp(1, 6);
    let scroll = auto_grow(input, 1, lines).key("math-scroll").instant_changes();
    let controls = row()
        .w_full()
        .center_y()
        .child(mode_button)
        .child(col().grow(1.).min_w(0.).py(5.).child(scroll))
        .child(extra)
        .child(cancel)
        .child(apply);
    let color = if issue.is_some() { p.danger } else { p.accent };
    let mut body = col()
        .key("math-bar")
        .w(width)
        .px(4.)
        .py(3.)
        .fill(p.paper)
        .border(1., color.alpha(0.42))
        .radius(8.)
        .instant_changes()
        .child(controls)
        .children(options(s, p, m));
    if let Some(issue) = issue {
        body = body.child(
            row()
                .px(9.)
                .w_full()
                .pb(3.)
                .child(text(warning(s, issue)).key("math-warning").w_full().wrap().font(font(12., 430.)).color(p.danger)),
        );
    }
    Some(row().w_full().center().py(if m.compact() { 4. } else { 10. }).child(body))
}
