//! The original Paper sidebar tool dock. Keep the four source SVGs at their
//! native stroke weights and preserve the order, spacing and colour steps.

use rune::{Color, Current, Cursor, Cx, El, Icon, KeyPlatform, Tx, col, el, icon, row};

use super::{
    Rail,
    landscape::{self, Landscape, blend},
};
use crate::{State, overlays::Panel, styles::Palette};

static SETTINGS: Icon = Icon::svg("paper-settings", include_str!("../../../flowie-ui/assets/icons/settings.svg"));
static TRASH: Icon = Icon::svg("paper-trash", include_str!("../../../flowie-ui/assets/icons/trash-2.svg"));
static TODAY: Icon = Icon::svg("paper-today", include_str!("../../../flowie-ui/assets/icons/calendar.svg"));
static COMMANDS: Icon = Icon::svg("paper-commands", include_str!("../../../flowie-ui/assets/icons/command.svg"));

fn contrast(a: Color, b: Color) -> f32 {
    let a = a.luminance() + 0.05;
    let b = b.luminance() + 0.05;
    a.max(b) / a.min(b)
}

// Find the required luminance directly in Rune's linear colour space. Follow
// the chosen theme ink up to its full strength, then extend to black or white.
fn reach(surface: Color, ink: Color, extreme: Color, ratio: f32) -> Color {
    let (start, end) = if contrast(surface, ink) >= ratio { (surface, ink) } else { (ink, extreme) };
    let base = surface.luminance() + 0.05;
    let target = if extreme == Color::WHITE { base * ratio } else { base / ratio } - 0.05;
    let span = end.luminance() - start.luminance();
    if span.abs() < 1e-6 {
        return end;
    }
    start.mix(end, ((target - start.luminance()) / span).clamp(0., 1.))
}

struct Tones {
    surface: Color,
    icon: Color,
    hover: Color,
    pressed: Color,
    hover_bg: Color,
    press_bg: Color,
}

impl Tones {
    fn resolve(p: Palette, art: Option<Landscape>) -> Self {
        let Some(art) = art else {
            let extreme = if p.dark { Color::WHITE } else { Color::BLACK };
            return Self {
                surface: p.rail,
                icon: p.muted,
                hover: p.text,
                pressed: blend(p.text, extreme, 0.45),
                hover_bg: p.hover,
                press_bg: p.selected,
            };
        };
        let surface = art.shore;
        let (light, dark) = if p.dark { (p.text, p.paper) } else { (p.paper, p.text) };
        let light_ink = contrast(surface, Color::WHITE) >= contrast(surface, Color::BLACK);
        let (ink, extreme) = if light_ink { (light, Color::WHITE) } else { (dark, Color::BLACK) };
        let icon = reach(surface, ink, extreme, 3.28);
        let preferred = blend(ink, extreme, 0.65);
        let pressed = if contrast(surface, preferred) >= 4.53 { preferred } else { reach(surface, preferred, extreme, 4.53) };
        let hover = reach(surface, ink, extreme, 3.28 + (contrast(surface, pressed) - 3.28) * 0.64);
        let (bg, h, a) = if !light_ink {
            (light, 0.26, 0.40)
        } else if surface.luminance() < 0.025 {
            (light, 0.14, 0.22)
        } else if p.dark {
            (Color::BLACK, 0.28, 0.42)
        } else {
            (Color::BLACK, 0.16, 0.26)
        };
        Self { surface, icon, hover, pressed, hover_bg: bg.alpha(h), press_bg: bg.alpha(a) }
    }
}

pub(super) fn footer(rail: Rail, s: &State, cx: &Cx<State>) -> El {
    let p = rail.colors;
    let [top, _, bottom, _] = crate::window::safe_area(cx);
    let viewport = cx.window_height() - top - bottom.max(cx.keyboard_inset());
    let art = (s.prefs.landscape && landscape::visible(rail.width, viewport)).then(|| Landscape::new(p));
    let t = Tones::resolve(p, art);
    let (size, glyph, height) = if rail.touch { (44., 19., 52.) } else { (30., 16., 44.) };
    let mac = KeyPlatform::current().mac();
    let button = |key: &'static str, svg: &'static Icon, label: &'static str, shortcut: &str, active: bool| {
        let hint = if shortcut.is_empty() || rail.touch { label.to_owned() } else { format!("{label}    {shortcut}") };
        let item = row()
            .key(key)
            .role("button")
            .label(label)
            .help(hint)
            .size(size, size)
            .radius(if rail.touch { 9. } else { 6. })
            .center()
            .focusable(true)
            .focus_on_press()
            .press_on_return()
            .focus_ring(1.5, -1.5, t.pressed)
            .cursor(Cursor::Pointer)
            .fill(if active { t.hover_bg } else { Color::TRANSPARENT })
            .hover_group()
            .hover_fill(t.hover_bg)
            .press_group()
            .press_fill(t.press_bg)
            .child(
                icon(svg, glyph)
                    .a11y_hidden()
                    .color(if active { t.hover } else { t.icon })
                    .group_color(t.hover)
                    .group_press()
                    .press_color(t.pressed),
            );
        if active { item.current(Current::Page) } else { item }
    };
    let settings_open = s.overlay.appearance_open();
    let settings = button("nav-workspace", &SETTINGS, s.tr("Settings", "设置"), if mac { "⌘," } else { "Ctrl+," }, settings_open)
        .on_press(|s: &mut State, tx: &mut Tx| s.open(Panel::Appearance, tx));
    let trash = button("nav-trash", &TRASH, s.tr("Trash", "回收站"), "", s.trash && !settings_open).on_press(State::show_trash);
    let today = button("sidebar-dock-today", &TODAY, s.tr("Today's journal", "今日日记"), if mac { "⌘J" } else { "Ctrl+J" }, false)
        .on_press(State::today);
    let commands = button("nav-commands", &COMMANDS, s.tr("Command palette", "命令面板"), if mac { "⇧⌘K" } else { "Ctrl+Shift+K" }, false)
        .on_press(|s: &mut State, tx: &mut Tx| s.open(Panel::Commands, tx));

    let dock = row()
        .key("outline-sidebar-dock")
        .w_full()
        .h(height)
        .center_y()
        .gap(3.)
        .px(8.)
        .fill(t.surface)
        .child(settings)
        .child(trash)
        .child(today)
        .child(commands);
    let footer = col().key("sidebar-footer").w_full();
    if let Some(art) = art {
        footer.child(art.view(s, cx, p, rail.width)).child(dock)
    } else {
        footer.child(el().key("dock-rule").w_full().h(1.).fill(p.line)).child(dock)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Prefs, styles::ACCENTS};

    #[test]
    fn dock_buttons_open_their_destinations_with_and_without_the_landscape() {
        use rune::{Env, Runtime};
        for height in [430., 710.] {
            for key in ["nav-workspace", "nav-trash", "sidebar-dock-today", "nav-commands"] {
                let mut s = State::demo();
                s.prefs.landscape = true;
                let mut rt = Runtime::new(s, crate::view, (1050., height), Env::new(true, 1.));
                rt.set_strict_keys(true);
                rt.window_focus(true);
                rt.frame(0.);
                assert_eq!(rt.find("sidebar-landscape").is_some(), height > 500.);
                let (x, y) = rt.find(key).unwrap();
                assert!(y < height);
                rt.pointer_move(x, y);
                rt.pointer_down(x, y);
                rt.frame(1. / 60.);
                rt.pointer_up(x, y);
                rt.frame(1. / 60.);
                match key {
                    "nav-workspace" => assert!(rt.state.overlay.appearance_open()),
                    "nav-trash" => assert!(rt.state.trash),
                    "sidebar-dock-today" => {
                        let id = rt.state.root.as_deref().unwrap();
                        assert!(rt.state.doc.journal_date(id).is_some());
                    }
                    "nav-commands" => assert!(rt.find("palette-query").is_some()),
                    _ => unreachable!(),
                }
            }
        }
    }

    #[test]
    fn original_dock_glyphs_load_and_have_distinct_interaction_states() {
        for glyph in [&SETTINGS, &TRASH, &TODAY, &COMMANDS] {
            assert_eq!(glyph.view_box(), Some([0., 0., 24., 24.]));
            assert!(glyph.body.contains(r#"stroke-width="2""#));
        }
        for dark in [false, true] {
            for accent in 0..ACCENTS.len() {
                let p = Palette::new(&Prefs { dark, accent, ..Prefs::default() });
                let art = Landscape::new(p);
                let t = Tones::resolve(p, Some(art));
                assert_eq!(t.surface, art.shore);
                let rest = contrast(t.surface, t.icon);
                let hover = contrast(t.surface, t.hover);
                let press = contrast(t.surface, t.pressed);
                assert!(rest > 3.27 && rest < hover && hover < press && press > 4.5);
            }
        }
    }
}
