use gpui::{
    div, point, prelude::*, px, Context, Entity, EntityInputHandler, FocusHandle, Render, ScrollHandle, SharedString, TestAppContext,
    Window,
};

use flowie_ui::components::package_modal::{
    PackageConflictView, PackageExportIntent, PackageExportView, PackageImportIntent, PackageImportView, PackageLayout, PackagePreviewLine,
    ACTION_GAP as PACKAGE_ACTION_GAP,
};
use flowie_ui::components::templates_modal::{
    TemplateEditorConflict, TemplateEditorView, TemplateIntent, TemplateItemView, TemplateLayout, TemplatesSheet,
};
use flowie_ui::components::trash::{TrashCopy, TrashIntent, TrashLayout, TrashList, TrashRowView};
use flowie_ui::components::TextField;
use flowie_ui::config::LineSpacing;
use flowie_ui::ui::theme::{ActiveTheme, ThemeOptions};

use crate::{
    click, click_all, click_and_draw, draw, init_default_theme, mount_view, replace_field_text, resize_and_draw, set_window_theme, win,
};

struct StandaloneTrashConsumer {
    rows: Vec<TrashRowView>,
    max_width: Option<f32>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    intents: Vec<TrashIntent>,
}

impl Render for StandaloneTrashConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        TrashList {
            rows: &self.rows,
            copy: TrashCopy {
                retention: "30 days".into(),
                empty: "Trash is empty".into(),
                restore: "Restore".into(),
                delete_forever: "Delete".into(),
            },
            spacing: LineSpacing::Normal,
            max_width: self.max_width,
        }
        .paint(
            window,
            &self.scroll,
            &self.focus,
            cx,
            cx.listener(|this, intent: &TrashIntent, _, cx| {
                this.intents.push(*intent);
                cx.notify();
            }),
        )
    }
}

#[gpui::test]
fn trash_list_consumer_renders_rows_and_emits_restore_and_delete_intents(cx: &mut TestAppContext) {
    let theme = init_default_theme(cx);

    // Stacked layout on a narrow viewport places Restore at the left edge and Delete at the right edge.
    let layout = TrashLayout::measure(360., None, 16., theme.content.body.size, f32::from(theme.font_size.body));
    assert!(layout.stacked);

    let (view, cx) = mount_view(cx, win(360., 480.), |_, cx| StandaloneTrashConsumer {
        rows: vec![
            TrashRowView { title: "Draft outline".into(), meta: "2 items · 1d ago".into() },
            TrashRowView { title: "Archived notes".into(), meta: "5 items · 3d ago".into() },
        ],
        max_width: None,
        scroll: ScrollHandle::new(),
        focus: cx.focus_handle(),
        intents: Vec::new(),
    });

    // Row 0 actions sit below the 1-line retention header and 2-line description.
    click(cx, point(px(48.), px(124.)));
    click(cx, point(px(312.), px(124.)));

    view.read_with(cx, |v, _| {
        assert_eq!(v.intents, vec![TrashIntent::Restore(0), TrashIntent::DeleteForever(0)]);
    });

    // Empty state renders cleanly without panicking.
    view.update(cx, |v, cx| {
        v.rows.clear();
        cx.notify();
    });
    draw(cx);
}

struct StandalonePackageExportConsumer {
    title_field: Entity<TextField>,
    desc_field: Entity<TextField>,
    has_completed: bool,
    include_completed: bool,
    author_name: String,
    scroll: ScrollHandle,
    focus: FocusHandle,
    intents: Vec<PackageExportIntent>,
}

impl StandalonePackageExportConsumer {
    fn new(cx: &mut Context<Self>) -> Self {
        let title_field = cx.new(|cx| TextField::new(cx).with_single_line_viewport(true).with_text("Project Plan"));
        let desc_field = cx.new(|cx| TextField::new(cx).with_single_line_viewport(true).with_placeholder("Optional description"));
        Self {
            title_field,
            desc_field,
            has_completed: true,
            include_completed: true,
            author_name: "Ada".into(),
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            intents: Vec::new(),
        }
    }

    fn on_intent(&mut self, intent: &PackageExportIntent, _window: &mut Window, cx: &mut Context<Self>) {
        self.intents.push(*intent);
        if matches!(intent, PackageExportIntent::ToggleIncludeCompleted) {
            self.include_completed = !self.include_completed;
        }
        cx.notify();
    }
}

impl Render for StandalonePackageExportConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let layout = PackageLayout::measure(window.viewport_size(), theme.ui_scale, false);
        let item_count = if self.include_completed { 12 } else { 8 };
        let summary: SharedString =
            format!("{item_count} items · {} KB · {}", self.title_field.read(cx).text().len(), self.desc_field.read(cx).text().len())
                .into();
        let view = PackageExportView {
            summary,
            author_name: self.author_name.clone().into(),
            has_completed: self.has_completed,
            include_completed: self.include_completed,
        };
        div().relative().size_full().child(view.paint_modal(
            layout,
            &self.focus,
            self.title_field.clone(),
            self.desc_field.clone(),
            &self.scroll,
            cx,
            cx.listener(Self::on_intent),
        ))
    }
}

struct StandalonePackageImportConsumer {
    title: String,
    from: String,
    summary: String,
    description: Option<String>,
    preview: Vec<(usize, &'static str)>,
    more_preview: usize,
    parent_label: String,
    has_completed: bool,
    keep_completion: bool,
    already: bool,
    can_update: bool,
    note: Option<String>,
    conflicts: Vec<(usize, &'static str, &'static str, bool)>,
    more_conflicts: usize,
    scroll: ScrollHandle,
    focus: FocusHandle,
    intents: Vec<PackageImportIntent>,
}

impl StandalonePackageImportConsumer {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            title: "Notebook".into(),
            from: "Ada · Today".into(),
            summary: "10 items · 4 KB".into(),
            description: Some("Shared outline notes".into()),
            preview: vec![(0, "Notebook"), (1, "Part 0"), (1, "Part 1")],
            more_preview: 7,
            parent_label: "Home".into(),
            has_completed: true,
            keep_completion: true,
            already: false,
            can_update: false,
            note: None,
            conflicts: Vec::new(),
            more_conflicts: 0,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            intents: Vec::new(),
        }
    }

    fn on_intent(&mut self, intent: &PackageImportIntent, _window: &mut Window, cx: &mut Context<Self>) {
        self.intents.push(*intent);
        match *intent {
            PackageImportIntent::ToggleKeepCompletion => self.keep_completion = !self.keep_completion,
            PackageImportIntent::SetConflict { index, take_theirs } => {
                if let Some(c) = self.conflicts.get_mut(index) {
                    c.3 = take_theirs;
                }
            }
            PackageImportIntent::PickParent => self.parent_label = "Inbox".into(),
            PackageImportIntent::ImportCopy | PackageImportIntent::Confirm | PackageImportIntent::Close => {}
        }
        cx.notify();
    }
}

impl Render for StandalonePackageImportConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let layout = PackageLayout::measure(window.viewport_size(), theme.ui_scale, self.can_update);
        let view = PackageImportView {
            title: self.title.clone().into(),
            from: self.from.clone().into(),
            summary: self.summary.clone().into(),
            description: self.description.clone().map(Into::into),
            preview: self.preview.iter().map(|&(depth, text)| PackagePreviewLine { depth, text: text.into() }).collect(),
            more_preview: self.more_preview,
            parent_label: self.parent_label.clone().into(),
            has_completed: self.has_completed,
            keep_completion: self.keep_completion,
            already: self.already,
            can_update: self.can_update,
            note: self.note.clone().map(Into::into),
            conflicts: self
                .conflicts
                .iter()
                .map(|&(key, mine, theirs, take_theirs)| PackageConflictView { key, mine: mine.into(), theirs: theirs.into(), take_theirs })
                .collect(),
            more_conflicts: self.more_conflicts,
        };
        div().relative().size_full().child(view.paint_modal(layout, &self.focus, &self.scroll, cx, cx.listener(Self::on_intent)))
    }
}

#[gpui::test]
fn package_export_consumer_renders_fields_and_emits_intents(cx: &mut TestAppContext) {
    init_default_theme(cx);

    let win_size = win(900., 720.);
    let (view, cx) = mount_view(cx, win_size, |_, cx| StandalonePackageExportConsumer::new(cx));

    // Edit title & description TextFields.
    let (title_field, desc_field) = view.read_with(cx, |v, _| (v.title_field.clone(), v.desc_field.clone()));
    cx.update(|window, cx| {
        title_field.update(cx, |f, cx| f.replace_text_in_range(None, " v2", window, cx));
        desc_field.update(cx, |f, cx| f.replace_text_in_range(None, "Notes", window, cx));
    });
    cx.run_until_parked();
    draw(cx);

    let (scroll_bounds, checkbox_bounds, author_bounds, button_h) = view.read_with(cx, |v, cx| {
        let layout = PackageLayout::measure(win_size, cx.theme().ui_scale, false);
        (
            v.scroll.bounds(),
            v.scroll.bounds_for_item(3).expect("include_completed checkbox bounds"),
            v.scroll.bounds_for_item(4).expect("author row bounds"),
            layout.button,
        )
    });
    assert!(scroll_bounds.size.width > px(300.) && scroll_bounds.size.height > px(100.));

    // Click checkbox row -> ToggleIncludeCompleted.
    click(cx, point(checkbox_bounds.left() + px(24.), checkbox_bounds.center().y));
    view.read_with(cx, |v, _| assert!(!v.include_completed));

    // Click "Change" author link -> OpenGeneralSettings.
    click(cx, point(author_bounds.right() - px(16.), author_bounds.center().y));

    // Click footer primary ("Export") and secondary ("Cancel") buttons.
    let footer_y = scroll_bounds.bottom() + px(2. * PACKAGE_ACTION_GAP) + button_h * 0.5;
    let export_pt = point(scroll_bounds.right() - px(20.), footer_y);
    let cancel_pt = point(scroll_bounds.left() + px(20.), footer_y);
    click_all(cx, &[export_pt, cancel_pt]);

    // Focus scrim and test Enter -> Confirm, Escape -> Close, plus dark narrow render.
    let focus = view.read_with(cx, |v, _| v.focus.clone());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    view.read_with(cx, |v, _| {
        assert_eq!(
            v.intents,
            vec![
                PackageExportIntent::ToggleIncludeCompleted,
                PackageExportIntent::OpenGeneralSettings,
                PackageExportIntent::Confirm,
                PackageExportIntent::Close,
                PackageExportIntent::Confirm,
                PackageExportIntent::Close,
            ]
        );
    });

    set_window_theme(cx, ThemeOptions { dark: true, ui_size: 18, ..Default::default() });
    resize_and_draw(cx, win(360., 640.));
    view.read_with(cx, |v, _| assert!(v.scroll.bounds().size.height > px(0.)));
}

#[gpui::test]
fn package_import_consumer_renders_preview_and_conflicts_and_emits_intents(cx: &mut TestAppContext) {
    init_default_theme(cx);

    let win_size = win(900., 720.);
    let (view, cx) = mount_view(cx, win_size, |_, cx| StandalonePackageImportConsumer::new(cx));

    // First verify initial import preview state (put_in + keep_completion).
    let (scroll_bounds, button_h) = view.read_with(cx, |v, cx| {
        let layout = PackageLayout::measure(win_size, cx.theme().ui_scale, false);
        (v.scroll.bounds(), layout.button)
    });
    let footer_y = scroll_bounds.bottom() + px(2. * PACKAGE_ACTION_GAP) + button_h * 0.5;
    click(cx, point(scroll_bounds.right() - px(20.), footer_y));

    // Switch to update + conflict resolution view without more_conflicts so last segment sits at body bottom.
    view.update(cx, |v, cx| {
        v.can_update = true;
        v.already = true;
        v.has_completed = false;
        v.note = Some("1 change, 2 conflicts".into());
        v.conflicts = vec![(11, "Local alpha", "Incoming alpha", false), (12, "Local beta", "Incoming beta", false)];
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx);

    let (scroll_bounds, body_bounds, button_h) = view.read_with(cx, |v, cx| {
        let layout = PackageLayout::measure(win_size, cx.theme().ui_scale, true);
        (v.scroll.bounds(), v.scroll.bounds_for_item(0).expect("import body bounds"), layout.button)
    });

    // Click "Take theirs" segment on the second conflict row at the bottom of `body`.
    let seg_y = body_bounds.bottom() - button_h * 0.5;
    click(cx, point(body_bounds.left() + px(130.), seg_y));

    // Click "Import a Copy", "Update", and "Cancel" in footer.
    let footer_y = scroll_bounds.bottom() + px(2. * PACKAGE_ACTION_GAP) + button_h * 0.5;
    let copy_pt = point(scroll_bounds.right() - px(110.), footer_y);
    let update_pt = point(scroll_bounds.right() - px(20.), footer_y);
    let cancel_pt = point(scroll_bounds.left() + px(20.), footer_y);
    click_all(cx, &[copy_pt, update_pt, cancel_pt]);

    // Verify Escape on focused scrim also emits Close.
    let focus = view.read_with(cx, |v, _| v.focus.clone());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    view.read_with(cx, |v, _| {
        assert!(v.conflicts[1].3, "second conflict must be switched to take_theirs");
        assert_eq!(
            v.intents,
            vec![
                PackageImportIntent::Confirm,
                PackageImportIntent::SetConflict { index: 1, take_theirs: true },
                PackageImportIntent::ImportCopy,
                PackageImportIntent::Confirm,
                PackageImportIntent::Close,
                PackageImportIntent::Close,
            ]
        );
    });
}

#[derive(Clone)]
struct MemoryTemplate {
    key: usize,
    custom_name: String,
    abbr: String,
    node_label: String,
    path: String,
}

impl MemoryTemplate {
    fn title(&self) -> &str {
        if self.custom_name.is_empty() {
            &self.node_label
        } else {
            &self.custom_name
        }
    }
}

struct StandaloneTemplatesConsumer {
    query_field: Entity<TextField>,
    name_field: Entity<TextField>,
    abbr_field: Entity<TextField>,
    all: Vec<MemoryTemplate>,
    visible: Vec<usize>,
    selected: usize,
    editing_key: Option<usize>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    dismissed: bool,
    jumped_keys: Vec<usize>,
    intents: Vec<TemplateIntent>,
}

impl StandaloneTemplatesConsumer {
    fn new(cx: &mut Context<Self>) -> Self {
        let host = cx.weak_entity();
        let query_field = cx.new(|cx| {
            TextField::new(cx).with_placeholder("Filter templates").with_embedded(true).on_change(move |text, _, cx| {
                let owned = text.to_owned();
                let _ = host.update(cx, |this, cx| {
                    this.selected = 0;
                    this.rebuild_visible(&owned);
                    cx.notify();
                });
            })
        });
        let name_field = cx.new(|cx| TextField::new(cx).with_placeholder("Template name"));
        let host_abbr = cx.weak_entity();
        let abbr_field = cx.new(|cx| {
            TextField::new(cx).with_placeholder("abbr").on_change(move |_, _, cx| {
                let _ = host_abbr.update(cx, |_, cx| cx.notify());
            })
        });
        let all = vec![
            MemoryTemplate {
                key: 10,
                custom_name: "Meeting Notes".into(),
                abbr: "meet".into(),
                node_label: "Weekly Sync".into(),
                path: "Work › Templates".into(),
            },
            MemoryTemplate {
                key: 11,
                custom_name: String::new(),
                abbr: "meet".into(),
                node_label: "Daily Standup".into(),
                path: "Work › Routines".into(),
            },
            MemoryTemplate {
                key: 12,
                custom_name: "Bug Triage".into(),
                abbr: "bug".into(),
                node_label: "Issue Template".into(),
                path: "Engineering".into(),
            },
        ];
        let visible = (0..all.len()).collect();
        Self {
            query_field,
            name_field,
            abbr_field,
            all,
            visible,
            selected: 0,
            editing_key: None,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            dismissed: false,
            jumped_keys: Vec::new(),
            intents: Vec::new(),
        }
    }

    fn rebuild_visible(&mut self, query: &str) {
        let q = query.trim().trim_start_matches('/').to_ascii_lowercase();
        self.visible = self
            .all
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                q.is_empty()
                    || item.custom_name.to_ascii_lowercase().contains(&q)
                    || item.abbr.to_ascii_lowercase().contains(&q)
                    || item.node_label.to_ascii_lowercase().contains(&q)
            })
            .map(|(ix, _)| ix)
            .collect();
        if self.visible.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.visible.len() {
            self.selected = self.visible.len() - 1;
        }
    }

    fn on_intent(&mut self, intent: &TemplateIntent, window: &mut Window, cx: &mut Context<Self>) {
        self.intents.push(*intent);
        match *intent {
            TemplateIntent::FocusQuery => self.query_field.update(cx, |f, cx| f.focus(window, cx)),
            TemplateIntent::Jump(ix) => {
                if let Some(&all_ix) = self.visible.get(ix) {
                    self.selected = ix;
                    self.jumped_keys.push(self.all[all_ix].key);
                }
            }
            TemplateIntent::BeginEdit(ix) => {
                if let Some(&all_ix) = self.visible.get(ix) {
                    let item = &self.all[all_ix];
                    self.selected = ix;
                    self.editing_key = Some(item.key);
                    let name = item.custom_name.clone();
                    let abbr = item.abbr.clone();
                    self.name_field.update(cx, |f, cx| {
                        f.set_text(name, false, cx);
                        f.focus(window, cx);
                    });
                    self.abbr_field.update(cx, |f, cx| f.set_text(abbr, false, cx));
                }
            }
            TemplateIntent::Remove(ix) => {
                if let Some(&all_ix) = self.visible.get(ix) {
                    let key = self.all[all_ix].key;
                    if self.editing_key == Some(key) {
                        self.editing_key = None;
                    }
                    self.all.remove(all_ix);
                    let q = self.query_field.read(cx).text().to_owned();
                    self.rebuild_visible(&q);
                    self.query_field.update(cx, |f, cx| f.focus(window, cx));
                }
            }
            TemplateIntent::SaveEdit => {
                if let Some(key) = self.editing_key.take() {
                    let name = self.name_field.read(cx).text().to_owned();
                    let abbr = self.abbr_field.read(cx).text().trim_start_matches('/').to_owned();
                    if let Some(item) = self.all.iter_mut().find(|it| it.key == key) {
                        item.custom_name = name;
                        item.abbr = abbr;
                    }
                    let q = self.query_field.read(cx).text().to_owned();
                    self.rebuild_visible(&q);
                }
                self.query_field.update(cx, |f, cx| f.focus(window, cx));
            }
            TemplateIntent::CancelEdit => {
                self.editing_key = None;
                self.query_field.update(cx, |f, cx| f.focus(window, cx));
            }
            TemplateIntent::Dismiss => {
                self.dismissed = true;
            }
        }
        cx.notify();
    }
}

impl Render for StandaloneTemplatesConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let layout = TemplateLayout::measure(window.viewport_size(), theme.ui_scale);
        let mut counts = std::collections::HashMap::new();
        for item in &self.all {
            if !item.abbr.is_empty() {
                *counts.entry(item.abbr.to_ascii_lowercase()).or_insert(0usize) += 1;
            }
        }
        let mut editing = None;
        let items = self
            .visible
            .iter()
            .enumerate()
            .map(|(ix, &all_ix)| {
                let item = &self.all[all_ix];
                if self.editing_key == Some(item.key) {
                    let cur_abbr = self.abbr_field.read(cx).text().trim_start_matches('/').to_ascii_lowercase();
                    let conflict = (!cur_abbr.is_empty()).then(|| {
                        self.all.iter().find(|other| other.key != item.key && other.abbr.to_ascii_lowercase() == cur_abbr).map(|other| {
                            TemplateEditorConflict {
                                abbr: self.abbr_field.read(cx).text().trim_start_matches('/').to_owned().into(),
                                name: other.title().to_owned().into(),
                            }
                        })
                    });
                    editing = Some(TemplateEditorView {
                        index: ix,
                        source: format!("{} · {}", item.node_label, item.path).into(),
                        conflict: conflict.flatten(),
                    });
                }
                let path = if layout.stacked { item.path.rsplit(" › ").next().unwrap_or(&item.path) } else { &item.path };
                let source = if item.custom_name.is_empty() { path.to_owned() } else { format!("{} · {path}", item.node_label) };
                let duplicate = !item.abbr.is_empty() && counts.get(&item.abbr.to_ascii_lowercase()).copied().unwrap_or(0) > 1;
                TemplateItemView {
                    key: item.key,
                    title: item.title().to_owned().into(),
                    source: source.into(),
                    abbr: item.abbr.clone().into(),
                    duplicate,
                }
            })
            .collect();

        div().relative().size_full().child(
            TemplatesSheet { items, total_count: self.all.len(), selected: self.selected, editing }.paint_modal(
                layout,
                &self.focus,
                self.query_field.clone(),
                self.name_field.clone(),
                self.abbr_field.clone(),
                &self.scroll,
                cx,
                cx.listener(Self::on_intent),
            ),
        )
    }
}

#[gpui::test]
fn templates_consumer_filters_edits_and_emits_intents(cx: &mut TestAppContext) {
    let theme = init_default_theme(cx);
    let k = theme.ui_scale;

    let win_size = win(900., 720.);
    let (view, cx) = mount_view(cx, win_size, |_, cx| StandaloneTemplatesConsumer::new(cx));

    // Filter down to 1 match, then to 0 matches (empty message), then clear back to 3 rows.
    let (query_field, name_field, abbr_field) = view.read_with(cx, |v, _| {
        assert_eq!(v.visible.len(), 3);
        (v.query_field.clone(), v.name_field.clone(), v.abbr_field.clone())
    });
    replace_field_text(cx, &query_field, "/bug");
    view.read_with(cx, |v, _| assert_eq!(v.visible.len(), 1));

    replace_field_text(cx, &query_field, "none");
    view.read_with(cx, |v, _| assert_eq!(v.visible.len(), 0));

    replace_field_text(cx, &query_field, "");

    // Click `tpl-edit` on row 1 (Daily Standup, which starts with duplicate `/meet`).
    let row1_bounds = view.read_with(cx, |v, _| v.scroll.bounds_for_item(1).expect("row 1 bounds"));
    let btn = theme.control.large;
    let right_inner = row1_bounds.right() - px(9. * k);
    let edit_pt = point(right_inner - btn * 2.5 - px(4. * k), row1_bounds.center().y);
    click_and_draw(cx, edit_pt);

    // Verify inline editor opened with conflict height (`abbr == "meet"` collides with Meeting Notes).
    let layout = TemplateLayout::measure(win_size, k);
    let editor_bounds = view.read_with(cx, |v, _| {
        assert_eq!(v.editing_key, Some(11));
        v.scroll.bounds_for_item(1).expect("expanded editor bounds")
    });
    assert_eq!(editor_bounds.size.height, layout.editor_height(true));

    // Update name + non-conflicting abbr, then click `tpl-save`.
    replace_field_text(cx, &name_field, "Morning Standup");
    replace_field_text(cx, &abbr_field, "standup");

    let editor_bounds = view.read_with(cx, |v, _| v.scroll.bounds_for_item(1).expect("non-conflict editor bounds"));
    assert_eq!(editor_bounds.size.height, layout.editor_height(false));
    let save_pt = point(editor_bounds.right() - px(20. * k), editor_bounds.bottom() - px(6. * k) - btn * 0.5);
    click_and_draw(cx, save_pt);

    view.read_with(cx, |v, _| {
        assert_eq!(v.editing_key, None);
        assert_eq!(v.all[1].custom_name, "Morning Standup");
        assert_eq!(v.all[1].abbr, "standup");
    });

    // Click row 0 body -> Jump(0), then click `tpl-remove` on row 1 -> Remove(1), then click scrim -> Dismiss.
    let (row0_bounds, row1_bounds) =
        view.read_with(cx, |v, _| (v.scroll.bounds_for_item(0).expect("row 0 bounds"), v.scroll.bounds_for_item(1).expect("row 1 bounds")));
    let jump_pt = point(row0_bounds.left() + px(48. * k), row0_bounds.center().y);
    let remove_pt = point(row1_bounds.right() - px(9. * k) - btn * 0.5, row1_bounds.center().y);
    let scrim_pt = point(px(4.), px(4.));
    click_all(cx, &[jump_pt, remove_pt, scrim_pt]);

    view.read_with(cx, |v, _| {
        assert_eq!(v.jumped_keys, vec![10]);
        assert_eq!(v.all.len(), 2);
        assert!(v.dismissed);
        assert_eq!(
            v.intents,
            vec![
                TemplateIntent::BeginEdit(1),
                TemplateIntent::SaveEdit,
                TemplateIntent::Jump(0),
                TemplateIntent::Remove(1),
                TemplateIntent::Dismiss,
            ]
        );
    });

    // Verify stacked dark-mode rendering at narrow portrait dimensions.
    set_window_theme(cx, ThemeOptions { dark: true, ui_size: 18, ..Default::default() });
    resize_and_draw(cx, win(360., 640.));
    view.read_with(cx, |v, _| assert!(v.scroll.bounds().size.height > px(0.)));
}
