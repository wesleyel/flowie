use super::*;
use crate::edit::field;
use crate::outline::tests::{fixture, frame, rect};
use crate::tests::{Window, command, commit, key, window};
use rune::{Ime, Key};

fn notebook(count: usize) -> Window {
    let mut text = String::new();
    for i in 0..count {
        let title = if i % 37 == 0 {
            "## Title"
        } else if i % 23 == 0 {
            "Wrap 中文 🌿 测试 跨行分组测量的位置 123456789 abcdefghijklmnop"
        } else {
            "line"
        };
        text.push_str(&format!("- {title} {i}\n"));
    }
    let state = fixture(&text);
    window(state, (620., 650.))
}

#[test]
fn an_edit_above_the_viewport_does_not_move_the_leading_row() {
    check_anchor(3200, true);
    check_anchor(3200, false);
    check_anchor(THRESHOLD - 1, false);
    check_anchor(THRESHOLD, true);
}

fn check_anchor(len: usize, nearby: bool) {
    let mut rt = notebook(len);
    for _ in 0..56 {
        rt.wheel(330., 254., -357.);
        frame(&mut rt);
    }
    let anchor = rt.state.heights.anchor(&rt.state).unwrap().key;
    let index = *rt.state.row_by_id.get(&anchor).unwrap();
    let top = rect(&rt, &anchor)[1];
    assert!(index > HEAD + FOCUS);
    let mut created = None;
    rt.update(|s, _| {
        created = Some(s.doc.create(None, if nearby { index as u32 - 1 } else { 0 }, "## Sync").unwrap().focus.unwrap().id);
        s.refresh(true);
    });
    frame(&mut rt);
    assert_eq!(*rt.state.row_by_id.get(&anchor).unwrap(), index + 1);
    let changed = rect(&rt, &anchor)[1];
    assert!((changed - top).abs() < 1.1, "insert in {len} rows (near={nearby}) shifted line {index} from {top} to {changed}");
    rt.update(|s, _| {
        s.doc.delete(&created.unwrap()).unwrap();
        s.refresh(true);
    });
    frame(&mut rt);
    assert_eq!(*rt.state.row_by_id.get(&anchor).unwrap(), index);
    assert!((rect(&rt, &anchor)[1] - top).abs() < 1.1);
}

#[test]
fn insert_delete_reorder_and_repin_cover_a_changing_page() {
    let mut bands = Bands::default();
    let mut len = 2501;
    bands.ensure(len);
    let mut state = 17usize;
    let mut next = |limit| {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        state % limit
    };
    for i in 0..800 {
        let first = next(len + 1);
        let removed = next((len - first + 1).min(75));
        let last = len - first - removed;
        let new_len = first + last + next(78);
        bands.ensure(new_len);
        len = new_len;
        let at = next(len.max(1));
        bands.pin(len, at);
        let ranges = (0..bands.count()).map(|i| bands.range(i));
        assert!(ranges.clone().all(|r| !r.is_empty() && r.len() <= GROUP));
        assert!(ranges.clone().flatten().eq(0..len), "bad coverage at {i}");
        if at < len {
            assert!(ranges.clone().any(|r| r.start == at && r.len() == 1), "target {at} at {i}");
        }
    }
}

#[test]
fn a_keyed_jump_after_rapid_wheeling_mounts_in_one_frame() {
    let mut rt = notebook(4111);
    rt.check_live_only(false);
    for offset in [0, 3, 1, 5, 4] {
        rt.update(|_, tx| tx.scroll_to_instant("page-scroll", 0., 0.));
        frame(&mut rt);
        for _ in 0..55 {
            rt.wheel(324., 360., -340.);
            rt.frame(1. / 60.);
        }
        frame(&mut rt);
        let len = rt.state.rows.len();
        let target = len * 3 / 4 + offset;
        let id = rt.state.rows[target].id.clone();
        let key = rt.state.row_key(&id);
        let initial = rt.state.heights.bands(len);
        assert!((initial.start..initial.end).contains(&target));
        rt.update(|_, tx| tx.scroll_key_to(key, 24.));
        rt.frame(1. / 60.);
        let after = rt.state.heights.bands(len);
        let marker = rt.find(&format!("marker-{id}"));
        assert!(
            marker.is_some_and(|(_, y)| (45.0..650.).contains(&y)),
            "target {target} move {} -> {} y {marker:?} scroll {}",
            initial.start,
            after.start,
            rt.state.page_scroll
        );
    }
}

fn jump(rt: &mut Window, index: usize, offset: f32) -> String {
    let id = rt.state.rows[index].id.clone();
    rt.update(|s, tx| tx.scroll_key_to(s.row_key(&id), offset));
    frame(rt);
    let top = rect(rt, &id)[1] - rect(rt, "page-scroll")[1];
    assert!((top - offset).abs() < 1.1, "target {index} at {top} instead of {offset}");
    id
}

#[test]
fn all_bands_cover_each_row_once_including_a_partial_tail() {
    for len in [1, 31, 101, THRESHOLD - 1, THRESHOLD, THRESHOLD + 1, 8191, 8192, 8193] {
        for at in [0, 1, 15, len / 2, len - 1, len + 2] {
            let mut bands = Bands::default();
            bands.pin(len, at);
            let ranges = (0..bands.count()).map(|i| bands.range(i));
            assert!(ranges.clone().all(|r| !r.is_empty() && r.len() <= GROUP));
            assert!(ranges.clone().flatten().eq(0..len));
            if at < len {
                assert!(ranges.clone().any(|r| r.start == at && r.len() == 1));
            }
        }
    }
}

#[test]
fn jump_focus_and_undo_work_across_distant_groups() {
    let mut rt = notebook(4099);
    for i in [4017, 127, 1972, 3111, 1058] {
        let id = jump(&mut rt, i, 35.);
        let before = rt.state.rows[i].text.clone();
        rt.update(|s, tx| s.focus(&id, false, None, tx));
        frame(&mut rt);
        assert_eq!(rect(&rt, &rt.state.row_key(&id)), rect(&rt, &id));
        assert_eq!(rt.state.editing.as_deref(), Some(&*id));
        commit(&mut rt, "😊你好");
        assert_eq!(rt.state.rows[i].text, format!("{before}😊你好"));
        command(&mut rt, 'z');
        assert_eq!(rt.state.rows[i].text, before);
        rt.update(|s, tx| s.move_row(&id, true, tx));
        frame(&mut rt);
        assert_eq!(rt.state.rows[i + 1].id, id);
        assert!(rt.find(&field(&id, false)).is_some());
        command(&mut rt, 'z');
        assert_eq!(rt.state.rows[i].id, id);
        key(&mut rt, Key::Enter);
        frame(&mut rt);
        assert_eq!(rt.state.rows.len(), 4100);
        assert!(rt.state.rows[i + 1].text.is_empty());
        command(&mut rt, 'z');
        frame(&mut rt);
        assert_eq!(rt.state.rows.len(), 4099);
        assert_eq!(rt.state.rows[i].id, id);
    }
}

#[test]
fn unpinned_wheel_target_keeps_the_same_row_during_composition_and_reflow() {
    let mut rt = notebook(3200);
    for _ in 0..56 {
        rt.wheel(330., 254., -357.);
        frame(&mut rt);
    }
    let (i, id, x, y) = rt
        .state
        .rows
        .iter()
        .enumerate()
        .find_map(|(i, row)| {
            let (x, y) = rt.find(&field(&row.id, false))?;
            (i > HEAD + FOCUS && (220.0..410.).contains(&y)).then(|| (i, row.id.clone(), x, y))
        })
        .expect("row in the viewport");
    let original = rt.state.rows[i].text.clone();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    frame(&mut rt);
    rt.pointer_up(x, y);
    frame(&mut rt);
    assert_eq!(rt.state.editing.as_deref(), Some(&*id));
    let before = rect(&rt, &id);
    assert!(before[1] <= y && before[1] + before[3] >= y, "pointer no longer hits original row {before:?} {y}");
    rt.ime(Ime::Preedit("shuru".into(), None, vec![]));
    frame(&mut rt);
    assert!(rt.state.fields[&field(&id, false)].is_composing());
    rt.set_viewport((355., 614.), 1.25);
    frame(&mut rt);
    assert_eq!(rt.state.rows[i].text, original);
    commit(&mut rt, "输入");
    assert_eq!(rt.state.rows[i].text.replace("输入", ""), original);
    assert!(rt.state.rows[i].text.contains("输入"));
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[i].text, original);
}

#[test]
fn a_selection_has_no_seams_when_two_groups_meet() {
    let mut rt = notebook(3103);
    rt.set_viewport((420., 720.), 1.25);
    rt.update(State::select_all_rows);
    frame(&mut rt);
    let mut checked = false;
    for _ in 0..48 {
        rt.wheel(265., 306., -495.);
        frame(&mut rt);
        for i in ((HEAD + FOCUS + GROUP)..880).step_by(GROUP) {
            let id = &rt.state.rows[i].id;
            let Some((_, y)) = rt.find(id) else { continue };
            if !(158.0..590.).contains(&y) {
                continue;
            }
            let a = rect(&rt, &rt.state.rows[i - 1].id);
            let b = rect(&rt, id);
            assert!((a[1] + a[3] - b[1]).abs() < 0.1, "{i} gap {a:?} {b:?}");
            for key in [&rt.state.rows[i - 1].id, id] {
                let item = rt.elements().into_iter().find(|r| r.key.as_ref() == Some(key) && !r.exiting).unwrap();
                assert_eq!(item.radius, 0.);
                assert!(item.item_selected);
            }
            checked = true;
        }
    }
    assert!(checked);
}

#[test]
fn anchor_history_tracks_the_actual_line_after_reflow() {
    let mut rt = notebook(4100);
    let target = jump(&mut rt, 2784, -7.);
    let before = rt.state.heights.anchor(&rt.state).unwrap();
    assert_eq!(before.key, target);
    assert!((before.local_offset - 7.).abs() < 1.);
    let topic = rt.state.rows[1].id.clone();
    rt.update(|s, tx| s.go(Some(topic.clone()), tx));
    frame(&mut rt);
    rt.set_viewport((375., 655.), 1.25);
    frame(&mut rt);
    rt.update(|s, tx| s.move_history(true, tx));
    frame(&mut rt);
    let pos = rect(&rt, &target)[1] - rect(&rt, "page-scroll")[1];
    assert!((pos + 7.).abs() < 1.1, "anchor drifted to {pos}");
}
