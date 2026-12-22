//! Local desktop integration. Copying a launch command and choosing an
//! optional image source never change the notebook's access level.
use super::{El, Palette, State, clickable, col, el, icon, icon_button, label, radio, radio_group, row, rule};
use crate::agent::Access;
use rune::{FileDialogOptions, LiveRegion, Tx};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub(in crate::overlays) mod instructions;

#[derive(Default)]
pub(in crate::overlays) enum Feedback {
    #[default]
    Idle,
    Pending(Arc<()>),
    Copied,
    CopyFailed,
    FolderFailed,
    StartFailed,
}

impl Feedback {
    // Opening a different panel (including a new instance of Settings) resets
    // this token. A stale picker or clipboard callback cannot update that panel.
    fn begin(&mut self) -> Arc<()> {
        let request = Arc::new(());
        *self = Self::Pending(request.clone());
        request
    }

    fn current(&self, request: &Arc<()>) -> bool {
        matches!(self, Self::Pending(pending) if Arc::ptr_eq(pending, request))
    }
}

fn configure(s: &mut State, access: Access, folder: Option<PathBuf>) {
    crate::agent::configure(s, access, folder);
    s.overlay.mcp_feedback = if s.prefs.agent.access == access { Feedback::Idle } else { Feedback::StartFailed };
}

fn notebook(s: &State) -> Option<&Path> {
    if s.blocked || s.doc.ws.writer.is_none() {
        return None;
    }
    s.store.database.as_deref()
}

fn configuration(db: &Path) -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let db = std::path::absolute(db).ok()?;
    let config = serde_json::json!({
        "mcpServers": {
            "flowie-rune": {
                "command": exe.to_str()?,
                "args": ["mcp"],
                "env": { "FLOWIE_RUNE_DB": db.to_str()? }
            }
        }
    });
    serde_json::to_string_pretty(&config).ok()
}

fn copy(s: &mut State, tx: &mut Tx) {
    let Some(db) = notebook(s) else { return };
    let Some(config) = configuration(db) else {
        s.overlay.mcp_feedback = Feedback::CopyFailed;
        return;
    };
    let request = s.overlay.mcp_feedback.begin();
    tx.copy_then(config, move |s: &mut State, result, _| {
        if s.overlay.mcp_feedback.current(&request) {
            s.overlay.mcp_feedback = if result.is_ok() { Feedback::Copied } else { Feedback::CopyFailed };
        }
    });
}

fn choose_folder(s: &mut State, tx: &mut Tx) {
    if notebook(s).is_none() {
        return;
    }
    let instance = s.doc.ws.tree.instance_id();
    let previous = s.prefs.agent.clone();
    let mut options = FileDialogOptions::new().add_to_recent(false);
    options.title = s.tr("Choose a folder for MCP image imports", "选择 MCP 可导入图片的文件夹").into();
    options.directory = previous.folder.clone();
    let request = s.overlay.mcp_feedback.begin();
    tx.open_folder(options, move |s: &mut State, result, _| {
        if !s.overlay.mcp_feedback.current(&request) {
            return;
        }
        s.overlay.mcp_feedback = Feedback::Idle;
        if notebook(s).is_none()
            || instance != s.doc.ws.tree.instance_id()
            || previous.access != s.prefs.agent.access
            || previous.folder != s.prefs.agent.folder
        {
            return;
        }
        match result {
            Ok(None) => {}
            Ok(Some(path)) if path.is_absolute() && path.to_str().is_some() && path.is_dir() => {
                if previous.folder.as_deref() != Some(&path) {
                    configure(s, previous.access, Some(path));
                }
            }
            _ => s.overlay.mcp_feedback = Feedback::FolderFailed,
        }
    });
}

fn access(s: &State, p: Palette, narrow: bool) -> El {
    let mut group = radio_group("mcp-access", s.tr("Local MCP access", "本机 MCP 访问权限"))
        .w_full()
        .radius(crate::styles::MENU_RADIUS)
        .padding(3.)
        .fill(p.hover);
    for (key, mode, name, width) in [
        ("mcp-off", Access::Off, s.tr("Off", "关闭"), 0.7),
        ("mcp-read", Access::ReadOnly, s.tr("Read only", "只读"), 1.0),
        ("mcp-write", Access::ReadWrite, s.tr("Read & write", "读写"), 1.3),
    ] {
        let selected = mode == s.prefs.agent.access;
        let segment = el()
            .key(key)
            .center()
            .w(0.)
            .min_w(0.)
            .grow(if s.prefs.zh { 1. } else { width })
            .h(if narrow { 44. } else { 34. })
            .radius(crate::styles::CONTROL_RADIUS);
        let mut choice = radio(segment, name, selected, p);
        if selected {
            choice = choice.fill(p.paper).hover_fill(p.paper);
        }
        group = group.child(choice.child(label(name, 13., 510., if selected { p.text } else { p.muted }).truncate()).on_press(
            move |s: &mut State| {
                if notebook(s).is_some() && mode != s.prefs.agent.access {
                    let folder = s.prefs.agent.folder.clone();
                    configure(s, mode, folder);
                }
            },
        ));
    }
    group
}

fn folder(s: &State, p: Palette, narrow: bool) -> El {
    let mut line = row().w_full().center_y().gap(4.);
    let choose = s.tr("Choose image folder", "选择图片文件夹");
    let (name, title) = match &s.prefs.agent.folder {
        Some(path) => (path.display().to_string(), s.tr("Change image folder", "更改图片文件夹")),
        None => (choose.to_owned(), choose),
    };
    let button = row()
        .key("mcp-folder")
        .role("button")
        .label(title)
        .help(name.clone())
        .h(if narrow { 44. } else { 34. })
        .grow(1.)
        .w(0.)
        .min_w(0.)
        .px(6.)
        .center_y()
        .gap(8.)
        .radius(crate::styles::CONTROL_RADIUS);
    line = line.child(
        clickable(button, p)
            .child(icon("folder-input", 16., p.muted))
            .child(label(name, 14., 460., p.text).grow(1.).min_w(0.).truncate())
            .on_press(choose_folder),
    );
    if s.prefs.agent.folder.is_some() {
        line = line.child(icon_button("mcp-clear", s.tr("Clear image folder", "清除图片文件夹"), "x", p, narrow).on_press(
            |s: &mut State, tx: &mut Tx| {
                if notebook(s).is_some() {
                    let mode = s.prefs.agent.access;
                    configure(s, mode, None);
                    tx.focus("mcp-folder", true);
                }
            },
        ));
    }
    line
}

pub(super) fn section(s: &State, p: Palette, narrow: bool) -> El {
    let section = col().key("mcp-settings").w_full().gap(6.).child(rule(p).my(6.));
    let heading = label(s.tr("Local MCP", "本机 MCP"), 15., 510., p.text).role("heading").level(3).pl(4.);
    let note = |value: &'static str| label(value, 13., 410., p.muted).w_full().px(4.).wrap_anywhere();
    if notebook(s).is_none() {
        return section.child(heading).child(note(s.tr("Open a local notebook to use MCP.", "打开本地笔记库后可使用 MCP。")));
    }
    let title = s.tr("Copy MCP configuration (JSON)", "复制 MCP 配置（JSON）");
    let h = if narrow { 44. } else { 34. };
    let button =
        row().key("mcp-copy").role("button").label(title).help(title).radius(crate::styles::CONTROL_RADIUS).center_y().gap(5.).px(6.).h(h);
    let (glyph, caption, ink) = match s.overlay.mcp_feedback {
        Feedback::Copied => ("check", s.tr("Copied", "已复制"), p.success),
        Feedback::CopyFailed => ("copy", s.tr("Copy failed", "复制失败"), p.danger),
        _ => ("copy", s.tr("Copy JSON", "复制配置"), p.accent),
    };
    let copy = clickable(button, p)
        .child(icon(glyph, 15., ink))
        .child(label(caption, 13., 500., ink).role("status").live_region(LiveRegion::Polite))
        .on_press(copy);
    let error = match s.overlay.mcp_feedback {
        Feedback::FolderFailed => Some(s.tr("Couldn’t open the image folder.", "无法打开图片文件夹。")),
        Feedback::StartFailed => Some(s.tr("Couldn’t start MCP. Access remains off.", "无法启动 MCP，访问权限仍处于关闭状态。")),
        _ => None,
    };
    section
        .child(row().w_full().center_y().child(heading.grow(1.).truncate()).child(copy))
        .child(note(s.tr(
            "When allowed, local MCP clients can read this entire notebook and its images while Rune is open. Read & write also allows edits and deletions.",
            "开启后，本机 MCP 客户端可在 Rune 运行时读取整个笔记库和已有图片。读写权限还允许修改和删除条目。",
        )))
        .child(access(s, p, narrow))
        .child(folder(s, p, narrow))
        .children(error.map(|value| note(value).color(p.danger).role("alert").live_region(LiveRegion::Assertive)))
        .child(note(s.tr(
            "Read & write can import images from this folder and its subfolders.",
            "读写模式可从所选文件夹及其子目录导入图片。",
        )))
        .child(instructions::control(s, p, narrow))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        overlays::Panel,
        storage::Storage,
        tests::{Window, click, empty, frame, key},
    };
    use rune::{Cx, Env, FileDialogKind, Key, Runtime};

    fn settings(mut s: State) -> Window {
        fn view(s: &State, _: &mut Cx<State>) -> El {
            col().w_full().h_full().px(18.).child(section(s, Palette::new(&s.prefs), true))
        }
        // No app handle, desktop host or clipboard provider. All permissions are
        // persisted only in a temporary notebook, with no listener to connect to.
        assert!(s.app_handle.is_none());
        s.overlay.open(Panel::Appearance, &mut Tx::default());
        let mut rt = Runtime::new(s, view, (304., 460.), Env::new(true, 1.));
        rt.set_strict_keys(true);
        rt.window_focus(true);
        frame(&mut rt);
        rt
    }

    #[test]
    fn sample_or_blocked_notebooks_cannot_offer_or_copy_access() {
        for blocked in [false, true] {
            let mut s = empty();
            s.blocked = blocked;
            let mut rt = settings(s);
            assert!(rt.find("mcp-settings").is_some());
            for key in ["mcp-write", "mcp-read", "mcp-folder", "mcp-copy"] {
                assert!(rt.find(key).is_none());
            }
            rt.update(copy);
            rt.update(choose_folder);
            assert!(rt.take_copy_request().is_none() && rt.file_dialog().is_none());
            assert_eq!(rt.state.prefs.agent.access, Access::Off);
        }
    }

    #[test]
    fn copying_json_targets_this_notebook_without_granting_access() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("笔记 本.sqlite");
        let (store, doc) = Storage::at(&db).unwrap();
        let mut s = State::new(store, doc, false);
        s.prefs.zh = true;
        let mut rt = settings(s);
        click(&mut rt, "mcp-copy");
        let request = rt.take_copy_request().unwrap();
        let config: serde_json::Value = serde_json::from_str(request.content().text()).unwrap();
        assert_eq!(
            config,
            serde_json::json!({
                "mcpServers": {
                    "flowie-rune": {
                        "command": std::env::current_exe().unwrap(),
                        "args": ["mcp"],
                        "env": {"FLOWIE_RUNE_DB": std::path::absolute(&db).unwrap()}
                    }
                }
            })
        );
        assert!(matches!(rt.state.overlay.mcp_feedback, Feedback::Pending(_)));
        assert!(rt.complete_copy(request.id().unwrap(), Ok(())));
        frame(&mut rt);
        assert!(matches!(rt.state.overlay.mcp_feedback, Feedback::Copied));
        click(&mut rt, "mcp-copy");
        let retry = rt.take_copy_request().unwrap().id().unwrap();
        assert!(rt.complete_copy(retry, Err(rune::CopyError::Failed("denied".into()))));
        frame(&mut rt);
        assert!(matches!(rt.state.overlay.mcp_feedback, Feedback::CopyFailed));

        click(&mut rt, "mcp-copy");
        let delayed = rt.take_copy_request().unwrap().id().unwrap();
        rt.update(|s, tx| {
            s.overlay.close();
            s.overlay.open(Panel::Appearance, tx);
        });
        assert!(rt.complete_copy(delayed, Ok(())));
        frame(&mut rt);
        assert!(matches!(rt.state.overlay.mcp_feedback, Feedback::Idle));
        assert_eq!(rt.state.prefs.agent.access, Access::Off);
    }

    #[test]
    fn narrow_dark_settings_keep_access_and_folder_independent() {
        let dir = tempfile::tempdir().unwrap();
        let (store, doc) = Storage::at(&dir.path().join("notes.sqlite")).unwrap();
        let mut s = State::new(store, doc, false);
        s.prefs.zh = false;
        s.prefs.dark = true;
        let mut rt = settings(s);
        rt.update(|_, tx| tx.focus("mcp-read", true));
        frame(&mut rt);
        key(&mut rt, Key::Enter);
        assert_eq!(rt.state.store.prefs().agent.access, Access::ReadOnly);
        click(&mut rt, "mcp-write");
        assert_eq!(rt.state.prefs.agent.access, Access::ReadWrite);

        click(&mut rt, "mcp-folder");
        assert_eq!(rt.file_dialog().map(|(kind, opts)| (kind, opts.add_to_recent)), Some((FileDialogKind::Folder, false)));
        rt.resolve_file_dialog(None).unwrap();
        frame(&mut rt);
        assert!(rt.state.prefs.agent.folder.is_none());
        click(&mut rt, "mcp-folder");
        rt.update(|s, _| configure(s, Access::Off, None));
        rt.resolve_file_dialog(Some(dir.path().to_owned())).unwrap();
        frame(&mut rt);
        assert!(rt.state.prefs.agent.folder.is_none());

        click(&mut rt, "mcp-folder");
        rt.resolve_file_dialog(Some(dir.path().to_owned())).unwrap();
        frame(&mut rt);
        assert_eq!(rt.state.store.prefs().agent.folder.as_deref(), Some(dir.path()));
        assert_eq!(rt.state.prefs.agent.access, Access::Off);
        click(&mut rt, "mcp-clear");
        assert!(rt.state.store.prefs().agent.folder.is_none());
        assert_eq!(rt.state.prefs.agent.access, Access::Off);
        assert!(rt.state.app_handle.is_none());
        assert!(rt.state.error.is_none(), "{:?}", rt.state.error);
    }
}
