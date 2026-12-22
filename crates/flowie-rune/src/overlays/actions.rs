//! One catalog backs the command palette, context menus and shortcut reference.
use super::{Insertion, Panel, Placement, State, Tx, switch_panel};
use crate::format_bar::ColorCommand;
use flowie_doc::api::{ExportFormat, TextFormat};
use flowie_editor::page_model::PageDepthStep;

#[cfg(test)]
mod tests;

/// Resolve a context click once, including when entering the type submenu.
/// The clicked row stays the popover anchor even for a selected descendant.
pub(super) struct RowTargets {
    tree: u64,
    revision: u64,
    pub(super) roots: Vec<String>,
    selected: bool,
    pub(super) kind: Option<String>,
    has_image: bool,
    all_done: bool,
}

impl RowTargets {
    fn new(s: &State, clicked: &str) -> Self {
        let selected = s.selected.contains(clicked);
        let roots = if !s.row_by_id.contains_key(clicked) {
            Vec::new()
        } else if selected && s.selected.len() > 1 {
            let ids = s.rows.iter().filter(|r| s.selected.contains(&r.id)).map(|r| r.id.clone()).collect::<Vec<_>>();
            s.doc.block_roots(&ids, s.root.as_deref()).unwrap_or_default()
        } else {
            vec![clicked.to_owned()]
        };
        let rows = || roots.iter().filter_map(|id| s.row_by_id.get(id).map(|&i| &s.rows[i]));
        let kind = rows().next().filter(|first| rows().all(|r| r.kind == first.kind)).map(|first| first.kind.as_str().to_owned());
        let has_image = rows().any(|r| r.kind == "image");
        let all_done = !roots.is_empty() && rows().all(|r| r.completed);
        Self { tree: s.doc.ws.tree.instance_id(), revision: s.doc.ws.tree.revision(), roots, selected, kind, has_image, all_done }
    }

    fn stale(&self, s: &State) -> bool {
        self.tree != s.doc.ws.tree.instance_id()
            || self.revision != s.doc.ws.tree.revision()
            || self.roots.is_empty()
            || self.roots.iter().any(|id| !s.row_by_id.contains_key(id))
    }
}

pub(super) fn row_targets(s: &State) -> Option<&RowTargets> {
    let Some(Panel::Row(clicked)) = &s.overlay.panel else { return None };
    Some(s.overlay.row_targets.get_or_init(|| RowTargets::new(s, clicked)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Back,
    Forward,
    FindNext,
    FindPrevious,
    ZoomOut,
    MirrorSource,
    ScrollTop,
    ScrollBottom,
    TextSize(i8),
    ContentWidth,
    TypewriterMode,
    ReadingMode,
    Flush,
    Copy,
    CopyPlain,
    Cut,
    PasteRows,
    Inline(TextFormat),
    TextColor(ColorCommand),
    Collapse,
    Expand,
    Search,
    FindHere,
    Commands,
    Appearance,
    Help,
    NewPage,
    Create,
    QuickCapture,
    AddTask,
    Today,
    Calendar,
    Home,
    Trash,
    Levels(u32),
    StepDepth(PageDepthStep),
    ToggleSidebar,
    HideCompleted,
    ToggleDark,
    Star,
    Undo,
    Redo,
    Export,
    Exchange,
    Sync,
    Import,
    Paste,
    Images,
    Save(ExportFormat),
    Package,
    ClearFilter,
    SaveSearch,
    ClearSearchHistory,
    SelectAll,
    OpenRow,
    CopyLink,
    Complete,
    Note,
    Format,
    Kind(&'static str),
    Duplicate,
    MoveTo,
    MirrorTo,
    InsertMirror,
    InsertTemplate,
    ToggleTemplate,
    Templates,
    MoveUp,
    MoveDown,
    Indent,
    Outdent,
    Delete,
}

pub(super) const COMMANDS: &[Action] = &[
    Action::Search,
    Action::FindHere,
    Action::FindNext,
    Action::FindPrevious,
    Action::Create,
    Action::QuickCapture,
    Action::NewPage,
    Action::AddTask,
    Action::Back,
    Action::Forward,
    Action::ZoomOut,
    Action::MirrorSource,
    Action::Today,
    Action::Calendar,
    Action::Home,
    Action::ScrollTop,
    Action::ScrollBottom,
    Action::Star,
    Action::ClearFilter,
    Action::SaveSearch,
    Action::ClearSearchHistory,
    Action::HideCompleted,
    Action::SelectAll,
    Action::OpenRow,
    Action::CopyLink,
    Action::Note,
    Action::Complete,
    Action::Collapse,
    Action::Expand,
    Action::Duplicate,
    Action::MoveTo,
    Action::MirrorTo,
    Action::InsertMirror,
    Action::InsertTemplate,
    Action::ToggleTemplate,
    Action::Templates,
    Action::MoveUp,
    Action::MoveDown,
    Action::Indent,
    Action::Outdent,
    Action::Delete,
    Action::Copy,
    Action::CopyPlain,
    Action::Cut,
    Action::PasteRows,
    Action::Inline(TextFormat::Bold),
    Action::Inline(TextFormat::Italic),
    Action::Inline(TextFormat::Code),
    Action::Inline(TextFormat::Strikethrough),
    Action::Inline(TextFormat::Highlight),
    Action::Inline(TextFormat::Link),
    Action::Inline(TextFormat::Math),
    Action::TextColor(ColorCommand::Cycle),
    Action::TextColor(ColorCommand::Set(Some(0))),
    Action::TextColor(ColorCommand::Set(Some(1))),
    Action::TextColor(ColorCommand::Set(Some(2))),
    Action::TextColor(ColorCommand::Set(Some(3))),
    Action::TextColor(ColorCommand::Set(Some(4))),
    Action::TextColor(ColorCommand::Set(Some(5))),
    Action::TextColor(ColorCommand::Set(Some(6))),
    Action::TextColor(ColorCommand::Set(None)),
    Action::Kind("bullet"),
    Action::Kind("paragraph"),
    Action::Kind("todo"),
    Action::Kind("numbered"),
    Action::Kind("h1"),
    Action::Kind("h2"),
    Action::Kind("h3"),
    Action::Kind("quote"),
    Action::Kind("code"),
    Action::Flush,
    Action::Export,
    Action::Exchange,
    Action::Sync,
    Action::Import,
    Action::Paste,
    Action::Images,
    Action::Save(ExportFormat::Markdown),
    Action::Save(ExportFormat::Opml),
    Action::Save(ExportFormat::PlainText),
    Action::Package,
    Action::Undo,
    Action::Redo,
    Action::StepDepth(PageDepthStep::More),
    Action::StepDepth(PageDepthStep::Less),
    Action::Levels(1),
    Action::Levels(2),
    Action::Levels(3),
    Action::Levels(u32::MAX),
    Action::ToggleSidebar,
    Action::ToggleDark,
    Action::TextSize(1),
    Action::TextSize(-1),
    Action::TextSize(0),
    Action::ContentWidth,
    Action::TypewriterMode,
    Action::ReadingMode,
    Action::Appearance,
    Action::Trash,
    Action::Help,
];

#[derive(Clone, Copy)]
pub(super) struct Item {
    pub action: Action,
    pub id: &'static str,
    pub icon: &'static str,
    pub en: &'static str,
    pub zh: &'static str,
}

impl Item {
    pub fn label(self, s: &State) -> &'static str {
        s.tr(self.en, self.zh)
    }
}

impl Action {
    pub(super) fn item(self, s: &State) -> Item {
        use Action::*;
        let (id, icon, en, zh) = match self {
            Back => ("back", "arrow-left", "Back", "后退"),
            Forward => ("forward", "arrow-right", "Forward", "前进"),
            ZoomOut => ("zoom-out", "arrow-up", "Go to parent", "回到上一级"),
            MirrorSource => ("mirror-source", "link", "Go to mirror source", "定位镜像源条目"),
            ScrollTop => ("scroll-top", "arrow-up-to-line", "Scroll to top", "滚动到顶部"),
            ScrollBottom => ("scroll-bottom", "arrow-down-to-line", "Scroll to bottom", "滚动到底部"),
            FindNext => ("find-next", "arrow-down", "Next match", "下个匹配项"),
            FindPrevious => ("find-previous", "arrow-up", "Previous match", "上个匹配项"),
            TextSize(0) => ("font-reset", "type", "Reset text size", "还原字号"),
            TextSize(1) => ("font-larger", "plus", "Increase text size", "增大字号"),
            TextSize(_) => ("font-smaller", "minus", "Decrease text size", "减小字号"),
            ContentWidth => ("content-width", "move-horizontal", "Switch content width", "切换内容宽度"),
            TypewriterMode => ("typewriter-mode", "align-vertical-space-around", "Typewriter mode", "打字机模式"),
            ReadingMode => ("reading-mode", "book-open", "Reading mode", "阅读模式"),
            Flush => ("save", "save", "Save changes", "保存更改"),
            Copy if row_targets(s).is_some() => ("copy", "copy", "Copy", "复制"),
            Copy => ("copy", "copy", "Copy selected items", "复制选中条目"),
            CopyPlain => ("copy-plain", "clipboard-type", "Copy as plain text", "复制为纯文本"),
            Cut if row_targets(s).is_some() => ("cut", "scissors", "Cut", "剪切"),
            Cut => ("cut", "scissors", "Cut selected items", "剪切选中条目"),
            PasteRows => ("paste-rows", "clipboard-paste", "Paste after selection", "在选区后粘贴"),
            Collapse => ("collapse", "chevron-right", "Collapse branch", "折叠分支"),
            Expand => ("expand", "chevron-down", "Expand branch", "展开分支"),
            TextColor(command) => command.info(),
            Inline(format) => match format {
                TextFormat::Bold => ("bold", "bold", "Bold", "加粗"),
                TextFormat::Italic => ("italic", "italic", "Italic", "斜体"),
                TextFormat::Code => ("inline-code", "code", "Inline code", "行内代码"),
                TextFormat::Highlight => ("highlight", "highlighter", "Highlight", "高亮"),
                TextFormat::Strikethrough => ("strike", "strikethrough", "Strikethrough", "删除线"),
                TextFormat::Link => ("link", "link", "Insert link", "插入链接"),
                TextFormat::Math | TextFormat::DisplayMath => ("formula", "sigma", "Insert or edit formula", "插入或编辑公式"),
            },
            Search => ("search", "search", "Search outline", "搜索大纲"),
            FindHere => ("find-here", "list-filter", "Find on this page", "在当前页查找"),
            Commands => ("commands", "command", "Command palette", "命令面板"),
            Appearance => ("appearance", "settings", "Settings", "设置"),
            Help => ("help", "keyboard", "Keyboard shortcuts", "快捷键"),
            NewPage => ("new-page", "file-plus", "New page", "新建页面"),
            Create => ("create", "plus", "Add bullet", "添加条目"),
            AddTask => ("add-task", "square-check", "Add task", "添加待办"),
            QuickCapture => ("quick-capture", "notebook-pen", "Quick capture", "快捷录入"),
            Today => ("today", "calendar", "Today’s journal", "今日日记"),
            Calendar => ("calendar", "calendar-days", "Calendar", "日历"),
            Home => ("home", "house", "Go home", "返回首页"),
            Trash => ("trash", "trash-2", "Open trash", "打开回收站"),
            Levels(1) => ("one-level", "list-chevrons-down-up", "Show top level", "仅看第一级"),
            Levels(2) => ("two-levels", "list-tree", "Show two levels", "展开两级"),
            Levels(3) => ("three-levels", "list-tree", "Show three levels", "展开三级"),
            Levels(_) => ("all-levels", "list-chevrons-up-down", "Expand all", "展开全部"),
            StepDepth(PageDepthStep::More) => ("expand-one-level", "chevron-down", "Expand one more level", "再展开一级"),
            StepDepth(PageDepthStep::Less) => ("collapse-one-level", "chevron-right", "Collapse one level", "收起一级"),
            ToggleSidebar => ("sidebar", "panel-left", "Toggle sidebar", "切换侧栏"),
            HideCompleted if s.prefs.hide_completed => ("completed", "eye", "Show completed", "显示已完成条目"),
            HideCompleted => ("completed", "check-check", "Hide completed", "隐藏已完成条目"),
            ToggleDark if s.prefs.is_dark() => ("dark", "sun-moon", "Switch to light mode", "切换到浅色模式"),
            ToggleDark => ("dark", "sun-moon", "Switch to dark mode", "切换到深色模式"),
            Star if target(s).and_then(|id| s.doc.bullet(id).ok()).is_some_and(|b| b.starred) => {
                ("star", "star-filled", "Remove from favorites", "取消收藏")
            }
            Star => ("star", "star", "Add to favorites", "添加到收藏"),
            Undo => ("undo", "undo-2", "Undo", "撤销"),
            Redo => ("redo", "redo-2", "Redo", "重做"),
            Export => ("export", "copy", "Copy page as Markdown", "复制页面为 Markdown"),
            Sync => ("cloud-sync", "cloud", "Server sync", "服务器同步"),
            Exchange if s.reading_mode => ("exchange", "arrow-down-to-line", "Export", "导出"),
            Exchange => ("exchange", "arrow-down-to-line", "Import and export", "导入与导出"),
            Import => ("import", "file-up", "Import outline", "导入大纲文件"),
            Paste => ("paste", "clipboard-paste", "Paste outline", "粘贴大纲"),
            Images => ("images", "image", "Insert images", "插入图片"),
            Save(ExportFormat::Markdown) => ("markdown", "file-down", "Export Markdown", "导出 Markdown"),
            Save(ExportFormat::PlainText) => ("plain", "file-down", "Export plain text", "导出纯文本"),
            Save(ExportFormat::Opml) => ("opml", "file-down", "Export OPML", "导出 OPML"),
            Package => ("package", "package", "Export Flowie package", "导出 Flowie 包"),
            ClearFilter => ("clear-filter", "circle-x", "Clear filter", "清除筛选"),
            SaveSearch if s.search_saved(&s.filter) => ("save-search", "star-filled", "Unsave search", "取消收藏搜索"),
            SaveSearch => ("save-search", "star", "Save search", "收藏搜索"),
            ClearSearchHistory => ("clear-search-history", "clock", "Clear search history", "清空搜索历史"),
            SelectAll => ("select-all", "list", "Select all bullets", "全选条目"),
            OpenRow => ("open", "arrow-right", "Open as page", "打开为页面"),
            CopyLink => ("copy-link", "link", "Copy link", "复制链接"),
            Complete
                if row_targets(s)
                    .map_or_else(|| target(s).and_then(|id| s.doc.bullet(id).ok()).is_some_and(|b| b.completed), |t| t.all_done) =>
            {
                ("complete", "circle", "Mark incomplete", "标为未完成")
            }
            Complete => ("complete", "check", "Mark complete", "标为已完成"),
            Note => ("note", "sticky-note", "Edit note", "编辑备注"),
            Format => ("format", "pilcrow", "Format", "格式"),
            Kind(kind) => {
                let (icon, en, zh) = match kind {
                    "todo" => ("square-check", "To-do", "待办"),
                    "numbered" => ("list-ordered", "Numbered list", "编号列表"),
                    "paragraph" => ("pilcrow", "Paragraph", "段落"),
                    "quote" => ("quote", "Quote", "引用"),
                    "code" => ("code", "Code", "代码"),
                    "h1" => ("heading-1", "Heading 1", "一级标题"),
                    "h2" => ("heading-2", "Heading 2", "二级标题"),
                    "h3" => ("heading-3", "Heading 3", "三级标题"),
                    _ => ("list", "Bullet", "普通条目"),
                };
                (kind, icon, en, zh)
            }
            Duplicate => ("duplicate", "copy-plus", "Duplicate", "创建副本"),
            MoveTo => ("move-to", "folder-input", "Move to…", "移动到…"),
            MirrorTo => ("mirror-to", "file-symlink", "Mirror to…", "镜像到…"),
            InsertMirror => ("insert-mirror", "file-symlink", "Insert mirror…", "插入镜像…"),
            InsertTemplate => ("insert-template", "layout-template", "Insert template…", "插入模板…"),
            ToggleTemplate if target(s).is_some_and(|id| s.doc.is_template(id)) => {
                ("toggle-template", "bookmark-check", "Remove from templates", "取消设为模板")
            }
            ToggleTemplate => ("toggle-template", "file-plus", "Save as template", "设为模板"),
            Templates => ("templates", "layout-template", "Manage templates…", "管理模板…"),
            MoveUp => ("move-up", "arrow-up", "Move up", "上移"),
            MoveDown => ("move-down", "arrow-down", "Move down", "下移"),
            Indent => ("indent", "list-indent-increase", "Indent", "增加缩进"),
            Outdent => ("outdent", "list-indent-decrease", "Outdent", "减少缩进"),
            Delete => ("delete", "trash-2", "Move to trash", "移至回收站"),
        };
        Item { action: self, id, icon, en, zh }
    }

    pub fn available(self, s: &State) -> bool {
        use Action::*;
        if s.reading_mode && !self.available_in_reading() {
            return false;
        }
        match self {
            ReadingMode => !s.blocked && s.math.is_none() && (!s.trash || s.reading_mode),
            Exchange if s.reading_mode => !s.blocked && (Export.available(s) || Package.available(s)),
            Back => !s.back.is_empty(),
            Forward => !s.forward.is_empty(),
            ZoomOut => s.root.is_some() || s.trash || !s.filter.is_empty(),
            MirrorSource => mirror_source(s).is_some(),
            Calendar | ScrollTop | ScrollBottom => {
                matches!(s.overlay.panel, None | Some(Panel::Commands | Panel::More))
                    && !s.overlay.query.is_composing()
                    && s.navigation_ready()
                    && (!s.drawer || self == Calendar)
            }
            FindNext | FindPrevious => !s.filter.is_empty() && !s.rows.is_empty(),
            TextSize(1) => s.prefs.font_size < 22.,
            TextSize(-1) => s.prefs.font_size > 14.,
            TextColor(_) => s.can_color_text(row_targets(s).map(|t| t.roots.as_slice())),
            Inline(_) => {
                !s.trash
                    && s.field_key.as_ref().and_then(|key| s.fields.get(key)).is_some_and(|edit| !edit.is_composing())
                    && (s.note_mode
                        || !s
                            .editing
                            .as_ref()
                            .and_then(|id| id.parse().ok())
                            .is_some_and(|node| s.doc.ws.tree.contains(node) && s.doc.ws.tree.kind(node) == flowie_core::BlockKind::Code))
            }
            Copy | Cut => !s.trash && (row_targets(s).is_some() || !s.selected.is_empty()),
            PasteRows => !s.trash && !s.selected.is_empty(),
            CopyPlain => !s.trash && (row_targets(s).is_some() || !s.selected.is_empty() || s.field_key.is_some()),
            Collapse | Expand | Complete | Duplicate | MoveUp | MoveDown | Indent | Outdent | Delete => {
                !s.trash && (!s.selected.is_empty() || row_target(s).is_some())
            }
            Note | OpenRow => !s.trash && row_target(s).is_some(),
            Format => Kind("bullet").available(s) || TextColor(ColorCommand::Cycle).available(s),
            Kind(_) => {
                !s.trash
                    && row_targets(s).map_or_else(
                        || row_target(s).and_then(|id| s.row_by_id.get(id)).is_some_and(|&i| s.rows[i].kind != "image"),
                        |t| !t.has_image,
                    )
            }
            Undo => s.doc.can_undo(),
            Redo => s.doc.can_redo(),
            Trash => !s.trash,
            Star => !s.trash && target(s).is_some_and(|id| s.doc.bullet(id).is_ok()),
            CopyLink => !s.trash && link_target(s).is_some_and(|id| s.doc.bullet(id).is_ok()),
            MoveTo | MirrorTo => !s.blocked && !s.trash && (!s.selected.is_empty() || row_target(s).is_some()),
            InsertMirror | InsertTemplate => Insertion::available(s, self),
            ToggleTemplate => {
                !s.blocked
                    && !s.trash
                    && (s.selected.len() <= 1 || matches!(s.overlay.panel, Some(Panel::Row(_))))
                    && target(s).is_some_and(|id| s.doc.bullet(id).is_ok())
            }
            Templates => !s.blocked && !s.trash,
            Levels(_) => !s.trash && s.filter.is_empty() && s.folded.is_some(),
            StepDepth(_) => s.can_step_depth(),
            SelectAll => !s.trash && !s.rows.is_empty(),
            QuickCapture => crate::capture::available(s),
            Sync => !s.blocked,
            Exchange | Import | Paste => !s.trash && !s.blocked,
            Images => !s.trash && !s.blocked && s.images_available(),
            Export | Save(_) => !s.trash && s.page.as_ref().map_or(!s.tree.is_empty(), |p| p.has_children),
            Package => !s.trash && !s.tree.is_empty(),
            ClearFilter => !s.trash && !s.filter.is_empty(),
            SaveSearch => !s.blocked && !s.trash && !s.filter.trim().is_empty(),
            ClearSearchHistory => !s.blocked && !s.prefs.recent_searches.is_empty(),
            HideCompleted | AddTask | Create | FindHere => !s.trash,
            _ => true,
        }
    }

    pub fn run(self, s: &mut State, tx: &mut Tx) {
        use Action::*;
        if row_targets(s).is_some_and(|t| t.stale(s)) {
            s.close_panel(tx);
            s.hint(s.tr("The outline has changed. Open the menu again.", "大纲已变化，请重新打开菜单。"));
            return;
        }
        if !self.available(s) {
            return;
        }
        match self {
            Search => return switch_panel(s, Panel::Search, tx),
            Commands => return switch_panel(s, Panel::Commands, tx),
            Appearance => return switch_panel(s, Panel::Appearance, tx),
            Help => return switch_panel(s, Panel::Help, tx),
            MirrorSource => {
                if let Some(source) = mirror_source(s) {
                    s.overlay.close();
                    s.locate_mirror_source(source, tx);
                }
                return;
            }
            Calendar => {
                s.overlay.close();
                return crate::calendar::open(s, tx);
            }
            QuickCapture => return crate::capture::open(s, tx),
            Sync => {
                crate::sync::open(s, tx);
                return;
            }
            Exchange => return switch_panel(s, Panel::Exchange, tx),
            Templates => return switch_panel(s, Panel::Templates, tx),
            InsertMirror | InsertTemplate => {
                if let Some(op) = Insertion::from_row(s, self) {
                    switch_panel(s, Panel::Insert(op), tx);
                }
                return;
            }
            MoveTo | MirrorTo => {
                if let Some(place) = Placement::from_row(s, self) {
                    switch_panel(s, Panel::Place(place), tx);
                }
                return;
            }
            Format => {
                s.overlay.formatting = true;
                tx.focus(if Kind("bullet").available(s) { "row-bullet" } else { "row-color-cycle" }, true);
                return;
            }
            _ => {}
        }
        let id = if self == CopyLink { link_target(s) } else { target(s) }.map(str::to_owned);
        let context = s.overlay.row_targets.take();
        let selected = context.as_ref().map_or(!s.selected.is_empty(), |t| t.selected);
        if s.overlay.visible() {
            s.close_panel(tx);
        }
        if let (Kind(kind), Some(t)) = (self, &context) {
            let next = if t.kind.as_deref() == Some(kind) { "bullet" } else { kind };
            let result = s.doc.set_kind_many(&t.roots, next);
            return s.finish_edit(result, tx);
        }
        if selected || context.is_some() && matches!(self, Copy | CopyPlain | Cut) {
            let action = match self {
                Copy => Some("copy"),
                CopyPlain => Some("copy-plain"),
                Cut => Some("cut"),
                PasteRows => Some("paste"),
                MoveUp => Some("up"),
                MoveDown => Some("down"),
                Duplicate => Some("duplicate"),
                Complete => Some("complete"),
                Delete => Some("delete"),
                Indent => Some("indent"),
                Outdent => Some("outdent"),
                Collapse | Expand => return s.fold_selected(self == Collapse, tx),
                _ => None,
            };
            if let Some(action) = action {
                return if let Some(targets) = context {
                    s.apply_row_action(targets.roots, action, tx)
                } else {
                    s.selected_action(action, tx)
                };
            }
        }
        match self {
            Back | Forward => s.move_history(self == Back, tx),
            ZoomOut => s.zoom_out(tx),
            ScrollTop | ScrollBottom => s.scroll_to_edge(self == ScrollBottom, tx),
            FindNext | FindPrevious => s.jump_match(self == FindNext, tx),
            TextSize(step) => s.adjust_font(step),
            ContentWidth => s.cycle_content_width(),
            TypewriterMode => s.toggle_typewriter(tx),
            ReadingMode => s.toggle_reading(tx),
            Flush => s.flush(),
            CopyPlain => s.copy_plain_field(tx),
            Inline(TextFormat::Math) => {
                crate::formula::shortcut(s, true, tx);
            }
            Inline(format) => s.format(format, tx),
            TextColor(command) => s.color_text(command, context.as_ref().map(|t| t.roots.as_slice()), tx),
            NewPage => s.new_page(tx),
            FindHere => s.find_here(tx),
            Create => s.add_bullet(tx),
            AddTask => s.add_task(tx),
            Today => s.today(tx),
            Home => s.go(None, tx),
            Trash => s.show_trash(tx),
            Levels(n) => s.show_levels(n, tx),
            StepDepth(step) => s.step_depth(step, tx),
            ToggleSidebar => s.toggle_sidebar(),
            HideCompleted => {
                s.prefs.hide_completed = !s.prefs.hide_completed;
                s.save_preferences();
            }
            ToggleDark => s.toggle_theme(),
            Undo => s.undo(tx),
            Redo => s.redo(tx),
            Export => s.export_clipboard(tx),
            Import => s.pick_outline(tx),
            Images => s.pick_images(tx),
            Paste => s.paste_outline(tx),
            Save(format) => s.save_exchange(Some(format), tx),
            Package => s.save_exchange(None, tx),
            SelectAll => s.select_all_rows(tx),
            ClearFilter => s.apply_filter(String::new(), tx),
            SaveSearch => s.toggle_saved_search(&s.filter.clone()),
            ClearSearchHistory => s.clear_search_history(),
            _ => {
                let Some(id) = id else { return };
                match self {
                    Star => s.toggle_star(&id),
                    ToggleTemplate => s.toggle_template(&id),
                    OpenRow => s.go(Some(id), tx),
                    Collapse | Expand => s.collapse(&id, self == Collapse, tx),
                    CopyLink => match s.doc.link(&id, s.tr("Untitled", "未命名")) {
                        Ok(link) => tx.copy_then(link, |s: &mut State, result, _| match result {
                            Ok(()) => s.toast = Some(s.tr("Link copied", "已复制链接").into()),
                            Err(_) => s.error = Some(s.tr("Couldn't copy the link", "无法复制链接").into()),
                        }),
                        Err(e) => s.error = Some(e.to_string()),
                    },
                    Complete => s.toggle_completed(&id, tx),
                    Note => s.edit_note(&id, tx),
                    Kind(kind) => s.set_kind(&id, kind, tx),
                    Duplicate => s.duplicate(&id, tx),
                    MoveUp | MoveDown => s.move_row(&id, self == MoveDown, tx),
                    Indent | Outdent => s.indent(&id, self == Outdent, tx),
                    Delete => s.delete(&id, tx),
                    _ => unreachable!(),
                }
            }
        }
    }
}

pub(super) fn row_target(s: &State) -> Option<&str> {
    let id = if let Some(targets) = row_targets(s) {
        let [id] = targets.roots.as_slice() else { return None };
        id.as_str()
    } else if s.selected.len() == 1 {
        s.selected.iter().next()?.as_str()
    } else {
        s.editing.as_deref().or(s.reading_match.as_deref())?
    };
    s.row_by_id.contains_key(id).then_some(id)
}

fn mirror_source(s: &State) -> Option<flowie_core::NodeId> {
    if s.overlay.query.is_composing() {
        return None;
    }
    let clicked = match &s.overlay.panel {
        Some(Panel::Row(id)) => Some(id.as_str()),
        None | Some(Panel::More | Panel::Commands) => None,
        _ => return None,
    };
    s.mirror_source(clicked)
}

fn target(s: &State) -> Option<&str> {
    if matches!(s.overlay.panel, Some(Panel::Row(_))) { row_target(s) } else { row_target(s).or(s.root.as_deref()) }
}

fn link_target(s: &State) -> Option<&str> {
    if let Some(t) = row_targets(s) { t.roots.first().map(String::as_str) } else { target(s) }
}
