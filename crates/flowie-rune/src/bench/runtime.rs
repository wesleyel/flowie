use super::report::{Sample, Trace};
use crate::{State, storage::Storage, tests::Window};
use flowie_doc::{Workspace, api::Outline};
use rune::{Env, Ime, Key, KeyEvent, Runtime, runtime::api::RuntimeConfig};

pub(super) fn open(ws: Workspace) -> Window {
    let mut doc = Outline::in_memory();
    doc.ws = ws;
    let mut state = State::new(Storage::default(), doc, false);
    state.prefs.sidebar = false;
    state.prefs.zh = true;
    state.prefs.font_size = 15.;
    let mut rt = Runtime::new(state, crate::view, (1280., 800.), Env::new(true, 1.));
    rt.configure(RuntimeConfig { on_key_capture: Some(State::keys), ..Default::default() });
    rt.window_focus(true);
    rt
}

pub(super) fn draw(rt: &mut Window) {
    rt.frame(1. / 60.);
}

pub(super) fn settle(rt: &mut Window) {
    draw(rt);
    rt.settle_all();
    draw(rt);
    assert!(rt.state.error.is_none(), "Rune editor reported an error");
}

fn event(rt: &mut Window, name: &'static str, send: impl FnOnce(&mut Window)) -> Sample {
    // Some Rune input handlers run *in* frame(). Report event dispatch and the
    // next frame separately. Only their total is an end-to-end interaction.
    let mut trace = Trace::start();
    send(rt);
    trace.mark("dispatch");
    draw(rt);
    trace.mark("frame");
    trace.finish(name)
}

fn visible(rt: &Window, id: &str) -> bool {
    rt.find(&format!("marker-{id}")).is_some_and(|(_, y)| (45.0..800.).contains(&y))
}

pub(super) fn type_char(rt: &mut Window, name: &'static str, row: usize) -> Sample {
    let id = rt.state.rows[row].id.clone();
    let before = rt.state.rows[row].text.clone();
    rt.update(|s, tx| s.focus(&id, false, Some((0, 0)), tx));
    settle(rt);
    assert!(visible(rt, &id), "typing target must be mounted");
    let tree = &rt.state.doc.ws.tree;
    let ordinary = tree.journal_is_empty() && !tree.has_mirrors();
    let revision = rt.state.layout_revision;
    let input = Ime::Commit("字".into());
    let sample = event(rt, name, |rt| rt.ime(input));
    assert_eq!(rt.state.rows[row].text.strip_prefix('字'), Some(&*before));
    if ordinary {
        assert_eq!(rt.state.layout_revision, revision, "ordinary typing rebuilt the page");
    }
    rt.key(KeyEvent { key: Key::Backspace, mods: Default::default() });
    settle(rt);
    rt.update(|s, tx| {
        s.settle();
        tx.blur();
    });
    settle(rt);
    assert!(rt.state.rows[row].text == before, "editing did not restore the original text");
    sample
}

pub(super) fn levels(rt: &mut Window, name: &'static str, depth: u32, expected: usize) -> Sample {
    let sample = event(rt, name, |rt| rt.update(|s, tx| s.show_levels(depth, tx)));
    assert_eq!(rt.state.rows.len(), expected);
    settle(rt);
    sample
}

pub(super) fn query(rt: &mut Window, term: &str, articles: Option<usize>) -> (Vec<Sample>, Vec<usize>) {
    let nodes = rt.state.rows.len();
    rt.update(State::find_here);
    settle(rt);
    let mut samples = Vec::new();
    let mut counts = Vec::new();
    let (prefix, suffix) = term.split_at(term.char_indices().next_back().unwrap().0);
    for (name, characters, filter, multiplier) in [("find", prefix, prefix, 2), ("narrow", suffix, term, 1)] {
        let input = Ime::Commit(characters.into());
        samples.push(event(rt, name, |rt| rt.ime(input)));
        assert!(rt.state.filter == filter, "find input was not applied on the first frame");
        let query = rt.state.doc.parse_query(filter);
        let hits = rt.state.row_by_id.matches(&rt.state.doc, rt.state.root.as_deref(), &query).expect("search roles");
        let first = &rt.state.rows[*hits.first().expect("missing search hit")];
        let count = hits.len();
        if let Some(n) = articles {
            assert_eq!(count, n * multiplier);
            assert!(hits.iter().all(|&i| rt.state.rows[i].text.contains(filter)));
        }
        assert!(visible(rt, &first.id), "first result was outside the viewport");
        counts.push(count);
        settle(rt);
    }
    rt.update(State::cancel_find);
    settle(rt);
    assert_eq!(rt.state.rows.len(), nodes);
    (samples, counts)
}

fn top(rt: &mut Window) {
    rt.update(|_, tx| tx.scroll_to_instant("page-scroll", 0., 0.));
    settle(rt);
}

pub(super) fn scroll(rt: &mut Window, wide: bool, steps: usize) -> Vec<Sample> {
    top(rt);
    let mut samples = Vec::with_capacity(steps + 1);
    let name = if wide { "wide_scroll" } else { "scroll" };
    for _ in 0..steps {
        samples.push(event(rt, name, |rt| rt.wheel(640., 400., -340.)));
    }
    settle(rt);
    assert!(rt.state.page_scroll > 0., "scroll workload needs more than one viewport");
    let target = rt.state.rows[rt.state.rows.len() * 3 / 4].id.clone();
    let key = if rt.state.virtualized() { target.clone() } else { format!("item-{target}") };
    let name = if wide { "wide_jump" } else { "jump" };
    samples.push(event(rt, name, |rt| rt.update(|_, tx| tx.scroll_key_to(key, 24.))));
    assert!(visible(rt, &target), "jump did not mount the destination row");
    top(rt);
    samples
}

/// Isolate the widest sibling set in the input. In the shared corpus this is
/// the 19,000 direct children of Wikipedia, with article bodies folded.
pub(super) fn wide_page(rt: &mut Window, articles: Option<usize>) -> usize {
    let tree = &rt.state.doc.ws.tree;
    let (parent, siblings) = std::iter::once(flowie_core::ROOT)
        .chain(rt.state.rows.iter().filter(|r| r.has_children).filter_map(|r| r.id.parse().ok()))
        .map(|id| (id, tree.children(tree.source(id)).len()))
        .max_by_key(|&(_, count)| count)
        .unwrap();
    if let Some(n) = articles {
        assert_eq!(siblings, n);
    }
    let root = (parent != flowie_core::ROOT).then(|| parent.to_string());
    rt.update(|s, tx| s.go(root, tx));
    settle(rt);
    rt.update(|s, tx| s.show_levels(1, tx));
    settle(rt);
    assert_eq!(rt.state.rows.len(), siblings);
    siblings
}

pub(super) fn wide_edit(rt: &mut Window) -> Vec<Sample> {
    let len = rt.state.rows.len();
    let id = rt.state.rows[0].id.clone();
    let mut samples = vec![type_char(rt, "wide_type", 0)];
    if rt.state.rows[0].has_children {
        for (name, fold) in [("wide_expand", false), ("wide_collapse", true)] {
            samples.push(event(rt, name, |rt| rt.update(|s, tx| s.collapse(&id, fold, tx))));
            assert_eq!(rt.state.rows[0].collapsed, fold);
            assert_eq!(rt.state.rows.len() == len, fold);
            settle(rt);
        }
    }
    samples
}
