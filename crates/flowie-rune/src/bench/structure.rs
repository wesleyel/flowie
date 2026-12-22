//! Measure the same leaf in the whole notebook and inside its article. A
//! structural edit on a twelve-row page should not parse every other title.
use super::{Sample, Window, count, fixture, open_page, runtime, settle, summary};
use crate::State;
use rune::{Key, KeyEvent};
use serde_json::json;
use std::{env, fs};

fn round(rt: &mut Window, id: &str) -> Vec<Sample> {
    let len = rt.state.rows.len();
    let i = *rt.state.row_by_id.get(id).unwrap();
    let next = rt.state.rows[i + 1].node;
    let label = rt.state.rows[i].text.clone();
    let mut samples = Vec::with_capacity(4);

    rt.update(|s, tx| s.focus(id, false, None, tx));
    settle(rt);
    assert!(runtime::visible(rt, id));
    samples.push(runtime::event(rt, "enter", |rt| {
        rt.key(KeyEvent { key: Key::Enter, mods: Default::default() });
    }));
    assert_eq!(rt.state.rows.len(), len + 1);
    assert!(rt.state.rows[i + 1].text.is_empty());
    assert_eq!(rt.state.rows[i + 2].node, next);
    assert_eq!(rt.state.editing.as_deref(), Some(rt.state.rows[i + 1].id.as_str()));
    settle(rt);

    samples.push(runtime::event(rt, "undo_enter", |rt| rt.update(State::undo)));
    assert_eq!(rt.state.rows.len(), len);
    assert_eq!(rt.state.rows[i].id, id);
    assert_eq!(rt.state.rows[i + 1].node, next);
    settle(rt);

    samples.push(runtime::event(rt, "move_down", |rt| rt.update(|s, tx| s.move_row(id, true, tx))));
    assert_eq!(rt.state.rows[i].node, next);
    assert_eq!(rt.state.rows[i + 1].id, id);
    settle(rt);

    samples.push(runtime::event(rt, "undo_move", |rt| rt.update(State::undo)));
    assert_eq!(rt.state.rows.len(), len);
    assert_eq!(rt.state.rows[i].text, label);
    assert_eq!(rt.state.rows[i].id, id);
    assert_eq!(rt.state.rows[i + 1].node, next);
    assert!(rt.state.doc.ws.tree.journal_is_empty());
    assert!(!rt.state.doc.ws.history.can_undo());
    settle(rt);
    samples
}

fn measure(articles: usize, warmup: usize, samples: usize) -> serde_json::Value {
    let (mut rt, _) = open_page(&fixture::corpus(articles), "opened");
    let nodes = 1 + 13 * articles;
    assert_eq!(rt.state.rows.len(), nodes);
    let article = rt.state.rows[1].id.clone();
    let id = rt.state.rows[4].id.clone();
    let mut result = json!({
        "nodes": nodes, "articles": articles, "warmup": warmup, "samples": samples,
        "timing": "Rune dispatch through first headless frame, excluding GPU presentation"
    });
    for (page, size) in [("home", nodes), ("article", 12)] {
        if page == "article" {
            rt.update(|s, tx| s.go(Some(article.clone()), tx));
            settle(&mut rt);
        }
        assert_eq!(rt.state.rows.len(), size);
        let rounds: Vec<_> = (0..1 + warmup + samples).map(|_| round(&mut rt, &id)).collect();
        result[page] = json!({"rows":size, "summary":summary(&rounds, warmup), "rounds":rounds});
    }
    result
}

#[test]
fn structural_edits_round_trip_on_static_and_virtual_pages() {
    let result = measure(12, 0, 1);
    assert!(result["home"]["rows"].as_u64().unwrap() > 96);
    assert_eq!(result["article"]["summary"]["undo_move"]["total"]["n"], 1);
}

#[test]
#[ignore = "explicit large-outline measurements"]
fn structural_edits() {
    let result = measure(
        count("FLOWIE_BENCH_ARTICLES", 19_000, 315..=100_000),
        count("FLOWIE_BENCH_WARMUP", 1, 0..=100),
        count("FLOWIE_BENCH_SAMPLES", 5, 1..=1000),
    );
    for page in ["home", "article"] {
        println!("RUNE_STRUCTURE {page} {}", result[page]["summary"]);
    }
    if let Some(path) = env::var_os("FLOWIE_BENCH_OUTPUT") {
        let file = fs::File::create_new(path).expect("choose a new JSON report path");
        serde_json::to_writer_pretty(file, &result).unwrap();
    }
}
