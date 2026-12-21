//! A drag only publishes a guide. The single document transaction is created
//! on release, after validating the destination again against the live tree.
use std::rc::Rc;

use flowie_core::{NodeId, ROOT};
use flowie_doc::api::{DropPlace, RowView};
use rune::{DragPayload, El, LiveRegion, PayloadDragOutcome, PointerEvent, Tx, el, row, text};

use crate::{
    State,
    chrome::Metrics,
    styles::{Palette, font, icon},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    Outline,
    Sidebar,
}

#[derive(Clone, Debug)]
struct Branch {
    id: String,
    node: NodeId,
    origin: Origin,
    document: u64,
    tree_revision: u64,
    revision: u64,
    page: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Guide {
    Gap { target: String, above: bool, depth: u16 },
    Into(NodeId),
}

fn available(s: &State) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    if s.sync.visible() {
        return false;
    }
    !s.trash
        && !s.blocked
        && s.filter.is_empty()
        && s.selected.is_empty()
        && !s.overlay.visible()
        && s.sidebar.calendar.is_none()
        && !s.fields.values().any(rune::TextEdit::is_composing)
}

impl Branch {
    fn begin(s: &State, id: &str, origin: Origin) -> Option<Self> {
        let tree = &s.doc.ws.tree;
        let node = id.parse().ok()?;
        if !available(s) || node == ROOT || !tree.contains(node) {
            return None;
        }
        Some(Self {
            id: id.to_owned(),
            node,
            origin,
            document: tree.instance_id(),
            tree_revision: tree.revision(),
            revision: s.revision,
            page: s.root.clone(),
        })
    }

    fn live(&self, s: &State) -> bool {
        // Rune can deliver a drag to another window of the same process.
        let tree = &s.doc.ws.tree;
        self.document == tree.instance_id()
            && self.tree_revision == tree.revision()
            && self.revision == s.revision
            && self.page == s.root
            && available(s)
    }

    fn can_enter(&self, s: &State, page: NodeId) -> bool {
        if !self.live(s) {
            return false;
        }
        let tree = &s.doc.ws.tree;
        let source = tree.resolve(self.node);
        let display = tree.resolve(page);
        let destination = tree.source(display);
        // Check the visible hierarchy as well as the expansion graph. A
        // mirror inside this branch may point outside it, or vice versa.
        if display != ROOT
            && (!tree.contains(display) || display == source || (display != destination && tree.is_ancestor(source, display)))
        {
            return false;
        }
        if tree.parent(source) == destination && tree.children(destination).last() == Some(&source) {
            return false;
        }
        tree.can_move_to(source, display)
    }
}

impl Metrics {
    pub(crate) fn step(self) -> f32 {
        if self.narrow { 21. } else { 27. }
    }
    pub(crate) fn offset(self, depth: u16) -> f32 {
        self.step() * f32::from(depth).min(((self.reading - 222.) / self.step()).clamp(1., 24.))
    }
    pub(crate) fn axis(self) -> f32 {
        if self.narrow { 16. } else { 36. }
    }
}

fn locate(s: &State, src: &Branch, key: &str, point: PointerEvent, m: Metrics) -> Option<(Guide, DropPlace)> {
    if src.origin != Origin::Outline || !src.live(s) {
        return None;
    }
    let before = point.y < point.h * 0.5;
    let i = *s.row_by_id.get(key)?;
    let gap = if before { i } else { i + 1 };
    let previous = gap.checked_sub(1).and_then(|k| s.rows.get(k));
    let next = s.rows.get(gap);
    let requested = ((point.x - m.axis()) / m.step()).round().max(0.) as u16;
    let place = s
        .doc
        .drop_place(
            s.root.as_deref(),
            Some(&src.id),
            previous.map(|r| r.id.as_str()),
            previous.map_or(0, |r| r.depth),
            next.map(|r| r.depth),
            requested,
        )
        .ok()??;
    Some((Guide::Gap { target: key.into(), above: before, depth: place.depth }, place))
}

fn preview(s: &State, id: &str, p: Palette, max: f32) -> El {
    let title = s
        .nav_by_id
        .get(id)
        .map(|&i| s.tree[i].title.clone())
        .or_else(|| s.row_by_id.get(id).map(|&i| flowie_core::markup::plain_text(s.rows[i].text.lines().next().unwrap_or_default())))
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| s.tr("Untitled", "未命名").to_owned());
    row()
        .center_y()
        .px(14.)
        .h(39.)
        .max_w(max)
        .gap(9.)
        .radius(11.)
        .fill(p.paper)
        .border(1., p.line)
        .shadow(6., 19., rune::Color::BLACK.alpha(if p.dark { 0.33 } else { 0.12 }))
        .child(icon("list-tree", 15., p.accent))
        .child(text(title).font(font(14., 520.)).color(p.text).truncate().shrink())
}

fn source(base: El, id: &str, p: Palette, origin: Origin, threshold: f32, max: f32) -> El {
    // A virtual row can outlive edits. Capture the document revision and
    // build the preview only once the press actually turns into a drag.
    let id: Rc<str> = id.into();
    let key = Rc::clone(&id);
    base.on_drag_payload(move |s: &State| Branch::begin(s, &id, origin).map(DragPayload::new))
        .drag_threshold(threshold)
        .drag_preview_opacity(0.96)
        .drag_ghost_offset(18., 24.)
        .drag_preview(move |s: &State| preview(s, &key, p, max))
        .on_payload_drag_start(|s: &mut State, payload, _| {
            s.slash = None;
            s.guide = None;
            s.lifting = payload.downcast_ref::<Branch>().map(|b| b.id.clone());
        })
        .on_payload_drag_end(|s: &mut State, outcome, tx| {
            s.guide = None;
            s.lifting = None;
            if matches!(outcome, PayloadDragOutcome::Escaped) {
                tx.announce(s.tr("Move cancelled", "已取消移动"), LiveRegion::Polite);
            }
        })
}

pub(crate) fn grip(base: El, s: &State, r: &RowView, p: Palette, m: Metrics) -> El {
    if !s.filter.is_empty() || !s.selected.is_empty() {
        return base;
    }
    let hint = if m.narrow || !s.prefs.sidebar {
        s.tr("Drag to move this branch. Esc cancels.", "拖动可移动整条分支，按 Esc 取消。")
    } else {
        s.tr("Drag to reorder or move this branch to a sidebar page. Esc cancels.", "拖动可排序，或将整条分支移至侧栏页面，按 Esc 取消。")
    };
    source(base.description(hint), &r.id, p, Origin::Outline, if m.touch { 10. } else { 5. }, (m.reading * 0.67).clamp(150., 340.))
}

pub(crate) fn page_grip(base: El, s: &State, id: &str, p: Palette) -> El {
    if s.trash || !s.filter.is_empty() || !s.selected.is_empty() {
        return base;
    }
    let hint = s.tr(
        "Left or Right to fold or unfold. Drag this page into another page or Home. Esc cancels.",
        "左右键收起或展开。可将此页拖入其他页面或首页，按 Esc 取消。",
    );
    let base = if s.lifting.is_none() {
        base.description(hint)
    } else if s.lifting.as_deref() == Some(id) {
        base.opacity(0.48)
    } else {
        base
    };
    source(base, id, p, Origin::Sidebar, 8., 250.)
}

fn move_into(s: &mut State, src: &Branch, page: NodeId, tx: &mut Tx) {
    s.guide = None;
    if !src.can_enter(s, page) {
        return;
    }
    let parent = (page != ROOT).then(|| page.to_string());
    let tree = &s.doc.ws.tree;
    let Ok(index) = tree.children(tree.source(page)).len().try_into() else {
        return;
    };
    // Append after all children, including hidden or completed ones. The
    // document engine keeps a moved branch folded and creates one undo step.
    let place = DropPlace { parent, index, depth: 0 };
    let result = s.doc.drop_bullet(&src.id, &place);
    let changed = result.as_ref().is_ok_and(|change| change.structure_changed);
    s.finish_edit(result, tx);
    if !changed {
        return;
    }

    // Keep the current page, back stack and scroll anchor. Reveal children
    // only after release, so a hover never moves another target underneath it.
    if let Some(id) = &place.parent
        && let Some(&i) = s.nav_by_id.get(id)
        && s.tree[i].has_children
    {
        s.sidebar.expand(id);
    }
    s.save_preferences();
    let name = match place.parent.as_ref() {
        None => s.tr("Home", "首页"),
        Some(id) => s
            .nav_by_id
            .get(id)
            .map(|&i| s.tree[i].title.trim())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| s.tr("Untitled", "未命名")),
    };
    let label = if s.prefs.zh { format!("已移至{name}") } else { format!("Moved to {name}") };
    tx.announce(label, LiveRegion::Polite);
}

/// The landing area spans the entire page row, including its disclosure
/// arrow, so a collapsed destination does not require precise aiming.
pub(crate) fn page_target(base: El, s: &State, id: Option<&str>, p: Palette) -> El {
    let page = match id {
        Some(id) => match id.parse() {
            Ok(node) => node,
            Err(_) => return base,
        },
        None => ROOT,
    };
    let active = s.guide.as_ref() == Some(&Guide::Into(page));
    let base = if active {
        let hint = if page == ROOT {
            s.tr("Release to move to Home", "松开移至首页")
        } else {
            s.tr("Release to move into this page", "松开移入此页")
        };
        base.description(hint).hover_fill(p.tint).child(
            el().key("drop-page-marker")
                .pin(Some(0.), Some(0.), Some(0.), Some(0.))
                .radius(10.)
                .border(1.5, p.accent)
                .fill(p.accent.alpha(0.10))
                .inert()
                .a11y_hidden(),
        )
    } else {
        base
    };
    base.accepts_payload(move |s: &State, payload| payload.downcast_ref::<Branch>().is_some_and(|src| src.can_enter(s, page)))
        .on_payload_hover(move |s: &mut State, hover, _| {
            let target = Guide::Into(page);
            if hover.left() {
                if s.guide.as_ref() == Some(&target) {
                    s.guide = None;
                }
            } else if s.guide.as_ref() != Some(&target) {
                s.guide = Some(target);
            }
        })
        .on_payload_drop_as(move |s: &mut State, src: &Branch, _, tx: &mut Tx| move_into(s, src, page, tx))
}

pub(crate) fn destination(mut line: El, s: &State, r: &RowView, p: Palette, m: Metrics) -> El {
    if !s.filter.is_empty() {
        return line;
    }
    if s.lifting.as_deref() == Some(&r.id) {
        line = line.opacity(0.38);
    }
    if let Some(Guide::Gap { target, above, depth }) = &s.guide
        && target == &r.id
    {
        let left = m.axis() + m.offset(*depth);
        let top = above.then_some(0.);
        let bottom = (!above).then_some(0.);
        line = line.child(
            row()
                .key("insertion-marker")
                .pin(Some(left - 3.), top, Some(9.), bottom)
                .center_y()
                .h(6.)
                .inert()
                .a11y_hidden()
                .child(el().size(6., 6.).radius(3.).fill(p.accent))
                .child(el().grow(1.).h(2.).radius(1.).fill(p.accent)),
        );
    }
    let target: Rc<str> = r.id.as_str().into();
    let hover = Rc::clone(&target);
    line.accepts_payload(|s: &State, payload| {
        payload.downcast_ref::<Branch>().is_some_and(|src| src.origin == Origin::Outline && src.live(s))
    })
    .on_payload_hover(move |s: &mut State, h, _| {
        if h.left() {
            if matches!(&s.guide, Some(Guide::Gap { target, .. }) if target == hover.as_ref()) {
                s.guide = None;
            }
            return;
        }
        s.guide = h
            .downcast_ref::<Branch>()
            .zip(h.point())
            .and_then(|(source, point)| locate(s, source, &hover, point, m).map(|(guide, _)| guide));
    })
    .on_payload_drop_as(move |s: &mut State, src: &Branch, point, tx: &mut Tx| {
        s.guide = None;
        if let Some((_, place)) = locate(s, src, &target, point, m) {
            let result = s.doc.drop_bullet(&src.id, &place);
            s.finish_edit(result, tx);
        }
    })
}
