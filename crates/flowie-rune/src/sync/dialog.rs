use flowie_doc::SyncPhase;
use rune::{Align, Autocapitalize, Autofill, Color, Cursor, El, EnterKeyHint, InputMode, ScrollSpec, Tx, col, row, text, text_input};

use super::{Issue, Session, close, lost, start, stop};
use crate::State;
use crate::styles::{Palette, font, icon};

pub(super) fn line(value: impl Into<String>, size: f32, weight: f32, ink: Color) -> El {
    text(value.into()).font(font(size, weight)).color(ink)
}

pub(super) fn button(key: &'static str, name: &'static str, p: Palette) -> El {
    row()
        .key(key)
        .role("button")
        .label(name)
        .center()
        .h(44.)
        .gap(8.)
        .radius(crate::styles::CONTROL_RADIUS)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .tab_always(true)
        .press_on_return()
        .focus_ring(2., -2., p.accent)
        .on_focus_change(move |_: &mut State, focused, tx| {
            if focused {
                tx.scroll_into_view(key);
            }
        })
}

fn field(input: El, key: &'static str, label: &'static str, p: Palette) -> El {
    let input = input
        .key(key)
        .label(label)
        .single_line()
        .spellcheck(false)
        .autofill(Autofill::Off)
        .autocorrect(false)
        .autocapitalize(Autocapitalize::None)
        .w_full()
        .h(46.)
        .px(12.)
        .align_y(Align::Center)
        .radius(crate::styles::CONTROL_RADIUS)
        .border(1., p.line)
        .fill(p.rail)
        .color(p.text)
        .caret(p.accent, p.tint)
        .focus_ring(1.5, -1., p.accent)
        .on_input_change(|s: &mut State, _: &mut Tx| s.sync.issue = None)
        .on_focus_change(move |_: &mut State, focused, tx| {
            if focused {
                tx.scroll_into_view(key);
            }
        });
    col().w_full().gap(6.).child(line(label, 14., 560., p.text)).child(input)
}

fn settings(s: &State, p: Palette) -> El {
    let server = text_input(&s.sync.server, font(16., 430.))
        .placeholder("https://sync.example.com", p.faint)
        .input_mode(InputMode::Url)
        .enter_key_hint(EnterKeyHint::Next)
        .on_edit_opt(|s: &mut State| (s.sync.visible && s.sync.review.is_none() && s.sync.session.is_none()).then_some(&mut s.sync.server))
        .on_submit(|_: &mut State, tx: &mut Tx| tx.focus("sync-token", false));
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    let server = server.secure();
    let token = text_input(&s.sync.token, font(16., 430.))
        .secure()
        .placeholder(s.tr("Paste your device token", "粘贴设备令牌"), p.faint)
        .enter_key_hint(EnterKeyHint::Done)
        .on_edit_opt(|s: &mut State| (s.sync.visible && s.sync.review.is_none() && s.sync.session.is_none()).then_some(&mut s.sync.token))
        .on_submit(|_: &mut State, tx: &mut Tx| tx.blur());
    let notice = s.tr(
        "Sync uploads all notes and images to this server. Edits and deletions merge both ways. Only connect to a server you trust.",
        "连接后，全部笔记和图片会上传至这台服务器。两端的修改和删除会相互同步。请只连接你信任的服务器。",
    );
    let form = col()
        .w_full()
        .gap(16.)
        .child(line(notice, 14., 430., p.muted).key("sync-notice").w_full().wrap())
        .child(field(server, "sync-server", s.tr("Server address", "服务器地址"), p))
        .child(field(token, "sync-token", s.tr("Device token", "设备令牌"), p));
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    let form = super::desktop::choices(s, form, p);
    let note = if let Some(issue) = s.sync.issue {
        let reason = match issue {
            Issue::Address => s.tr(
                "Use HTTPS or a loopback HTTP address. Remove credentials, queries and fragments from the URL.",
                "请使用 HTTPS 或本机回环 HTTP 地址，移除网址中的凭据、查询参数和片段。",
            ),
            Issue::Token => s.tr("Check the token for spaces or line breaks.", "请检查令牌是否含空格或换行。"),
            Issue::Storage => s.tr("Couldn't save local edits. Sync has not started.", "无法保存本地修改，同步未启动。"),
            Issue::Unavailable => s.tr("Sync is unavailable in this preview.", "当前预览无法同步。"),
            #[cfg(target_os = "android")]
            Issue::Trust => s.tr(
                "Android's trusted certificates are unavailable. Sync has not started.",
                "无法读取 Android 系统信任的证书，同步未启动。",
            ),
        };
        line(reason, 14., 470., p.danger).role("alert")
    } else {
        let hint = if cfg!(target_family = "wasm") {
            s.tr(
                "Your token stays in memory. Refreshing or closing this tab stops sync.",
                "令牌仅保存在内存中，刷新或关闭这个标签页后停止同步。",
            )
        } else {
            s.tr("Your token stays in memory. Sync ends when you quit.", "令牌仅保存在内存中，退出应用后停止同步。")
        };
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        let hint = if s.sync.desktop.remember {
            s.tr("The system credential store saves the server address and token.", "系统凭据存储将保管服务器地址和令牌。")
        } else {
            hint
        };
        line(hint, 13., 440., p.muted)
    };
    let name = s.tr("Start two-way sync", "开始双向同步");
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    let name = if s.sync.desktop.remember {
        s.tr("Save and start syncing", "保存并开始同步")
    } else if s.sync.desktop.fallback() {
        s.tr("Connect once", "仅本次连接")
    } else {
        name
    };
    let ink = if p.dark { p.rail } else { Color::WHITE };
    let ready = !s.sync.server.text.trim().is_empty() && !s.sync.token.text.trim().is_empty();
    let action = button("sync-start", name, p)
        .w_full()
        .fill(if ready { p.accent } else { p.selected })
        .hover_fill(p.accent.alpha(0.9))
        .press_fill(p.accent.alpha(0.8))
        .disabled(!ready)
        .on_press(start)
        .child(icon("refresh-cw", 16., if ready { ink } else { p.muted }))
        .child(line(name, 15., 580., if ready { ink } else { p.muted }));
    form.child(note.w_full().wrap()).child(action)
}

fn status(s: &State, session: &Session, p: Palette) -> El {
    let (symbol, title, ink, detail) = match session.driver.phase(&s.doc.ws) {
        SyncPhase::Synced => (
            "cloud-check",
            s.tr("Up to date", "已同步"),
            p.success,
            if cfg!(target_family = "wasm") {
                s.tr(
                    "Sync continues until you stop it, refresh, or close this tab.",
                    "关闭此窗口后仍会双向同步，直到手动停止、刷新或关闭这个标签页。",
                )
            } else {
                s.tr("Changes sync both ways until you stop or quit.", "关闭此窗口后仍会双向同步，直到手动停止或退出应用。")
            },
        ),
        SyncPhase::Syncing => (
            "refresh-cw",
            s.tr("Syncing…", "正在同步…"),
            p.accent,
            s.tr("You can close this window and continue editing.", "你可以关闭此窗口，继续编辑笔记。"),
        ),
        SyncPhase::Offline(_) => (
            "cloud-alert",
            s.tr("Offline · retrying", "连接失败，正在重试"),
            p.danger,
            s.tr("Check your connection. Stop sync to change the server or token.", "请检查网络。如需更改服务器或令牌，请先停止同步。"),
        ),
    };
    let name = s.tr("Stop syncing", "停止同步");
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    let server = s.sync.desktop.host.as_deref().unwrap_or("");
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    let server = s.sync.server.text.as_str();
    let body = col()
        .w_full()
        .gap(16.)
        .child(
            col()
                .key("sync-status")
                .role("status")
                .w_full()
                .padding(16.)
                .radius(crate::styles::MENU_RADIUS)
                .fill(p.rail)
                .gap(7.)
                .child(row().center_y().gap(9.).child(icon(symbol, 18., ink)).child(line(title, 16., 580., ink)))
                .child(line(server, 14., 440., p.muted).w_full().truncate()),
        )
        .child(line(detail, 14., 440., p.muted).w_full().wrap())
        .child(
            button("sync-stop", name, p)
                .w_full()
                .fill(p.danger.alpha(0.08))
                .hover_fill(p.danger.alpha(0.13))
                .press_fill(p.danger.alpha(0.19))
                .child(line(name, 15., 560., p.danger))
                .on_press(stop),
        );
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    let body = super::desktop::saved_status(s, p, body);
    body
}

fn connection(s: &State, p: Palette) -> El {
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    if let Some(panel) = super::desktop::panel(s, p) {
        return panel;
    }
    settings(s, p)
}

pub(crate) fn view(s: &State, p: Palette, width: f32, height: f32, narrow: bool) -> Option<El> {
    if !s.sync.visible {
        return None;
    }
    let reviewing = s.sync.review.is_some();
    let title = if reviewing { s.tr("Conflict copies", "冲突副本") } else { s.tr("Self-hosted sync", "自建服务器同步") };
    let edge = if narrow || height < 430. { 8. } else { 22. };
    let pad = if narrow { 16. } else { 22. };
    let leading = if reviewing {
        button("sync-copy-back", s.tr("Back", "返回"), p)
            .w(44.)
            .hover_fill(p.hover)
            .press_fill(p.selected)
            .child(icon("chevron-left", 18., p.muted))
            .on_press(lost::back)
    } else {
        icon("cloud", 20., p.accent)
    };
    let header = row()
        .w_full()
        .h(if reviewing && height < 310. { 46. } else { 60. })
        .center_y()
        .pl(if reviewing { 6. } else { pad })
        .pr(10.)
        .gap(9.)
        .child(leading)
        .child(line(title, 19., 620., p.text).role("heading").level(2).grow(1.).min_w(0.).truncate())
        .child(
            button("sync-close", s.tr("Close", "关闭"), p)
                .w(44.)
                .hover_fill(p.hover)
                .press_fill(p.selected)
                .child(icon("x", 17., p.muted))
                .on_press(close),
        );
    let mut panel = p
        .floating(col(), true)
        .key("sync-dialog")
        .role("dialog")
        .label(title)
        .w((width - 2. * edge).clamp(0., 488.))
        .max_h((height - 2. * edge).max(0.))
        .modal_tx(true, close)
        .child(header);
    if let Some(review) = &s.sync.review {
        panel = lost::view(s, review, p, panel, pad);
    } else {
        let mut body = match &s.sync.session {
            Some(session) => status(s, session, p),
            None => connection(s, p),
        };
        if let Some(entry) = lost::entry(s, p) {
            body = col().w_full().gap(12.).child(entry).child(body);
        }
        panel = panel
            .on_escape(close)
            .child(col().key("sync-scroll").w_full().shrink().min_h(0.).scroll(ScrollSpec::default()).child(body.px(pad).pt(2.).pb(pad)));
    }
    Some(col().key("sync-backdrop").pin(Some(0.), Some(0.), Some(0.), Some(0.)).center().padding(edge).fill(p.scrim()).child(panel))
}
