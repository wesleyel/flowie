//! The cross-platform Rune host for Flowie's document model.

mod calendar;
mod chrome;
mod compose;
mod edit;
mod exchange;
mod find;
mod format_bar;
mod formula;
mod markup;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod mobile;
mod outline;
mod overlays;
mod picture;
mod reorder;
mod sidebar;
mod state;
mod storage;
mod styles;
mod suggest;
#[cfg(not(target_arch = "wasm32"))]
mod sync;
#[cfg(test)]
mod tests;
mod touch;
#[cfg(target_arch = "wasm32")]
mod web;

use rune::{App, AppSpec, Color, Cx, El, Tx, col, row, text};
pub use state::State;
use state::{NavItem, Prefs};
use styles::{Palette, font, icon};

pub fn app() -> App<State> {
    let app = App::new(AppSpec {
        min_size: Some((320., 360.)),
        scenes: &[
            ("light", |s: &mut State| s.prefs.dark = false),
            ("dark", |s| s.prefs.dark = true),
            ("drawer", |s| s.drawer = true),
            ("focus", |s| s.prefs.sidebar = false),
            ("compact", |s| s.prefs.compact = true),
            #[cfg(not(any(target_arch = "wasm32", target_os = "ios", target_os = "android")))]
            ("river", |s| s.show_example(false)),
            #[cfg(not(any(target_arch = "wasm32", target_os = "ios", target_os = "android")))]
            ("river-night", |s| s.show_example(true)),
        ],
        ..AppSpec::new("Flowie", (1280., 820.), State::load, view)
    });
    #[cfg(target_os = "windows")]
    let app = app.font_smoothing(rune::FontSmoothing::Windfoil);
    let handle = app.handle();
    app.init(move || {
        let mut state = State::load();
        state.app_handle = Some(handle);
        state
    })
    .on_key_capture(State::keys)
    .on_focus(|s, focused, _| {
        if !focused {
            s.flush()
        }
    })
    .on_visibility(|s, visible, _| {
        if !visible {
            s.flush()
        }
    })
    .on_close_request(|s, _| s.close_request())
    .on_quit_request(|s, _| s.quit_request())
    .on_close(|s, _| s.flush())
    .on_quit(|s, _| s.flush())
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let (w, h) = cx.window_size();
    let [top, right, bottom, left] = cx.safe_area();
    let bottom = bottom.max(cx.keyboard_inset());
    let width = (w - left - right).max(0.);
    let height = (h - top - bottom).max(0.);
    let narrow = width < 760.;
    let touch = narrow || cx.touch_controls();
    s.narrow.set(narrow);
    let p = Palette::new(&s.prefs);
    let rail = !narrow && s.prefs.sidebar;
    let rail_width = if rail { (width * 0.195).clamp(226., 282.) } else { 0. };
    let bg = if rail { p.rail } else { p.paper };
    let root =
        col().key("flowie").lang(if s.prefs.zh { "zh-CN" } else { "en" }).w_full().h_full().fill(bg).pt(top).pr(right).pb(bottom).pl(left);
    if s.blocked {
        return root.center().child(
            col()
                .w_full()
                .max_w(520.)
                .padding(32.)
                .gap(14.)
                .child(icon("triangle-alert", 24., p.danger))
                .child(text(s.tr("Couldn't open this notebook", "无法打开笔记库")).font(font(22., 600.)).color(p.text))
                .child(
                    text(s.tr(
                        "If Flowie is already running, switch to that window. Otherwise check the data folder and reopen Flowie.",
                        "如果已打开 Flowie，请切换到原窗口。否则请检查数据目录的权限，再重新打开。",
                    ))
                    .font(font(16., 420.))
                    .w_full()
                    .wrap()
                    .color(p.muted),
                )
                .child(text(s.error.as_deref().unwrap_or("").to_owned()).font(font(13., 420.)).color(p.faint).w_full().wrap_anywhere()),
        );
    }

    let mut split = row().w_full().h_full();
    if rail {
        split = split.child(sidebar::sidebar(s, cx, p, rail_width, false));
    }
    let m = chrome::Metrics::new(width - rail_width, height, narrow, touch, rail);
    let mut page = col().key("document").role("main").label(s.title()).min_w(0.).grow(1.).h_full().fill(p.paper);
    if rail {
        page = page.radius(15.).border(1., p.line);
    }
    page = page.child(chrome::header(s, p, m));
    page = page.child(outline::content(s, p, m));
    if let Some(notice) = chrome::notice(s, cx, p, m) {
        page = page.child(notice);
    }
    let mut layer = col().w_full().h_full().child(split.child(page));
    if narrow && s.drawer {
        let drawer = sidebar::sidebar(s, cx, p, (width - 48.).clamp(228., 322.), true)
            .modal_tx(true, |s: &mut State, _: &mut Tx| s.drawer = false)
            .focus_return("show-navigation")
            .shadow(6., 20., Color::BLACK.alpha(0.10));
        layer = layer.child(
            row()
                .key("drawer-backdrop")
                .pin(Some(0.), Some(0.), Some(0.), Some(0.))
                .fill(Color::BLACK.alpha(if p.dark { 0.45 } else { 0.18 }))
                .child(drawer),
        );
    }
    if let Some(menu) = s.completion_list(cx, p, touch) {
        layer = layer.child(menu);
    }
    if let Some(bar) = format_bar::view(s, cx, p) {
        layer = layer.child(bar);
    }
    if let Some(calendar) = calendar::view(s, p, width, height, narrow) {
        layer = layer.child(calendar);
    }
    if s.overlay.visible() {
        layer = layer.child(overlays::view(s, cx, p, width, height, narrow));
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(dialog) = sync::view(s, p, width, height, narrow) {
        layer = layer.child(dialog);
    }
    let root = exchange::drop_target(root.child(layer));
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let root = mobile::gestures(root, s);
    root
}
