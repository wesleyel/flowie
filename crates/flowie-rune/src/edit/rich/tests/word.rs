use super::{Ime, Key, ROOT, Window, command, commit, empty, frame, key, line, window};
use crate::tests::stroke;
use rune::{KeyPlatform, Mods};

fn marked(text: &str) -> (String, u32) {
    let (before, after) = text.split_once('|').unwrap();
    (format!("{before}{after}"), before.encode_utf16().count() as u32)
}

fn check(rt: &Window, expected: &str) {
    let (text, caret) = marked(expected);
    assert_eq!(rt.state.rows[0].text.as_str(), text, "{expected}");
    let focus = rt.state.current_focus().unwrap();
    assert_eq!((focus.start, focus.end), (caret, caret), "{expected}");
}

#[test]
fn deleting_across_nested_style_edges_keeps_the_active_format_and_replays_both_carets() {
    let cases = [
        ("{red}a{/} **|bold**", Key::Backspace, "**|bold**"),
        ("{red}a **|bold**{/}", Key::Backspace, "{red}**|bold**{/}"),
        ("**bold|** {red}a{/}", Key::Delete, "**bold|**"),
        ("{red}**bold|** a{/}", Key::Delete, "{red}**bold|**{/}"),
        ("词语 {red}**|加粗**{/}", Key::Backspace, "{red}**|加粗**{/}"),
        ("{red}**加粗|**{/} 词语", Key::Delete, "{red}**加粗|**{/}"),
    ];
    for (platform, mods) in
        [(KeyPlatform::Windows, Mods::CMD | Mods::CTRL), (KeyPlatform::Linux, Mods::CTRL), (KeyPlatform::Mac, Mods::ALT)]
    {
        for (before, event, after) in &cases {
            let (text, at) = marked(before);
            let mut rt = line(&text, "bullet", (at, at));
            rt.set_key_platform(platform);
            stroke(&mut rt, event.clone(), mods);
            check(&rt, after);
            rt.update(|s, tx| s.undo(tx));
            frame(&mut rt);
            check(&rt, before);
            rt.update(|s, tx| s.redo(tx));
            frame(&mut rt);
            check(&rt, after);
            commit(&mut rt, "新🌲");
            check(&rt, &after.replace('|', "新🌲|"));
        }
    }
}

#[test]
fn folded_word_stops_skip_color_names_and_urls_and_do_not_split_graphemes() {
    for (before, event, after) in [
        ("foo {red}bar{/}|", Key::Backspace, "foo |"),
        ("foo {red}one two{/}|", Key::Backspace, "foo {red}one {/}|"),
        ("|{red}bar{/} foo", Key::Delete, "| foo"),
        ("|{red}one two{/} foo", Key::Delete, "|{red} two{/} foo"),
        ("**甲 e\u{301}中**|", Key::Backspace, "**甲 **|"),
        ("**甲**👩‍💻 |乙", Key::Backspace, "|乙"),
        ("前 [文 档](https://example.org)| 后", Key::Backspace, "前 | 后"),
        ("前 |[别名](flowie:0000000000000000000000000000002a) 后", Key::Delete, "前 | 后"),
        ("**甲** $x+1$|", Key::Backspace, "**甲** |"),
    ] {
        let (raw, at) = marked(before);
        let mut rt = line(&raw, "bullet", (at, at));
        rt.set_key_platform(KeyPlatform::Windows);
        stroke(&mut rt, event, Mods::CMD | Mods::CTRL);
        check(&rt, after);
        command(&mut rt, 'z');
        check(&rt, before);
    }
}

#[test]
fn visual_edges_and_preedit_do_not_delete_hidden_syntax_or_join_items() {
    for (before, event) in [("{red}**|开头**{/}", Key::Backspace), ("{red}**末尾|**{/}", Key::Delete)] {
        let (raw, at) = marked(before);
        let mut rt = line(&raw, "bullet", (at, at));
        rt.set_key_platform(KeyPlatform::Mac);
        let revision = rt.state.doc.ws.tree.revision();
        stroke(&mut rt, event, Mods::ALT);
        check(&rt, before);
        assert_eq!(rt.state.doc.ws.tree.revision(), revision);
    }
    let mut rt = line("a **bold**", "bullet", (4, 4));
    rt.set_key_platform(KeyPlatform::Windows);
    rt.ime(Ime::Preedit("xin".into(), None, vec![]));
    frame(&mut rt);
    for event in [Key::Backspace, Key::Delete] {
        stroke(&mut rt, event, Mods::CMD | Mods::CTRL);
        assert_eq!(rt.state.rows[0].text, "a **bold**");
    }
    commit(&mut rt, "新");
    check(&rt, "a **新|bold**");
}

#[test]
fn native_selection_code_and_explicit_link_source_keep_literal_word_edits() {
    let ctrl = Mods::CMD | Mods::CTRL;
    let mut rt = line("a **one two**", "bullet", (4, 11));
    rt.set_key_platform(KeyPlatform::Windows);
    stroke(&mut rt, Key::Backspace, ctrl);
    check(&rt, "a |");

    let mut rt = line("a **bold**", "code", (4, 4));
    rt.set_key_platform(KeyPlatform::Windows);
    stroke(&mut rt, Key::Backspace, ctrl);
    check(&rt, "a |bold**");

    let mut rt = line("[文](https://example.org/leaf)", "bullet", (1, 1));
    rt.set_key_platform(KeyPlatform::Windows);
    key(&mut rt, Key::Function(2));
    key(&mut rt, Key::Right);
    stroke(&mut rt, Key::Backspace, ctrl);
    check(&rt, "[文](https://example.org/|)");
}

#[test]
fn word_delete_in_a_mirrored_code_note_retains_the_occurrence_on_undo() {
    let mut s = empty();
    let id = s.doc.create(None, 0, "code").unwrap().focus.unwrap().id;
    s.doc.set_kind(&id, "code").unwrap();
    let (note, at) = marked("词语 **|内容**");
    s.doc.set_note(&id, &note).unwrap();
    let mirror = s.doc.ws.tree.create_mirror(id.parse().unwrap(), ROOT, 1).unwrap().to_string();
    s.doc.ws.commit_with_imports(None, None, None);
    s.refresh(true);
    let mut rt = window(s, (1000., 730.));
    rt.set_key_platform(KeyPlatform::Windows);
    rt.update(|s, tx| s.focus(&mirror, true, Some((at, at)), tx));
    frame(&mut rt);
    stroke(&mut rt, Key::Backspace, Mods::CMD | Mods::CTRL);
    assert_eq!(rt.state.raw(&id, true), Some("**内容**"));
    assert_eq!(rt.state.raw(&mirror, true), Some("**内容**"));
    assert_eq!(rt.state.current_focus().unwrap().start, 2);
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&id, true), Some(note.as_str()));
    assert_eq!(rt.state.current_focus().unwrap().start, at);
    assert_eq!(rt.state.editing.as_deref(), Some(mirror.as_str()));
    assert!(rt.state.note_mode);
}
