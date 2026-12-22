//! Measure the same leaf in the whole notebook and inside its article. A
//! structural edit on a twelve-row page should not parse every other title.
use super::{Sample, Window, count, fixture, open_page, runtime, settle, summary};
use crate::State;
use rune::{Key, KeyEvent};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{env, fs};

/// The paired trace uses a direct command on both hosts. Keyboard Enter
/// runs in Rune's frame callback and may render the change one frame later.
pub(super) fn paired(rt: &mut Window, article: bool, report: &mut Value, rounds: usize) -> Vec<Vec<Sample>> {
    let id = rt.state.rows[4].id.clone();
    if article {
        let root = rt.state.rows[1].id.clone();
        rt.update(|s, tx| s.go(Some(root), tx));
        settle(rt);
        assert_eq!(rt.state.rows.len(), 12);
    }
    let i = if article { 2 } else { 4 };
    assert_eq!(rt.state.rows[i].id, id);
    report["edit_row"] = json!(i);
    report["page_rows"] = json!(rt.state.rows.len());
    report["target_sha256"] = json!(format!("{:x}", Sha256::digest(rt.state.rows[i].text.as_bytes())));
    (0..rounds).map(|_| round(rt, &id, false)).collect()
}

fn round(rt: &mut Window, id: &str, keyboard: bool) -> Vec<Sample> {
    let len = rt.state.rows.len();
    let can_undo = rt.state.doc.ws.history.can_undo();
    let i = *rt.state.row_by_id.get(id).unwrap();
    let next = rt.state.rows[i + 1].node;
    let label = rt.state.rows[i].text.clone();
    let mut samples = Vec::with_capacity(4);

    rt.update(|s, tx| s.focus(id, false, None, tx));
    settle(rt);
    assert!(runtime::visible(rt, id));
    samples.push(runtime::event(rt, "enter", |rt| {
        if keyboard {
            rt.key(KeyEvent { key: Key::Enter, mods: Default::default() });
        } else {
            rt.update(|s, tx| s.enter(id, tx));
        }
    }));
    assert_eq!(rt.state.rows.len(), len + 1);
    assert!(rt.state.rows[i + 1].text.is_empty());
    assert_eq!(rt.state.rows[i + 2].node, next);
    assert_eq!(rt.state.editing.as_deref(), Some(rt.state.rows[i + 1].id.as_str()));
    let added = rt.state.rows[i + 1].id.clone();
    if !keyboard {
        assert!(runtime::visible(rt, &added));
    }
    settle(rt);
    assert!(runtime::visible(rt, &added));

    samples.push(runtime::event(rt, "undo_enter", |rt| rt.update(State::undo)));
    assert_eq!(rt.state.rows.len(), len);
    assert_eq!(rt.state.rows[i].id, id);
    assert_eq!(rt.state.rows[i + 1].node, next);
    assert!(runtime::visible(rt, id));
    assert_eq!(rt.state.doc.ws.history.can_undo(), can_undo);
    settle(rt);

    samples.push(runtime::event(rt, "move_down", |rt| rt.update(|s, tx| s.move_row(id, true, tx))));
    assert_eq!(rt.state.rows[i].node, next);
    assert_eq!(rt.state.rows[i + 1].id, id);
    assert!(runtime::visible(rt, id));
    settle(rt);

    samples.push(runtime::event(rt, "undo_move", |rt| rt.update(State::undo)));
    assert_eq!(rt.state.rows.len(), len);
    assert_eq!(rt.state.rows[i].text, label);
    assert_eq!(rt.state.rows[i].id, id);
    assert_eq!(rt.state.rows[i + 1].node, next);
    assert!(rt.state.doc.ws.tree.journal_is_empty());
    assert_eq!(rt.state.doc.ws.history.can_undo(), can_undo);
    assert!(runtime::visible(rt, id));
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
        let rounds: Vec<_> = (0..1 + warmup + samples).map(|_| round(&mut rt, &id, true)).collect();
        result[page] = json!({"rows":size, "summary":summary(&rounds, warmup), "rounds":rounds});
    }
    result
}

#[test]
fn commands_draw_the_inserted_row_and_restore_the_initial_history() {
    for mode in ["opened", "imported"] {
        let (mut rt, _) = open_page(&fixture::corpus(12), mode);
        let mut home = json!({});
        let mut article = json!({});
        assert_eq!(paired(&mut rt, false, &mut home, 2).len(), 2);
        assert_eq!(paired(&mut rt, true, &mut article, 2).len(), 2);
        assert_eq!(home["target_sha256"], article["target_sha256"]);
    }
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
