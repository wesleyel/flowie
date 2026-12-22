use super::*;

use crate::{
    edit::field,
    tests::{click, command, commit, empty, frame, key, window},
};
use flowie_doc::api::TextFormat;
use rune::{Ime, Key};

fn edit(raw: &str, range: Range<usize>) -> (State, String) {
    let mut s = empty();
    let id = s.doc.create(None, 0, raw).unwrap().focus.unwrap().id;
    s.refresh(true);
    s.activate(&id, false);
    s.bind_field(&id, false).unwrap().set_selection(range.start, range.end);
    s.remember_input_caret();
    (s, id)
}

#[test]
fn selection_color_toggles_without_changing_highlight_or_reversed_selection() {
    let raw = "a ==甲🌲乙== b";
    let a = raw.find('🌲').unwrap();
    let b = a + "🌲".len();
    let (mut s, id) = edit(raw, a..b);
    s.bind_field(&id, false).unwrap().set_selection(b, a);
    let mut tx = Tx::default();
    let blue = ColorCommand::Set(Some(4));
    s.color_text(blue, None, &mut tx);
    let changed = "a ==甲{blue}🌲{/}乙== b";
    assert_eq!(s.raw(&id, false), Some(changed));
    let editor = &s.fields[&field(&id, false)];
    assert_eq!(editor.selected(), "🌲");
    assert!(editor.anchor > editor.focus);
    assert_eq!(Colors::for_field(editor).uniform(), Some(Some(4)));
    s.color_text(blue, None, &mut tx);
    assert_eq!(s.raw(&id, false), Some(raw));
    s.undo(&mut tx);
    assert_eq!(s.raw(&id, false), Some(changed));
    s.redo(&mut tx);
    assert_eq!(s.raw(&id, false), Some(raw));
}

#[test]
fn color_full_capsules_even_when_only_a_partial_label_is_selected() {
    for (capsule, selected) in [
        ("[访问地址](https://example.org/a)", "问地"),
        ("[内部链接](flowie:0000000000000000000000000000002a)", "部链"),
        ("`code`", "od"),
        ("$x^2$", "x"),
        ("\\*", "*"),
    ] {
        let raw = format!("前{capsule}后");
        let at = raw.find(selected).unwrap();
        let mut e = TextEdit::new(&raw);
        e.set_selection(at, at + selected.len());
        let range = target_range(&e);
        assert_eq!(&raw[range.clone()], capsule);
        let colored = markup::recolor(&raw, range, Some(0));
        assert_eq!(colored.text, format!("前{{red}}{capsule}{{/}}后"));
        assert_eq!(markup::plain_text(&colored.text), markup::plain_text(&raw));
    }
}

#[test]
fn cycle_at_a_caret_selects_the_whole_row_then_removes_gray() {
    let (mut s, id) = edit("一😀二", "一".len().."一".len());
    let mut tx = Tx::default();
    for name in markup::COLORS {
        s.color_text(ColorCommand::Cycle, None, &mut tx);
        assert_eq!(s.raw(&id, false).unwrap(), format!("{{{name}}}一😀二{{/}}"));
        assert!(s.editing.is_none() && s.selected.contains(&id));
    }
    s.color_text(ColorCommand::Cycle, None, &mut tx);
    assert_eq!(s.raw(&id, false), Some("一😀二"));
    let revision = s.doc.ws.tree.revision();
    s.color_text(ColorCommand::Set(None), None, &mut tx);
    s.color_text(ColorCommand::Set(Some(u8::MAX)), None, &mut tx);
    assert_eq!(s.doc.ws.tree.revision(), revision);
}

#[test]
fn code_is_literal_while_its_note_and_a_page_title_keep_their_caret() {
    let mut s = empty();
    let source = "fn main() {}";
    let id = s.doc.create(None, 0, source).unwrap().focus.unwrap().id;
    s.doc.set_kind(&id, "code").unwrap();
    s.doc.set_note(&id, "甲乙").unwrap();
    s.refresh(true);
    let mut tx = Tx::default();
    s.focus(&id, false, Some((0, 4)), &mut tx);
    s.color_text(ColorCommand::Cycle, None, &mut tx);
    assert_eq!(s.raw(&id, false), Some(source));
    s.focus(&id, true, Some((1, 1)), &mut tx);
    s.color_text(ColorCommand::Cycle, None, &mut tx);
    assert_eq!(s.raw(&id, true), Some("{red}甲乙{/}"));
    assert_eq!(s.fields[&field(&id, true)].focus, "{red}甲".len());
    assert!(s.note_mode && s.selected.is_empty());
    let (mut s, id) = edit("Title", 2..2);
    s.go(Some(id.clone()), &mut tx);
    s.focus(&id, false, Some((2, 2)), &mut tx);
    s.color_text(ColorCommand::Set(Some(3)), None, &mut tx);
    assert_eq!(s.raw(&id, false), Some("{green}Title{/}"));
    assert_eq!(s.fields[&field(&id, false)].focus, "{green}Ti".len());
    assert!(s.selected.is_empty());
}

#[test]
fn block_cycle_uses_visible_order_deduplicates_mirrors_and_skips_code_and_children() {
    let mut s = empty();
    let tree = &mut s.doc.ws.tree;
    let first = tree.create_at(ROOT, 0, "{blue}one{/}");
    let nested = tree.create_at(first, 0, "child");
    let other = tree.create_at(ROOT, 1, "two");
    let code = tree.create_at(ROOT, 2, "raw");
    tree.set_kind(code, BlockKind::Code);
    let mirror = tree.create_mirror(first, ROOT, 3).unwrap();
    s.doc.ws.commit_with_imports(None, None, None);
    s.refresh(true);
    let mut tx = Tx::default();
    s.select_all_rows(&mut tx);
    let selected = s.selected.clone();
    s.color_text(ColorCommand::Cycle, None, &mut tx);
    assert_eq!(s.selected, selected);
    for id in [first, mirror] {
        assert_eq!(s.raw(&id.to_string(), false), Some("{purple}one{/}"));
    }
    assert_eq!(s.raw(&other.to_string(), false), Some("{purple}two{/}"));
    assert_eq!(s.raw(&nested.to_string(), false), Some("child"));
    assert_eq!(s.raw(&code.to_string(), false), Some("raw"));
    s.undo(&mut tx);
    assert_eq!(s.raw(&first.to_string(), false), Some("{blue}one{/}"));
    assert_eq!(s.raw(&other.to_string(), false), Some("two"));
}

#[test]
fn selection_bar_preserves_focus_and_can_color_cycle_and_reset_a_highlight() {
    let raw = "前 ==选中😀== 后";
    let (mut s, id) = edit(raw, 0..0);
    s.prefs.sidebar = false;
    let mut rt = window(s, (1050., 720.));
    rt.update(|s, tx| s.focus(&id, false, Some((4, 8)), tx));
    frame(&mut rt);
    let key = field(&id, false);
    for (button, expected) in [
        ("format-color-blue", "前 {blue}==选中😀=={/} 后"),
        ("format-color-cycle", "前 {purple}==选中😀=={/} 后"),
        ("format-color-none", raw),
    ] {
        click(&mut rt, button);
        assert_eq!(rt.state.raw(&id, false), Some(expected));
        assert!(rt.elements().iter().any(|item| item.focused && item.key.as_ref() == Some(&key)));
    }
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&id, false), Some("前 {purple}==选中😀=={/} 后"));
}

#[test]
fn ime_and_explicit_url_or_alias_editing_reject_style_commands() {
    let raw = "[标题](https://example.org) [别名](flowie:0000000000000000000000000000002a)";
    for target in ["https://example.org", "别名"] {
        let at = raw.find(target).unwrap();
        let (mut s, id) = edit(raw, at..at + target.len());
        let mut tx = Tx::default();
        assert!(!s.can_color_text(None));
        s.color_text(ColorCommand::Cycle, None, &mut tx);
        s.format(TextFormat::Highlight, &mut tx);
        assert_eq!(s.raw(&id, false), Some(raw));
        assert!(!s.can_color_text(Some(std::slice::from_ref(&id))));
    }
    let (mut s, id) = edit("甲乙", 0.."甲".len());
    s.bind_field(&id, false).unwrap().ime(&Ime::Preedit("xin".into(), None, vec![]));
    s.color_text(ColorCommand::Cycle, None, &mut Tx::default());
    assert!(s.fields[&field(&id, false)].is_composing());
    assert_eq!(s.raw(&id, false), Some("甲乙"));
}

#[test]
fn slash_color_inserts_an_empty_pair_at_the_cursor_then_keeps_the_wrapped_text() {
    for (query, color) in [("/red", "red"), ("、紫色", "purple"), ("/grey", "gray")] {
        let (s, id) = edit("前😀 后", 0..0);
        let mut rt = window(s, (360., 710.));
        rt.update(|s, tx| s.focus(&id, false, Some((4, 4)), tx));
        frame(&mut rt);
        commit(&mut rt, query);
        key(&mut rt, Key::Enter);
        let open = format!("前😀 {{{color}}}");
        assert_eq!(rt.state.raw(&id, false).unwrap(), format!("{open}{{/}}后"));
        assert_eq!(rt.state.fields[&field(&id, false)].focus, open.len());
        commit(&mut rt, "新");
        assert_eq!(rt.state.raw(&id, false).unwrap(), format!("{open}新{{/}}后"));
    }
}

#[test]
fn compact_format_menu_colors_the_text_selection_and_keeps_touch_targets_separate() {
    use rune::TouchPhase;
    let (mut s, id) = edit("甲😀乙", 0..0);
    s.prefs.sidebar = false;
    let mut rt = window(s, (320., 760.));
    rt.update(|s, tx| s.focus(&id, false, Some((1, 3)), tx));
    frame(&mut rt);
    for (i, key) in [format!("row-more-{id}"), "row-format".into(), "row-color-green".into()].iter().enumerate() {
        rt.settle_all();
        frame(&mut rt);
        if i == 2 {
            let boxes = rt
                .elements()
                .into_iter()
                .filter(|item| item.key.as_deref().is_some_and(|k| k.starts_with("row-color-")))
                .map(|item| item.rect)
                .collect::<Vec<_>>();
            assert_eq!(boxes.len(), 9);
            for (index, &[x, y, w, h]) in boxes.iter().enumerate() {
                assert!(x >= 0. && x + w <= 320.1 && w >= 44. && h >= 44., "{x} {y} {w} {h}");
                for &[x2, y2, w2, h2] in &boxes[..index] {
                    assert!(x + w <= x2 + 0.1 || x2 + w2 <= x + 0.1 || y + h <= y2 + 0.1 || y2 + h2 <= y + 0.1);
                }
            }
        }
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
        rt.touch(1, TouchPhase::Started, x, y, i as f64 + 1.);
        frame(&mut rt);
        rt.touch(1, TouchPhase::Ended, x, y, i as f64 + 1.1);
        frame(&mut rt);
    }
    assert_eq!(rt.state.raw(&id, false), Some("甲{green}😀{/}乙"));
    assert_eq!(rt.state.fields[&field(&id, false)].selected(), "😀");
}

#[test]
fn cycle_order_matches_authored_colors() {
    for (i, &name) in markup::COLORS.iter().enumerate() {
        let action = ColorCommand::ALL[i + 1];
        assert_eq!(action.info().0, format!("color-{name}"));
        assert_eq!(action, ColorCommand::Set(Some(i as u8)));
    }
}
