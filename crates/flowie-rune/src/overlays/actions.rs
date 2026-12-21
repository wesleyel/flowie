//! One catalog backs the command palette, context menus and shortcut reference.
use super::{Panel, Placement, State, Tx, switch_panel};
use flowie_doc::api::ExportFormat;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Search,
    FindHere,
    Commands,
    Appearance,
    Help,
    NewPage,
    Create,
    AddTask,
    Today,
    Home,
    Trash,
    Levels(u32),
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
    MoveUp,
    MoveDown,
    Indent,
    Outdent,
    Delete,
}

pub(super) const COMMANDS: &[Action] = &[
    Action::Search,
    Action::FindHere,
    Action::Create,
    Action::NewPage,
    Action::AddTask,
    Action::Today,
    Action::Home,
    Action::Star,
    Action::ClearFilter,
    Action::HideCompleted,
    Action::SelectAll,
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
    Action::Levels(1),
    Action::Levels(2),
    Action::Levels(3),
    Action::Levels(u32::MAX),
    Action::ToggleSidebar,
    Action::ToggleDark,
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
    pub shortcut: &'static str,
}

impl Item {
    pub fn label(self, s: &State) -> &'static str {
        s.tr(self.en, self.zh)
    }
}

impl Action {
    pub fn item(self, s: &State) -> Item {
        use Action::*;
        let (id, icon, en, zh, shortcut) = match self {
            Search => ("search", "search", "Search outline", "搜索大纲", "Ctrl+K"),
            FindHere => ("find-here", "list-filter", "Find on this page", "在当前页查找", "Ctrl+F"),
            Commands => ("commands", "command", "Command palette", "命令面板", "Ctrl+Shift+K"),
            Appearance => ("appearance", "palette", "Appearance", "外观设置", "Ctrl+,"),
            Help => ("help", "keyboard", "Keyboard shortcuts", "快捷键", "Ctrl+/"),
            NewPage => ("new-page", "file-plus", "New page", "新建页面", "Ctrl+Shift+N"),
            Create => ("create", "plus", "Add bullet", "添加条目", "Ctrl+N"),
            AddTask => ("add-task", "square-check", "Add task", "添加待办", ""),
            Today => ("today", "calendar", "Today’s journal", "今日日记", "Ctrl+J"),
            Home => ("home", "house", "Go home", "返回首页", "Ctrl+Shift+H"),
            Trash => ("trash", "trash-2", "Open trash", "打开回收站", ""),
            Levels(1) => ("one-level", "list-chevrons-down-up", "Show top level", "仅看第一级", ""),
            Levels(2) => ("two-levels", "list-tree", "Show two levels", "展开两级", ""),
            Levels(3) => ("three-levels", "list-tree", "Show three levels", "展开三级", ""),
            Levels(_) => ("all-levels", "list-chevrons-up-down", "Expand all", "展开全部", ""),
            ToggleSidebar => ("sidebar", "panel-left", "Toggle sidebar", "切换侧栏", "Ctrl+\\"),
            HideCompleted if s.prefs.hide_completed => ("completed", "eye", "Show completed", "显示已完成条目", ""),
            HideCompleted => ("completed", "check-check", "Hide completed", "隐藏已完成条目", ""),
            ToggleDark if s.prefs.dark => ("dark", "sun-moon", "Switch to light mode", "切换到浅色模式", "Ctrl+Shift+L"),
            ToggleDark => ("dark", "sun-moon", "Switch to dark mode", "切换到深色模式", "Ctrl+Shift+L"),
            Star if target(s).and_then(|id| s.doc.bullet(id).ok()).is_some_and(|b| b.starred) => {
                ("star", "star-filled", "Remove from favorites", "取消收藏", "")
            }
            Star => ("star", "star", "Add to favorites", "添加到收藏", ""),
            Undo => ("undo", "undo-2", "Undo", "撤销", "Ctrl+Z"),
            Redo => ("redo", "redo-2", "Redo", "重做", "Ctrl+Shift+Z"),
            Export => ("export", "copy", "Copy page as Markdown", "复制页面为 Markdown", ""),
            Sync => ("cloud-sync", "cloud", "Server sync", "服务器同步", ""),
            Exchange => ("exchange", "arrow-down-to-line", "Import and export", "导入与导出", ""),
            Import => ("import", "file-up", "Import outline", "导入大纲文件", ""),
            Paste => ("paste", "clipboard-paste", "Paste outline", "粘贴大纲", ""),
            Images => ("images", "image", "Insert images", "插入图片", ""),
            Save(ExportFormat::Markdown) => ("markdown", "file-down", "Export Markdown", "导出 Markdown", ""),
            Save(ExportFormat::PlainText) => ("plain", "file-down", "Export plain text", "导出纯文本", ""),
            Save(ExportFormat::Opml) => ("opml", "file-down", "Export OPML", "导出 OPML", ""),
            Package => ("package", "package", "Export Flowie package", "导出 Flowie 包", ""),
            ClearFilter => ("clear-filter", "circle-x", "Clear filter", "清除筛选", ""),
            SelectAll => ("select-all", "list", "Select all bullets", "全选条目", ""),
            OpenRow => ("open", "arrow-right", "Open as page", "打开为页面", "Ctrl+]"),
            CopyLink => ("copy-link", "link", "Copy link", "复制链接", ""),
            Complete if target(s).and_then(|id| s.doc.bullet(id).ok()).is_some_and(|b| b.completed) => {
                ("complete", "circle", "Mark incomplete", "标为未完成", "Ctrl+Enter")
            }
            Complete => ("complete", "check", "Mark complete", "标为已完成", "Ctrl+Enter"),
            Note => ("note", "sticky-note", "Edit note", "编辑备注", ""),
            Format => ("format", "pilcrow", "Change type", "更改类型", ""),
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
                (kind, icon, en, zh, "")
            }
            Duplicate => ("duplicate", "copy-plus", "Duplicate", "创建副本", "Ctrl+D"),
            MoveTo => ("move-to", "folder-input", "Move to…", "移动到…", ""),
            MirrorTo => ("mirror-to", "file-symlink", "Mirror to…", "镜像到…", ""),
            MoveUp => ("move-up", "arrow-up", "Move up", "上移", "Alt+↑"),
            MoveDown => ("move-down", "arrow-down", "Move down", "下移", "Alt+↓"),
            Indent => ("indent", "list-indent-increase", "Indent", "增加缩进", "Tab"),
            Outdent => ("outdent", "list-indent-decrease", "Outdent", "减少缩进", "Shift+Tab"),
            Delete => ("delete", "trash-2", "Move to trash", "移至回收站", "Ctrl+Shift+Backspace"),
        };
        Item { action: self, id, icon, en, zh, shortcut }
    }

    pub fn available(self, s: &State) -> bool {
        use Action::*;
        match self {
            Undo => s.doc.can_undo(),
            Redo => s.doc.can_redo(),
            Trash => !s.trash,
            Star | CopyLink => !s.trash && target(s).is_some_and(|id| s.doc.bullet(id).is_ok()),
            MoveTo | MirrorTo => Placement::from_row(s, self).is_some(),
            Levels(_) => !s.trash && s.filter.is_empty() && s.rows.iter().any(|r| r.has_children),
            SelectAll => !s.trash && !s.rows.is_empty(),
            Sync => !cfg!(target_arch = "wasm32") && !s.blocked,
            Exchange | Import | Paste => !s.trash && !s.blocked,
            Images => !s.trash && !s.blocked && s.images_available(),
            Export | Save(_) => !s.trash && s.page.as_ref().map_or(!s.tree.is_empty(), |p| p.has_children),
            Package => !cfg!(target_arch = "wasm32") && !s.trash && !s.tree.is_empty(),
            ClearFilter => !s.trash && !s.filter.is_empty(),
            HideCompleted | AddTask | Create | FindHere => !s.trash,
            _ => true,
        }
    }

    pub fn run(self, s: &mut State, tx: &mut Tx) {
        use Action::*;
        if !self.available(s) {
            return;
        }
        match self {
            Search => return switch_panel(s, Panel::Search, tx),
            Commands => return switch_panel(s, Panel::Commands, tx),
            Appearance => return switch_panel(s, Panel::Appearance, tx),
            Help => return switch_panel(s, Panel::Help, tx),
            Sync => {
                #[cfg(not(target_arch = "wasm32"))]
                crate::sync::open(s, tx);
                return;
            }
            Exchange => return switch_panel(s, Panel::Exchange, tx),
            MoveTo | MirrorTo => {
                if let Some(place) = Placement::from_row(s, self) {
                    switch_panel(s, Panel::Place(place), tx);
                }
                return;
            }
            Format => {
                s.overlay.formatting = true;
                tx.focus("row-bullet", true);
                return;
            }
            _ => {}
        }
        let id = target(s).map(str::to_owned);
        s.close_panel(tx);
        match self {
            NewPage => s.new_page(tx),
            FindHere => s.find_here(tx),
            Create => s.add_bullet(tx),
            AddTask => s.add_task(tx),
            Today => s.today(tx),
            Home => s.go(None, tx),
            Trash => s.show_trash(tx),
            Levels(n) => s.show_levels(n, tx),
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
            _ => {
                let Some(id) = id else { return };
                match self {
                    Star => s.toggle_star(&id),
                    OpenRow => s.go(Some(id), tx),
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

fn target(s: &State) -> Option<&str> {
    match &s.overlay.panel {
        Some(Panel::Row(id)) => Some(id),
        _ => s.root.as_deref(),
    }
}

pub(super) fn shortcut(stroke: &str) -> String {
    if cfg!(target_vendor = "apple") {
        stroke.replace("Ctrl", "⌘").replace("Shift", "⇧").replace("Alt", "⌥").replace('+', "")
    } else {
        stroke.to_owned()
    }
}
