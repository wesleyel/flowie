use super::*;
use crate::tests::empty;
use serde_json::json;

fn call(s: &mut State, method: &str, p: Value) -> Result<String, String> {
    request(s, method, &p, images::Files::default(), &mut Tx::default()).and_then(Reply::into_text)
}

fn read(s: &mut State, params: Value) -> Value {
    serde_json::from_str(&call(s, "read", params).unwrap()).unwrap()
}

#[test]
fn access_is_explicit_local_and_checked_before_each_operation() {
    let mut s = empty();
    assert_eq!(s.prefs.agent.access, Access::Off);
    assert!(call(&mut s, "current", json!({})).is_err());
    s.prefs.agent.access = Access::ReadOnly;
    assert!(call(&mut s, "current", json!({})).unwrap().contains("Home"));
    let create = json!({"ops":[{"op":"create","markdown":"- Read me"}]});
    assert!(call(&mut s, "write", create.clone()).is_err());
    assert!(read(&mut s, json!({}))["rows"].as_array().unwrap().is_empty());
    s.prefs.agent.access = Access::ReadWrite;
    call(&mut s, "write", create).unwrap();
    assert_eq!(s.rows[0].text, "Read me");
    s.prefs.agent.access = Access::Off;
    assert!(call(&mut s, "read", json!({})).is_err());
}

fn notebook(text: &str) -> State {
    let mut s = empty();
    s.doc.import_text(text, None).unwrap();
    s.refresh(true);
    s.prefs.agent.access = Access::ReadWrite;
    s
}

fn write(s: &mut State, p: Value) -> Value {
    serde_json::from_str(&call(s, "write", p).unwrap()).unwrap()
}

#[test]
fn instructions_are_optional_bounded_and_follow_notebook_access() {
    let mut s = notebook("- Scratch");
    let old: Config = serde_json::from_value(json!({"access":"read-only","folder":null})).unwrap();
    assert!(old.instructions.is_empty());
    assert!(serde_json::to_value(old).unwrap().get("instructions").is_none());
    let read = |s: &mut State| call(s, "current", json!({})).unwrap();
    s.prefs.agent.instructions = " \n\t ".into();
    assert!(!read(&mut s).contains("User instructions:"));
    s.prefs.agent.instructions = format!("   {}hidden", "字🌿".repeat(mcp::MAX_AGENT_INSTRUCTIONS_CHARS / 2));
    let response = read(&mut s);
    let (_, tail) = response.split_once("User instructions:\n").unwrap();
    assert_eq!(tail.trim_end().chars().count(), mcp::MAX_AGENT_INSTRUCTIONS_CHARS);
    assert!(tail.ends_with("字🌿\n"));
    assert!(!response.contains("hidden"));
    s.prefs.agent.access = Access::Off;
    assert!(call(&mut s, "current", json!({})).is_err());
}

#[test]
fn current_reports_selected_subtrees_once_in_display_order() {
    let mut s = notebook("- Parent\n  - Child\n    - Deep\n- Other\n- Final");
    let ids: Vec<_> = s.rows.iter().map(|row| row.id.clone()).collect();
    let mut tx = Tx::default();
    for i in [4, 2, 1, 0] {
        s.select(&ids[i], false, &mut tx);
    }
    let result = call(&mut s, "current", json!({})).unwrap();
    assert!(result.contains("Selected bullets:"));
    assert!(result.find("Parent").unwrap() < result.find("Final").unwrap());
    for label in ["Child", "Deep", "Other"] {
        assert!(!result.contains(label), "{result}");
    }
    // A selected grandchild under an unselected branch is a root too.
    s.select(&ids[0], false, &mut tx);
    s.select(&ids[1], false, &mut tx);
    assert!(selected_roots(&s).eq([s.rows[2].node, s.rows[4].node]));
    s.selected.clear();
    s.selected.insert(ROOT.to_string());
    s.selected.insert("missing".to_string());
    let result = call(&mut s, "current", json!({})).unwrap();
    assert!(!result.contains("Selected bullets:"));
}

#[test]
fn current_deduplicates_mirror_children_after_resolving_visual_nesting() {
    let mut s = notebook("- Original\n  - Leaf\n");
    let source = s.rows[0].node;
    let leaf = s.rows[1].node;
    let tree = &mut s.doc.ws.tree;
    let mirror = tree.create_mirror(source, ROOT, 1).unwrap();
    tree.set_collapsed(mirror, false);
    s.doc.ws.commit_with_imports(None, None, None);
    s.refresh(true);
    assert_eq!(s.rows.len(), 4);
    assert!(s.rows[3].node.is_virtual());
    let mut tx = Tx::default();
    for i in [3, 1] {
        let id = s.rows[i].id.clone();
        s.select(&id, false, &mut tx);
    }
    assert!(selected_roots(&s).eq([leaf]));
    s.select_all_rows(&mut tx);
    assert!(selected_roots(&s).eq([source, mirror]));
    let result = call(&mut s, "current", json!({})).unwrap();
    assert!(!result.contains("Leaf"));
    assert_eq!(result.lines().filter(|line| line.starts_with("- ")).count(), 2);
}

#[test]
fn mixed_commands_are_one_undo_and_stale_or_failed_writes_leave_no_changes() {
    let mut s = notebook("- 原节点");
    let base = s.rows[0].id.clone();
    let initial = read(&mut s, json!({}));
    let request = json!({"if_revision":initial["revision"],"ops":[
        {"op":"create","markdown":"- 周报","key":"p"},
        {"op":"create","parent":"$p","markdown":"- 初稿","key":"c"},
        {"op":"update","id":"$c","text":"定稿"},
        {"op":"move","id":base,"after":"$c"},
        {"op":"complete","id":base}
    ]});
    let result = write(&mut s, request.clone());
    assert_eq!(result["changed"], 5);
    assert!(call(&mut s, "write", request).unwrap_err().contains("if_revision"));
    let page = s.rows[0].id.clone();
    let child = s.rows[1].id.clone();
    assert_eq!(s.rows[1].text, "定稿");
    assert!(s.rows[2].completed);
    let fail = json!({"ops":[
        {"op":"delete","ids":[base]},
        {"op":"update","id":child,"note":"不得保留"},
        {"op":"create","markdown":"- 不得保留"},
        {"op":"move","id":page,"parent":child}
    ]});
    assert!(call(&mut s, "write", fail).unwrap_err().contains("op 4"));
    assert_eq!(read(&mut s, json!({"depth":3}))["rows"].as_array().unwrap().len(), 3);
    assert!(s.doc.ws.tree.content(child.parse().unwrap()).note.is_empty());
    let mut tx = Tx::default();
    s.undo(&mut tx);
    assert_eq!(s.rows.len(), 1);
    assert_eq!(s.rows[0].id, base);
    assert!(!s.rows[0].completed);
    s.redo(&mut tx);
    assert_eq!(s.rows.len(), 3);
    assert_eq!(s.rows[1].text, "定稿");
}

#[test]
fn journal_outline_patch_and_home_move_round_trip_together() {
    let mut s = notebook("- 父\n  - 子");
    let child = s.rows[1].id.clone();
    let patch = format!("---\noutline-md: 1\nmode: patch\n---\n\n- [at:{child}] 已修改\n");
    let result = write(
        &mut s,
        json!({"ops":[
            {"op":"journal","date":"2024-02-29","markdown":"- 日志","key":"d"},
            {"op":"patch","markdown":patch},
            {"op":"move","ids":[child,"$d"],"parent":"home"}
        ]}),
    );
    assert_eq!(result["changed"], 3);
    assert_eq!(s.rows.last().unwrap().text, "日志");
    assert_eq!(s.doc.bullet(&child).unwrap().text, "已修改");
    s.undo(&mut Tx::default());
    assert_eq!(s.rows[1].text, "子");
    assert_eq!(s.rows.len(), 2);
}

#[test]
fn read_pages_and_alias_updates_keep_the_stored_identity() {
    let mut s = notebook("- 甲 #测试\n- 乙\n- 丙");
    let source = s.rows[0].id.clone();
    s.doc.mirror_to(std::slice::from_ref(&source), None).unwrap();
    s.refresh(true);
    let first = read(&mut s, json!({"fields":["text","url"],"limit":2,"expand":"none"}));
    assert_eq!(first["next_offset"], 2);
    assert_eq!(first["rows"][0]["url"], format!("flowie://node/{source}?expand=none"));
    assert!(call(&mut s, "read", json!({"offset":2})).is_err());
    let rest = read(&mut s, json!({"offset":2,"if_revision":first["revision"]}));
    assert_eq!(rest["rows"].as_array().unwrap().len(), 2);
    let mirror = s.rows.iter().find(|r| r.id != source && r.text == "甲 #测试").unwrap().id.clone();
    let conflict = json!({"ops":[{"op":"update","id":source,"note":"A"},{"op":"update","id":mirror,"text":"B"}]});
    assert!(call(&mut s, "write", conflict).is_err());
    assert!(s.doc.ws.tree.content(source.parse().unwrap()).note.is_empty());
    let change = write(&mut s, json!({"fields":["text"],"ops":[{"op":"update","id":mirror,"text":"同步内容"}]}));
    assert_eq!(change["rows"][0]["text"], "同步内容");
    assert_eq!(s.doc.bullet(&source).unwrap().text, "同步内容");
    assert_eq!(s.rows.iter().filter(|r| r.text == "同步内容").count(), 2);
    assert_eq!(s.tree.iter().filter(|item| item.title == "同步内容").count(), 2);
    assert!(call(&mut s, "read", json!({"offset":2,"if_revision":first["revision"]})).is_err());
}

#[test]
fn images_use_the_user_selected_directory_and_can_be_read_after_it_is_revoked() {
    use crate::storage::Storage;
    use std::{fs, sync::atomic::AtomicBool};
    let dir = tempfile::tempdir().unwrap();
    let (store, doc) = Storage::at(&dir.path().join("images.db")).unwrap();
    let mut s = State::new(store, doc, false);
    s.prefs.agent.access = Access::ReadWrite;
    let folder = dir.path().join("exchange");
    fs::create_dir(&folder).unwrap();
    let icon = include_bytes!("../../../../assets/icon.png");
    fs::write(dir.path().join("private.png"), icon).unwrap();
    fs::write(folder.join("sample.png"), icon).unwrap();
    let active = AtomicBool::new(true);
    let args = json!({"path":"sample.png","caption":"图像"});
    let paths = images::requested("attach_image", &args).unwrap();
    assert!(images::Source::new(&s).unwrap().prepare(paths.clone(), &active).is_err());
    s.prefs.agent.folder = Some(folder);
    assert!(images::Source::new(&s).unwrap().prepare(["../private.png".into()].into(), &active).is_err());
    let prepared = images::Source::new(&s).unwrap().prepare(paths, &active).unwrap();
    request(&mut s, "attach_image", &args, prepared, &mut Tx::default()).unwrap();
    assert_eq!(s.rows[0].text, "图像");
    s.prefs.agent.folder = None;
    s.prefs.agent.access = Access::ReadOnly;
    let (targets, opts) = images::targets(&s, &json!({"id":s.rows[0].id,"max_edge":128})).unwrap();
    let blocks = flowie_agent::image_codec::build_read_image_blocks(&targets, opts).unwrap();
    assert!(blocks.iter().any(|b| b["type"] == "image" && !b["data"].as_str().unwrap().is_empty()));
}

#[test]
fn mcp_preserves_a_live_caret_and_respects_preedit() {
    use crate::tests::{commit, frame, window};
    use rune::Ime;
    let mut rt = window(notebook("- 原文🌲\n- 另一个条目"), (980., 640.));
    let first = rt.state.rows[0].id.clone();
    let second = rt.state.rows[1].id.clone();
    rt.update(|s, tx| s.focus(&first, false, Some((1, 1)), tx));
    frame(&mut rt);
    let action = json!({"ops":[{"op":"update","id":second,"note":"远端"}]});
    rt.ime(Ime::Preedit("wen".into(), None, vec![]));
    frame(&mut rt);
    assert!(call(&mut rt.state, "write", action.clone()).is_err());
    assert!(call(&mut rt.state, "open", json!({"id":second})).is_err());
    commit(&mut rt, "文");
    write(&mut rt.state, action);
    assert_eq!(rt.state.editing.as_ref(), Some(&first));
    commit(&mut rt, "字");
    assert_eq!(rt.state.rows[0].text, "原文字文🌲");
    assert_eq!(rt.state.rows[1].note, "远端");
}
