use super::*;
use crate::styles::font;
use crate::tests::{click, command, commit, empty, frame, key, window};
use flowie_editor::rich_edit::rich_toggle_wrap;
use rune::{Env, Ime, Key, Runtime, col, text_input};

fn selected(source: &str) -> State {
    let mut doc = flowie_doc::api::Outline::in_memory();
    doc.import_text(&format!("- {source}"), None).unwrap();
    let mut s = State::new(Default::default(), doc, false);
    let id = s.rows[0].id.clone();
    s.activate(&id, false);
    let edit = s.bind_field(&id, false).unwrap();
    edit.focused = true;
    edit.set_selection(0, edit.text.len());
    s
}

#[test]
fn centers_above_selection_flips_below_header_and_clamps_to_page() {
    let bounds = [200., 56., 760., 400.];
    let mid = position(bounds, [412., 192., 64., 24.]).unwrap();
    assert_eq!(mid, (444. - WIDTH * 0.5, 192. - OFFSET - HEIGHT));
    assert_eq!(position(bounds, [201., 56., 16., 26.]), Some((208., 90.)));
    assert_eq!(position(bounds, [945., 420., 15., 24.]).unwrap().0, 960. - WIDTH - OFFSET);
    for b in [[200., 32., 64., 24.], [201., 442., 14., 24.], [201., 94., 0., 24.], [f32::NAN, 95., 22., 22.]] {
        assert!(position(bounds, b).is_none());
    }
    for (available, expected) in [(430., WIDTH), (320., COMPACT), (210., TOOLS_ONLY)] {
        let pos = position([0., 24., available, 180.], [available - 13., 120., 50., 20.]).unwrap();
        assert_eq!(pos.0 + expected, available - OFFSET);
    }
    assert!(position([0., 24., 200., 180.], [130., 120., 50., 20.]).is_none());
}

#[test]
fn delayed_actions_reject_a_new_selection_new_content_or_replaced_input() {
    let mut s = selected("甲乙");
    let key = s.field_key.clone().unwrap();
    let before = Target::new(selection(&s).unwrap());
    assert!(before.current(&s));
    s.fields.get_mut(&key).unwrap().set_selection(0, "甲".len());
    assert!(!before.current(&s));
    let edit = s.fields.get_mut(&key).unwrap();
    edit.replace_text("甲丙");
    edit.set_selection(0, edit.text.len());
    assert!(!before.current(&s));
    let same_text = Target::new(selection(&s).unwrap());
    let mut replacement = TextEdit::new("甲丙");
    replacement.set_selection(0, replacement.text.len());
    s.fields.insert(key, replacement);
    assert!(!same_text.current(&s));
}

#[test]
fn guards_against_composition_multiple_items_and_transient_layers() {
    let mut s = selected("书写");
    let id = s.editing.clone().unwrap();
    assert!(selection(&s).is_some());
    s.selected.insert(id.clone());
    assert!(selection(&s).is_none());
    s.clear_selection();
    s.narrow.set(true);
    assert!(selection(&s).is_none());
    s.narrow.set(false);
    s.overlay.open(crate::overlays::Panel::Search, &mut Tx::default());
    assert!(selection(&s).is_none());
    s.overlay.close();
    s.bind_field(&id, false).unwrap().ime(&Ime::Preedit("shu".into(), None, vec![]));
    assert!(selection(&s).is_none());
    let edit = s.bind_field(&id, false).unwrap();
    edit.cancel_composition();
    edit.set_caret(0);
    assert!(selection(&s).is_none());
    let edit = s.bind_field(&id, false).unwrap();
    *edit = TextEdit::new("first\nsecond");
    edit.set_selection(0, edit.text.len());
    assert!(selection(&s).is_none());
}

#[test]
fn current_style_follows_the_document_engine() {
    let mut edit = TextEdit::new("***word***");
    edit.set_selection(3, 7);
    let styles = formats(&edit).unwrap();
    assert_eq!(styles.bold, FormatSlotState::new(true, true));
    assert_eq!(styles.italic, FormatSlotState::new(true, true));
    assert_eq!(styles.strikethrough, FormatSlotState::new(false, true));
    let mut math = TextEdit::new("$x^2$");
    math.set_selection(1, 4);
    // The GPUI rich editor normalizes an inner math selection to the
    // whole capsule. Style markers must never land in the formula.
    assert!(formats(&math).is_none());
    assert_eq!(rich_toggle_wrap(&math.text, 1..4, "*", "*").apply(&math.text), "*$x^2$*");
    let code = rich_toggle_wrap(&math.text, 1..4, "\u{60}", "\u{60}");
    assert!(code.range.is_empty() && code.insert.is_empty());
}

#[test]
fn link_button_keeps_styles_and_focus_in_reversed_chinese_text_and_notes() {
    let raw = "前 {red}**甲🌲乙**{/} 后";
    let prefix = raw.find('甲').unwrap();
    let start = raw[..prefix].encode_utf16().count() as u32;
    let end = start + "甲🌲乙".encode_utf16().count() as u32;
    for note in [false, true] {
        let mut s = empty();
        let id = s.doc.create(None, 0, raw).unwrap().focus.unwrap().id;
        s.doc.set_note(&id, raw).unwrap();
        s.refresh(true);
        let mut rt = window(s, (768., 690.));
        rt.update(|s, tx| s.focus(&id, note, Some((end, start)), tx));
        frame(&mut rt);
        let field = crate::edit::field(&id, note);
        let elements = rt.elements();
        let link = elements.iter().find(|e| e.key.as_deref() == Some("format-link")).unwrap();
        assert_eq!(link.label.as_deref(), Some("插入链接"));
        assert!(!link.disabled && !link.focusable);
        let [left, top, width, height] = elements.iter().find(|e| e.key.as_deref() == Some("format-bar")).unwrap().rect;
        assert!(left >= 0. && left + width <= 768.);
        let mut buttons = elements
            .iter()
            .filter(|e| e.role == "button" && e.key.as_deref().is_some_and(|key| key.starts_with("format-")))
            .collect::<Vec<_>>();
        buttons.sort_by(|a, b| a.rect[0].total_cmp(&b.rect[0]));
        assert!(buttons.len() >= 6);
        let mut right = left;
        for item in buttons {
            let [x, y, w, h] = item.rect;
            assert!(x >= right - 0.1 && x + w <= left + width + 0.1 && top <= y && y + h <= top + height, "{:?}", item.key);
            right = x + w;
        }
        click(&mut rt, "format-link");
        let inserted = raw.replace("甲🌲乙", "[甲🌲乙](https://)");
        assert_eq!(rt.state.raw(&id, note), Some(inserted.as_str()));
        assert_eq!(rt.state.raw(&id, !note), Some(raw));
        assert_eq!(rt.state.fields[&field].selected(), "https://");
        assert!(rt.elements().iter().any(|e| e.key.as_ref() == Some(&field) && e.focused));
        assert!(rt.find("format-bar").is_none());
        commit(&mut rt, "https://example.org/中文");
        key(&mut rt, Key::Enter);
        let updated = inserted.replace("https://", "https://example.org/中文");
        assert_eq!(rt.state.raw(&id, note), Some(updated.as_str()));
        assert_eq!(rt.state.rows.len(), 1);
        assert_eq!(rt.state.fields[&field].focus, updated.find("**{/}").unwrap());
        command(&mut rt, 'z');
        assert_eq!(rt.state.raw(&id, note), Some(inserted.as_str()));
        command(&mut rt, 'z');
        assert_eq!(rt.state.raw(&id, note), Some(raw));
    }
}

#[test]
fn link_cannot_be_nested_and_f2_still_edits_an_existing_url() {
    let raw = "前 [中文](https://example.org) 后";
    let mut s = empty();
    let id = s.doc.create(None, 0, raw).unwrap().focus.unwrap().id;
    s.refresh(true);
    let mut rt = window(s, (900., 690.));
    rt.update(|s, tx| s.focus(&id, false, Some((3, 5)), tx));
    frame(&mut rt);
    let link = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("format-link")).unwrap();
    assert!(link.disabled);
    let [left, top, w, h] = link.rect;
    let (x, y) = (left + w / 2., top + h / 2.);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frame(&mut rt);
    assert_eq!(rt.state.raw(&id, false), Some(raw));
    key(&mut rt, Key::Function(2));
    assert_eq!(rt.state.fields[&crate::edit::field(&id, false)].selected(), "https://example.org");
    assert!(rt.find("format-bar").is_none());
}

#[test]
fn link_slot_respects_existing_links_code_brackets_and_formula_source() {
    for (raw, selected, active) in [
        ("[中文](https://example.org)", "中文", true),
        ("[中文](https://example.org)", "文", true),
        ("`中文`", "中文", false),
        ("前 $x^2$ 后", "前 $x^2$", false),
        ("[甲]", "[甲]", false),
    ] {
        let mut text = TextEdit::new(raw);
        let i = raw.find(selected).unwrap();
        text.set_selection(i + selected.len(), i);
        let states = formats(&text).unwrap();
        assert_eq!(slot(TextFormat::Link, &states), FormatSlotState::new(active, false), "{raw}");
    }
    for (raw, selected) in [("未完 $x+", "x+"), ("**甲**", "**"), ("$x^2$", "x^2")] {
        let mut text = TextEdit::new(raw);
        let i = raw.find(selected).unwrap();
        text.set_selection(i, i + selected.len());
        assert!(formats(&text).is_none(), "{raw}");
    }
}

#[test]
fn all_buttons_keep_a_multibyte_selection_and_can_toggle_back() {
    fn scene(s: &State, cx: &mut Cx<State>) -> El {
        let id = s.editing.clone().unwrap();
        let key = s.field_key.as_ref().unwrap();
        let field = text_input(&s.fields[key], font(17., 430.))
            .key(key.clone())
            .label("Outline item")
            .w_full()
            .on_edit_opt(move |s: &mut State| s.bind_field(&id, false));
        let mut root = col().w_full().h_full().child(col().key("page-scroll").w_full().h_full().padding(112.).child(field));
        if let Some(bar) = view(s, cx, Palette::new(&s.prefs)) {
            root = root.child(bar);
        }
        root
    }
    const TEXT: &str = "编辑 😀";
    let mut rt = Runtime::new(selected(TEXT), scene, (840., 360.), Env::new(true, 1.));
    rt.window_focus(true);
    rt.frame(0.);
    let (x, y) = rt.find(rt.state.field_key.as_deref().unwrap()).unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    rt.key(rune::KeyEvent { key: rune::Key::Command('a'), mods: rune::Mods { cmd: true, ..Default::default() } });
    for (target, marker) in [("bold", "**"), ("italic", "*"), ("code", "\u{60}"), ("highlighter", "=="), ("strikethrough", "~~")] {
        for expected in [format!("{marker}{TEXT}{marker}"), TEXT.to_string()] {
            rt.frame(1. / 60.);
            rt.frame(1. / 60.);
            assert!(selection(&rt.state).is_some(), "field has a live text selection before {expected}");
            let (x, y) = rt.find(&format!("format-{target}")).unwrap_or_else(|| panic!("missing toolbar before {expected}"));
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.frame(1. / 60.);
            rt.pointer_up(x, y);
            rt.frame(1. / 60.);
            let edit = selection(&rt.state).unwrap();
            let (a, b) = edit.range();
            assert_eq!(&edit.text[a..b], TEXT);
            assert_eq!(edit.text, expected);
            assert_eq!(rt.state.rows[0].text, expected);
        }
    }
    rt.window_focus(false);
    rt.frame(1. / 60.);
    assert!(rt.find("format-bar").is_none());
}
