//! The cross-platform Rune host for Flowie's document model.

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
mod agent;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub use agent::run as run_mcp;

#[cfg(all(test, not(target_family = "wasm")))]
mod bench;
mod calendar;
mod capture;
mod chrome;
mod compose;
mod edit;
mod exchange;
mod find;
mod format_bar;
mod formula;
mod layout;
mod links;
mod markup;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod mobile;
mod outline;
mod overlays;
mod picture;
mod query;
mod reading;
mod reorder;
mod sidebar;
mod state;
mod storage;
mod styles;
mod suggest;
mod sync;
#[cfg(test)]
mod tests;
mod touch;
mod typewriter;
#[cfg(target_arch = "wasm32")]
mod web;
mod window;

use rune::{App, AppSpec, Color, Cx, El, Tx, col, el, row, text};
pub use state::State;
use state::{NavItem, Prefs};
use styles::{Palette, font, icon};

pub fn app() -> App<State> {
    let app = App::new(AppSpec {
        min_size: Some((320., 360.)),
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        poll: Some(capture::global::poll),
        #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
        poll: Some(sync::resume),
        scenes: &[
            ("light", |s: &mut State| s.prefs.dark = false),
            ("dark", |s| s.prefs.dark = true),
            ("drawer", |s| s.drawer = true),
            ("focus", |s| s.prefs.sidebar = false),
            ("compact", |s| s.prefs.compact = true),
            ("landscape", |s| s.prefs.landscape = true),
            #[cfg(not(any(target_arch = "wasm32", target_os = "ios", target_os = "android")))]
            ("river", |s| s.show_example(false)),
            #[cfg(not(any(target_arch = "wasm32", target_os = "ios", target_os = "android")))]
            ("river-night", |s| s.show_example(true)),
        ],
        ..AppSpec::new("Flowie", (1280., 820.), State::load, view)
    });
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    let app = app.titlebar(rune::Titlebar::new(window::HEADER_HEIGHT).own_frame(true));
    #[cfg(target_os = "windows")]
    let app = app.font_smoothing(rune::FontSmoothing::Windfoil);
    let handle = app.handle();
    app.init(move || {
        let mut state = State::load();
        window::labels(state.prefs.zh);
        handle.set_color_scheme(state.prefs.scheme());
        state.app_handle = Some(handle);
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        {
            if let Some(arg) = std::env::args_os().nth(1) {
                links::compact_argument(&mut state, &arg);
            }
            agent::start(&mut state);
        }
        state
    })
    .on_open_url(links::incoming)
    .on_key_capture(State::keys)
    .on_focus(|s, focused, _| {
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        s.capture_global.focus(focused);
        if !focused {
            s.flush()
        }
    })
    .on_visibility(|s, visible, _| {
        if !visible {
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            s.capture_global.focus(false);
            s.flush()
        }
    })
    .on_close_request(|s, tx| {
        capture::review_on_close(s, tx);
        s.close_request()
    })
    .on_quit_request(|s, tx| {
        capture::review_on_close(s, tx);
        s.quit_request()
    })
    .on_close(|s, _| s.shutdown())
    .on_quit(|s, _| s.shutdown())
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let (w, h) = cx.window_size();
    let [top, right, bottom, left] = window::safe_area(cx);
    let bottom = bottom.max(cx.keyboard_inset());
    let width = (w - left - right).max(0.);
    let height = (h - top - bottom).max(0.);
    let narrow = width < 760.;
    let touch = narrow || cx.touch_controls();
    s.narrow.set(narrow);
    s.prefs.system_dark.set(cx.system_dark());
    let p = Palette::new(&s.prefs);
    let frame = window::Frame::read(cx, p);
    let rail = !narrow && s.prefs.sidebar;
    let rail_width = if rail { (width * 0.195).clamp(226., 282.) } else { 0. };
    let bg = if rail { p.rail } else { p.paper };
    let root =
        col().key("flowie").lang(if s.prefs.zh { "zh-CN" } else { "en" }).w_full().h_full().fill(bg).pt(top).pr(right).pb(bottom).pl(left);
    if s.blocked {
        let message = col()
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
            .child(text(s.error.as_deref().unwrap_or("").to_owned()).font(font(13., 420.)).color(p.faint).w_full().wrap_anywhere());
        return root
            .children(frame.desktop().then(|| frame.header("window-bar", el().h(window::HEADER_HEIGHT))))
            .child(col().w_full().grow(1.).min_h(0.).center().child(message));
    }

    s.queries.schedule(&s.doc.ws.tree, cx);
    s.measure_caret(cx);
    let mut split = row().w_full().h_full();
    if rail {
        split = split.child(sidebar::sidebar(s, cx, p, rail_width, false, frame.pane(0., width - rail_width)));
    }
    let m = chrome::Metrics::new(width - rail_width, height, narrow, touch, rail).with_content_width(s.prefs.content_width);
    let mut page = col().key("document").role("main").label(s.title()).min_w(0.).grow(1.).h_full().fill(p.paper);
    let (header, bottom_tools) = chrome::header(s, p, m, frame.pane(rail_width, 0.));
    page = page.child(header).child(outline::content(s, p, m)).children(crate::formula::bar(s, cx, p, m)).children(bottom_tools);
    if rail {
        page = page.child(el().pin(Some(0.), Some(0.), None, Some(0.)).w(1.).fill(p.line));
    }
    if let Some(notice) = chrome::notice(s, cx, p, m) {
        page = page.child(notice);
    }
    let mut layer = col().w_full().h_full().child(split.child(page));
    if narrow && s.drawer {
        let drawer_width = (width - 48.).clamp(228., 322.);
        let drawer = sidebar::sidebar(s, cx, p, drawer_width, true, frame.pane(0., width - drawer_width))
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
    if !s.reading_mode
        && let Some(bar) = format_bar::view(s, cx, p)
    {
        layer = layer.child(bar);
    }
    let modal_top = frame.modal_top();
    let modal_height = (height - modal_top).max(0.);
    let modal = |view: El| view.pin(Some(0.), Some(modal_top), Some(0.), Some(0.));
    if let Some(calendar) = calendar::view(s, p, width, modal_height, narrow) {
        layer = layer.child(modal(calendar));
    }
    if s.overlay.visible() {
        layer = layer.child(modal(overlays::view(s, cx, p, width, modal_height, narrow)));
    }
    if let Some(dialog) = sync::view(s, p, width, modal_height, narrow) {
        layer = layer.child(modal(dialog));
    }
    let root = root.child(layer);
    let root = if s.reading_mode { root } else { exchange::drop_target(root) };
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let root = mobile::gestures(root, s);
    root
}
