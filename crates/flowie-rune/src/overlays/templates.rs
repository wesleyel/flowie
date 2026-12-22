//! Template names and slash abbreviations use the same optional metadata as
//! desktop Flowie. A legacy entry can contain just the source bullet ID.
use flowie_core::template::{self, TemplateEntry};
use rune::{Align, El, EnterKeyHint, col, row, text_input};

use super::{Palette, Panel, State, Tx, clickable, font, heading, label, palette::line, scrollable, surface};

pub(super) const NAME: &str = "template-name";
const ABBR: &str = "template-abbr";

pub(crate) struct Template {
    pub(crate) entry: TemplateEntry,
    pub(crate) title: String,
    pub(crate) rank: u8,
}

impl State {
    pub(crate) fn matching_templates(&self, query: &str) -> Vec<Template> {
        let query = query.trim().trim_start_matches(['/', '、']).to_lowercase();
        let mut choices = Vec::new();
        for item in self.doc.templates() {
            let Ok(id) = item.bullet.id.parse() else { continue };
            let fallback = line(&item.bullet.text, self.tr("Untitled", "未命名"));
            let title = if item.name.is_empty() { fallback.clone() } else { item.name.clone() };
            let rank = if query.is_empty() {
                4
            } else {
                let name = title.to_lowercase();
                let abbr = item.abbr.to_lowercase();
                if abbr == query {
                    0
                } else if name == query {
                    1
                } else if abbr.starts_with(&query) || name.starts_with(&query) {
                    2
                } else if name.contains(&query)
                    || abbr.contains(&query)
                    || fallback.to_lowercase().contains(&query)
                    || "template 模板".contains(&query)
                {
                    3
                } else {
                    continue;
                }
            };
            choices.push(Template { entry: TemplateEntry { id, name: item.name, abbr: item.abbr }, title, rank });
        }
        choices.sort_by_key(|item| item.rank);
        choices
    }

    pub(super) fn toggle_template(&mut self, id: &str) {
        let save = !self.doc.is_template(id);
        match self.doc.set_template(id, save) {
            Ok(()) => {
                // is:template is resolved against preferences, not a tree edit.
                self.refresh(false);
                self.persist();
                self.hint(if save {
                    self.tr("Template saved", "已设为模板")
                } else {
                    self.tr("Template removed", "已取消设为模板")
                });
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
}

#[derive(Clone, Copy)]
enum Edit {
    Save,
    Remove,
    Open,
}

fn apply(s: &mut State, choice: Edit, tx: &mut Tx) {
    let Some(Panel::EditTemplate(tree, original)) = &s.overlay.panel else { return };
    if s.blocked || s.trash || s.overlay.query.is_composing() || s.overlay.template_abbr.is_composing() {
        return;
    }
    let mut entries = template::parse_templates(s.doc.ws.pref("templates").unwrap_or_default());
    let Some(current) = entries.iter_mut().find(|e| *e == original && *tree == s.doc.ws.tree.instance_id() && s.doc.ws.tree.contains(e.id))
    else {
        s.close_panel(tx);
        s.hint(s.tr("Template changed. Open it again.", "模板已更改，请重新打开。"));
        return;
    };
    let id = current.id.to_string();
    match choice {
        Edit::Save => {
            let value = TemplateEntry::with_meta(current.id, &s.overlay.query.text, &s.overlay.template_abbr.text);
            if value != *current {
                *current = value;
                s.doc.ws.set_pref("templates", &template::format_templates(&entries));
                s.persist();
            }
            s.open(Panel::Templates, tx);
        }
        Edit::Remove => {
            s.toggle_template(&id);
            s.open(Panel::Templates, tx);
        }
        Edit::Open => s.go(Some(id), tx),
    }
}

fn field(s: &State, p: Palette, abbr: bool, fallback: &str) -> El {
    let (key, title, input) = if abbr {
        (ABBR, s.tr("Slash abbreviation", "斜杠缩写"), &s.overlay.template_abbr)
    } else {
        (NAME, s.tr("Display name", "显示名称"), &s.overlay.query)
    };
    let input = text_input(input, font(15., 450.))
        .key(key)
        .label(title)
        .single_line()
        .spellcheck(false)
        .enter_key_hint(if abbr { EnterKeyHint::Done } else { EnterKeyHint::Next })
        .color(p.text)
        .caret(p.accent, p.tint)
        .placeholder(fallback.to_owned(), p.muted)
        .w_full()
        .h(42.)
        .px(10.)
        .align_y(Align::Center)
        .radius(crate::styles::CONTROL_RADIUS)
        .border(1., p.line)
        .on_edit_opt(move |s: &mut State| {
            if !matches!(s.overlay.panel, Some(Panel::EditTemplate(..))) {
                return None;
            }
            Some(if abbr { &mut s.overlay.template_abbr } else { &mut s.overlay.query })
        })
        .on_input_key(move |s: &mut State, ev, _| {
            let edit = if abbr { &s.overlay.template_abbr } else { &s.overlay.query };
            crate::edit::composing_key(edit, ev).unwrap_or(false)
        })
        .on_submit(move |s: &mut State, tx: &mut Tx| {
            if abbr {
                apply(s, Edit::Save, tx);
            } else if !s.overlay.query.is_composing() {
                tx.focus(ABBR, false);
            }
        });
    col().w_full().gap(5.).child(label(title, 13., 500., p.muted)).child(if abbr { input } else { input.autofocus() })
}

pub(super) fn sheet(s: &State, p: Palette, entry: &TemplateEntry, narrow: bool) -> El {
    let title = s.tr("Edit template", "编辑模板");
    let fallback = s.doc.bullet(&entry.id.to_string()).map(|b| line(&b.text, s.tr("Untitled", "未命名"))).unwrap_or_default();
    let button = |key: &'static str, name: &'static str, choice: Edit| {
        let color = if matches!(choice, Edit::Remove) { p.danger } else { p.accent };
        clickable(
            row().key(key).role("button").label(name).h(44.).min_w(0.).shrink().px(7.).radius(crate::styles::CONTROL_RADIUS).center(),
            p,
        )
        .child(label(name, 14., 500., color).truncate())
        .on_press(move |s: &mut State, tx: &mut Tx| apply(s, choice, tx))
    };
    let fields = col().w_full().px(20.).gap(12.).pb(12.).child(field(s, p, false, &fallback)).child(field(s, p, true, "/standup")).child(
        row()
            .w_full()
            .center_y()
            .gap(3.)
            .child(button("template-open", s.tr("Open source", "查看原条目"), Edit::Open))
            .child(button("template-remove", s.tr("Remove", "取消模板"), Edit::Remove))
            .child(rune::el().grow(1.))
            .child(button("template-save", s.tr("Save", "保存"), Edit::Save)),
    );
    surface("template-editor", title, p, false).child(heading(s, p, title, narrow)).child(scrollable("template-form").child(fields))
}
