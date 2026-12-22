//! Inline / commands, [[links]], #tags, and @mentions use Flowie's existing parser.
use crate::{
    State,
    format_bar::ColorCommand,
    styles::{Palette, font, icon},
};
use flowie_doc::{
    api::{self, InlineTriggerKind},
    utf16::from_utf16,
};
use rune::{Cursor, El, Key, KeyEvent, ScrollSpec, Tx, col, row, text};

pub(crate) enum Choice {
    Kind(&'static str),
    Query,
    Mirror,
    Template(flowie_core::NodeId),
    Templates,
    Math(bool),
    Color(u8),
    Replace(String),
    Link(String),
    Page(String),
}
pub(crate) struct Suggestion {
    label: String,
    glyph: &'static str,
    action: Choice,
}
impl State {
    pub(crate) fn suggestions(&self) -> Option<(api::InlineTrigger, Vec<Suggestion>)> {
        let edit = self.fields.get(self.field_key.as_ref()?)?;
        if edit.is_composing() || edit.focus != edit.anchor || self.note_mode {
            return None;
        }
        let trigger = api::detect_inline_trigger(&edit.text, crate::edit::range_utf16(edit).1)?;
        let query = &trigger.query;
        let mut list = Vec::new();
        match trigger.kind {
            InlineTriggerKind::Slash => {
                let needle = query.to_lowercase();
                for (kind, ico, en, zh) in [
                    ("todo", "square-check", "To-do", "待办事项"),
                    ("h1", "heading-1", "Heading 1", "一级标题"),
                    ("h2", "heading-2", "Heading 2", "二级标题"),
                    ("h3", "heading-3", "Heading 3", "三级标题"),
                    ("bullet", "list", "Bullet", "项目符号"),
                    ("numbered", "list-ordered", "Numbered list", "有序列表"),
                    ("quote", "quote", "Quote", "引用"),
                    ("code", "square-code", "Code", "代码块"),
                    ("paragraph", "pilcrow", "Paragraph", "段落"),
                ] {
                    if format!("{kind} {en} {zh}").to_lowercase().contains(&needle) {
                        list.push(Suggestion { label: self.tr(en, zh).into(), glyph: ico, action: Choice::Kind(kind) });
                    }
                }
                let supports_markup =
                    self.editing.as_ref().and_then(|id| self.row_by_id.get(id)).is_some_and(|&i| self.rows[i].kind != "code");
                if supports_markup {
                    for (name, en, zh, glyph, display) in [
                        ("math latex", "Inline math", "行内公式", "sigma", false),
                        ("display_math latex", "Display math", "独立公式", "square-sigma", true),
                    ] {
                        if format!("{name} {en} {zh}").to_lowercase().contains(&needle) {
                            list.push(Suggestion { label: self.tr(en, zh).into(), glyph, action: Choice::Math(display) });
                        }
                    }
                }
                // The document parser recognizes a search only when it occupies
                // the whole item. Never replace surrounding prose or source code.
                if "query inline search 实时内联搜索 查询".contains(&needle)
                    && edit.text[..from_utf16(&edit.text, trigger.start as usize)].trim().is_empty()
                    && edit.text[edit.focus..].trim().is_empty()
                    && supports_markup
                {
                    list.push(Suggestion {
                        label: self.tr("Inline search", "实时内联搜索").into(),
                        glyph: "search",
                        action: Choice::Query,
                    });
                }
                if supports_markup {
                    if "mirror insert mirror 插入镜像".contains(&needle) {
                        list.push(Suggestion {
                            label: self.tr("Insert mirror…", "插入镜像…").into(),
                            glyph: "file-symlink",
                            action: Choice::Mirror,
                        });
                    }
                    let mut exact = 0;
                    if self.editing.as_ref().and_then(|id| self.row_by_id.get(id)).is_some_and(|&i| self.rows[i].kind != "image") {
                        for item in self.matching_templates(&needle) {
                            let label =
                                if item.entry.abbr.is_empty() { item.title } else { format!("{} · /{}", item.title, item.entry.abbr) };
                            let choice = Suggestion { label, glyph: "layout-template", action: Choice::Template(item.entry.id) };
                            // An explicit abbreviation can override a built-in
                            // slash command, as on the GPUI desktop.
                            if item.rank == 0 {
                                list.insert(exact, choice);
                                exact += 1;
                            } else {
                                list.push(choice);
                            }
                        }
                    }
                    if "templates manage templates 管理模板".contains(&needle) {
                        list.push(Suggestion {
                            label: self.tr("Manage templates…", "管理模板…").into(),
                            glyph: "layout-template",
                            action: Choice::Templates,
                        });
                    }
                    if color_entry_allowed(edit, &trigger) {
                        for command in ColorCommand::ALL {
                            let ColorCommand::Set(Some(c)) = command else { continue };
                            let (id, glyph, en, zh) = command.info();
                            let alias = c == 6 && needle == "grey";
                            if alias || format!("{id} {zh} 文字颜色").contains(&needle) {
                                let choice = Suggestion { label: self.tr(en, zh).into(), glyph, action: Choice::Color(c) };
                                // "numbered" also matches "red". Exact template
                                // abbreviations still outrank built-in colours.
                                if alias || flowie_core::markup::COLORS[c as usize] == needle || zh.strip_suffix("文字") == Some(&needle)
                                {
                                    list.insert(exact, choice);
                                } else {
                                    list.push(choice);
                                }
                            }
                        }
                    }
                }
            }
            InlineTriggerKind::Link => {
                let links = self.doc.complete_links(query, self.editing.as_deref(), 7);
                for b in links.bullets {
                    list.push(Suggestion { label: b.text, glyph: "link", action: Choice::Link(b.id) });
                }
                if links.can_create && !query.trim().is_empty() {
                    list.push(Suggestion {
                        label: format!("{} {query}", self.tr("Create", "创建")),
                        glyph: "plus",
                        action: Choice::Page(query.clone()),
                    });
                }
            }
            InlineTriggerKind::Tag | InlineTriggerKind::Mention => {
                let mention = matches!(trigger.kind, InlineTriggerKind::Mention);
                let sigil = if mention { "@" } else { "#" };
                for tag in self.doc.complete_tags(sigil, query, 7) {
                    let full = format!("{sigil}{}", tag.tag.trim_start_matches(sigil));
                    if full == format!("{sigil}{query}") {
                        continue;
                    }
                    list.push(Suggestion {
                        label: full.clone(),
                        glyph: if mention { "at-sign" } else { "hash" },
                        action: Choice::Replace(format!("{full} ")),
                    });
                }
            }
        }
        (!list.is_empty()).then_some((trigger, list))
    }

    pub(crate) fn handle_suggestion(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let Some((_, items)) = self.suggestions() else { return false };
        let i = self.slash.unwrap_or(0).min(items.len() - 1);
        match ev.key {
            Key::Up => self.slash = Some((i + items.len() - 1) % items.len()),
            Key::Down => self.slash = Some((i + 1) % items.len()),
            Key::Escape => self.slash = None,
            Key::Enter | Key::Tab if !ev.mods.shift => self.choose(i, tx),
            _ => return false,
        }
        if let Some(index) = self.slash {
            tx.scroll_into_view(format!("suggest-{index}"))
        }
        true
    }

    fn choose(&mut self, index: usize, tx: &mut Tx) {
        let Some(id) = self.editing.clone() else { return };
        let Some((trigger, items)) = self.suggestions() else { return };
        let Some(item) = items.get(index) else { return };
        self.slash = None;
        let insert = match &item.action {
            Choice::Kind(_) | Choice::Templates => String::new(),
            Choice::Query => "{{query }}".into(),
            Choice::Mirror | Choice::Template(_) => {
                let target = if let Choice::Template(id) = item.action { Some(id) } else { None };
                self.insert_from_slash((trigger.start, trigger.end), target, tx);
                return;
            }
            Choice::Math(display) => {
                crate::formula::slash(self, *display, trigger.start, trigger.end, tx);
                return;
            }
            Choice::Color(c) => format!("{{{}}}{{/}}", flowie_core::markup::COLORS[*c as usize]),
            Choice::Replace(tag) => tag.clone(),
            Choice::Link(target) => match self.doc.link(target, self.tr("Untitled", "未命名")) {
                Ok(link) => link,
                Err(e) => {
                    self.error = Some(e.to_string());
                    return;
                }
            },
            Choice::Page(query) => {
                let out = self.doc.create_page_and_link(&id, trigger.start, trigger.end, query);
                self.finish_edit(out, tx);
                return;
            }
        };
        let Some(edit) = self.bind_field(&id, false) else { return };
        let a = from_utf16(&edit.text, trigger.start as usize);
        let mut b = from_utf16(&edit.text, trigger.end as usize);
        if matches!(item.action, Choice::Link(_)) && edit.text[b..].starts_with("]]") {
            b += 2
        }
        edit.set_selection(a, b);
        edit.insert(&insert);
        if matches!(item.action, Choice::Templates) {
            self.isolated_field_change(&id, false);
            self.open(crate::overlays::Panel::Templates, tx);
            return;
        } else if matches!(item.action, Choice::Query) {
            edit.set_caret(a + "{{query ".len());
            self.isolated_field_change(&id, false);
        } else if matches!(item.action, Choice::Color(_)) {
            edit.set_caret(a + insert.len() - "{/}".len());
            self.isolated_field_change(&id, false);
        } else {
            self.field_changed(&id, false);
        }
        self.slash = None;
        if let Choice::Kind(kind) = item.action {
            self.set_kind(&id, kind, tx)
        }
        self.restore_focus(tx);
    }

    pub(crate) fn completion_list(&self, cx: &rune::Cx<State>, p: Palette, touch: bool) -> Option<El> {
        let index = self.slash?;
        if self.drawer || self.overlay.visible() || self.sidebar.calendar.is_some() || self.lifting.is_some() {
            return None;
        }
        if self.sync.visible() {
            return None;
        }
        let key = self.field_key.as_ref()?;
        let [x, y, _, line] = cx.caret(key)?;
        if self.fields.get(key)?.is_composing() {
            return None;
        }
        let [left, top, width, height] = cx.window_layout("page-scroll")?;
        let [inset_y, _, _, inset_x] = crate::window::safe_area(cx);
        if y + line <= top || y >= top + height || width < 110. {
            return None;
        }
        let (_, items) = self.suggestions()?;
        let row_h = if touch { 44. } else { 35. };
        let menu_w = (width - 28.).min(294.);
        let menu_h = (items.len().min(6) as f32 * row_h + 12.).min(226.);
        let below = top + height - y - line - 14.;
        let above = y - top - 14.;
        let (py, h) = if below >= menu_h || below >= above {
            (y + line + 6., menu_h.min(below))
        } else {
            let h = menu_h.min(above);
            (y - h - 6., h)
        };
        if h < row_h + 10. {
            return None;
        }
        let px = (x - 16.).clamp(left + 12., left + width - menu_w - 12.);
        // Position relative to the safe-area root, outside the measured row.
        // Showing or filtering suggestions must never displace subsequent lines.
        let mut list = p
            .floating(col(), false)
            .key("suggestions")
            .role("listbox")
            .absolute(px - inset_x, py - inset_y)
            .size(menu_w, h)
            .instant_changes()
            .padding(5.)
            .preserve_focus_on_press(true)
            .scroll(ScrollSpec { stick_bottom: false });
        for (i, item) in items.iter().enumerate() {
            let glyph = match item.action {
                Choice::Color(c) => {
                    rune::el().size(16., 16.).center().child(rune::el().size(12., 12.).radius(6.).fill(crate::markup::ink(p, c)))
                }
                _ => icon(item.glyph, 16., if i == index { p.accent } else { p.muted }),
            };
            list = list.child(
                row()
                    .key(format!("suggest-{i}"))
                    .role("option")
                    .label(item.label.clone())
                    .a11y_selected(i == index)
                    .w_full()
                    .h(row_h)
                    .preserve_focus_on_press(true)
                    .center_y()
                    .px(10.)
                    .gap(10.)
                    .radius(crate::styles::CONTROL_RADIUS)
                    .cursor(Cursor::Pointer)
                    .fill(if i == index { p.tint } else { p.paper })
                    .hover(p.hover)
                    .on_press(move |s: &mut State, tx: &mut Tx| s.choose(i, tx))
                    .child(glyph)
                    .child(text(item.label.clone()).font(font(14., 460.)).color(p.text).grow(1.).min_w(0.).truncate()),
            );
        }
        Some(list)
    }
}

fn color_entry_allowed(edit: &rune::TextEdit, trigger: &api::InlineTrigger) -> bool {
    use flowie_core::markup::{SpanKind, parse_markup};
    let at = from_utf16(&edit.text, trigger.start as usize);
    !parse_markup(&edit.text).spans.iter().any(|span| {
        span.range.contains(&at)
            && (matches!(span.kind, SpanKind::Code | SpanKind::Link { .. } | SpanKind::Math { .. })
                || span.kind == SpanKind::Style && edit.text[span.open.clone()].starts_with('{'))
    })
}
