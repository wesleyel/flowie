//! Run in wasm under Node by scripts/ci/wasm-check.sh: two outlines sync through the bodies the
//! server would carry, with an in-memory backend standing in for it.
#![cfg(target_arch = "wasm32")]

use flowie_sync::wire::{ModifyRequest, ModifyResponse};
use flowie_sync::MemoryServer;
use flowie_wasm::Outline;
use wasm_bindgen_test::*;

/// What web/sync.js does, with `server` for fetch.
fn round(outline: &mut Outline, server: &mut MemoryServer) {
    while let Some(body) = outline.next_saves(50) {
        let request: ModifyRequest = serde_json::from_str(&body).unwrap();
        let answer = ModifyResponse { results: server.modify(request.saves) };
        outline.on_saved(&serde_json::to_string(&answer).unwrap()).unwrap();
    }
    let batch = server.changes(outline.cursor().as_deref(), 500);
    outline.on_fetched(&serde_json::to_string(&batch).unwrap()).unwrap();
}

#[wasm_bindgen_test]
fn two_browser_outlines_sync_and_keep_what_they_saved() {
    let mut server = MemoryServer::new();
    let mut a = Outline::open("a.sqlite", Some("memory".into())).unwrap();
    let mut b = Outline::open("b.sqlite", Some("memory".into())).unwrap();
    let x = a.create(None, 0, "from a browser").unwrap();
    a.set_text(&x, "from a browser, edited").unwrap();
    round(&mut a, &mut server);
    assert!(!a.has_unsent());
    round(&mut b, &mut server);
    let page: serde_json::Value = serde_json::from_str(&b.page(None, None).unwrap()).unwrap();
    assert_eq!(page[0]["text"], "from a browser, edited");

    b.set_completed(&x, true).unwrap();
    round(&mut b, &mut server);
    round(&mut a, &mut server);
    let page: serde_json::Value = serde_json::from_str(&a.page(None, None).unwrap()).unwrap();
    assert_eq!(page[0]["completed"], true);

    // A failed request leaves its saves to go again.
    a.set_text(&x, "offline edit").unwrap();
    let body = a.next_saves(50).unwrap();
    a.on_save_failed(&body, "offline").unwrap();
    assert!(a.has_unsent());
    round(&mut a, &mut server);
    assert!(!a.has_unsent());
}

#[wasm_bindgen_test]
fn structure_edits_and_breadcrumbs() {
    let mut o = Outline::open("structure.sqlite", Some("memory".into())).unwrap();
    let a = o.create(None, 0, "a").unwrap();
    let b = o.create_after(&a, "b").unwrap();
    assert!(o.indent(&b).unwrap(), "b goes under a");
    let page: serde_json::Value = serde_json::from_str(&o.page(None, None).unwrap()).unwrap();
    assert_eq!((page[1]["text"].as_str(), page[1]["depth"].as_u64()), (Some("b"), Some(1)));
    let path: serde_json::Value = serde_json::from_str(&o.path(&b).unwrap()).unwrap();
    assert_eq!(path.as_array().unwrap().iter().map(|p| p["text"].as_str().unwrap()).collect::<Vec<_>>(), ["a", "b"]);
    assert!(!o.outdent(&b, Some(a.clone())).unwrap(), "not out of the page it is zoomed into");
    assert!(o.outdent(&b, None).unwrap());
    o.set_collapsed(&a, true).unwrap();
    let page: serde_json::Value = serde_json::from_str(&o.page(None, None).unwrap()).unwrap();
    assert_eq!(page.as_array().unwrap().len(), 2);
    assert_eq!(page[1]["depth"], 0);
}

#[wasm_bindgen_test]
fn search_stars_today_and_undo() {
    let mut o = Outline::open("more.sqlite", Some("memory".into())).unwrap();
    let a = o.create(None, 0, "groceries").unwrap();
    o.create(Some(a.clone()), 0, "buy #milk").unwrap();
    o.create(None, 1, "work").unwrap();
    let found: serde_json::Value = serde_json::from_str(&o.page(None, Some("#milk".into())).unwrap()).unwrap();
    let texts: Vec<_> = found.as_array().unwrap().iter().map(|r| r["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["groceries", "buy #milk"], "the match and the bullet above it");

    o.set_starred(&a, true).unwrap();
    let starred: serde_json::Value = serde_json::from_str(&o.starred().unwrap()).unwrap();
    assert_eq!(starred[0]["text"], "groceries");
    let page: serde_json::Value = serde_json::from_str(&o.page(None, None).unwrap()).unwrap();
    assert_eq!(page[0]["starred"], true);
    assert_eq!(page[0]["image"], "", "a bullet that isn't an image shows none");

    let today = o.today();
    assert_eq!(o.today(), today, "the same page each time");
    assert!(o.undo());
    assert!(o.redo());
}

fn value(json: &str) -> serde_json::Value {
    serde_json::from_str(json).unwrap()
}

fn texts(o: &mut Outline, root: Option<String>) -> Vec<String> {
    value(&o.page(root, None).unwrap()).as_array().unwrap().iter().map(|r| r["text"].as_str().unwrap().to_string()).collect()
}

#[wasm_bindgen_test]
fn return_and_backspace_split_and_merge_in_utf16() {
    let mut o = Outline::open("keys.sqlite", Some("memory".into())).unwrap();
    let a = o.create(None, 0, "日😀 world").unwrap();
    // After 日😀: three UTF-16 units, as JavaScript counts them.
    let out = value(&o.enter(&a, 3, 3, None).unwrap());
    assert_eq!(out["structure_changed"], true);
    let focus = &out["focus"];
    assert_eq!((focus["start"].as_u64(), focus["end"].as_u64()), (Some(0), Some(0)));
    assert_eq!(texts(&mut o, None), ["日😀", " world"]);
    let back = value(&o.backspace_at_start(focus["id"].as_str().unwrap(), None).unwrap());
    assert_eq!((back["focus"]["id"].as_str(), back["focus"]["start"].as_u64()), (Some(a.as_str()), Some(3)));
    assert_eq!(texts(&mut o, None), ["日😀 world"]);
    assert!(o.can_undo() && !o.can_redo());
    assert!(o.undo());
    assert!(o.can_redo());
}

#[wasm_bindgen_test]
fn the_first_clients_calls_also_leave_their_outcome() {
    let mut o = Outline::open("outcome.sqlite", Some("memory".into())).unwrap();
    let a = o.create(None, 0, "a").unwrap();
    assert_eq!(value(&o.last_outcome())["focus"]["id"], a.as_str());
    let b = o.create_after(&a, "b").unwrap();
    assert!(o.indent(&b).unwrap());
    assert_eq!(value(&o.last_outcome())["structure_changed"], true);
    o.set_text(&b, "typed").unwrap();
    let out = value(&o.last_outcome());
    assert_eq!((out["changed_ids"][0].as_str(), out["structure_changed"].as_bool()), (Some(b.as_str()), Some(false)));
    let rows = value(&o.rows(vec![b.clone()], None).unwrap());
    assert_eq!((rows[0]["text"].as_str(), rows[0]["depth"].as_u64()), (Some("typed"), Some(1)));
    assert_eq!(o.page_levels(None).unwrap(), 2);
    assert_eq!(o.page_packed(None).unwrap()[..4], 2u32.to_le_bytes());
}

#[wasm_bindgen_test]
fn moves_drops_and_folding_levels() {
    let mut o = Outline::open("moves.sqlite", Some("memory".into())).unwrap();
    let a = o.create(None, 0, "a").unwrap();
    let b = o.create(Some(a.clone()), 0, "b").unwrap();
    let c = o.create(None, 1, "c").unwrap();
    assert_eq!(value(&o.move_up(&c, None).unwrap())["structure_changed"], true);
    assert_eq!(texts(&mut o, None), ["c", "a", "b"]);
    o.move_down(&c, None).unwrap();
    let place = o.drop_place(Some(a.clone()), Some(c.clone()), Some(b.clone()), 0, None, 1).unwrap();
    assert_eq!(value(&place), serde_json::json!({ "parent": b, "index": 0, "depth": 1 }));
    o.drop_bullet(&c, &place).unwrap();
    assert_eq!(texts(&mut o, Some(a.clone())), ["b", "c"]);
    assert_eq!(o.drop_place(Some(a.clone()), Some(a.clone()), Some(b.clone()), 0, None, 1).unwrap(), "null");
    o.expand_to_level(None, 1).unwrap();
    assert_eq!(texts(&mut o, None), ["a"]);
    o.expand_to_level(None, u32::MAX).unwrap();
    o.move_to(&c, None).unwrap();
    assert_eq!(texts(&mut o, None), ["a", "b", "c"]);
    o.set_completed(&c, true).unwrap();
    o.set_hide_completed(true);
    assert!(o.hide_completed());
    assert_eq!(texts(&mut o, None), ["a", "b"]);
}

#[wasm_bindgen_test]
fn markup_formats_search_links_journal_and_trash() {
    let runs = value(&flowie_wasm::markup("**粗** #tag"));
    assert_eq!((runs[1]["start"].as_u64(), runs[1]["bold"].as_bool()), (Some(2), Some(true)));
    assert_eq!(runs.as_array().unwrap().last().unwrap()["kind"]["type"], "tag");
    let formatted = value(&flowie_wasm::toggle_format("a b", 2, 3, "bold").unwrap());
    assert_eq!(formatted, serde_json::json!({ "text": "a **b**", "start": 4, "end": 5 }));
    let math = value(&flowie_wasm::toggle_format("a x", 2, 3, "math").unwrap());
    assert_eq!(math, serde_json::json!({ "text": "a $x$", "start": 3, "end": 4 }));
    let display_math = value(&flowie_wasm::toggle_format("a x", 2, 3, "display_math").unwrap());
    assert_eq!(display_math, serde_json::json!({ "text": "a $$x$$", "start": 4, "end": 5 }));
    assert!(flowie_wasm::toggle_format("a", 0, 1, "loud").is_err());

    let mut o = Outline::open("lists.sqlite", Some("memory".into())).unwrap();
    let a = o.create(None, 0, "**Errands**").unwrap();
    let milk = o.create(Some(a.clone()), 0, "buy milk #shop").unwrap();
    o.set_note(&milk, "oat").unwrap();
    assert_eq!(value(&o.search("oat", 10))[0]["id"], milk.as_str());
    assert_eq!(value(&o.quick_find("err", vec![], 10))[0]["text"], "Errands");
    assert_eq!(value(&o.bullet(&milk).unwrap())["path"][0]["text"], "Errands");
    assert_eq!(o.link(&a, "Untitled").unwrap(), format!("[Errands](flowie:{a})"));
    o.set_starred(&a, true).unwrap();
    let starred = value(&o.starred().unwrap());
    assert_eq!((starred[0]["text"].as_str(), starred[0]["plain"].as_str()), (Some("**Errands**"), Some("Errands")));
    assert_eq!(value(&o.index_pages())[0]["title"], "Errands");
    assert_eq!(value(&o.saved_searches()), serde_json::json!([]));
    o.create(None, 1, &format!("see [it](flowie:{a})")).unwrap();
    assert_eq!(value(&o.backlinks(&a).unwrap()).as_array().unwrap().len(), 1);

    let out = value(&o.open_day("2026-11-28").unwrap());
    assert_eq!(out["structure_changed"], true);
    let day = o.journal_day("2026-11-28").unwrap().unwrap();
    assert_eq!(o.journal_date(&day).as_deref(), Some("2026-11-28"));
    o.journal_append("2026-11-28", "first\nsecond").unwrap();
    assert_eq!(texts(&mut o, Some(day.clone())), ["first", "second"]);
    assert!(o.journal_day("tomorrow").is_err());

    o.delete(&milk).unwrap();
    let trash = value(&o.trashed());
    assert_eq!((trash[0]["id"].as_str(), trash[0]["count"].as_u64()), (Some(milk.as_str()), Some(1)));
    assert_eq!(value(&o.restore(&milk).unwrap())["focus"]["id"], milk.as_str());
    o.set_kind(&milk, "todo").unwrap();
    assert_eq!(value(&o.rows(vec![milk.clone()], Some(a.clone())).unwrap())[0]["kind"], "todo");
    assert_eq!(value(&o.rows(vec![milk.clone()], Some(a.clone())).unwrap())[0]["is_mirror"], false);
    assert_eq!(value(&o.rows(vec![milk.clone()], Some(a.clone())).unwrap())[0]["number"], 0);
    o.set_kind(&milk, "numbered").unwrap();
    assert_eq!(value(&o.rows(vec![milk.clone()], Some(a)).unwrap())[0]["number"], 1);
    let multi = o.create(None, 2, "line1\r\nline2").unwrap();
    assert_eq!(value(&o.rows(vec![multi], None).unwrap())[0]["text"], "line1\nline2");
    assert!(o.set_kind(&milk, "image").is_err());
    assert!(!o.is_empty());
}

#[wasm_bindgen_test]
fn a_local_outline_goes_to_the_server_when_sync_is_turned_on() {
    let mut server = MemoryServer::new();
    let mut a = Outline::open("local.sqlite", None).unwrap();
    let x = a.create(None, 0, "written before sync").unwrap();
    a.snapshot("local.sqlite.before-sync").unwrap();
    assert!(a.snapshot("local.sqlite.before-sync").is_err(), "a copy is never overwritten");
    let mut copy = Outline::open("local.sqlite.before-sync", None).unwrap();
    assert!(copy.page(None, None).unwrap().contains("written before sync"));

    assert!(a.set_remote(Some("memory".into())), "a backend it never synced with: everything goes");
    round(&mut a, &mut server);
    assert!(!a.has_unsent());
    // Off, an edit waits; back on with the same server, it goes, and nothing else again.
    assert!(!a.set_remote(None));
    a.set_text(&x, "edited while sync was off").unwrap();
    assert!(!a.set_remote(Some("memory".into())));
    let body = a.next_saves(50).unwrap();
    assert_eq!(serde_json::from_str::<ModifyRequest>(&body).unwrap().saves.len(), 1);
    a.on_save_failed(&body, "offline").unwrap();
    round(&mut a, &mut server);

    let mut b = Outline::open("joining.sqlite", None).unwrap();
    assert!(b.set_remote(Some("memory".into())));
    round(&mut b, &mut server);
    assert!(b.page(None, None).unwrap().contains("edited while sync was off"));
    assert_eq!(b.lost(), "[]");
    assert!(!b.dismiss_lost(0));
}

#[wasm_bindgen_test]
fn import_export_and_packages() {
    let page = |o: &mut Outline, root: Option<String>| -> serde_json::Value { serde_json::from_str(&o.page(root, None).unwrap()).unwrap() };
    let mut a = Outline::open("files-a.sqlite", None).unwrap();
    assert_eq!(a.import_text("- shared\n  - first\n- other\n", None).unwrap(), 3);
    assert_eq!(a.import_text("", None).unwrap(), 0);
    let rows = page(&mut a, None);
    let shared = rows[0]["id"].as_str().unwrap().to_string();
    assert!(a.export_text("markdown", Some(shared.clone())).unwrap().contains("first"));
    assert!(!a.export_text("text", Some(shared.clone())).unwrap().contains("other"));
    assert!(a.export_text("opml", None).unwrap().contains("<opml"));
    assert!(a.export_text("pdf", None).is_err());

    // The first import keeps the package's IDs, so a later version updates it.
    let mut b = Outline::open("files-b.sqlite", None).unwrap();
    let bytes = a.export_package(Some(shared.clone())).unwrap();
    let preview: serde_json::Value = serde_json::from_str(&b.package_preview(bytes.clone()).unwrap()).unwrap();
    assert_eq!((preview["title"].as_str(), preview["count"].as_u64()), (Some("shared"), Some(2)));
    assert_eq!(preview["comparison"]["already"], false);
    assert_eq!(b.package_import(None).unwrap(), 2);
    let preview: serde_json::Value = serde_json::from_str(&b.package_preview(bytes).unwrap()).unwrap();
    assert_eq!((preview["comparison"]["already"].as_bool(), preview["comparison"]["update"].is_null()), (Some(true), true));

    let first = page(&mut a, Some(shared.clone()))[0]["id"].as_str().unwrap().to_string();
    a.set_text(&first, "first, edited").unwrap();
    let preview: serde_json::Value = serde_json::from_str(&b.package_preview(a.export_package(Some(shared)).unwrap()).unwrap()).unwrap();
    assert_eq!(preview["comparison"]["update"]["changed"], 1);
    // An edit after the preview asks for a fresh look before updating.
    b.create(None, 0, "meanwhile").unwrap();
    assert!(b.package_apply_update(vec![]).is_err());
    b.package_apply_update(vec![]).unwrap();
    let texts: Vec<_> = page(&mut b, None).as_array().unwrap().iter().map(|r| r["text"].as_str().unwrap().to_string()).collect();
    assert!(texts.contains(&"first, edited".to_string()), "{texts:?}");

    assert!(b.package_preview(b"not a zip".to_vec()).is_err());
}

/// A 1×1 PNG.
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73,
    68, 65, 84, 120, 218, 99, 100, 248, 207, 80, 15, 0, 3, 134, 1, 128, 90, 52, 125, 107, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

#[wasm_bindgen_test]
fn images_are_staged_inserted_synced_and_packaged() {
    let page = |o: &mut Outline, root: Option<String>| -> serde_json::Value { serde_json::from_str(&o.page(root, None).unwrap()).unwrap() };
    let mut o = Outline::open("images.sqlite", Some("memory".into())).unwrap();
    let empty = o.create(None, 0, "").unwrap();
    let name = o.stage_image(PNG).unwrap();
    assert!(name.ends_with(".png"));
    assert!(o.stage_image(b"not an image").is_err());
    let added: serde_json::Value = serde_json::from_str(&o.insert_images(Some(empty.clone()), None).unwrap()).unwrap();
    assert_eq!(added["ids"][0].as_str(), Some(empty.as_str()), "the empty bullet takes the image");
    let rows = page(&mut o, None);
    assert_eq!((rows[0]["image"].as_str(), rows[0]["width"].as_u64()), (Some(name.as_str()), Some(1)));

    // A second image after an image bullet with a caption goes after it, as a new bullet.
    o.set_text(&empty, "caption").unwrap();
    o.stage_image(PNG).unwrap();
    let added: serde_json::Value = serde_json::from_str(&o.insert_images(Some(empty.clone()), None).unwrap()).unwrap();
    assert_ne!(added["ids"][0].as_str(), Some(empty.as_str()));
    assert_eq!(page(&mut o, None).as_array().unwrap().len(), 2);

    // Inserting an SVG into a non-image bullet with text converts it and keeps the text as caption.
    let text_id = o.create(None, 2, "vector caption").unwrap();
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80"/>"#;
    let svg_name = o.stage_image(svg).unwrap();
    assert!(svg_name.ends_with(".svg"));
    let added: serde_json::Value = serde_json::from_str(&o.insert_images(Some(text_id.clone()), None).unwrap()).unwrap();
    assert_eq!(added["ids"][0].as_str(), Some(text_id.as_str()));
    let rows = page(&mut o, None);
    assert_eq!(
        (rows[2]["text"].as_str(), rows[2]["image"].as_str(), rows[2]["width"].as_u64(), rows[2]["height"].as_u64()),
        (Some("vector caption"), Some(svg_name.as_str()), Some(120), Some(80))
    );
    o.backspace_at_start(&text_id, None).unwrap();
    let rows = page(&mut o, None);
    assert_eq!(
        (rows[2]["text"].as_str(), rows[2]["kind"].as_str(), rows[2]["image"].as_str()),
        (Some("vector caption"), Some("bullet"), Some(""))
    );
    o.delete(&text_id).unwrap();
    let second_id = rows[1]["id"].as_str().unwrap().to_string();
    o.delete(&second_id).unwrap();

    // Saves name the files to upload first.
    let body = o.next_saves(50).unwrap();
    assert_eq!(o.save_images(&body), vec![name.clone()]);
    assert!(o.keep_image(&name, PNG));
    assert!(!o.keep_image("0000.png", PNG));

    // Packages carry the files handed over, and give them back on import.
    assert_eq!(o.export_image_names(None), vec![name.clone()]);
    o.stage_export_image(name.clone(), PNG.to_vec());
    let bytes = o.export_package(None).unwrap();
    let mut other = Outline::open("images-b.sqlite", None).unwrap();
    let preview: serde_json::Value = serde_json::from_str(&other.package_preview(bytes).unwrap()).unwrap();
    assert_eq!(preview["images"], 1);
    assert_eq!(other.package_image_names(), vec![name.clone()]);
    assert_eq!(other.package_image(&name).as_deref(), Some(PNG));
    other.package_import(None).unwrap();
    assert_eq!(page(&mut other, None)[0]["image"].as_str(), Some(name.as_str()));
}

#[wasm_bindgen_test]
fn the_tutorial_seeds_and_stays_out_of_a_joined_outline() {
    let page = |o: &mut Outline| -> serde_json::Value { serde_json::from_str(&o.page(None, None).unwrap()).unwrap() };
    let mut o = Outline::open("tutorial.sqlite", None).unwrap();
    let text = "- Start here {{#start}} {{star}}\n  - See [the start](flowie:@start)\n  - Folded {{collapsed}}\n    - inside\n  - Logo {{image icon}}\n";
    let icon = o.stage_image(PNG).unwrap();
    let root = o.insert_tutorial(text, Some(icon.clone()), true);
    let rows = page(&mut o);
    assert_eq!(rows[0]["id"].as_str(), Some(root.as_str()));
    assert_eq!((rows[0]["text"].as_str(), rows[0]["starred"].as_bool()), (Some("Start here"), Some(true)));
    let inside: serde_json::Value = serde_json::from_str(&o.page(Some(root.clone()), None).unwrap()).unwrap();
    assert_eq!(inside[0]["text"].as_str(), Some(format!("See [the start](flowie:{root})").as_str()));
    assert_eq!(inside[1]["collapsed"], true);
    assert_eq!(inside[2]["image"].as_str(), Some(icon.as_str()));
    assert!(o.saved_searches().contains("is:todo is:open"));
    assert!(!o.undo(), "seeding isn't an undo step");

    assert_eq!(o.untouched_tutorial().as_deref(), Some(root.as_str()));
    assert!(o.discard_tutorial(&root));
    assert_eq!(page(&mut o).as_array().unwrap().len(), 0);
    assert!(o.untouched_tutorial().is_none());

    // Help's copy goes at the end, as an undo step.
    o.create(None, 0, "mine").unwrap();
    let again = o.insert_tutorial(text, None, false);
    assert_eq!(page(&mut o)[1]["id"].as_str(), Some(again.as_str()));
    assert!(o.untouched_tutorial().is_none(), "not all the outline holds");
}

/// A long page loads whole (the page draws only what is near the window). Kept small here:
/// a debug build is slow; a release build reads 10,000 rows in well under a second.
#[wasm_bindgen_test]
fn a_long_page() {
    let mut o = Outline::open("large.sqlite", None).unwrap();
    let text: String = (0..2_000).map(|i| format!("- bullet {i}\n")).collect();
    assert_eq!(o.import_text(&text, None).unwrap(), 2_000);
    let page: serde_json::Value = serde_json::from_str(&o.page(None, None).unwrap()).unwrap();
    assert_eq!(page.as_array().unwrap().len(), 2_000);
}

#[wasm_bindgen_test]
fn conflicting_text_edits_keep_a_conflict_copy_to_restore() {
    let mut server = MemoryServer::new();
    let mut a = Outline::open("conflict-a.sqlite", Some("memory".into())).unwrap();
    let mut b = Outline::open("conflict-b.sqlite", Some("memory".into())).unwrap();
    let x = a.create(None, 0, "start").unwrap();
    round(&mut a, &mut server);
    round(&mut b, &mut server);

    a.set_text(&x, "from a").unwrap();
    b.set_text(&x, "from b").unwrap();
    round(&mut a, &mut server);
    round(&mut b, &mut server);
    round(&mut a, &mut server);

    let loser = if !value(&a.lost()).as_array().unwrap().is_empty() { &mut a } else { &mut b };
    assert_eq!(value(&loser.lost()).as_array().unwrap().len(), 1);
    assert_eq!(value(&loser.restore_lost(0))["structure_changed"], true);
    assert_eq!(value(&loser.lost()), serde_json::json!([]));
    assert_eq!(texts(loser, None).len(), 2);
}

#[wasm_bindgen_test]
fn cursor_tracks_sync_checkpoint_and_empty_zoom_page() {
    let mut server = MemoryServer::new();
    let mut a = Outline::open("cursor-a.sqlite", Some("memory".into())).unwrap();
    assert!(a.cursor().is_none());

    let x = a.create(None, 0, "first").unwrap();
    assert!(a.cursor().is_none());
    assert_eq!(texts(&mut a, Some(x.clone())), Vec::<String>::new());

    round(&mut a, &mut server);
    let first_cursor = a.cursor().expect("cursor after first sync round");

    a.set_text(&x, "updated").unwrap();
    round(&mut a, &mut server);
    let second_cursor = a.cursor().expect("cursor after second sync round");
    assert_ne!(first_cursor, second_cursor);
}
