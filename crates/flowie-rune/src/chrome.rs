//! Keep navigation and editing controls in reach while the outline scrolls.
use crate::{
    State,
    layout::ContentWidth,
    overlays::Panel,
    styles::{Palette, font, icon},
    window::{Frame, HEADER_HEIGHT},
};
use rune::{Color, Cursor, El, Tx, col, el, row, spacer, text};

#[derive(Clone, Copy)]
pub(crate) struct Metrics {
    pub width: f32,
    pub height: f32,
    pub narrow: bool,
    pub touch: bool,
    pub rail: bool,
    pub gutter: f32,
    pub reading: f32,
}
impl Metrics {
    pub(crate) fn new(width: f32, height: f32, narrow: bool, touch: bool, rail: bool) -> Self {
        let gutter = if width < 520. {
            12.
        } else if width < 780. {
            20.
        } else {
            36.
        };
        let reading = (width - 2. * gutter).max(0.);
        Self { width, height, narrow, touch, rail, gutter, reading }
    }
    pub(crate) fn with_content_width(mut self, width: ContentWidth) -> Self {
        self.reading = width.column(self.reading);
        self
    }
    pub(crate) fn column(self) -> El {
        col().w_full().max_w(self.reading)
    }
    pub(crate) fn compact(self) -> bool {
        self.height < 545. || self.width < 590.
    }
}
pub(crate) fn action(base: El, label: &str, p: Palette) -> El {
    base.role("button")
        .label(label)
        .help(label)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .tab_always(true)
        .press_on_return()
        .focus_ring(2., -2., p.accent)
        .hover_fill(p.hover)
        .press_fill(p.selected)
}
pub(crate) fn control(key: &str, label: &str, name: &str, p: Palette, touch: bool) -> El {
    let size = if touch { 44. } else { 33. };
    action(el().key(key.to_owned()).size(size, size).radius(crate::styles::CONTROL_RADIUS).center(), label, p).child(icon(
        name,
        if touch { 18. } else { 16.5 },
        p.muted,
    ))
}
fn path(s: &State, p: Palette, m: Metrics) -> El {
    let mut path = row().key("path").center_y().min_w(0.).shrink().gap(3.);
    let mut crumb = |key: String, id: Option<String>, label: &str| {
        let cell =
            action(row().key(key).max_w(152.).min_w(36.).shrink().center_y().h(30.).px(5.).radius(crate::styles::CONTROL_RADIUS), label, p)
                .child(text(label.to_owned()).font(font(14., 450.)).color(p.muted).shrink().truncate())
                .on_press(move |s: &mut State, tx: &mut Tx| s.go(id.clone(), tx));
        path = std::mem::replace(&mut path, row()).child(cell).child(icon("chevron-right", 12., p.faint));
    };
    if !m.narrow && (s.root.is_some() || s.trash) {
        crumb("path-home".into(), None, s.tr("Home", "主页"));
    }
    if let Some(page) = &s.page {
        let keep = if m.width > 880. {
            2
        } else if m.width >= 550. {
            1
        } else {
            0
        };
        for c in page.path.iter().skip(page.path.len().saturating_sub(keep)) {
            let label = if c.text.is_empty() { s.tr("Untitled", "未命名") } else { &c.text };
            crumb(format!("path-{}", c.id), Some(c.id.clone()), label);
        }
    }
    path.child(
        action(
            row()
                .key("path-actions")
                .shrink()
                .min_w(0.)
                .px(6.)
                .h(if m.touch { 44. } else { 32. })
                .radius(crate::styles::CONTROL_RADIUS)
                .center_y()
                .gap(6.),
            s.tr("Open commands", "打开命令菜单"),
            p,
        )
        .child(text(s.title()).font(font(14.5, 590.)).color(p.text).truncate().min_w(0.).shrink())
        .child(icon("chevron-down", 13., p.muted))
        .on_press(|s: &mut State, tx: &mut Tx| s.open(Panel::Commands, tx)),
    )
}

pub(crate) fn header(s: &State, p: Palette, page: Metrics, frame: Frame) -> (El, Option<El>) {
    // Reserve a strip to drag even if every action is visible. Only the
    // header sees the reduced width; reading and drag guides stay put.
    let drag = if frame.desktop() { 24. } else { 0. };
    let width = (frame.available(page.width) - drag).max(0.);
    let tight = frame.desktop() && width < 320.;
    let narrow = page.narrow || page.touch && width < 510.;
    let m = Metrics::new(width, page.height, narrow, page.touch && !tight, page.rail).with_content_width(s.prefs.content_width);
    let batch = !s.selected.is_empty();
    let mut bottom = None;
    let bar = if let Some(f) = s.find.as_ref() {
        crate::find::bar(s, f, p, m)
    } else if (narrow && batch) || (page.narrow && s.math.is_none() && s.editing.is_some() && s.editing != s.root) {
        if tight {
            // A snapped desktop window can have just 180 pt beside its caption
            // buttons. Keep all 44 pt targets and the first row's position.
            bottom = Some(crate::touch::toolbar(s, p, page));
            navigation(s, p, m)
        } else {
            crate::touch::toolbar(s, p, m)
        }
    } else if batch {
        row().w_full().h(HEADER_HEIGHT).center().px(3.).child(toolbar(s, p, m).max_w(740.))
    } else {
        navigation(s, p, m)
    };
    let content = if frame.desktop() { col().w_full().pr(drag).child(bar) } else { bar };
    (frame.header("window-bar", content), bottom)
}

fn navigation(s: &State, p: Palette, m: Metrics) -> El {
    let mut bar = row()
        .key("page-header")
        .role("toolbar")
        .label(s.tr("Page actions", "页面操作"))
        .w_full()
        .h(HEADER_HEIGHT)
        .px(if m.touch || m.narrow { 5. } else { 12. })
        .gap(if m.touch || m.narrow { 0. } else { 3. })
        .center_y();
    let button = |key, help, glyph| control(key, help, glyph, p, m.touch);
    {
        let label = if m.rail { s.tr("Hide sidebar", "收起侧栏") } else { s.tr("Open sidebar", "展开侧栏") };
        bar = bar.child(button("show-navigation", label, "panel-left").on_press(State::toggle_sidebar));
    }
    let back = !s.back.is_empty() || s.root.is_some() || s.trash;
    if !m.narrow || back {
        bar = bar.child(
            button("back", s.tr("Go back", "后退"), "chevron-left").disabled(!back).opacity(if back { 1. } else { 0.38 }).on_press(
                |s: &mut State, tx: &mut Tx| {
                    if s.back.is_empty() { s.go(None, tx) } else { s.move_history(true, tx) }
                },
            ),
        );
    }
    if !m.narrow {
        let forward = !s.forward.is_empty();
        bar = bar.child(
            button("forward", s.tr("Go forward", "前进"), "chevron-right")
                .disabled(!forward)
                .opacity(if forward { 1. } else { 0.38 })
                .on_press(|s: &mut State, tx: &mut Tx| s.move_history(false, tx)),
        );
    }
    if m.width >= 204. {
        bar = bar.child(path(s, p, m));
    }
    bar = bar.child(spacer());
    if !m.rail {
        bar = bar.child(button("find", s.tr("Search", "搜索"), "search").on_press(|s: &mut State, tx: &mut Tx| s.open(Panel::Search, tx)));
    }
    if s.reading_mode {
        let label = s.tr("Exit reading mode", "退出阅读模式");
        let wide = !m.narrow && m.width > 760.;
        let side = if m.touch { 44. } else { 33. };
        let mut exit =
            row().key("exit-reading").h(side).min_w(side).center().radius(crate::styles::CONTROL_RADIUS).fill(p.tint).child(icon(
                "book-open",
                if m.touch { 18. } else { 16.5 },
                p.accent,
            ));
        if wide {
            exit = exit.gap(6.).px(9.).child(text(s.tr("Reading mode", "阅读模式")).font(font(14., 520.)).color(p.accent));
        }
        bar = bar.child(action(exit, label, p).on_press(State::toggle_reading));
    } else if !m.narrow {
        bar = bar.child(
            button("undo", s.tr("Undo", "撤销"), "undo-2")
                .disabled(!s.doc.can_undo())
                .opacity(if s.doc.can_undo() { 1. } else { 0.38 })
                .on_press(State::undo),
        );
        if s.doc.can_redo() {
            bar = bar.child(button("redo", s.tr("Redo", "重做"), "redo-2").on_press(State::redo));
        }
    }
    if !m.narrow && m.width > 625. {
        if s.filter.is_empty()
            && let Some(folded) = s.folded
        {
            let tooltip = if folded { s.tr("Expand all", "展开全部") } else { s.tr("Show top level", "仅看第一级") };
            bar = bar.child(
                button("show-levels", tooltip, if folded { "list-chevrons-up-down" } else { "list-chevrons-down-up" })
                    .on_press(move |s: &mut State, tx: &mut Tx| s.show_levels(if folded { u32::MAX } else { 1 }, tx)),
            );
        }
        bar = bar.child(
            button(
                "switch-theme",
                if p.dark { s.tr("Light mode", "切换到浅色模式") } else { s.tr("Dark mode", "切换到深色模式") },
                "sun-moon",
            )
            .on_press(State::toggle_theme),
        );
    }
    if let Some(page) = &s.page
        && m.width > 380.
    {
        let id = page.id.clone();
        let label = if page.starred { s.tr("Remove from starred", "取消收藏") } else { s.tr("Star this page", "收藏页面") };
        let size = if m.touch { 44. } else { 33. };
        let star = if page.starred {
            icon("star-filled", 17., Color::srgb(if p.dark { 0xf4c778 } else { 0xc58722 }))
        } else {
            icon("star", 17., p.muted)
        };
        bar = bar.child(
            action(el().key("star-page").size(size, size).radius(crate::styles::CONTROL_RADIUS).center(), label, p)
                .child(star)
                .on_press(move |s: &mut State| s.toggle_star(&id)),
        );
    }
    bar.child(button("page-more", s.tr("More actions", "更多操作"), "more").on_press(|s: &mut State, tx: &mut Tx| s.open(Panel::More, tx)))
}

pub(crate) struct Toast {
    message: String,
    undo_revision: Option<u64>,
    hint: bool,
    until: std::cell::OnceCell<i64>,
}

impl From<&str> for Toast {
    fn from(message: &str) -> Self {
        Self { message: message.to_owned(), undo_revision: None, hint: false, until: Default::default() }
    }
}

impl State {
    pub(crate) fn hint(&mut self, message: &str) {
        self.toast = Some(Toast { hint: true, ..message.into() })
    }
    pub(crate) fn undo_notice(&mut self, message: impl Into<String>) {
        self.toast = Some(Toast {
            message: message.into(),
            undo_revision: Some(self.doc.ws.tree.revision()),
            hint: false,
            until: Default::default(),
        })
    }
    pub(crate) fn dismiss_toast(&mut self, tx: &Tx) -> bool {
        self.toast.take().is_some_and(|t| t.until.get().is_none_or(|end| tx.unix_ms() < *end))
    }
}

/// A view-owned wake expires transient feedback even when the window is idle.
/// Save errors remain visible until acknowledged. Neither reflows the editor.
pub(crate) fn notice(s: &State, cx: &rune::Cx<State>, p: Palette, m: Metrics) -> Option<El> {
    let mut undo = None;
    let (msg, glyph, ink) = if let Some(e) = &s.error {
        (e.as_str(), "triangle-alert", p.danger)
    } else {
        let t = s.toast.as_ref()?;
        let now = cx.unix_ms();
        let until = *t.until.get_or_init(|| now.saturating_add(if t.undo_revision.is_some() { 5100 } else { 2900 }));
        if now >= until {
            return None;
        }
        cx.wake_at_unix(until);
        undo = t.undo_revision.filter(|&rev| !s.reading_mode && rev == s.doc.ws.tree.revision() && s.doc.can_undo());
        if t.hint { (t.message.as_str(), "info", p.muted) } else { (t.message.as_str(), "check", p.success) }
    };
    let edge = if m.narrow { 10. } else { 20. };
    let mut card = row()
        .key("status-notice")
        .role("status")
        .label(msg.to_owned())
        .pin(None, Some(if m.touch { 51. } else { 54. }), Some(edge), None)
        .max_w((m.width - 2. * edge).clamp(100., 440.))
        .center_y()
        .pl(13.)
        .pr(3.)
        .py(2.)
        .gap(7.)
        .border(1., p.line)
        .radius(crate::styles::MENU_RADIUS)
        .fill(p.paper)
        .shadow(3., 13., Color::BLACK.alpha(if p.dark { 0.25 } else { 0.095 }))
        .child(icon(glyph, 16., ink))
        .child(text(msg.to_string()).font(font(14., 450.)).min_w(0.).shrink().wrap_anywhere().color(p.text).py(5.));
    if let Some(rev) = undo {
        let label = s.tr("Undo", "撤销");
        card = card.child(
            action(
                row().key("undo-notice").h(if m.touch { 44. } else { 31. }).min_w(44.).center().radius(crate::styles::CONTROL_RADIUS),
                label,
                p,
            )
            .child(text(label).font(font(14., 580.)).color(p.accent))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                if rev == s.doc.ws.tree.revision() {
                    s.undo(tx)
                }
            }),
        );
    }
    Some(card.child(control("close-notice", s.tr("Dismiss", "关闭"), "x", p, m.touch).on_press(|s: &mut State| {
        s.error = None;
        s.toast = None;
    })))
}

/// Desktop multi-selection keeps the command row in the header, so the
/// first selected item stays exactly under the pointer.
fn toolbar(s: &State, p: Palette, m: Metrics) -> El {
    let n = s.selected.len();
    let count = if s.prefs.zh { format!("已选 {n} 条") } else { format!("{n} selected") };
    let mut tools = row()
        .key("editing-tools")
        .role("toolbar")
        .label(s.tr("Edit outline", "编辑大纲"))
        .w_full()
        .min_h(48.)
        .px(4.)
        .center_y()
        .gap(if m.width < 600. { 0. } else { 4. })
        .child(text(count).font(font(14., 550.)).color(p.accent).px(8.).shrink().truncate())
        .child(spacer());
    for (key, icon, label) in [
        ("outdent", "list-indent-decrease", s.tr("Outdent", "减少缩进")),
        ("indent", "list-indent-increase", s.tr("Indent", "增加缩进")),
        ("complete", "square-check", s.tr("Toggle done", "切换完成状态")),
        ("up", "arrow-up", s.tr("Move up", "上移")),
        ("down", "arrow-down", s.tr("Move down", "下移")),
        ("copy", "copy", s.tr("Copy", "复制")),
        ("duplicate", "copy-plus", s.tr("Duplicate", "创建副本")),
        ("delete", "trash-2", s.tr("Delete", "移至回收站")),
    ] {
        tools = tools.child(
            control(&format!("toolbar-{key}"), label, icon, p, m.touch)
                .on_press(move |s: &mut State, tx: &mut Tx| s.selected_action(key, tx)),
        );
    }
    tools.child(spacer()).child(control("toolbar-done", s.tr("Done", "完成"), "x", p, m.touch).on_press(|s: &mut State, tx: &mut Tx| {
        s.clear_selection();
        s.settle();
        tx.blur();
    }))
}
