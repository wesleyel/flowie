//! Standalone right-click bullet context menu, decoupled from `NodePage`.

use flowie_core::{BlockKind, NodeId};
use gpui::{div, prelude::*, App, Bounds, Context, Entity, EventEmitter, FocusHandle, Pixels, Point, Render, ScrollHandle, Window};

use crate::actions::{block_kinds, icons, keymap, ActionId};
use crate::services::config_store::ConfigStore;
use crate::services::session::DocumentSession;
use flowie_ui::components::menu::reading::{
    MenuCursor, ReadingCell, ReadingItem, ReadingMenu, ReadingMenuDock, ReadingMenuIntent, StripCellTone,
};
use flowie_ui::components::VisualIcon;
use flowie_ui::i18n::t;
use flowie_ui::ui::anim::EnterAnim;

#[derive(Clone, Debug)]
pub enum ContextMenuEvent {
    ZoomIn(NodeId),
    ExpandSubtree { ids: Vec<NodeId>, level: usize },
    ToggleComplete(Vec<NodeId>),
    ToggleStar(NodeId),
    ToggleTemplate(NodeId),
    EditTemplate(NodeId),
    MarkSeen(Vec<NodeId>),
    SetKind { ids: Vec<NodeId>, kind: BlockKind },
    Copy(Vec<NodeId>),
    CopyPlain(Vec<NodeId>),
    CopyLink(Vec<NodeId>),
    Duplicate(Vec<NodeId>),
    MoveTo(Vec<NodeId>),
    MirrorTo(Vec<NodeId>),
    ExportMarkdown(Vec<NodeId>),
    ExportPackage(Vec<NodeId>),
    Delete(Vec<NodeId>),
    Close,
}

#[derive(Clone, Copy)]
enum BulletMenuAction {
    ZoomIn,
    ExpandAll,
    CollapseAll,
    ToggleComplete,
    ToggleStar,
    MarkSeen,
    ToggleTemplate,
    EditTemplate,
    SetKind(BlockKind),
    Copy,
    CopyPlain,
    CopyLink,
    Duplicate,
    MoveTo,
    MirrorTo,
    ExportMarkdown,
    ExportPackage,
    Delete,
}

pub struct BulletContextMenu {
    session: Entity<DocumentSession>,
    config: Entity<ConfigStore>,
    pub at: Point<Pixels>,
    pub row_bounds: Option<Bounds<Pixels>>,
    pub root: NodeId,
    pub ids: Vec<NodeId>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    cursor: MenuCursor,
    pub(crate) entrance: EnterAnim,
    // Repeated key moves and previews must not walk the same subtree.
    descendants: Option<((u64, u64, NodeId), usize)>,
}

impl EventEmitter<ContextMenuEvent> for BulletContextMenu {}

impl BulletContextMenu {
    pub fn new(
        session: Entity<DocumentSession>,
        config: Entity<ConfigStore>,
        at: Point<Pixels>,
        root: NodeId,
        ids: Vec<NodeId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            session,
            config,
            at,
            row_bounds: None,
            root,
            ids,
            scroll: ScrollHandle::new(),
            focus,
            cursor: MenuCursor::default(),
            entrance: EnterAnim::start(cx),
            descendants: None,
        }
    }

    pub fn with_row_bounds(mut self, row_bounds: Option<Bounds<Pixels>>) -> Self {
        self.row_bounds = row_bounds;
        self
    }

    pub fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.focus, cx);
    }

    pub fn focus_handle(&self) -> gpui::FocusHandle {
        self.focus.clone()
    }

    fn valid_ids(&self, cx: &App) -> Vec<NodeId> {
        let s = self.session.read(cx);
        self.ids.iter().copied().filter(|id| s.ws.tree.contains(*id)).collect()
    }

    fn on_intent(&mut self, intent: &ReadingMenuIntent<BulletMenuAction>, _: &mut Window, cx: &mut Context<Self>) {
        match *intent {
            ReadingMenuIntent::CursorChanged(cursor) => {
                self.cursor = cursor;
                cx.notify();
            }
            ReadingMenuIntent::Close => cx.emit(ContextMenuEvent::Close),
            ReadingMenuIntent::Pick(action) => {
                let ids = self.valid_ids(cx);
                let Some(&first) = ids.first() else {
                    cx.emit(ContextMenuEvent::Close);
                    return;
                };
                let ev = match action {
                    BulletMenuAction::ZoomIn => ContextMenuEvent::ZoomIn(first),
                    BulletMenuAction::ExpandAll => ContextMenuEvent::ExpandSubtree { ids, level: usize::MAX },
                    BulletMenuAction::CollapseAll => ContextMenuEvent::ExpandSubtree { ids, level: 1 },
                    BulletMenuAction::ToggleComplete => ContextMenuEvent::ToggleComplete(ids),
                    BulletMenuAction::ToggleStar => ContextMenuEvent::ToggleStar(first),
                    BulletMenuAction::MarkSeen => ContextMenuEvent::MarkSeen(ids),
                    BulletMenuAction::ToggleTemplate => ContextMenuEvent::ToggleTemplate(first),
                    BulletMenuAction::EditTemplate => ContextMenuEvent::EditTemplate(first),
                    BulletMenuAction::SetKind(kind) => ContextMenuEvent::SetKind { ids, kind },
                    BulletMenuAction::Copy => ContextMenuEvent::Copy(ids),
                    BulletMenuAction::CopyPlain => ContextMenuEvent::CopyPlain(ids),
                    BulletMenuAction::CopyLink => ContextMenuEvent::CopyLink(ids),
                    BulletMenuAction::Duplicate => ContextMenuEvent::Duplicate(ids),
                    BulletMenuAction::MoveTo => ContextMenuEvent::MoveTo(ids),
                    BulletMenuAction::MirrorTo => ContextMenuEvent::MirrorTo(ids),
                    BulletMenuAction::ExportMarkdown => ContextMenuEvent::ExportMarkdown(ids),
                    BulletMenuAction::ExportPackage => ContextMenuEvent::ExportPackage(ids),
                    BulletMenuAction::Delete => ContextMenuEvent::Delete(ids),
                };
                cx.emit(ev);
            }
        }
    }
}

impl Render for BulletContextMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.session.read(cx);
        let cfg = self.config.read(cx).config();
        let ids: Vec<NodeId> = self.ids.iter().copied().filter(|id| s.ws.tree.contains(*id)).collect();
        let Some(&first) = ids.first() else {
            return div().into_any_element();
        };

        let single = ids.len() == 1;
        let chip = |act: ActionId| keymap::primary_key_for_action(act, cfg);
        let has_kids = ids.iter().any(|id| s.ws.tree.has_children(s.ws.tree.source(*id)));
        let all_done = ids.iter().all(|id| s.ws.tree.node(s.ws.tree.source(*id)).completed);
        let starred = s.ws.tree.is_starred(first);
        let is_template = s.is_template(first);
        let kind = s.ws.tree.kind(first);
        let same_kind = ids.iter().all(|id| s.ws.tree.kind(*id) == kind);
        let has_unread = single && s.unread(first).is_some();

        let dock = match self.row_bounds {
            Some(row) => ReadingMenuDock::Row { anchor_x: self.at.x, row },
            None => ReadingMenuDock::Point(self.at),
        };
        let mut menu = ReadingMenu::new("bullet-menu", dock, self.cursor);

        let kinds = block_kinds()
            .enumerate()
            .map(|(i, (k, icon_name, label))| ReadingCell {
                id: ("bullet-menu-kind", i).into(),
                icon: VisualIcon::Svg(icon_name),
                tone: StripCellTone::Toggle,
                selected: same_kind && k == kind,
                round: false,
                label: label.into(),
                shortcut: keymap::primary_key_for_target(&crate::actions::kind_target(k), cfg),
                token: BulletMenuAction::SetKind(k),
            })
            .collect();
        menu.strip("bullet-menu-kind", "", kinds);
        menu.separator();

        let row = |menu: &mut ReadingMenu<BulletMenuAction>,
                   ix: usize,
                   icon: VisualIcon,
                   label: String,
                   shortcut: Option<String>,
                   tok: BulletMenuAction| {
            let danger = matches!(tok, BulletMenuAction::Delete);
            menu.item(ReadingItem::new(("bullet-menu-item", ix), icon, label, shortcut, tok).danger(danger));
        };
        let action = |menu: &mut ReadingMenu<BulletMenuAction>, ix: usize, act: ActionId, label: &str, tok: BulletMenuAction| {
            row(menu, ix, act.icon(), label.into(), chip(act), tok);
        };

        if single {
            action(&mut menu, 0, ActionId::ZoomIn, ActionId::ZoomIn.label(), BulletMenuAction::ZoomIn);
        }
        if has_kids {
            row(&mut menu, 1, icons::SUBTREE_EXPAND, t!("bullet_menu.expand_all").into(), None, BulletMenuAction::ExpandAll);
            row(&mut menu, 2, icons::SUBTREE_COLLAPSE, t!("bullet_menu.collapse_all").into(), None, BulletMenuAction::CollapseAll);
        }
        if single || has_kids {
            menu.separator();
        }

        let done_label = if all_done { t!("bullet_menu.uncomplete") } else { ActionId::Complete.label() };
        action(&mut menu, 3, ActionId::Complete, done_label, BulletMenuAction::ToggleComplete);
        if single {
            let star_label = if starred { t!("bullet_menu.unstar") } else { t!("bullet_menu.star") };
            action(&mut menu, 4, ActionId::Star, star_label, BulletMenuAction::ToggleStar);
            if has_unread {
                row(&mut menu, 6, icons::MARK_SEEN, t!("bullet_menu.mark_seen").into(), None, BulletMenuAction::MarkSeen);
            }
            let tpl_label = if is_template { t!("bullet_menu.remove_template") } else { t!("bullet_menu.save_template") };
            action(&mut menu, 5, ActionId::ToggleTemplate, tpl_label, BulletMenuAction::ToggleTemplate);
            if is_template {
                row(
                    &mut menu,
                    16,
                    icons::settings_tab_svg(crate::command_schema::SettingsTabId::Editor).into(),
                    t!("bullet_menu.edit_template").into(),
                    None,
                    BulletMenuAction::EditTemplate,
                );
            }
        }

        menu.separator();
        action(&mut menu, 7, ActionId::Copy, t!("bullet_menu.copy"), BulletMenuAction::Copy);
        action(&mut menu, 8, ActionId::CopyPlain, ActionId::CopyPlain.label(), BulletMenuAction::CopyPlain);
        row(&mut menu, 9, icons::EXTERNAL_LINK, t!("bullet_menu.copy_link").into(), None, BulletMenuAction::CopyLink);

        menu.separator();
        action(&mut menu, 10, ActionId::Duplicate, t!("bullet_menu.duplicate"), BulletMenuAction::Duplicate);
        action(&mut menu, 11, ActionId::MoveTo, ActionId::MoveTo.label(), BulletMenuAction::MoveTo);
        action(&mut menu, 12, ActionId::Mirror, t!("bullet_menu.mirror_to"), BulletMenuAction::MirrorTo);

        menu.separator();
        action(&mut menu, 13, ActionId::ExportMarkdown, ActionId::ExportMarkdown.label(), BulletMenuAction::ExportMarkdown);
        action(&mut menu, 14, ActionId::ExportPackage, ActionId::ExportPackage.label(), BulletMenuAction::ExportPackage);
        menu.separator();

        let below = if single {
            let tree = &s.ws.tree;
            let src = tree.source(first);
            let key = (tree.instance_id(), tree.structure_rev(), src);
            match self.descendants {
                Some((cached, count)) if key == cached => count,
                _ => {
                    let count = tree.descendants(src).len();
                    self.descendants = Some((key, count));
                    count
                }
            }
        } else {
            // Neither the multi-delete label nor the count needs descendants.
            0
        };
        let delete_label = match (single, below) {
            (true, 0) => ActionId::DeleteBullet.label().to_string(),
            (true, n) => t!("bullet_menu.delete_with_children", count = n),
            (false, _) => t!("bullet_menu.delete_count", count = ids.len()),
        };
        action(&mut menu, 15, ActionId::DeleteBullet, &delete_label, BulletMenuAction::Delete);

        let motion = self.entrance.sample(window, cx);
        menu.with_motion(motion).paint(&self.focus, &self.scroll, window, cx, cx.listener(Self::on_intent))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use flowie_core::{Tree, ROOT};
    use flowie_doc::Workspace;
    use gpui::{point, px, size, TestAppContext};

    use super::*;
    use crate::config::AppConfig;
    use flowie_ui::components::menu::reading::{cell_size, menu_width};
    use flowie_ui::ui::theme::{set_active_theme, Theme};

    #[test]
    fn app_block_kinds_and_color_swatches_fit_reading_menu_width() {
        for width in [320., 390., 1280.] {
            for scale in [11. / 13., 1., 18. / 13.] {
                let card = menu_width(px(width), scale);
                for count in [block_kinds().count(), flowie_core::markup::COLORS.len() + 1] {
                    let cell = cell_size(card, count, scale);
                    assert!(cell >= px(24.));
                    assert!(cell * count as f32 + px(22.) <= card);
                }
            }
        }
    }

    struct Host {
        menu: Entity<BulletContextMenu>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().relative().size_full().child(self.menu.clone())
        }
    }

    #[gpui::test]
    fn bullet_context_menu_starts_with_kind_strip_docks_outside_row_and_scrolls_all_actions(cx: &mut TestAppContext) {
        cx.update(|app| set_active_theme(Theme::light(), app));
        let mut tree = Tree::new();
        let parent = tree.create_at(ROOT, 0, "Project roadmap");
        let _child = tree.create_at(parent, 0, "Milestone 1");
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let row_bounds = Bounds::new(point(px(120.), px(620.)), size(px(520.), px(28.)));
        let events: Rc<RefCell<Vec<ContextMenuEvent>>> = Rc::new(RefCell::new(Vec::new()));

        let (host, vcx) = cx.add_window_view(|window, cx| {
            let menu = cx.new(|cx| {
                BulletContextMenu::new(session, config, point(px(140.), px(634.)), parent, vec![parent], window, cx)
                    .with_row_bounds(Some(row_bounds))
            });
            let ev_sink = events.clone();
            cx.subscribe(&menu, move |_, _, ev: &ContextMenuEvent, _| ev_sink.borrow_mut().push(ev.clone())).detach();
            Host { menu }
        });
        vcx.simulate_resize(size(px(1000.), px(720.)));
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        let menu = host.read_with(vcx, |h, _| h.menu.clone());
        let (card, max_scroll) = menu.read_with(vcx, |m, _| (m.scroll.bounds(), f32::from(m.scroll.max_offset().y)));
        assert!(card.bottom() <= row_bounds.top(), "menu near bottom must flip above row ({card:?} vs {row_bounds:?})");
        assert!(max_scroll > 50.0, "full action list without 'more' expander must scroll beyond ~12 visible rows ({max_scroll})");

        // First `down` lands on the top block-kind strip; pressing `end` jumps straight to Delete at the bottom and scrolls there.
        vcx.simulate_keystrokes("down");
        vcx.run_until_parked();
        menu.read_with(vcx, |m, _| assert_eq!(m.cursor.active, Some(("bullet-menu-kind", 0))));

        vcx.simulate_keystrokes("end enter");
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        menu.read_with(vcx, |m, _| {
            assert_eq!(m.cursor.active, Some(("bullet-menu-item", 15)));
            let scrolled = f32::from(-m.scroll.offset().y);
            assert!((scrolled - max_scroll).abs() < 1.5, "scroll must follow Delete at end of list ({scrolled} vs {max_scroll})");
        });
        assert!(matches!(events.borrow().as_slice(), [ContextMenuEvent::Delete(ids)] if ids == &[parent]));
    }
}
