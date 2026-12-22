use super::*;
use crate::{overlays::Panel, storage::Storage};
use flowie_doc::api::Outline;
use rune::{ChromeInsets, Env, Runtime, TitlebarAction};

fn settle(rt: &mut Runtime<State>) {
    rt.frame(0.);
    rt.settle_all();
    rt.frame(0.);
}

fn desktop(width: f32, leading: f32, trailing: f32) -> Runtime<State> {
    let mut doc = Outline::in_memory();
    doc.import_text("- A long page title with some extra words\n  - First\n  - Second", None).unwrap();
    let mut s = State::new(Storage::default(), doc, false);
    s.root = Some(s.rows[0].id.clone());
    s.refresh(true);
    let mut rt = Runtime::new(s, crate::view, (width, 500.), Env::new(true, 1.));
    rt.set_strict_keys(true);
    rt.set_chrome_insets(ChromeInsets::new(leading, trailing, HEADER_HEIGHT));
    rt.window_focus(true);
    settle(&mut rt);
    rt
}

fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| !e.exiting && e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("missing {key}")).rect
}

#[test]
fn navigation_find_and_selection_stay_out_of_the_caption_buttons() {
    for (leading, trailing) in [(0., 138.), (76., 0.), (41., 78.)] {
        for width in [320., 481., 482., 759., 760., 1180.] {
            let mut rt = desktop(width, leading, trailing);
            let check = |rt: &Runtime<State>, id: &str| {
                let [x, y, w, h] = rect(rt, id);
                assert!(w > 0. && h > 0.);
                assert!(
                    y >= HEADER_HEIGHT || x >= leading - 0.5 && x + w <= width - trailing + 0.5,
                    "{id} overlaps a caption at {width} ({leading}, {trailing}): {:?}",
                    [x, y, w, h],
                );
            };
            check(&rt, "show-navigation");
            check(&rt, "page-more");
            if width >= 760. {
                check(&rt, "nav-new");
            } else {
                rt.click("show-navigation");
                settle(&mut rt);
                check(&rt, "nav-new");
                check(&rt, "nav-close");
                rt.click("nav-close");
                settle(&mut rt);
                assert!(!rt.state.drawer);
            }
            let before = rect(&rt, "page-scroll");
            rt.update(State::find_here);
            settle(&mut rt);
            check(&rt, "find-query");
            check(&rt, "find-apply");
            check(&rt, "find-cancel");
            rt.click("find-cancel");
            settle(&mut rt);
            assert!(rt.state.find.is_none());
            rt.update(State::select_all_rows);
            settle(&mut rt);
            check(&rt, "toolbar-outdent");
            check(&rt, "toolbar-done");
            assert_eq!(&rect(&rt, "page-scroll")[..3], &before[..3], "selection shifted the outline at {width}");
            rt.click("toolbar-done");
            settle(&mut rt);
            assert!(rt.state.selected.is_empty());
        }
    }
}

#[test]
fn traffic_lights_move_between_panes_and_disappear_in_full_screen() {
    let mut rt = desktop(940., 76., 0.);
    let nav_x = rect(&rt, "show-navigation")[0];
    assert!((226.0..250.0).contains(&nav_x), "traffic lights reserved twice");
    rt.click("show-navigation");
    settle(&mut rt);
    let x = rect(&rt, "show-navigation")[0];
    assert!((76.0..100.0).contains(&x));
    rt.set_chrome_insets(ChromeInsets::new(0., 0., HEADER_HEIGHT));
    rt.set_safe_area([10., 0., 0., 0.]);
    rt.set_full_screen_top_inset(46.);
    settle(&mut rt);
    assert!(rect(&rt, "show-navigation")[0] < 24.);
    assert_eq!(rect(&rt, "page-header")[1], 46.);
    rt.set_full_screen_top_inset(0.);
    settle(&mut rt);
    assert_eq!(rect(&rt, "page-header")[1], 10.);
}

#[test]
fn narrow_dialog_close_buttons_clear_the_window_close_button() {
    let mut rt = desktop(320., 0., 138.);
    rt.set_viewport((320., 360.), 1.);
    for panel in [Panel::Search, Panel::Appearance, Panel::More] {
        rt.update(|s, tx| s.open(panel, tx));
        settle(&mut rt);
        assert!(rect(&rt, "overlay-close")[1] >= HEADER_HEIGHT);
        rt.click("overlay-close");
        settle(&mut rt);
        assert!(!rt.state.overlay.visible());
    }
}

#[test]
fn bare_headers_drag_the_window_while_navigation_buttons_keep_their_clicks() {
    let mut rt = desktop(900., 0., 138.);
    rt.click("show-navigation");
    settle(&mut rt);
    assert_eq!(rt.take_titlebar_action(), None);
    assert!(!rt.state.prefs.sidebar);
    for blocked in [false, true] {
        rt.update(|s, _| s.blocked = blocked);
        settle(&mut rt);
        let x = if blocked { 450. } else { 900. - 138. - 12. };
        let y = HEADER_HEIGHT / 2.;
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        // On Linux the compositor receives a drag only after motion.
        rt.pointer_move(x - 10., y);
        assert_eq!(rt.take_titlebar_action(), Some(TitlebarAction::Drag));
        rt.pointer_up(x - 10., y);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        assert_eq!(rt.take_titlebar_action(), Some(TitlebarAction::DoubleClick));
        rt.pointer_up(x, y);
    }
}
