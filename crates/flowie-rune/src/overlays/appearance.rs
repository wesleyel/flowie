//! Live appearance controls use the same palette as the editor. Changing language
//! or colour leaves the dialog, focus and scroll position intact.
use flowie_doc::keys::ParagraphEnter;
use rune::{Color, El, LiveRegion, col, el, row, text};

use super::actions::Action;
use super::{Palette, Panel, State, clickable, heading, icon, icon_button, label, rule, scrollable, surface};
use crate::layout::ContentWidth;
use crate::styles::{ACCENTS, font};

pub(super) fn sheet(s: &State, p: Palette, panel: &Panel, w: f32, narrow: bool) -> El {
    if matches!(panel, Panel::Help) {
        return super::shortcuts::sheet(s, p, w, narrow);
    }
    let title = Action::Appearance.item(s).label(s);
    surface("appearance-panel", title, p, false)
        .child(heading(s, p, title, narrow))
        .child(scrollable("appearance-scroll").child(settings(s, p, w, narrow)))
}

fn radio_group(key: &'static str, title: &'static str) -> El {
    row().key(key).role("radiogroup").label(title).focus_group().tab_always(true).center_y()
}

fn radio(base: El, title: &'static str, selected: bool, p: Palette) -> El {
    clickable(base.role("radio").label(title).checked(selected).focus_selected(selected), p)
}

fn segment(key: &'static str, title: &'static str, selected: bool, p: Palette, width: f32, narrow: bool) -> El {
    let base = el().key(key).center().size(width, if narrow { 44. } else { 34. }).radius(crate::styles::CONTROL_RADIUS);
    let mut item = radio(base, title, selected, p);
    if selected {
        item = item.fill(p.paper).hover_fill(p.paper).shadow(1., 4., Color::BLACK.alpha(0.08));
    }
    item.child(label(title, 14., 500., if selected { p.text } else { p.muted }))
}

fn theme(s: &State, p: Palette, preview: Palette) -> El {
    let dark = preview.dark;
    let selected = !s.prefs.follow_system && p.dark == dark;
    let (key, name) = if dark { ("theme-dark", s.tr("Dark", "深色")) } else { ("theme-light", s.tr("Light", "浅色")) };
    let line = |width: f32, ink: Color| el().w_frac(width).h(4.).radius(2.).fill(ink);
    let mut outline = col().grow(1.).w(0.).gap(8.).child(line(0.55, preview.text)).child(line(0.94, preview.muted.alpha(0.52)));
    let bullet = |width: f32| {
        row()
            .w_full()
            .center_y()
            .gap(6.)
            .child(el().size(4., 4.).radius(2.).fill(preview.muted))
            .child(line(width, preview.muted.alpha(0.52)))
    };
    outline = outline.child(bullet(0.66)).child(bullet(0.46));
    let sample = row()
        .w_full()
        .h(60.)
        .radius(crate::styles::CONTROL_RADIUS)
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
            .gap(4.)
            .radius(crate::styles::MENU_RADIUS)
            .fill(if selected { p.tint } else { p.paper })
            .border(if selected { 1.5 } else { 1. }, if selected { p.accent } else { p.line }),
        name,
        selected,
        p,
    )
    .child(sample)
    .child(caption)
    .on_press(move |s: &mut State| {
        if s.prefs.follow_system || s.prefs.dark != dark {
            s.set_theme(Some(dark));
        }
    })
}

/// Keep the frame fixed as type size and spacing change, so a second press on
/// either stepper still lands on the same button. Match the desktop row rhythm.
fn reading_sample(s: &State, p: Palette) -> El {
    let body = font(s.prefs.font_size, 400.);
    let height = crate::outline::body_height(&s.prefs);
    let dot = s.prefs.font_size * 0.37;
    let sample = |key: &'static str, value: &'static str, nested: bool| {
        let mut line = row().w_full().h(height).center_y().gap(10.);
        if nested {
            line = line.pl(24.).child(el().pin(Some((dot - 1.) / 2.), Some(0.), None, Some(0.)).w(1.).fill(p.selected));
        }
        line.child(el().size(dot, dot).radius(dot / 2.).fill(p.muted))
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
        .radius(crate::styles::MENU_RADIUS)
        .fill(p.rail)
        .child(sample("sample-parent", s.tr("Weekend reading", "周末阅读计划"), false))
        .child(sample("sample-child", s.tr("Read chapter one", "读完第一章"), true))
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub(super) mod agent;

fn settings(s: &State, p: Palette, w: f32, narrow: bool) -> El {
    let mut preview = crate::Prefs { follow_system: false, ..s.prefs.clone() };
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
    let mut languages = radio_group("languages", language).radius(crate::styles::MENU_RADIUS).padding(3.).fill(p.hover);
    for (key, name, zh) in [("language-en", "English", false), ("language-zh", "简体中文", true)] {
        let selected = s.prefs.zh == zh;
        languages = languages.child(segment(key, name, selected, p, 86., narrow).on_press(move |s: &mut State| {
            if s.prefs.zh != zh {
                s.prefs.zh = zh;
                crate::window::labels(zh);
                s.save_preferences();
            }
        }));
    }

    let width_title = s.tr("Content width", "内容宽度");
    let mut widths = radio_group("content-width", width_title).radius(crate::styles::MENU_RADIUS).padding(3.).fill(p.hover);
    if let Some(key) = Action::ContentWidth.shortcut_labels(s).next() {
        widths = widths.shortcut_hint(key);
    }
    let segment_w = ((w - 50.) / 3.).clamp(44., 72.);
    for (key, width) in [("width-narrow", ContentWidth::Narrow), ("width-medium", ContentWidth::Medium), ("width-full", ContentWidth::Full)]
    {
        let choice = segment(key, width.label(s), s.prefs.content_width == width, p, segment_w, narrow);
        widths = widths.child(choice.on_press(move |s: &mut State| s.set_content_width(width)));
    }

    let enter_title = s.tr("Enter in a paragraph", "段落内按回车");
    let mut enter = radio_group("paragraph-enter", enter_title).radius(crate::styles::MENU_RADIUS).padding(3.).fill(p.hover);
    let enter_w = ((w - 50.) / 2.).clamp(74., 98.);
    for (key, mode, name, help) in [
        (
            "paragraph-newline",
            ParagraphEnter::Newline,
            s.tr("New line", "段内换行"),
            s.tr("Press Enter twice to start a new paragraph", "连按两次回车新建段落"),
        ),
        (
            "paragraph-split",
            ParagraphEnter::Split,
            s.tr("Split", "拆分段落"),
            s.tr("Press Shift+Enter for a line break", "按 Shift+Enter 在段内换行"),
        ),
    ] {
        let choice = segment(key, name, s.prefs.paragraph_enter == mode, p, enter_w, narrow).help(help);
        enter = enter.child(choice.on_press(move |s: &mut State| s.set_paragraph_enter(mode)));
    }

    let font_title = s.tr("Text size", "正文字号");
    let mut typewriter = toggle("typewriter-mode", Action::TypewriterMode.item(s).label(s), s.prefs.typewriter_mode, p)
        .help(s.tr("Keep the active line near the middle while typing", "输入时让光标所在行保持在视口中间附近"))
        .on_press(State::toggle_typewriter);
    if let Some(key) = Action::TypewriterMode.shortcut_labels(s).next() {
        typewriter = typewriter.shortcut_hint(key);
    }
    let size = s.prefs.font_size;
    let size_button = |more: bool| {
        let (key, name, glyph) = if more {
            ("font-larger", s.tr("Increase text size", "增大字号"), "plus")
        } else {
            ("font-smaller", s.tr("Decrease text size", "减小字号"), "minus")
        };
        let disabled = if more { size >= 22. } else { size <= 14. };
        icon_button(key, name, glyph, p, narrow)
            .disabled(disabled)
            .opacity(if disabled { 0.38 } else { 1. })
            .on_press(move |s: &mut State| s.adjust_font(if more { 1 } else { -1 }))
    };
    let size_picker = row()
        .role("group")
        .label(font_title)
        .center_y()
        .radius(crate::styles::CONTROL_RADIUS)
        .border(1., p.line)
        .child(size_button(false))
        .child(el().w(48.).center().child(label(format!("{size:.0}"), 16., 520., p.text).role("status").live_region(LiveRegion::Polite)))
        .child(size_button(true));

    let field = |name: &'static str, control: El, stack: bool| {
        let title = label(name, 15., 460., p.text);
        if stack {
            col().w_full().px(4.).py(8.).gap(4.).child(title).child(control)
        } else {
            row().w_full().px(4.).min_h(if narrow { 52. } else { 46. }).gap(8.).center_y().child(title.grow(1.).truncate()).child(control)
        }
    };
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    let mcp = Some(agent::section(s, p, narrow));
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    let mcp: Option<El> = None;
    col()
        .w_full()
        .px(18.)
        .pb(16.)
        .child(themes.mb(4.))
        .child(toggle("theme-system", s.tr("Follow system theme", "跟随系统主题"), s.prefs.follow_system, p).on_press(|s: &mut State| {
            let dark = s.prefs.is_dark();
            s.set_theme(s.prefs.follow_system.then_some(dark));
        }))
        .child(field(accent, swatches, w < if narrow { 388. } else { 360. }))
        .child(rule(p))
        .child(field(font_title, size_picker, w < 270.))
        .child(reading_sample(s, p).mt(2.).mb(6.))
        .child(field(width_title, widths, w < 390.))
        .child(toggle("compact", s.tr("Compact spacing", "紧凑间距"), s.prefs.compact, p).on_press(|s: &mut State| {
            s.prefs.compact = !s.prefs.compact;
            s.save_preferences();
        }))
        .child(typewriter)
        .child(toggle("hide-completed", s.tr("Hide completed bullets", "隐藏已完成条目"), s.prefs.hide_completed, p).on_press(
            |s: &mut State| {
                s.prefs.hide_completed = !s.prefs.hide_completed;
                s.save_preferences();
            },
        ))
        .child(toggle("sidebar-art", s.tr("Sidebar landscape", "侧栏风景插画"), s.prefs.landscape, p).on_press(|s: &mut State| {
            s.prefs.landscape = !s.prefs.landscape;
            s.save_preferences();
        }))
        .child(field(enter_title, enter, w < 410.))
        .child(rule(p).my(4.))
        .child(field(language, languages, w < 320.))
        .children(mcp)
}

fn toggle(key: &'static str, name: &'static str, on: bool, p: Palette) -> El {
    let mut track = row().size(36., 22.).radius(11.).padding(3.).fill(if on { p.accent } else { p.faint });
    if on {
        track = track.justify_end();
    }
    clickable(
        row()
            .key(key)
            .role("switch")
            .label(name)
            .checked(on)
            .w_full()
            .h(44.)
            .gap(8.)
            .px(4.)
            .center_y()
            .radius(crate::styles::CONTROL_RADIUS),
        p,
    )
    .child(label(name, 15., 460., p.text).grow(1.).truncate())
    .child(track.child(el().size(16., 16.).radius(8.).fill(if p.dark { p.paper } else { Color::WHITE })))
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
    fn explicit_theme_wins_until_the_system_option_is_selected() {
        use crate::tests::{click, empty, frame, window};
        let mut s = empty();
        // Old preferences carry only a dark flag. They must retain that choice.
        s.prefs = serde_json::from_str(r#"{"dark":false}"#).unwrap();
        let mut rt = window(s, (1024., 850.));
        assert!(rt.find("sidebar-landscape").is_none());
        assert!(!Palette::new(&rt.state.prefs).dark);
        rt.update(|s, tx| s.open(Panel::Appearance, tx));
        frame(&mut rt);
        click(&mut rt, "theme-system");
        assert!(Palette::new(&rt.state.prefs).dark);
        assert_eq!(rt.state.prefs.scheme(), rune::ColorScheme::System);
        rt.set_system_dark(false);
        frame(&mut rt);
        assert!(!Palette::new(&rt.state.prefs).dark);
        click(&mut rt, "theme-dark");
        assert_eq!(rt.state.prefs.scheme(), rune::ColorScheme::Dark);
        assert!(Palette::new(&rt.state.prefs).dark);
        click(&mut rt, "sidebar-art");
        assert!(rt.find("sidebar-landscape").is_some());
        let saved = serde_json::to_value(&rt.state.prefs).unwrap();
        assert_eq!(saved["landscape"], true);
        assert!(saved.get("system_dark").is_none());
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
