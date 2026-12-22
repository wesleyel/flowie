//! Actual shaped inline children, IME and key dispatch in the application view.
use super::{field, session::INPUT};
use crate::tests::{Window, click, command, commit, empty, frame, key, stroke, window};
use rune::{CloseResponse, Ime, Key, Mods, QuitResponse};

fn setup(raw: &str, width: f32) -> (Window, String) {
    let mut s = empty();
    let id = s.doc.create(None, u32::MAX, raw).unwrap().focus.unwrap().id;
    s.refresh(true);
    (window(s, (width, 460.)), id)
}

fn rect(rt: &Window, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| !e.exiting && e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("missing {key}")).rect
}

#[test]
fn web_leave_prompt_tracks_preedit_dirty_mode_undo_cancel_and_apply() {
    let (mut rt, id) = setup("前 $x$ 后", 760.);
    let formula = format!("{}-formula-{}", field(&id, false), "前 ".len());
    let armed = |rt: &Window| rt.core().host.confirm_leave.current() == Some(&true);
    click(&mut rt, &formula);
    assert!(!armed(&rt));
    rt.ime(Ime::Preedit("z".into(), None, vec![]));
    frame(&mut rt);
    assert!(armed(&rt));
    rt.ime(Ime::Preedit(String::new(), None, vec![]));
    frame(&mut rt);
    assert!(!armed(&rt));
    click(&mut rt, "math-mode");
    assert!(armed(&rt));
    click(&mut rt, "math-mode");
    assert!(!armed(&rt));
    commit(&mut rt, "x+1");
    assert!(armed(&rt));
    command(&mut rt, 'z');
    assert!(!armed(&rt));
    commit(&mut rt, "x+2");
    key(&mut rt, Key::Escape);
    assert!(!armed(&rt));
    assert_eq!(rt.state.rows[0].text, "前 $x$ 后");
    key(&mut rt, Key::Function(2));
    commit(&mut rt, "x+3");
    assert!(armed(&rt));
    click(&mut rt, "math-apply");
    assert!(!armed(&rt));
    assert_eq!(rt.state.rows[0].text, "前 $x+3$ 后");
}

#[test]
fn inline_click_tracks_exact_source_across_cjk_markup_and_undo() {
    const RAW: &str = "**中文** 😀 $x$ 与 $y^2$ 末尾";
    let (mut rt, id) = setup(RAW, 1100.);
    let body = field(&id, false);
    let formula = format!("{body}-formula-{}", RAW.find("$y").unwrap());
    let initial_width = rect(&rt, &formula)[2];
    let version = rt.state.layout_revision;
    click(&mut rt, &formula);
    let d = rt.state.math.as_ref().unwrap();
    assert_eq!(d.edit.text, "y^2");
    assert_eq!(d.edit.range(), (0, 3));
    assert_eq!(&RAW[d.range.clone()], "$y^2$");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some(INPUT) && e.focused));
    commit(&mut rt, r"\frac{1+2+3+4}{n}");
    assert!(rect(&rt, &formula)[2] > initial_width);
    assert_eq!(rt.state.layout_revision, version, "typing must not rescan the keys of the entire outline");
    assert_eq!(rt.state.rows[0].text, RAW);
    key(&mut rt, Key::Enter);
    let fixed = RAW.replace("$y^2$", r"$\frac{1+2+3+4}{n}$");
    assert_eq!(rt.state.rows[0].text, fixed);
    assert_eq!(rt.state.fields[&body].focus, fixed.find(" 末尾").unwrap());
    commit(&mut rt, "后");
    assert_eq!(rt.state.rows[0].text, fixed.replace(" 末尾", "后 末尾"));
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[0].text, fixed);
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[0].text, RAW);
}

#[test]
fn both_edges_of_the_same_shaped_box_map_to_different_raw_offsets() {
    let raw = "**前文** 😀 $x^2$ 后文";
    for after in [false, true] {
        let (mut rt, id) = setup(raw, 950.);
        let body = field(&id, false);
        let start = raw.find('$').unwrap();
        let [x, y, w, h] = rect(&rt, &format!("{body}-formula-{start}"));
        let x = if after { x + w + 0.75 } else { x - 0.75 };
        let y = y + h * 0.5;
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        frame(&mut rt);
        assert!(rt.state.math.is_none());
        let expected = if after { start + "$x^2$".len() } else { start };
        assert_eq!(rt.state.fields[&body].focus, expected, "after={after}");
    }
}

#[test]
fn native_input_steps_across_an_inline_formula_and_opens_its_actual_bounds() {
    let raw = "中文😀 $x^2+y^2$ 后 $z$";
    let (mut rt, id) = setup(raw, 930.);
    let body = field(&id, false);
    let start = raw.find('$').unwrap();
    let end = start + "$x^2+y^2$".len();
    let units = raw[..start].encode_utf16().count() as u32;
    rt.update(|s, tx| s.focus(&id, false, Some((units, units)), tx));
    frame(&mut rt);
    assert_eq!(rt.state.fields[&body].pills().count(), 2);
    let [left, y, _, h] = rt.input_caret(&body).unwrap();
    key(&mut rt, Key::Right);
    assert_eq!(rt.state.fields[&body].focus, end);
    assert!(rt.state.math.is_none());
    let [right, _, _, _] = rt.input_caret(&body).unwrap();
    assert!(right > left + 8.);
    key(&mut rt, Key::Left);
    assert_eq!(rt.state.fields[&body].focus, start);
    let (x, y) = ((left + right) * 0.5, y + h * 0.5);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frame(&mut rt);
    assert_eq!(rt.state.math.as_ref().unwrap().edit.selected(), "x^2+y^2");
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.fields[&body].focus, end);
    key(&mut rt, Key::Backspace);
    assert_eq!(rt.state.rows[0].text, "中文😀  后 $z$");
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[0].text, raw);
}

#[test]
fn alt_click_selects_the_whole_capsule_then_enter_edits_only_the_latex() {
    let raw = "前 $a+b$ 后";
    let (mut rt, id) = setup(raw, 980.);
    let body = field(&id, false);
    let token = format!("{body}-formula-{}", raw.find('$').unwrap());
    rt.physical_input(rune::PhysicalInput::Modifiers(Mods { alt: true, ..Mods::default() }));
    click(&mut rt, &token);
    rt.physical_input(rune::PhysicalInput::Modifiers(Mods::default()));
    assert!(rt.state.math.is_none());
    assert_eq!(rt.state.fields[&body].selected(), "$a+b$");
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.math.as_ref().unwrap().edit.selected(), "a+b");
    commit(&mut rt, "c");
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.rows[0].text, raw);
    assert_eq!(rt.state.fields[&body].focus, raw.find(" 后").unwrap());
}

#[test]
fn switching_between_formulas_uses_the_projected_utf8_ranges_and_protects_invalid_text() {
    let raw = "**前** 😀 $x$，$y^2$ 后";
    let (mut rt, id) = setup(raw, 1100.);
    let body = field(&id, false);
    let token = |start| format!("{body}-formula-{start}");
    let first = token(raw.find("$x").unwrap());
    click(&mut rt, &first);
    commit(&mut rt, r"\frac{\alpha}{\beta}");
    let next = raw.replace("$x$", r"$\frac{\alpha}{\beta}$");
    let second = token(next.find("$y").unwrap());
    click(&mut rt, &second);
    assert_eq!(rt.state.rows[0].text, next);
    assert_eq!(rt.state.math.as_ref().unwrap().edit.selected(), "y^2");
    commit(&mut rt, "a+$b");
    click(&mut rt, &first);
    assert_eq!(rt.state.math.as_ref().unwrap().edit.text, "a+$b");
    assert_eq!(rt.state.rows[0].text, next);
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.fields[&body].focus, next.find(" 后").unwrap());
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[0].text, raw);
}

#[test]
fn cancelling_an_empty_insertion_rebases_the_following_hit() {
    let raw = "😀 余项 $y$";
    let (mut rt, id) = setup(raw, 980.);
    let body = field(&id, false);
    rt.update(|s, tx| s.focus(&id, false, Some((2, 2)), tx));
    frame(&mut rt);
    commit(&mut rt, "$");
    let placeholder = rt.state.math.as_ref().unwrap().projected().len();
    let second = raw.find("$y").unwrap();
    click(&mut rt, &format!("{body}-formula-{}", second + placeholder));
    let d = rt.state.math.as_ref().unwrap();
    assert_eq!(d.range, second..raw.len());
    assert_eq!(d.edit.selected(), "y");
    assert_eq!(rt.state.rows[0].text, raw);
}

#[test]
fn new_inline_block_cancel_and_keyboard_reopen() {
    let (mut rt, id) = setup("初稿😀", 970.);
    let body = field(&id, false);
    rt.update(|s, tx| s.focus(&id, false, None, tx));
    frame(&mut rt);
    commit(&mut rt, "$");
    assert!(rt.state.math.is_some());
    key(&mut rt, Key::Backspace);
    assert!(rt.state.math.is_none());
    assert_eq!(rt.state.rows[0].text, "初稿😀");
    key(&mut rt, Key::Text("$".into()));
    commit(&mut rt, "$");
    let d = rt.state.math.as_ref().unwrap();
    assert!(d.display && d.edit.text.is_empty());
    rt.ime(Ime::Preedit("su".into(), None, vec![]));
    frame(&mut rt);
    assert!(rt.state.math.as_ref().unwrap().edit.is_composing());
    assert_eq!(rt.state.rows[0].text, "初稿😀");
    commit(&mut rt, r"\text{速度} = v");
    key(&mut rt, Key::Enter);
    let fixed = r"初稿😀$$\text{速度} = v$$";
    assert_eq!(rt.state.rows[0].text, fixed);
    assert_eq!(rt.state.fields[&body].focus, fixed.len());
    key(&mut rt, Key::Function(2));
    assert_eq!(rt.state.math.as_ref().unwrap().edit.text, r"\text{速度} = v");
    commit(&mut rt, r"\frac{");
    assert!(rt.find("math-warning").is_some());
    assert_eq!(rt.state.rows[0].text, fixed);
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.fields[&body].focus, fixed.len());
    assert_eq!(rt.state.rows[0].text, fixed);
}

#[test]
fn slash_source_is_empty_and_cancel_restores_the_utf16_trigger_selection() {
    let (mut rt, id) = setup("", 1050.);
    rt.update(|s, tx| s.focus(&id, false, None, tx));
    frame(&mut rt);
    commit(&mut rt, "😀 /math");
    key(&mut rt, Key::Enter);
    assert!(rt.state.math.as_ref().is_some_and(|d| d.edit.text.is_empty() && !d.display));
    key(&mut rt, Key::Escape);
    let body = &rt.state.fields[&field(&id, false)];
    assert_eq!(body.range(), ("😀 ".len(), "😀 /math".len()));
    let shortcut = Mods { cmd: true, ctrl: true, shift: true, ..Mods::default() };
    stroke(&mut rt, Key::Command('e'), shortcut);
    assert_eq!(rt.state.math.as_ref().unwrap().edit.text, "/math");
    command(&mut rt, 'a');
    commit(&mut rt, "2^n");
    click(&mut rt, "math-apply");
    assert_eq!(rt.state.rows[0].text, "😀 $2^n$");
}

#[test]
fn escapes_prices_code_and_paste_stay_on_the_standard_input_path() {
    for (raw, pos, code) in [(r"价格\", 3, false), ("\u{60}foo\u{60}", 2, false), ("code", 4, true), ("$x", 2, false)] {
        let (mut rt, id) = setup(raw, 960.);
        rt.update(|s, tx| {
            if code {
                s.doc.set_kind(&id, "code").unwrap();
                s.refresh(true);
            }
            s.focus(&id, false, Some((pos, pos)), tx);
        });
        frame(&mut rt);
        commit(&mut rt, "$");
        assert!(rt.state.math.is_none(), "{raw}");
        assert_eq!(rt.state.rows[0].text.len(), raw.len() + 1);
    }
    let (mut rt, id) = setup("", 960.);
    rt.update(|s, tx| s.focus(&id, false, None, tx));
    frame(&mut rt);
    rt.paste("$");
    frame(&mut rt);
    assert_eq!(rt.state.rows[0].text, "$");
    commit(&mut rt, "5 and $6");
    assert_eq!(rt.state.rows[0].text, "$5 and $6");
    assert!(rt.state.math.is_none());
}

#[test]
fn stale_or_uncommitted_formula_is_never_silently_discarded() {
    let (mut rt, id) = setup("$a$", 940.);
    click(&mut rt, &field(&id, false));
    commit(&mut rt, "b+c");
    rt.window_focus(false);
    rt.state.flush();
    assert!(matches!(rt.state.close_request(), CloseResponse::Defer));
    assert!(matches!(rt.state.quit_request(), QuitResponse::Defer));
    rt.window_focus(true);
    rt.update(|s, _| {
        s.doc.set_text(&id, "同步更新").unwrap();
        s.refresh(true);
    });
    frame(&mut rt);
    assert_eq!(rt.state.math.as_ref().unwrap().edit.text, "b+c");
    assert!(rt.find("math-warning").is_some());
    key(&mut rt, Key::Enter);
    assert!(rt.state.math.is_some());
    assert_eq!(rt.state.rows[0].text, "同步更新");
    click(&mut rt, "math-cancel");
    assert!(rt.state.math.is_none());
    assert_eq!(rt.state.rows[0].text, "同步更新");
    assert!(matches!(rt.state.close_request(), CloseResponse::Close));
}

#[test]
fn long_expression_reserves_a_bounded_scrollable_source_on_a_phone() {
    let raw = format!("{0}{1}x{0}", "$$", "x+".repeat(80));
    let (mut rt, id) = setup(&raw, 320.);
    click(&mut rt, &field(&id, false));
    rt.settle_all();
    frame(&mut rt);
    let [_, top, _, page] = rect(&rt, "page-scroll");
    let [x, y, w, h] = rect(&rt, "math-bar");
    assert!(x >= 0. && x + w <= 320.5 && y >= top + page - 0.5 && y + h <= 460.5, "{x} {y} {w} {h}");
    assert!(rect(&rt, "math-scroll")[3] < rect(&rt, INPUT)[3]);
    assert!(rect(&rt, "math-apply")[0] < 320.);
    click(&mut rt, "math-cancel");
    assert_eq!(rt.state.rows[0].text, raw);
}
