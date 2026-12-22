use super::actions::{Action, Item, row_targets};
use super::{
    Palette, Panel, State, Tx, clickable, close_button, escape, heading, icon, icon_button, label, row, rule, scrollable, surface,
};
use flowie_doc::api::ExportFormat;
use rune::{El, FocusGroupAxis, Key, col};

const PAGE: &[&[Action]] = &[
    &[Action::Search, Action::FindHere, Action::Commands, Action::Calendar, Action::MirrorSource],
    &[Action::Create, Action::QuickCapture, Action::NewPage, Action::AddTask, Action::Templates],
    &[Action::Undo, Action::Redo, Action::SelectAll],
    &[Action::Exchange, Action::Sync],
    &[Action::ContentWidth, Action::TypewriterMode, Action::ReadingMode, Action::HideCompleted, Action::SaveSearch, Action::ClearFilter],
    &[Action::ScrollTop, Action::ScrollBottom],
    &[Action::Appearance, Action::Help],
];

const ROW: &[&[Action]] = &[
    &[Action::OpenRow, Action::MirrorSource, Action::Star, Action::Complete, Action::Note, Action::Format],
    &[Action::Copy, Action::CopyPlain, Action::CopyLink, Action::Cut],
    &[Action::Duplicate, Action::MoveTo, Action::MirrorTo],
    &[Action::InsertMirror, Action::InsertTemplate, Action::ToggleTemplate],
    &[Action::Indent, Action::Outdent, Action::MoveUp, Action::MoveDown],
    &[Action::Delete],
];

const FORMAT: &[&[Action]] = &[
    &[Action::Kind("bullet"), Action::Kind("paragraph"), Action::Kind("todo"), Action::Kind("numbered")],
    &[Action::Kind("h1"), Action::Kind("h2"), Action::Kind("h3")],
    &[Action::Kind("quote"), Action::Kind("code")],
];

fn entry(s: &State, item: Item, p: Palette, checked: bool, narrow: bool, prefix: &str) -> El {
    let action = item.action;
    let title = item.label(s);
    let destructive = matches!(action, Action::Delete);
    let color = if destructive { p.danger } else { p.text };
    let glyph = if checked {
        p.accent
    } else if destructive {
        p.danger
    } else {
        p.muted
    };
    let mut line = clickable(
        row()
            .key(format!("{prefix}-{}", item.id))
            .role("menuitem")
            .label(title)
            .w_full()
            .h(if narrow { 46. } else { 36. })
            .center_y()
            .px(11.)
            .gap(10.)
            .radius(crate::styles::CONTROL_RADIUS),
        p,
    )
    .on_press(move |s: &mut State, tx: &mut Tx| action.run(s, tx))
    .child(icon(item.icon, 16., glyph))
    .child(label(title, if narrow { 15. } else { 14. }, 450., color).grow(1.).truncate());
    if let Action::Kind(_) = action {
        line = line.role("menuitemradio").checked(checked);
        if checked {
            line = line.fill(p.tint).child(icon("check", 16., p.accent));
        }
    } else if action == Action::Format {
        line = line.child(icon("chevron-right", 15., p.muted)).on_key(|s: &mut State, ev, tx| {
            if ev.key == Key::Right && !ev.mods.alt {
                Action::Format.run(s, tx);
                true
            } else {
                false
            }
        });
    } else if !narrow {
        let keys = action.shortcut(s);
        if !keys.is_empty() {
            line = line.child(label(keys, 12., 420., p.muted));
        }
    }
    if matches!(action, Action::TypewriterMode | Action::ReadingMode) {
        line = line.role("menuitemcheckbox").checked(checked);
        if checked {
            line = line.fill(p.tint).child(icon("check", 16., p.accent));
        }
    }
    line
}

pub(super) fn menu(s: &State, p: Palette, panel: &Panel, narrow: bool) -> El {
    let formatting = s.overlay.formatting;
    let (key, title, prefix, groups) = if formatting {
        ("row-formats", s.tr("Format", "格式"), "row", FORMAT)
    } else if matches!(panel, Panel::Row(_)) {
        ("row-menu", s.tr("Bullet actions", "条目操作"), "row", ROW)
    } else {
        ("page-menu", s.tr("Page actions", "页面操作"), "more", PAGE)
    };
    let active_kind = row_targets(s).and_then(|targets| targets.kind.as_deref());
    // Rapidly reopening on another row can replace the first action.
    // Slide-in siblings must never overlap the new action's hit area.
    let mut card = surface(key, title, p, !narrow).instant_changes().padding(7.);
    if narrow || formatting {
        let mut header = row().center_y().w_full().pl(if formatting { 0. } else { 11. }).gap(4.).pb(4.);
        if formatting {
            header = header.child(icon_button("format-back", s.tr("Back", "返回"), "chevron-left", p, narrow).on_press(escape));
        }
        header = header.child(label(title, 15., 600., p.text).grow(1.).truncate());
        if narrow {
            header = header.child(close_button(s, p, true));
        }
        card = card.child(header).child(rule(p));
    }
    let mut items = col()
        .key("menu-choices")
        .role(if narrow { "menu" } else { "group" })
        .label(title)
        .focus_group()
        .focus_group_axis(FocusGroupAxis::Vertical)
        .tab_always(true)
        .w_full();
    if formatting
        && let Some(t) = row_targets(s)
        && s.can_color_text(Some(&t.roots))
    {
        items = items.child(crate::format_bar::row_colors(s, p, narrow, &t.roots)).child(rule(p).my(5.));
    }
    let mut count = 0;
    for group in groups {
        let mut start_group = count > 0;
        for &action in *group {
            if !action.available(s) {
                continue;
            }
            if start_group {
                items = items.child(rule(p).my(5.));
                start_group = false;
            }
            let checked = match action {
                Action::Kind(kind) => active_kind == Some(kind),
                Action::TypewriterMode => s.prefs.typewriter_mode,
                Action::ReadingMode => s.reading_mode,
                _ => false,
            };
            let mut line = entry(s, action.item(s), p, checked, narrow, prefix);
            if count == 0 {
                line = line.autofocus();
            }
            items = items.child(line);
            count += 1;
        }
    }
    card.child(scrollable("menu-scroll").child(items))
}

pub(super) fn exchange(s: &State, p: Palette, narrow: bool) -> El {
    use Action::*;
    let title = Exchange.item(s).label(s);
    let file_types = "Markdown · OPML · TXT · .flowie";
    let incoming = [(Import, file_types), (Paste, ""), (Images, "PNG · JPEG")];
    let outgoing = [
        (Save(ExportFormat::Markdown), ".md"),
        (Save(ExportFormat::Opml), ".opml"),
        (Save(ExportFormat::PlainText), ".txt"),
        (Package, s.tr("Includes notes and images", "包含备注与图片")),
        (Export, ""),
    ];
    let group = |name: &'static str, choices: &[(Action, &'static str)]| {
        let mut list =
            col().w_full().role("group").label(name).child(label(name, 13., 500., p.muted).role("heading").level(3).mx(10.).mb(6.));
        for &(action, detail) in choices {
            if !action.available(s) {
                continue;
            }
            let item = action.item(s);
            let title = item.label(s);
            let mut text = col().grow(1.).shrink().min_w(0.).gap(1.).child(label(title, 14., 470., p.text).truncate());
            let stacked = narrow && !detail.is_empty() && !detail.starts_with('.');
            if stacked {
                text = text.child(label(detail, 12., 420., p.muted).truncate());
            }
            let mut line = clickable(
                row()
                    .key(format!("exchange-{}", item.id))
                    .role("button")
                    .label(title)
                    .description(detail)
                    .w_full()
                    .h(if stacked {
                        56.
                    } else if narrow {
                        46.
                    } else {
                        40.
                    })
                    .radius(crate::styles::CONTROL_RADIUS)
                    .center_y()
                    .gap(10.)
                    .px(10.),
                p,
            )
            .on_press(move |s: &mut State, tx: &mut Tx| action.run(s, tx))
            .child(icon(item.icon, 17., p.muted))
            .child(text);
            if !stacked && !detail.is_empty() {
                line = line.child(label(detail, 12., 420., p.muted));
            }
            list = list.child(line);
        }
        list
    };
    let mut contents = col()
        .w_full()
        .px(12.)
        .pb(16.)
        .child(
            row()
                .center_y()
                .w_full()
                .px(10.)
                .gap(8.)
                .mb(15.)
                .child(icon("file-text", 16., p.accent))
                .child(label(s.title(), 14., 520., p.text).grow(1.).truncate()),
        )
        .children((!s.reading_mode).then(|| group(s.tr("Append to this page", "追加到当前页"), &incoming)));
    if outgoing.iter().any(|(a, _)| a.available(s)) {
        contents = contents.child(rule(p).my(12.)).child(group(s.tr("Export entire page", "导出完整页面"), &outgoing));
        if s.prefs.hide_completed || !s.filter.is_empty() {
            let warning = s.tr("Exports include hidden and filtered bullets.", "导出内容包括隐藏和筛选掉的条目。");
            contents = contents.child(label(warning, 13., 450., p.muted).mx(10.).mt(8.).wrap());
        }
    }
    surface("exchange-panel", title, p, false).child(heading(s, p, title, narrow)).child(scrollable("exchange-scroll").child(contents))
}
