use super::*;

#[test]
fn phone_widths_fit_complete_action_targets() {
    for width in 320..760 {
        for (batch, more) in [(false, false), (true, false), (true, true)] {
            let l = layout(width as f32, batch, more);
            assert!(l.width >= TARGET);
            assert!(l.width * l.tools.len() as f32 + EDGE * 2. <= width as f32);
            assert_eq!(l.tools.last(), Some(&Tool::Done));
            assert_eq!(l.tools.contains(&Tool::Up), l.tools.contains(&Tool::Down));
        }
    }
}

use crate::storage::Storage;
use flowie_doc::api::Outline;
use rune::{BackGestureEvent, Cx, Env, Ime, Key, KeyEvent, Runtime, TouchPhase, runtime::api::RuntimeConfig};

type Window = Runtime<State>;

fn fixture(markdown: &str) -> State {
    let mut s = State::new(Storage::default(), Outline::in_memory(), false);
    s.doc.import_text(markdown, None).unwrap();
    s.refresh(true);
    s
}

fn frame(rt: &mut Window) {
    rt.frame(1. / 60.);
    rt.frame(1. / 60.);
}

fn window(s: State, width: f32, view: fn(&State, &mut Cx<State>) -> El) -> Window {
    let mut rt = Runtime::new(s, view, (width, 680.), Env::new(true, 1.));
    rt.configure(RuntimeConfig { on_key_capture: Some(State::keys), ..Default::default() });
    rt.set_strict_keys(true);
    rt.window_focus(true);
    frame(&mut rt);
    rt
}

fn tap(rt: &mut Window, key: &str, time: f64) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.touch(1, TouchPhase::Started, x, y, time);
    rt.frame(0.016);
    rt.touch(1, TouchPhase::Ended, x, y, time + 0.05);
    frame(rt);
}

fn assert_header(rt: &mut Window, left: f32, top: f32, width: f32) {
    // Safe-area and viewport changes animate. Check the actual rendered rectangles
    // after the host transition has finished, including alternate batch controls.
    rt.settle_all();
    frame(rt);
    let nodes = rt.elements();
    let header = nodes.iter().find(|e| e.key.as_deref() == Some("editing-tools")).unwrap();
    let [x, y, w, h] = header.rect;
    assert!((x - left).abs() <= 1. && (y - top).abs() <= 1. && (w - width).abs() <= 1. && h <= 52.1, "header {:?} at {width}", header.rect);
    let mut controls = nodes
        .iter()
        .filter(|e| !e.exiting && e.key.as_deref().is_some_and(|name| name.starts_with("toolbar-") || name.starts_with("row-more-")))
        .collect::<Vec<_>>();
    controls.sort_by(|a, b| a.rect[0].total_cmp(&b.rect[0]));
    let plan = layout(width, !rt.state.selected.is_empty(), rt.state.touch_more);
    assert_eq!(controls.len(), plan.tools.len(), "wrong control count at {width}");
    let mut right = left;
    for control in controls {
        let [x, y, w, h] = control.rect;
        assert!(
            x >= right - 0.5 && x + w <= left + width + 0.5 && y >= top && y + h <= top + 52.5 && w >= TARGET - 0.1 && h >= TARGET - 0.1,
            "small, overlapping or clipped {:?} {:?} at {width}",
            control.key,
            control.rect
        );
        assert!(control.label.as_ref().is_some_and(|label| !label.is_empty()));
        right = x + w;
    }
}

#[test]
fn header_hits_fit_notches_and_layout_breakpoints() {
    for batch in [false, true] {
        let mut s = fixture("- One\n- Two\n- Three");
        s.prefs.zh = batch;
        s.prefs.dark = batch;
        if batch {
            s.select_all_rows(&mut Tx::default());
        } else {
            let id = s.rows[1].id.clone();
            s.activate(&id, false);
        }
        let mut rt = window(s, 340., crate::view);
        rt.set_safe_area([26., 11., 20., 9.]);
        rt.set_keyboard_inset(298.);
        for w in [320., 363., 364., 390., 407., 408., 451., 452., 495., 496., 539., 540., 759.] {
            rt.set_viewport((w + 20., 680.), 1.);
            frame(&mut rt);
            assert_header(&mut rt, 9., 26., w);
            if batch && layout(w, true, false).paged {
                rt.click("toolbar-more");
                assert_header(&mut rt, 9., 26., w);
                rt.click("toolbar-more");
            }
        }
    }
}

#[test]
fn touch_preserves_chinese_composition_and_reveals_the_caret_above_the_keyboard() {
    let mut s = fixture("- a\n- b\n- c\n- d\n- e\n- f\n- g\n- h\n- i\n- j");
    s.prefs.zh = true;
    let id = s.rows[8].id.clone();
    let key = format!("edit-{id}");
    let mut rt = window(s, 360., crate::view);
    rt.click(&key);
    rt.ime(Ime::Preedit("wu".into(), None, vec![]));
    frame(&mut rt);
    rt.set_safe_area([28., 0., 20., 0.]);
    rt.set_keyboard_inset(320.);
    frame(&mut rt);
    rt.settle_all();
    frame(&mut rt);
    let field = rt.elements().into_iter().find(|e| e.key.as_ref() == Some(&key)).unwrap();
    let caret = field.caret.expect("focused caret");
    assert!(
        field.focused && caret[1] >= 79. && caret[1] + caret[3] <= 361.,
        "caret {caret:?} should be between the header and the keyboard"
    );
    tap(&mut rt, "toolbar-done", 1.);
    assert!(rt.state.fields[&key].is_composing(), "do not discard an uncommitted Chinese candidate");
    rt.ime(Ime::Commit("雾🌲".into()));
    frame(&mut rt);
    assert!(rt.state.rows[8].text.contains("雾🌲"));
    tap(&mut rt, "toolbar-note", 2.);
    rt.ime(Ime::Commit("备注".into()));
    frame(&mut rt);
    assert_eq!(rt.state.rows[8].note, "备注");
    tap(&mut rt, "toolbar-note", 3.);
    assert_eq!(rt.state.field_key.as_ref(), Some(&key));
    tap(&mut rt, "toolbar-done", 4.);
    assert!(rt.state.editing.is_none());
    assert!(rt.find("page-header").is_some());
}

#[test]
fn edit_actions_preserve_unicode_selection_and_restore_focus_after_the_menu() {
    let s = fixture("- One\n- A😀文\n- Three");
    let id = s.rows[1].id.clone();
    let key = format!("edit-{id}");
    let mut rt = window(s, 390., crate::view);
    rt.update(|s, tx| s.focus(&id, false, Some((1, 3)), tx));
    frame(&mut rt);
    tap(&mut rt, "toolbar-indent", 1.);
    assert_eq!(rt.state.rows[1].depth, 1);
    assert_eq!(rt.state.fields[&key].range(), (1, "A😀".len()));
    tap(&mut rt, "toolbar-outdent", 2.);
    assert_eq!(rt.state.rows[1].depth, 0);
    tap(&mut rt, "toolbar-todo", 3.);
    assert_eq!(rt.state.rows[1].kind, "todo");
    tap(&mut rt, "toolbar-complete", 4.);
    assert!(rt.state.rows[1].completed);
    tap(&mut rt, "toolbar-undo", 5.);
    assert!(!rt.state.rows[1].completed);
    tap(&mut rt, &format!("row-more-{id}"), 6.);
    assert!(rt.state.overlay.visible());
    rt.key(KeyEvent::from(Key::Escape));
    frame(&mut rt);
    assert!(!rt.state.overlay.visible());
    assert!(rt.elements().iter().any(|e| e.key.as_ref() == Some(&key) && e.focused));
}

#[test]
fn compact_long_press_changes_kind_without_also_completing() {
    let s = fixture("- walk");
    let id = s.rows[0].id.clone();
    let mut rt = window(s, 320., crate::view);
    rt.click(&format!("edit-{id}"));
    let (x, y) = rt.find("toolbar-complete").unwrap();
    rt.touch(1, TouchPhase::Started, x, y, 0.1);
    rt.frame(0.6);
    rt.touch(1, TouchPhase::Ended, x, y, 0.75);
    frame(&mut rt);
    assert_eq!(rt.state.rows[0].kind, "todo");
    assert!(!rt.state.rows[0].completed);
    tap(&mut rt, "toolbar-complete", 1.);
    assert!(rt.state.rows[0].completed);
}

#[test]
fn compact_batch_controls_move_repeatedly_and_undo_a_group() {
    let mut s = fixture("- One\n- Two\n- Three\n- Four");
    for i in [1, 2] {
        let id = s.rows[i].id.clone();
        s.select(&id, false, &mut Tx::default());
    }
    let mut rt = window(s, 320., crate::view);
    tap(&mut rt, "toolbar-more", 1.);
    tap(&mut rt, "toolbar-up", 2.);
    assert_eq!(rt.state.rows[0].text, "Two");
    assert!(rt.state.touch_more);
    tap(&mut rt, "toolbar-down", 3.);
    assert_eq!(rt.state.rows[0].text, "One");
    tap(&mut rt, "toolbar-todo", 4.);
    assert_eq!(rt.state.rows.iter().filter(|row| row.kind == "todo").count(), 2);
    tap(&mut rt, "toolbar-undo", 5.);
    assert!(!rt.state.rows.iter().any(|row| row.kind == "todo"));
    tap(&mut rt, "toolbar-done", 6.);
    assert!(rt.state.selected.is_empty() && rt.state.selection_anchor.is_none() && !rt.state.touch_more);
}

fn page(view: fn(&State, &mut Cx<State>) -> El) -> Window {
    let mut s = fixture("- Parent\n  - Child");
    let id = s.rows[0].id.clone();
    s.go(Some(id), &mut Tx::default());
    window(s, 390., view)
}

#[test]
fn android_back_is_cancel_safe_and_dismisses_the_editor_before_navigation() {
    use BackGestureEvent::{Cancelled, Committed};
    let mut rt = page(|s, cx| back::android(crate::view(s, cx), s));
    let id = rt.state.rows[0].id.clone();
    rt.click(&format!("edit-{id}"));
    rt.back_gesture(Cancelled);
    frame(&mut rt);
    assert!(rt.state.editing.is_some());
    rt.ime(Ime::Preedit("shan".into(), None, vec![]));
    frame(&mut rt);
    assert!(!rt.back_gesture(Committed));
    assert!(rt.state.editing.is_some());
    rt.ime(Ime::Commit("山".into()));
    frame(&mut rt);
    assert!(rt.back_gesture(Committed));
    frame(&mut rt);
    assert!(rt.state.editing.is_none() && rt.state.root.is_some());
    assert!(rt.state.rows[0].text.contains('山'));
    assert!(rt.back_gesture(Committed));
    frame(&mut rt);
    assert!(rt.state.root.is_none());
    assert!(!rt.back_gesture(Committed), "the launcher should receive Back at Home");
}

#[test]
fn ios_leading_edge_requires_a_committed_horizontal_pan() {
    let mut rt = page(|s, cx| back::ios(crate::view(s, cx), s));
    let mut swipe = |time: f64, dx: f32, dy: f32, end: TouchPhase| {
        rt.touch(1, TouchPhase::Started, 4., 260., time);
        rt.touch(1, TouchPhase::Moved, 4. + dx, 260. + dy, time + 0.1);
        rt.touch(1, end, 4. + dx, 260. + dy, time + 0.2);
        frame(&mut rt);
        rt.state.root.is_some()
    };
    assert!(swipe(1., 95., 0., TouchPhase::Cancelled));
    assert!(swipe(2., 35., 0., TouchPhase::Ended));
    assert!(swipe(3., 65., 109., TouchPhase::Ended));
    assert!(!swipe(4., 95., 4., TouchPhase::Ended));
}
