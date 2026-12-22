//! Pop one transient mode per committed gesture. Modal surfaces use Rune's own
//! escape handling. At home we remove our handler to preserve system Back.
use crate::State;
use rune::{El, TextEdit, Tx};

fn available(s: &State) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    if s.sync.visible() {
        return false;
    }
    !s.blocked
        && !s.overlay.visible()
        && s.sidebar.calendar.is_none()
        && s.lifting.is_none()
        && !s.fields.values().any(TextEdit::is_composing)
        && s.math.as_ref().is_none_or(|d| !d.is_composing())
        && s.find.as_ref().is_none_or(|f| !f.input.is_composing())
        && (s.drawer
            || s.find.is_some()
            || s.math.is_some()
            || s.slash.is_some()
            || !s.selected.is_empty()
            || s.editing.is_some()
            || !s.back.is_empty()
            || !s.filter.is_empty()
            || s.root.is_some()
            || s.trash)
}

fn commit(s: &mut State, tx: &mut Tx) -> bool {
    if !available(s) {
        return false;
    }
    if s.drawer {
        s.drawer = false;
    } else if s.find.is_some() {
        s.cancel_find(tx);
    } else if s.math.is_some() {
        crate::formula::back(s, tx);
    } else if s.slash.is_some() {
        s.slash = None;
    } else if !s.selected.is_empty() {
        if s.touch_more {
            s.touch_more = false;
        } else {
            s.clear_selection();
        }
    } else if let Some(id) = s.editing.clone() {
        // Changing focus drops the bound TextEdit. Keep the draft available
        // if the edit wasn't accepted by the document (including a query).
        if let Some(edit) = s.field_key.as_ref().and_then(|k| s.fields.get(k))
            && s.raw(&id, s.note_mode) != Some(edit.text.as_str())
        {
            s.hint(s.tr("Keep this edit open until it is saved.", "当前编辑未保存，请先检查内容。"));
            return true;
        }
        if s.note_mode {
            s.focus(&id, false, None, tx);
            return true;
        }
        // iOS has no Android-style fallback Escape after a leading-edge pan.
        // Dismiss the current editor before leaving the page on either platform.
        s.settle();
        tx.blur();
    } else if tx.text_focused() {
        return false;
    } else if !s.back.is_empty() {
        s.move_history(true, tx);
    } else if !s.filter.is_empty() {
        s.apply_filter(String::new(), tx);
        s.back.clear();
    } else {
        // A restored notebook starts on the last page with an empty history.
        s.go(None, tx);
        s.back.clear();
    }
    true
}

#[cfg(any(target_os = "android", test))]
pub(crate) fn android(root: El, s: &State) -> El {
    if !available(s) {
        return root;
    }
    root.on_back_gesture(|s: &mut State, event, tx| match event {
        rune::BackGestureEvent::Committed => commit(s, tx),
        _ => true,
    })
}

#[cfg(any(target_os = "ios", test))]
pub(crate) fn ios(root: El, s: &State) -> El {
    if !available(s) {
        return root;
    }
    root.on_edge_drag(rune::SwipeEdge::Left, 22., |s: &mut State, drag, tx| {
        if drag.phase == rune::Phase::Up && !drag.cancelled() && drag.dx >= 56. && drag.dx > drag.dy.abs() {
            commit(s, tx);
        }
    })
}

#[cfg(test)]
mod tests {
    use crate::{
        State,
        edit::field,
        tests::{Window, click, commit, empty, frame, key},
    };
    use rune::{
        BackGestureEvent::{Cancelled, Committed},
        Env, Ime, Key, Runtime,
        runtime::api::RuntimeConfig,
    };

    fn page(body: &str) -> (Window, String) {
        let mut s = empty();
        s.doc.import_text(&format!("- Page\n  - {body}"), None).unwrap();
        s.refresh(true);
        s.go(Some(s.rows[0].id.clone()), &mut rune::Tx::default());
        let id = s.rows[0].id.clone();
        let mut rt = Runtime::new(s, |s, cx| super::android(crate::view(s, cx), s), (390., 680.), Env::new(true, 1.));
        rt.configure(RuntimeConfig { on_key_capture: Some(State::keys), ..Default::default() });
        rt.window_focus(true);
        frame(&mut rt);
        (rt, id)
    }

    fn back(rt: &mut Window) {
        assert!(rt.back_gesture(Committed));
        frame(rt);
        assert!(rt.state.root.is_some());
    }

    #[test]
    fn back_protects_math_during_preedit_and_requires_explicit_discard() {
        let (mut rt, id) = page("前 $x$ 后");
        let formula = format!("{}-formula-{}", field(&id, false), "前 ".len());
        click(&mut rt, &formula);
        back(&mut rt);
        assert!(rt.state.math.is_none() && rt.state.editing.is_some());
        key(&mut rt, Key::Function(2));
        assert!(rt.state.math.is_some());
        rt.ime(Ime::Preedit("jia".into(), None, vec![]));
        frame(&mut rt);
        assert!(!rt.back_gesture(Committed));
        assert!(rt.state.math.as_ref().unwrap().is_composing());
        commit(&mut rt, "x+1");
        click(&mut rt, "math-more");
        rt.back_gesture(Cancelled);
        frame(&mut rt);
        assert!(rt.find("math-copy").is_some());
        back(&mut rt);
        assert!(rt.find("math-copy").is_none());
        back(&mut rt);
        assert!(rt.find("math-warning").is_some());
        assert_eq!(rt.state.rows[0].text, "前 $x$ 后");
        click(&mut rt, "math-apply");
        assert_eq!(rt.state.rows[0].text, "前 $x+1$ 后");
    }

    #[test]
    fn back_keeps_note_then_query_and_never_drops_unaccepted_input() {
        let (mut rt, id) = page("{{query is:todo}}");
        rt.update(|s, tx| s.focus(&id, true, None, tx));
        frame(&mut rt);
        commit(&mut rt, "备注");
        back(&mut rt);
        assert_eq!(rt.state.rows[0].note, "备注");
        assert!(!rt.state.note_mode && rt.state.editing.as_ref() == Some(&id));
        rt.update(|s, tx| s.focus(&id, false, Some((15, 15)), tx));
        frame(&mut rt);
        commit(&mut rt, " is:open");
        back(&mut rt);
        assert!(rt.state.editing.is_none());
        assert_eq!(rt.state.rows[0].text, "{{query is:todo is:open}}");
        assert!(rt.find(&format!("query-results-{id}")).is_some());
        click(&mut rt, &format!("query-{id}"));
        rt.update(|s, _| s.bind_field(&id, false).unwrap().insert(" extra"));
        frame(&mut rt);
        back(&mut rt);
        assert!(rt.state.fields[&field(&id, false)].text.contains(" extra"));
    }
}
