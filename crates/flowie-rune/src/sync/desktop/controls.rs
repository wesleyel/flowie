//! Credential prompts, saved connections and session-only fallback share
//! the existing scrolling sync dialog and its keyboard navigation.
use crate::{
    State,
    styles::{Palette, icon},
    sync::dialog::{button, line},
};
use rune::{El, LiveRegion, col, el};

use super::{Fault, Mode, Op, forget, host, reconnect, temporary};

fn notice(s: &State, fault: Fault, p: Palette) -> El {
    let message = match fault {
        Fault::Unavailable => s.tr("This notebook cannot save a connection.", "当前笔记库无法保存连接。"),
        Fault::Unsupported => s.tr("The system credential store is unavailable.", "系统凭据存储不可用。"),
        Fault::Denied => s.tr("The system credential store is locked or access was denied.", "系统凭据存储已锁定或未获授权。"),
        Fault::Vault => s.tr("The system credential store did not complete the request.", "系统凭据存储未能完成操作。"),
        Fault::Invalid => s.tr("The saved connection is invalid or too large for this device.", "连接信息无效或超出系统存储限制。"),
        Fault::Missing => s.tr("This device has no matching credential.", "本机没有对应的凭据。"),
        Fault::Changed => s.tr("The notebook or server has changed. No connection was made.", "笔记库或服务器已变化，没有自动连接。"),
        Fault::Local => s.tr("Could not save local settings. Sync did not start.", "本地设置保存失败，同步未启动。"),
        Fault::Removal => s.tr(
            "The credential may still be on this device. Retry removal before quitting.",
            "本机可能仍有已保存的凭据。请在退出前重试移除。",
        ),
        Fault::Pause => s.tr(
            "Disconnected. Neither local settings nor the credential store confirmed automatic sync is off. Retry before quitting.",
            "本次连接已断开，但本地设置和系统凭据均未能确认停用自动连接。请在退出前重试。",
        ),
        Fault::PauseLocal => s.tr(
            "Automatic access was revoked in the credential store. Local settings could not be saved.",
            "系统凭据已撤销自动授权，但本地设置未能保存。",
        ),
        Fault::PauseVault => s.tr(
            "Automatic sync is off locally. Could not update the system credential. Retry before restoring old settings.",
            "本地自动连接已停用，但系统凭据未能更新。恢复旧设置前请重试。",
        ),
        Fault::Migration => s.tr(
            "The saved sync cursors could not be verified. Your notes are available offline. Sync is disabled.",
            "无法核对原同步游标。笔记可继续离线编辑，同步已停用。",
        ),
    };
    line(message, 14., 480., p.danger).key("sync-credential-error").role("alert").w_full().wrap()
}

fn check(key: &'static str, name: &'static str, enabled: bool, p: Palette) -> El {
    button(key, name, p)
        .role("checkbox")
        .checked(enabled)
        .w_full()
        .px(4.)
        .hover_fill(p.hover)
        .press_fill(p.selected)
        .child(
            el().size(16., 16.)
                .center()
                .radius(4.)
                .border(1., if enabled { p.accent } else { p.faint })
                .child(icon("check", 13., p.accent).opacity(if enabled { 1. } else { 0. })),
        )
        .child(line(name, 14., 470., p.text).min_w(0.).grow(1.).wrap())
}

fn automatic(s: &State, p: Palette) -> El {
    let name = s.tr("Connect when this notebook opens", "打开此笔记库时自动连接");
    check("sync-automatic", name, s.sync.desktop.automatic, p).on_press(|s: &mut State| {
        if !s.sync.desktop.busy() && (s.sync.desktop.remember || s.prefs.saved_sync.is_some()) {
            s.sync.desktop.automatic = !s.sync.desktop.automatic;
        }
    })
}

pub(in crate::sync) fn choices(s: &State, mut form: El, p: Palette) -> El {
    let settings = &s.sync.desktop;
    if let Some(host) = host(&s.sync.server.text) {
        // Never render credentials, URL paths, query strings or a failed
        // parse in diagnostics or the accessibility tree.
        form = form.child(line(host, 13., 520., p.muted).w_full().wrap_anywhere());
    }
    if let Some(fault) = settings.fault {
        form = form.child(notice(s, fault, p));
    }
    if settings.once {
        return form;
    }
    let name = s.tr("Save connection on this device", "在本机保存连接");
    let mut options = col().w_full().child(check("sync-remember", name, settings.remember, p).on_press(|s: &mut State| {
        if !s.sync.desktop.busy() && !s.sync.server.is_composing() && !s.sync.token.is_composing() {
            s.sync.desktop.remember = !s.sync.desktop.remember;
            s.sync.desktop.automatic = false;
        }
    }));
    if settings.remember {
        options = options.child(automatic(s, p));
    }
    form.child(options)
}

fn remove(s: &State, p: Palette) -> El {
    let name = s.tr("Disconnect and forget on this device", "断开并移除本机凭据");
    button("sync-forget", name, p)
        .w_full()
        .px(8.)
        .hover_fill(p.danger.alpha(0.1))
        .child(line(name, 14., 520., p.danger).min_w(0.).shrink().wrap())
        .on_press(forget)
}

pub(in crate::sync) fn saved_status(s: &State, p: Palette, body: El) -> El {
    let Some(grant) = s.prefs.saved_sync.filter(|_| !s.sync.desktop.once) else { return body };
    let hint = if grant.mode == Mode::Automatic {
        s.tr(
            "Opening this notebook reconnects automatically. Stop syncing to turn that off.",
            "打开此笔记库时会自动连接。停止同步将同时关闭自动连接。",
        )
    } else {
        s.tr("Saved on this device. Reconnect manually after quitting.", "连接已保存在本机，退出后需要手动重连。")
    };
    body.child(line(hint, 13., 460., p.muted).w_full().wrap()).child(remove(s, p))
}

pub(in crate::sync) fn panel(s: &State, p: Palette) -> Option<El> {
    let settings = &s.sync.desktop;
    let mut body = col().w_full().gap(10.);
    if let Some(job) = &settings.pending {
        let label = if job.op == Op::Forget {
            s.tr("Removing local credential…", "正在移除本机凭据…")
        } else if job.op == Op::Pause {
            s.tr("Disabling automatic sync…", "正在停用自动连接…")
        } else if job.cancelled {
            s.tr("Cancelling…", "正在取消…")
        } else {
            s.tr("Waiting for the system credential store…", "正在等待系统凭据存储…")
        };
        body = body.child(
            line(label, 14., 480., p.muted).key("sync-credential-pending").role("status").live_region(LiveRegion::Polite).w_full().wrap(),
        );
        if !job.op.revoking() && !job.cancelled {
            let cancel = s.tr("Cancel connection", "取消连接");
            body = body.child(
                button("sync-stop", cancel, p)
                    .w_full()
                    .hover_fill(p.hover)
                    .child(line(cancel, 14., 500., p.danger))
                    .on_press(crate::sync::stop),
            );
        }
        return Some(body);
    }
    if s.store.sync_book.blocked {
        body = body.child(notice(s, settings.fault.unwrap_or(Fault::Migration), p));
        return Some(if s.prefs.saved_sync.is_some() { body.child(remove(s, p)) } else { body });
    }
    let grant = s.prefs.saved_sync.filter(|_| !settings.once)?;
    if let Some(fault) = settings.fault {
        body = body.child(notice(s, fault, p));
    }
    if matches!(grant.mode, Mode::Saving | Mode::Removing) {
        let hint = s.tr(
            "A previous operation was interrupted. Remove the local credential before saving a new connection.",
            "上次操作未完成。保存新连接前，请先移除本机凭据。",
        );
        return Some(body.child(line(hint, 14., 440., p.muted).w_full().wrap()).child(remove(s, p)));
    }
    if matches!(settings.fault, Some(Fault::Pause | Fault::PauseVault | Fault::PauseLocal)) {
        let name = s.tr("Retry disabling automatic sync", "重试停用自动连接");
        body = body.child(
            button("sync-retry-pause", name, p)
                .w_full()
                .hover_fill(p.hover)
                .child(line(name, 14., 520., p.accent))
                .on_press(super::retry_pause),
        );
        if settings.unsafe_stop {
            return Some(body.child(remove(s, p)));
        }
    }
    let hint = s.tr(
        "Reconnect to the saved server to sync all notes and images. Changes and deletions merge both ways.",
        "重新连接已保存的服务器，双向同步全部笔记、图片及删除操作。",
    );
    let name = s.tr("Reconnect", "重新连接");
    body = body.child(line(hint, 14., 440., p.muted).w_full().wrap()).child(automatic(s, p)).child(
        button("sync-reconnect", name, p)
            .w_full()
            .fill(p.tint)
            .hover_fill(p.hover)
            .child(line(name, 15., 550., p.accent))
            .on_press(reconnect),
    );
    if settings.fault.is_some() {
        let once = s.tr("Connect for this session only", "仅本次连接");
        body =
            body.child(button("sync-once", once, p).w_full().hover_fill(p.hover).child(line(once, 14., 510., p.text)).on_press(temporary));
    }
    Some(body.child(remove(s, p)))
}
