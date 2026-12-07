#if canImport(UIKit)
import SwiftUI
import UIKit
import FlowieFFI

// MARK: - Custom Component 3: JumpSheet

/// Command palette and quick jump sheet: bottom search bar pinned above the software keyboard,
/// listing `Home` (always first!), `Today`, `Starred`, `Recent`, and `Saved Searches` when empty,
/// and `Pages`, `Bullets`, and `Commands` in exact order when searching.
struct JumpSheet: View {
    struct PaletteCommand: Identifiable {
        let id: String
        let title: String
        let keywords: String
        let symbol: String
        let action: () -> Void
    }

    @ObservedObject var store: OutlineStore
    @ObservedObject var nav: Navigation
    let focusedPage: PageModel?
    let initialQuery: String
    let autoFocus: Bool
    let onOpenPage: (PageRef, String?) -> Void
    let onImport: () -> Void
    let onExport: () -> Void
    let onRecentlyDeleted: () -> Void
    let onSettings: () -> Void
    let onClose: () -> Void

    @StateObject private var query: Local<String>
    @FocusState private var fieldFocused: Bool
    @AppStorage("compactDensity") private var compactDensity = false

    init(
        store: OutlineStore,
        nav: Navigation,
        focusedPage: PageModel?,
        initialQuery: String = "",
        autoFocus: Bool = true,
        onOpenPage: @escaping (PageRef, String?) -> Void,
        onImport: @escaping () -> Void,
        onExport: @escaping () -> Void,
        onRecentlyDeleted: @escaping () -> Void,
        onSettings: @escaping () -> Void,
        onClose: @escaping () -> Void
    ) {
        self.store = store
        self.nav = nav
        self.focusedPage = focusedPage
        self.initialQuery = initialQuery
        self.autoFocus = autoFocus
        self.onOpenPage = onOpenPage
        self.onImport = onImport
        self.onExport = onExport
        self.onRecentlyDeleted = onRecentlyDeleted
        self.onSettings = onSettings
        self.onClose = onClose
        _query = StateObject(wrappedValue: Local(initialQuery))
    }

    private var trimmedQuery: String {
        query.value.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var availableCommands: [PaletteCommand] {
        var cmds: [PaletteCommand] = [
            PaletteCommand(
                id: "collapse_all",
                title: NSLocalizedString("Collapse All", comment: "Page menu item: fold every top-level bullet"),
                keywords: "collapse all fold 1 全部折叠 折叠",
                symbol: "list.bullet"
            ) {
                focusedPage?.setFoldDepth(.one)
            },
            PaletteCommand(
                id: "expand_all",
                title: NSLocalizedString("Expand All", comment: "Page menu item: unfold every bullet on the page"),
                keywords: "expand all unfold 全部展开 展开",
                symbol: "arrow.up.and.line.horizontal.and.arrow.down"
            ) {
                focusedPage?.setFoldDepth(.all)
            },
            PaletteCommand(
                id: "fold_1",
                title: PageFoldDepth.one.title,
                keywords: "fold level 1 show 1 level 折叠 1 级 一级",
                symbol: "1.circle"
            ) {
                focusedPage?.setFoldDepth(.one)
            },
            PaletteCommand(
                id: "fold_2",
                title: PageFoldDepth.two.title,
                keywords: "fold level 2 show 2 levels 展开两级 折叠 2 级 二级",
                symbol: "2.circle"
            ) {
                focusedPage?.setFoldDepth(.two)
            },
            PaletteCommand(
                id: "fold_3",
                title: PageFoldDepth.three.title,
                keywords: "fold level 3 show 3 levels 折叠 3 级 三级",
                symbol: "3.circle"
            ) {
                focusedPage?.setFoldDepth(.three)
            },
            PaletteCommand(
                id: "hide_completed",
                title: store.hideCompleted
                    ? NSLocalizedString("Show Completed", comment: "Menu item")
                    : NSLocalizedString("Hide Completed", comment: "Menu item"),
                keywords: "hide show completed done 隐藏已完成 显示已完成",
                symbol: store.hideCompleted ? "eye" : "checklist"
            ) {
                store.setHideCompleted(!store.hideCompleted)
            },
            PaletteCommand(
                id: "reading_mode",
                title: store.readingMode
                    ? NSLocalizedString("Turn Off Reading Mode", comment: "Navigation bar button shown while reading mode is on")
                    : NSLocalizedString("Reading Mode", comment: "Page menu toggle: nothing can be edited while on"),
                keywords: "reading mode read only 阅读模式 只读",
                symbol: store.readingMode ? "book.fill" : "book"
            ) {
                store.setReadingMode(!store.readingMode)
            },
            PaletteCommand(
                id: "compact_density",
                title: NSLocalizedString("Compact Density", comment: "Page menu toggle for tighter row spacing"),
                keywords: "compact density tight spacing 紧凑排版 密度",
                symbol: "rectangle.compress.vertical"
            ) {
                let next = !compactDensity
                compactDensity = next
                store.setCompactDensity(next)
            },
            PaletteCommand(
                id: "export",
                title: NSLocalizedString("Export…", comment: "Page menu item: export or share current page or outline"),
                keywords: "export share markdown opml package 导出 分享",
                symbol: "square.and.arrow.up",
                action: onExport
            ),
        ]
        if !store.readingMode {
            cmds.append(PaletteCommand(
                id: "import",
                title: NSLocalizedString("Import…", comment: "Page menu item: import Markdown, Plain Text, OPML, or Flowie package"),
                keywords: "import markdown opml package 导入",
                symbol: "square.and.arrow.down",
                action: onImport
            ))
        }
        cmds.append(contentsOf: [
            PaletteCommand(
                id: "recently_deleted",
                title: NSLocalizedString("Recently Deleted", comment: "Settings row"),
                keywords: "recently deleted trash restore 最近删除 回收站 废纸篓",
                symbol: "trash",
                action: onRecentlyDeleted
            ),
            PaletteCommand(
                id: "settings",
                title: NSLocalizedString("Settings", comment: "Opens the settings sheet"),
                keywords: "settings preferences sync appearance 设置 外观 同步",
                symbol: "gearshape",
                action: onSettings
            ),
        ])
        return cmds
    }

    private func matchingCommands(for q: String) -> [PaletteCommand] {
        let lower = q.lowercased()
        return availableCommands.filter { cmd in
            cmd.title.lowercased().contains(lower) || cmd.keywords.lowercased().contains(lower)
        }
    }

    private func matchingPages(for q: String) -> [BulletView] {
        store.quickFind(q, excluding: [], limit: 24).filter { bullet in
            bullet.hasChildren || bullet.starred || store.outline.journalDate(id: bullet.id) != nil
        }
    }

    private var matchesHome: Bool {
        let q = trimmedQuery.lowercased()
        guard !q.isEmpty else { return false }
        let localized = NSLocalizedString("Home", comment: "Title of the outline's top page").lowercased()
        return "home".contains(q) || localized.contains(q)
    }

    private var matchesToday: Bool {
        let q = trimmedQuery.lowercased()
        guard !q.isEmpty else { return false }
        let localized = NSLocalizedString("Today", comment: "Title of today's journal page").lowercased()
        return "today".contains(q) || localized.contains(q)
    }

    var body: some View {
        let _ = store.revision
        let text = trimmedQuery

        List {
            if text.isEmpty {
                emptyStateSections
            } else {
                searchResultSections(for: text)
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .background(Color(uiColor: FlowieTheme.bg).ignoresSafeArea())
        .safeAreaInset(edge: .bottom) {
            bottomSearchBar
        }
        .onAppear {
            if autoFocus {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) {
                    fieldFocused = true
                }
            }
        }
        .tint(Color(uiColor: FlowieTheme.accent))
        .presentationDetents([.large])
        .presentationDragIndicator(.visible)
        .presentationCornerRadius(FlowieTheme.sheetCornerRadius)
        .presentationBackground(Color(uiColor: FlowieTheme.bg))
    }

    @ViewBuilder
    private var emptyStateSections: some View {
        let stars = store.starred()
        let recent = store.validRecentPages(excludingStarred: true)
        let savedSearches = store.savedSearches()

        Section {
            jumpRow(
                title: NSLocalizedString("Home", comment: "Title of the outline's top page"),
                subtitle: nil,
                symbol: "house.fill",
                tint: Color(uiColor: FlowieTheme.accent)
            ) {
                selectPage(.home, reveal: nil)
            }

            jumpRow(
                title: NSLocalizedString("Today", comment: "Title of today's journal page"),
                subtitle: LaunchMemory.today,
                symbol: "sun.max.fill",
                tint: Color(uiColor: FlowieTheme.date)
            ) {
                selectPage(.day(LaunchMemory.today), reveal: nil)
            }
        } header: {
            sectionHeader(NSLocalizedString("Jump", comment: "Jump sheet section header"))
        }

        if !stars.isEmpty {
            Section {
                ForEach(stars, id: \.id) { bullet in
                    jumpRow(
                        title: bullet.title,
                        subtitle: bullet.pathLine(),
                        symbol: "star.fill",
                        tint: Color(uiColor: FlowieTheme.accent)
                    ) {
                        selectPage(store.pageRef(bullet: bullet.id), reveal: nil)
                    }
                }
            } header: {
                sectionHeader(NSLocalizedString("Starred", comment: "Jump sheet section header for starred pages"))
            }
        }

        if !recent.isEmpty {
            Section {
                ForEach(recent, id: \.self) { ref in
                    recentRow(for: ref)
                }
            } header: {
                sectionHeader(NSLocalizedString("Recent", comment: "Jump sheet section header for recently visited pages"))
            }
        }

        if !savedSearches.isEmpty {
            Section {
                ForEach(savedSearches, id: \.self) { saved in
                    jumpRow(
                        title: saved,
                        subtitle: nil,
                        symbol: "magnifyingglass",
                        tint: Color(uiColor: FlowieTheme.muted)
                    ) {
                        query.value = saved
                    }
                }
            } header: {
                sectionHeader(NSLocalizedString("Saved Searches", comment: "Sidebar section: the searches saved on the desktop"))
            }
        }
    }

    @ViewBuilder
    private func searchResultSections(for text: String) -> some View {
        let isCommandMode = text.hasPrefix(">")
        let cmdFilter = isCommandMode ? String(text.dropFirst()).trimmingCharacters(in: .whitespacesAndNewlines) : text
        let pages = isCommandMode ? [] : matchingPages(for: text)
        let shownPageIDs: Set<String> = {
            var ids = Set(pages.map(\.id))
            if matchesToday, let todayID = (try? store.outline.journalDay(date: LaunchMemory.today)) ?? nil {
                ids.insert(todayID)
            }
            return ids
        }()
        let bullets = isCommandMode ? [] : store.search(query.value, limit: 60).filter { !shownPageIDs.contains($0.id) }
        let commands = (isCommandMode && cmdFilter.isEmpty) ? availableCommands : matchingCommands(for: cmdFilter)
        let hasPages = !isCommandMode && (matchesHome || matchesToday || !pages.isEmpty)

        if hasPages {
            Section {
                if matchesHome {
                    jumpRow(
                        title: NSLocalizedString("Home", comment: "Title of the outline's top page"),
                        subtitle: nil,
                        symbol: "house.fill",
                        tint: Color(uiColor: FlowieTheme.accent)
                    ) {
                        selectPage(.home, reveal: nil)
                    }
                }
                if matchesToday {
                    jumpRow(
                        title: NSLocalizedString("Today", comment: "Title of today's journal page"),
                        subtitle: LaunchMemory.today,
                        symbol: "sun.max.fill",
                        tint: Color(uiColor: FlowieTheme.date)
                    ) {
                        selectPage(.day(LaunchMemory.today), reveal: nil)
                    }
                }
                ForEach(pages, id: \.id) { bullet in
                    jumpRow(
                        title: bullet.title,
                        subtitle: bullet.pathLine(),
                        symbol: "circle.fill",
                        tint: Color(uiColor: FlowieTheme.accent),
                        smallDot: true
                    ) {
                        selectPage(store.pageRef(bullet: bullet.id), reveal: nil)
                    }
                }
            } header: {
                sectionHeader(NSLocalizedString("Pages", comment: "Jump sheet section header for matching pages"))
            }
        }

        if !bullets.isEmpty {
            Section {
                ForEach(bullets, id: \.id) { bullet in
                    let targetPage = bullet.path.last.map { store.pageRef(bullet: $0.id) } ?? .home
                    jumpRow(
                        title: bullet.title,
                        subtitle: bullet.pathLine(),
                        symbol: "minus",
                        tint: Color(uiColor: FlowieTheme.muted),
                        completed: bullet.completed
                    ) {
                        selectPage(targetPage, reveal: bullet.id)
                    }
                }
            } header: {
                sectionHeader(NSLocalizedString("Bullets", comment: "Jump sheet section header for matching bullets"))
            }
        }

        if !commands.isEmpty {
            Section {
                ForEach(commands) { cmd in
                    jumpRow(
                        title: cmd.title,
                        subtitle: nil,
                        symbol: cmd.symbol,
                        tint: Color(uiColor: FlowieTheme.accent)
                    ) {
                        fieldFocused = false
                        onClose()
                        cmd.action()
                    }
                }
            } header: {
                sectionHeader(NSLocalizedString("Commands", comment: "Jump sheet section header for matching commands"))
            }
        }

        if !hasPages && bullets.isEmpty && commands.isEmpty {
            ContentUnavailableView.search(text: text)
                .listRowBackground(Color.clear)
                .listRowSeparator(.hidden)
        }
    }

    @ViewBuilder
    private func recentRow(for ref: PageRef) -> some View {
        switch ref {
        case .bullet(let id):
            if let bullet = store.bullet(id) {
                jumpRow(
                    title: bullet.title,
                    subtitle: bullet.pathLine(),
                    symbol: "circle.fill",
                    tint: Color(uiColor: FlowieTheme.muted),
                    smallDot: true
                ) {
                    selectPage(store.pageRef(bullet: id), reveal: nil)
                }
            }
        case .day(let day):
            jumpRow(
                title: DayNames.title(day),
                subtitle: day,
                symbol: "sun.max",
                tint: Color(uiColor: FlowieTheme.date)
            ) {
                selectPage(.day(day), reveal: nil)
            }
        case .home, .stars, .search:
            EmptyView()
        }
    }

    private func jumpRow(
        title: String,
        subtitle: String?,
        symbol: String,
        tint: Color,
        smallDot: Bool = false,
        completed: Bool = false,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 9, style: .continuous)
                        .fill(Color(uiColor: FlowieTheme.surface))
                        .frame(width: 30, height: 30)
                        .overlay(
                            RoundedRectangle(cornerRadius: 9, style: .continuous)
                                .strokeBorder(Color(uiColor: FlowieTheme.stroke), lineWidth: 1)
                        )
                    if smallDot {
                        Circle()
                            .fill(tint)
                            .frame(width: 7, height: 7)
                    } else {
                        Image(systemName: symbol)
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(tint)
                    }
                }

                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: title)
                        .font(.body)
                        .strikethrough(completed)
                        .foregroundStyle(completed ? Color(uiColor: FlowieTheme.faint) : Color(uiColor: FlowieTheme.text))
                        .lineLimit(2)

                    if let subtitle, !subtitle.isEmpty {
                        Text(verbatim: subtitle)
                            .font(.caption)
                            .foregroundStyle(Color(uiColor: FlowieTheme.muted))
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                }

                Spacer(minLength: 0)
            }
            .padding(.vertical, 3)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .listRowBackground(Color.clear)
        .listRowSeparator(.hidden)
    }

    private func sectionHeader(_ text: String) -> some View {
        Text(text)
            .font(.caption.weight(.semibold))
            .foregroundStyle(Color(uiColor: FlowieTheme.muted))
            .textCase(nil)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 16)
            .padding(.vertical, 6)
            .background(Color(uiColor: FlowieTheme.bg))
            .listRowInsets(EdgeInsets())
            .listRowBackground(Color(uiColor: FlowieTheme.bg))
    }

    private var bottomSearchBar: some View {
        HStack(spacing: 8) {
            HStack(spacing: 8) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 16, weight: .medium))
                    .foregroundStyle(Color(uiColor: FlowieTheme.muted))

                TextField(
                    NSLocalizedString("Search pages, bullets, or commands", comment: "Placeholder in Jump sheet bottom search field"),
                    text: $query.value
                )
                .focused($fieldFocused)
                .font(.body)
                .foregroundStyle(Color(uiColor: FlowieTheme.text))
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .submitLabel(.go)
                .onSubmit {
                    submitFirstMatch()
                }
                .accessibilityIdentifier("jump.field")

                if !query.value.isEmpty {
                    Button {
                        query.value = ""
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .foregroundStyle(Color(uiColor: FlowieTheme.faint))
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(NSLocalizedString("Clear", comment: "Clears search query"))
                }
            }
            .padding(.horizontal, 16)
            .frame(height: 48)
            .background(
                Capsule().fill(Color(uiColor: FlowieTheme.surface))
            )
            .overlay(
                Capsule().strokeBorder(Color(uiColor: FlowieTheme.stroke), lineWidth: 1)
            )

            if fieldFocused {
                Button {
                    fieldFocused = false
                } label: {
                    Image(systemName: "keyboard.chevron.compact.down")
                        .font(.system(size: 17, weight: .medium))
                        .foregroundStyle(Color(uiColor: FlowieTheme.text))
                        .frame(width: 48, height: 48)
                        .background(Circle().fill(Color(uiColor: FlowieTheme.surface)))
                        .overlay(Circle().strokeBorder(Color(uiColor: FlowieTheme.stroke), lineWidth: 1))
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("jump.hideKeyboard")
                .accessibilityLabel(NSLocalizedString("Hide Keyboard", comment: "Dismisses the search keyboard"))
            } else {
                Button(action: onClose) {
                    Image(systemName: "xmark")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(Color(uiColor: FlowieTheme.text))
                        .frame(width: 48, height: 48)
                        .background(Circle().fill(Color(uiColor: FlowieTheme.surface)))
                        .overlay(Circle().strokeBorder(Color(uiColor: FlowieTheme.stroke), lineWidth: 1))
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("jump.close")
                .accessibilityLabel(NSLocalizedString("Close", comment: "Closes the Jump sheet"))
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(
            Color(uiColor: FlowieTheme.bg)
                .overlay(alignment: .top) {
                    Rectangle().fill(Color(uiColor: FlowieTheme.guide)).frame(height: 0.5)
                }
        )
    }

    private func selectPage(_ target: PageRef, reveal: String?) {
        fieldFocused = false
        onClose()
        onOpenPage(target, reveal)
    }

    private func submitFirstMatch() {
        let text = trimmedQuery
        if text.isEmpty {
            selectPage(.home, reveal: nil)
            return
        }
        if matchesHome {
            selectPage(.home, reveal: nil)
            return
        }
        if matchesToday {
            selectPage(.day(LaunchMemory.today), reveal: nil)
            return
        }
        if let firstPage = matchingPages(for: text).first {
            selectPage(store.pageRef(bullet: firstPage.id), reveal: nil)
            return
        }
        if let firstBullet = store.search(query.value, limit: 1).first {
            let targetPage = firstBullet.path.last.map { store.pageRef(bullet: $0.id) } ?? .home
            selectPage(targetPage, reveal: firstBullet.id)
            return
        }
        if let firstCmd = matchingCommands(for: text).first {
            fieldFocused = false
            onClose()
            firstCmd.action()
        }
    }
}
#endif
