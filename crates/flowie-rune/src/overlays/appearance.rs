//! Live appearance controls use the same palette as the editor. Changing language
//! or colour leaves the dialog, focus and scroll position intact.
use rune::{Color, El, LiveRegion, col, el, row, text};

use super::actions::{Action, shortcut};
use super::{Palette, Panel, State, clickable, heading, icon, icon_button, label, rule, scrollable, surface};
use crate::{
    format_bar,
    styles::{ACCENTS, font},
};

pub(super) fn sheet(s: &State, p: Palette, panel: &Panel, w: f32, narrow: bool) -> El {
    let help = matches!(panel, Panel::Help);
    let (key, scroll, action) = if help {
        ("shortcut-help", "shortcuts-scroll", Action::Help)
    } else {
        ("appearance-panel", "appearance-scroll", Action::Appearance)
    };
    let title = action.item(s).label(s);
    let contents = if help { shortcuts(s, p, w) } else { settings(s, p, w, narrow) };
    surface(key, title, p, false).child(heading(s, p, title, narrow)).child(scrollable(scroll).child(contents))
}

fn radio_group(key: &'static str, title: &'static str) -> El {
    row().key(key).role("radiogroup").label(title).focus_group().tab_always(true).center_y()
}

fn radio(base: El, title: &'static str, selected: bool, p: Palette) -> El {
    clickable(base.role("radio").label(title).checked(selected).focus_selected(selected), p)
}

fn theme(s: &State, p: Palette, preview: Palette) -> El {
    let dark = preview.dark;
    let selected = p.dark == dark;
    let (key, name) = if dark { ("theme-dark", s.tr("Dark", "深色")) } else { ("theme-light", s.tr("Light", "浅色")) };
    let line = |width: f32, ink: Color| el().w_frac(width).h(4.).radius(2.).fill(ink);
    let mut outline = col().grow(1.).w(0.).gap(8.).child(line(0.55, preview.text)).child(line(0.94, preview.muted.alpha(0.52)));
    let bullet = |width: f32| {
        row()
            .w_full()
            .center_y()
            .gap(6.)
            .child(el().size(4., 4.).radius(2.).fill(preview.accent))
            .child(line(width, preview.muted.alpha(0.52)))
    };
    outline = outline.child(bullet(0.66)).child(bullet(0.46));
    let sample = row()
        .w_full()
        .h(76.)
        .radius(10.)
        .fill(preview.paper)
        .border(1., preview.line)
        .padding(6.)
        .center_y()
        .gap(10.)
        .child(
            col()
                .w_frac(0.25)
                .h_full()
                .padding(5.)
                .radius(6.)
                .fill(preview.rail)
                .gap(7.)
                .child(line(0.65, preview.muted))
                .child(el().w_full().h(11.).radius(4.).fill(preview.selected))
                .child(line(0.78, preview.faint.alpha(0.5))),
        )
        .child(outline);
    let mut caption = row().w_full().center_y().px(5.).child(label(name, 15., 500., p.text).grow(1.).truncate());
    if selected {
        caption = caption.child(icon("check", 16., p.accent));
    }
    radio(
        col()
            .key(key)
            .grow(1.)
            .w(0.)
            .min_w(0.)
            .padding(6.)
            .gap(8.)
            .radius(15.)
            .fill(if selected { p.tint } else { p.paper })
            .border(if selected { 1.5 } else { 1. }, if selected { p.accent } else { p.line }),
        name,
        selected,
        p,
    )
    .child(sample)
    .child(caption)
    .on_press(move |s: &mut State| {
        if s.prefs.dark != dark {
            s.prefs.dark = dark;
            s.save_preferences();
        }
    })
}

/// Keep the frame fixed as type size and spacing change, so a second press on
/// either stepper still lands on the same button. Match the desktop row rhythm.
fn reading_sample(s: &State, p: Palette) -> El {
    let body = font(s.prefs.font_size, 430.);
    let height = body.line_height.max(if s.prefs.compact { 27. } else { 34. });
    let sample = |key: &'static str, value: &'static str, nested: bool| {
        let mut line = row().w_full().h(height).center_y().gap(10.);
        if nested {
            line = line.pl(24.).child(el().pin(Some(2.25), Some(0.), None, Some(0.)).w(1.).fill(p.selected));
        }
        line.child(el().size(5.5, 5.5).radius(2.75).fill(p.muted))
            .child(text(value).key(key).font(body).color(p.text).min_w(0.).shrink().truncate().selectable(false))
    };
    col()
        .key("font-sample")
        .role("img")
        .label(s.tr("Text size and spacing preview", "字号与间距预览"))
        .w_full()
        .h(84.)
        .px(16.)
        .justify_center()
        .radius(12.)
        .fill(p.rail)
        .child(sample("sample-parent", s.tr("Weekend reading", "周末阅读计划"), false))
        .child(sample("sample-child", s.tr("Read chapter one", "读完第一章"), true))
}

fn settings(s: &State, p: Palette, w: f32, narrow: bool) -> El {
    let mut preview = s.prefs.clone();
    let mut themes = radio_group("themes", s.tr("Theme", "主题")).w_full().gap(12.);
    for dark in [false, true] {
        preview.dark = dark;
        themes = themes.child(theme(s, p, Palette::new(&preview)));
    }

    let accent = s.tr("Accent colour", "强调色");
    let colours = [s.tr("Blue", "蓝色"), s.tr("Pine", "松绿"), s.tr("Violet", "紫罗兰"), s.tr("Rose", "玫瑰"), s.tr("Amber", "琥珀")];
    let mut swatches = radio_group("accents", accent);
    preview.dark = p.dark;
    let extent = if narrow { 44_f32.min((w - 48.).max(0.) / ACCENTS.len() as f32) } else { 38. };
    for (index, name) in colours.into_iter().enumerate() {
        preview.accent = index;
        let color = Palette::new(&preview).accent;
        let selected = index == s.prefs.accent;
        let mut dot = el().size(22., 22.).radius(11.).fill(color).center();
        if selected {
            dot = dot.outline(1.5, 2.5, color).child(icon("check", 15., p.paper));
        }
        let swatch =
            radio(el().key(format!("accent-{index}")).size(extent, extent).center().radius(extent * 0.5).help(name), name, selected, p)
                .child(dot)
                .on_press(move |s: &mut State| {
                    if s.prefs.accent != index {
                        s.prefs.accent = index;
                        s.save_preferences();
                    }
                });
        swatches = swatches.child(swatch);
    }

    let language = s.tr("Language", "语言");
    let mut languages = radio_group("languages", language).radius(12.).padding(3.).fill(p.hover);
    for (key, name, zh) in [("language-en", "English", false), ("language-zh", "简体中文", true)] {
        let selected = s.prefs.zh == zh;
        let segment = el().key(key).center().size(86., if narrow { 44. } else { 34. }).radius(9.);
        let mut item = radio(segment, name, selected, p);
        if selected {
            item = item.fill(p.paper).hover_fill(p.paper).shadow(1., 4., Color::BLACK.alpha(0.08));
        }
        languages =
            languages.child(item.child(label(name, 14., 500., if selected { p.text } else { p.muted })).on_press(move |s: &mut State| {
                if s.prefs.zh != zh {
                    s.prefs.zh = zh;
                    s.save_preferences();
                }
            }));
    }

    let font_title = s.tr("Text size", "正文字号");
    let size = s.prefs.font_size;
    let size_button = |more: bool| {
        let (key, name, glyph) = if more {
            ("font-larger", s.tr("Increase text size", "增大字号"), "plus")
        } else {
            ("font-smaller", s.tr("Decrease text size", "减小字号"), "minus")
        };
        let disabled = if more { size >= 22. } else { size <= 14. };
        icon_button(key, name, glyph, p, narrow).disabled(disabled).opacity(if disabled { 0.38 } else { 1. }).on_press(
            move |s: &mut State| {
                let step = if more { 1. } else { -1. };
                s.prefs.font_size = (s.prefs.font_size + step).clamp(14., 22.);
                s.save_preferences();
            },
        )
    };
    let size_picker = row()
        .role("group")
        .label(font_title)
        .center_y()
        .radius(11.)
        .border(1., p.line)
        .child(size_button(false))
        .child(el().w(48.).center().child(label(format!("{size:.0}"), 16., 520., p.text).role("status").live_region(LiveRegion::Polite)))
        .child(size_button(true));

    let field = |name: &'static str, control: El, stack: bool| {
        let title = label(name, 15., 460., p.text);
        if stack {
            col().w_full().px(4.).py(8.).gap(4.).child(title).child(control)
        } else {
            row().w_full().px(4.).min_h(if narrow { 60. } else { 54. }).gap(8.).center_y().child(title.grow(1.).truncate()).child(control)
        }
    };
    col()
        .w_full()
        .px(18.)
        .pb(16.)
        .child(themes.mb(8.))
        .child(field(accent, swatches, w < if narrow { 388. } else { 360. }))
        .child(rule(p))
        .child(field(font_title, size_picker, w < 270.))
        .child(reading_sample(s, p).mt(2.).mb(6.))
        .child(toggle("compact", s.tr("Compact spacing", "紧凑间距"), s.prefs.compact, p).on_press(|s: &mut State| {
            s.prefs.compact = !s.prefs.compact;
            s.save_preferences();
        }))
        .child(toggle("hide-completed", s.tr("Hide completed bullets", "隐藏已完成条目"), s.prefs.hide_completed, p).on_press(
            |s: &mut State| {
                s.prefs.hide_completed = !s.prefs.hide_completed;
                s.save_preferences();
            },
        ))
        .child(rule(p).my(6.))
        .child(field(language, languages, w < 320.))
}

fn toggle(key: &'static str, name: &'static str, on: bool, p: Palette) -> El {
    let mut track = row().size(36., 22.).radius(11.).padding(3.).fill(if on { p.accent } else { p.faint });
    if on {
        track = track.justify_end();
    }
    clickable(row().key(key).role("switch").label(name).checked(on).w_full().h(48.).gap(8.).px(4.).center_y().radius(9.), p)
        .child(label(name, 15., 460., p.text).grow(1.).truncate())
        .child(track.child(el().size(16., 16.).radius(8.).fill(if p.dark { p.paper } else { Color::WHITE })))
}

fn shortcuts(s: &State, p: Palette, w: f32) -> El {
    use Action::*;
    let section = |name: &'static str| label(name, 14., 560., p.muted).role("heading").level(3).mb(5.);
    let binding = |name: &'static str, stroke: &'static str, glyph: Option<&'static str>| {
        let stroke = shortcut(stroke);
        let stack = w < 355. && (stroke.chars().count() > 13 || (!s.prefs.zh && name.len() + stroke.len() > 24));
        let keys = label(stroke, 13., 490., p.text).px(8.).py(3.).radius(6.).fill(p.rail).border(1., p.line);
        let mut caption = row().center_y().min_w(0.).gap(9.);
        if let Some(glyph) = glyph {
            caption = caption.child(icon(glyph, 16., p.muted));
        }
        caption = caption.child(label(name, 15., 440., p.text).min_w(0.).shrink().truncate());
        if stack {
            col().w_full().gap(5.).py(6.).child(caption.w_full()).child(row().child(keys))
        } else {
            row().w_full().min_h(38.).gap(8.).center_y().child(caption.grow(1.).shrink()).child(keys)
        }
    };
    let action = |a: Action| {
        let item = a.item(s);
        binding(item.label(s), item.shortcut, None)
    };
    let mut contents = col()
        .w_full()
        .px(22.)
        .pb(20.)
        .child(section(s.tr("Navigation", "导航")))
        .child(action(Search))
        .child(action(Commands))
        .child(action(ToggleSidebar))
        .child(action(ToggleDark))
        .child(binding(s.tr("Back", "后退"), "Alt+←", None))
        .child(binding(s.tr("Forward", "前进"), "Alt+→", None))
        .child(action(OpenRow))
        .child(binding(s.tr("Go to parent", "回到上一级"), "Ctrl+[", None))
        .child(action(Home))
        .child(action(Today))
        .child(action(Appearance))
        .child(action(Help))
        .child(rule(p).my(12.))
        .child(section(s.tr("Text formatting", "文本格式")));
    for tool in format_bar::tools(s) {
        contents = contents.child(binding(tool.title, tool.shortcut, Some(tool.glyph)));
    }
    contents
        .child(rule(p).my(12.))
        .child(section(s.tr("Editing", "编辑")))
        .child(action(Create))
        .child(action(NewPage))
        .child(binding(s.tr("Indent / outdent", "缩进与减少缩进"), "Tab / Shift+Tab", None))
        .child(binding(s.tr("Move branch", "移动分支"), "Alt+↑ / ↓", None))
        .child(binding(s.tr("Fold / unfold", "折叠与展开"), "Ctrl+↑ / ↓", None))
        .child(binding(s.tr("Edit note", "编辑备注"), "Ctrl+Shift+Enter", None))
        .child(binding(s.tr("New line in item", "条目内换行"), "Shift+Enter", None))
        .child(binding(s.tr("Toggle completion", "切换完成状态"), "Ctrl+Enter", None))
        .child(action(Duplicate))
        .child(action(Delete))
        .child(action(Undo))
        .child(action(Redo))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Runtime, Tx};

    fn scene(s: &State, cx: &mut Cx<State>) -> El {
        let (w, h) = cx.window_size();
        col().w_full().h_full().child(crate::overlays::view(s, cx, Palette::new(&s.prefs), w, h, w < 760.))
    }

    #[test]
    fn live_sample_changes_spacing_without_moving_the_stepper() {
        for (size, zh, dark) in [((860., 720.), true, false), ((320., 640.), false, true)] {
            let mut s = State::new(Default::default(), flowie_doc::api::Outline::in_memory(), false);
            s.prefs.font_size = 16.;
            s.prefs.compact = false;
            s.prefs.zh = zh;
            s.prefs.dark = dark;
            s.overlay.open(Panel::Appearance, &mut Tx::default());
            let mut rt = Runtime::new(s, scene, size, Env::new(true, 1.));
            rt.window_focus(true);
            rt.frame(0.);
            let stepper = rt.find("font-larger").unwrap();
            let distance = |rt: &Runtime<State>| rt.find("sample-child").unwrap().1 - rt.find("sample-parent").unwrap().1;
            let normal = distance(&rt);
            for key in ["font-larger", "compact"] {
                let (x, y) = rt.find(key).unwrap();
                assert!(x > 0. && x < size.0 && y > 0. && y < size.1);
                rt.pointer_move(x, y);
                rt.pointer_down(x, y);
                rt.pointer_up(x, y);
                rt.frame(1. / 60.);
                assert_eq!(rt.find("font-larger"), Some(stepper));
            }
            assert_eq!(rt.state.prefs.font_size, 17.);
            assert!(rt.state.prefs.compact);
            assert!(distance(&rt) < normal);
        }
    }
}
