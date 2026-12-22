//! Desktop-only extension of the Quick Capture shortcut row.
use super::{El, KeyPlatform, LiveRegion, Palette, State, Tx, button, clickable, col, el, icon, label, row};
use crate::capture::global::{self, Issue};

const TOGGLE: &str = "shortcut-quick-capture-global";

fn message(s: &State, issue: Issue) -> String {
    match issue {
        Issue::Missing => s.tr("Assign a shortcut to use Quick Capture globally.", "请先为快捷录入设置快捷键。").into(),
        Issue::Unsafe(key) | Issue::Conflict(key) => {
            let name = key.label_on(KeyPlatform::current());
            if matches!(issue, Issue::Conflict(_)) {
                if s.prefs.zh {
                    format!("{name} 已被其他应用占用。请更换按键或释放后重试。")
                } else {
                    format!("{name} is already in use. Change the shortcut or free it and retry.")
                }
            } else if s.prefs.zh {
                format!("{name} 不适合作为全局快捷键，请更换按键。")
            } else {
                format!("{name} cannot be used globally. Choose another shortcut.")
            }
        }
        Issue::Unsupported => s.tr("Global shortcuts are unavailable in this session.", "当前环境不支持全局快捷键。").into(),
        Issue::Permission => {
            s.tr("Permission was declined. Quick Capture still works inside Flowie.", "未获得系统授权，仍可在应用内使用。").into()
        }
        Issue::Registration => s.tr("Could not enable the global shortcut.", "无法启用全局快捷键。").into(),
        Issue::Release => s.tr("The system could not release the previous shortcut.", "系统未能释放原来的快捷键。").into(),
        Issue::Restore => s.tr("Another command now uses the previous shortcut.", "原来的快捷键已被其他命令占用。").into(),
    }
}

pub(super) fn controls(s: &State, p: Palette, narrow: bool) -> El {
    let global = &s.capture_global;
    let enabled = s.prefs.quick_capture_global;
    let name = s.tr("Global shortcut", "全局快捷键");
    let title = s.tr("Open Quick Capture from other apps", "在其他应用中唤起快捷录入");
    let option = clickable(
        row()
            .key(TOGGLE)
            .role("checkbox")
            .label(format!("{name} · {title}"))
            .help(title)
            .checked(enabled)
            .w_full()
            .min_h(if narrow { 44. } else { 34. })
            .center_y()
            .gap(8.)
            .px(6.)
            .radius(crate::styles::CONTROL_RADIUS),
        p,
    )
    .child(
        el().size(16., 16.)
            .center()
            .radius(4.)
            .border(1., if enabled { p.accent } else { p.faint })
            .child(icon("check", 13., p.accent).opacity(if enabled { 1. } else { 0. })),
    )
    .child(label(name, 13., 480., p.muted).grow(1.).min_w(0.).wrap())
    .on_press(|s: &mut State| {
        if !s.overlay.query.is_composing() {
            s.prefs.quick_capture_global = !s.prefs.quick_capture_global;
            s.save_preferences();
        }
    });
    let mut body = col().w_full().pl(12.).child(option);
    let issue = global.issue();
    let status = if let Some(issue) = issue {
        message(s, issue)
    } else if global.pending() {
        s.tr("Waiting for the system…", "正在等待系统响应…").into()
    } else {
        return body;
    };
    body = body.child(
        label(status, 13., 460., if issue.is_some() { p.danger } else { p.muted })
            .key("shortcut-global-status")
            .role("status")
            .live_region(LiveRegion::Polite)
            .px(6.)
            .py(3.)
            .w_full()
            .wrap(),
    );
    let mut actions = row().w_full().center_y();
    if matches!(issue, Some(Issue::Conflict(_) | Issue::Permission | Issue::Registration | Issue::Release)) {
        let retry = button("shortcut-global-retry", s.tr("Retry", "重试"), p).on_press(|s: &mut State, tx: &mut Tx| {
            global::retry(s);
            tx.focus(TOGGLE, true);
        });
        actions = actions.child(if narrow { retry.h(44.) } else { retry });
    }
    if global.can_restore() {
        let undo = button("shortcut-global-undo", s.tr("Restore keys", "恢复原按键"), p).on_press(|s: &mut State, tx: &mut Tx| {
            global::restore(s);
            tx.focus(TOGGLE, true);
        });
        actions = actions.child(if narrow { undo.h(44.) } else { undo });
    }
    body.child(actions)
}
