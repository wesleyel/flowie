import Foundation
import SwiftUI
import FlowieFFI
#if canImport(UIKit)
import UIKit
#endif

/// Legacy tab names kept for `LaunchMemory.Place` and screenshot launch argument compatibility.
public enum AppTab: String, Hashable, CaseIterable, Sendable {
    case today, home, stars, search

    public var root: PageRef {
        switch self {
        case .today: return .day(LaunchMemory.today)
        case .home: return .home
        case .stars: return .home
        case .search: return .search("")
        }
    }

    public init(for page: PageRef) {
        switch page {
        case .day: self = .today
        case .stars: self = .stars
        case .search: self = .search
        case .home, .bullet: self = .home
        }
    }
}

/// History identifier; the redesigned shell navigates one unified `.window` history everywhere.
public enum HistoryKey: Hashable, Sendable {
    case tab(AppTab)
    case window
}

/// Width-driven shell layout mode (never branched on `UIDevice.current.userInterfaceIdiom`).
public enum ShellLayoutMode: Equatable, Sendable {
    /// `width < 680`: compact single-pane layout (iPhone, narrow iPad Split View, small Stage Manager window).
    case compact
    /// `width >= 680` when not wide landscape 2-pane: single-pane shell with centered `680pt` column.
    case regularCentered
    /// `width > height && width >= 1000 && !singlePane`: side-by-side 2-pane (`left = origin`, `right = focus`).
    case twoPane

    public static let columnMaxWidth: CGFloat = 680

    public static func classify(size: CGSize, singlePane: Bool = false) -> ShellLayoutMode {
        if size.width < 680 {
            return .compact
        }
        if size.width > size.height && size.width >= 1000 && !singlePane {
            return .twoPane
        }
        return .regularCentered
    }
}

/// Localized journal day titles and headlines.
enum DayNames {
    static func title(_ day: String) -> String {
        let today = LaunchMemory.today
        switch day {
        case today: return NSLocalizedString("Today", comment: "Title of today's journal page")
        case LaunchMemory.day(today, offset: -1): return NSLocalizedString("Yesterday", comment: "Title of yesterday's journal page")
        case LaunchMemory.day(today, offset: 1): return NSLocalizedString("Tomorrow", comment: "Title of tomorrow's journal page")
        default:
            guard let date = LaunchMemory.date(of: day) else { return day }
            return date.formatted(.dateTime.month(.abbreviated).day().weekday(.abbreviated))
        }
    }

    static func subtitle(_ day: String) -> String? {
        guard let date = LaunchMemory.date(of: day) else { return nil }
        return date.formatted(date: .complete, time: .omitted)
    }

    static func journalHeadline(_ day: String) -> String {
        guard let date = LaunchMemory.date(of: day) else { return title(day) }
        return date.formatted(.dateTime.month().day().weekday(.abbreviated))
    }

    static func journalSubtitle(_ day: String) -> String {
        guard let date = LaunchMemory.date(of: day) else { return day }
        let cal = Calendar(identifier: .gregorian)
        let ordinal = cal.ordinality(of: .day, in: .year, for: date) ?? 1
        let today = LaunchMemory.today
        if day == today {
            return String.localizedStringWithFormat(
                NSLocalizedString("Today · Day %lld", comment: "Journal header subtitle for today; %lld is the day of the year"),
                ordinal
            )
        }
        if day == LaunchMemory.day(today, offset: -1) {
            return String.localizedStringWithFormat(
                NSLocalizedString("Yesterday · Day %lld", comment: "Journal header subtitle for yesterday"),
                ordinal
            )
        }
        if day == LaunchMemory.day(today, offset: 1) {
            return String.localizedStringWithFormat(
                NSLocalizedString("Tomorrow · Day %lld", comment: "Journal header subtitle for tomorrow"),
                ordinal
            )
        }
        let year = date.formatted(.dateTime.year())
        let dayPart = String.localizedStringWithFormat(
            NSLocalizedString("Day %lld", comment: "Day of the year in journal subtitle"),
            ordinal
        )
        return "\(year) · \(dayPart)"
    }
}

/// Unified single-history window navigation model shared across iPhone and iPad window widths.
@MainActor
public final class Navigation: ObservableObject {
    @Published public var tab: AppTab = .home
    @Published public private(set) var histories: [HistoryKey: PageHistory] = [.window: PageHistory(.home)]
    /// Active container size driving width-only layout rules.
    @Published public private(set) var windowSize: CGSize = .zero
    /// Regular width (`windowWidth >= 680`): sidebar button & centered 680pt column / 2-pane support.
    @Published public private(set) var wide = false
    /// Sidebar drawer visibility on regular/wide windows.
    @Published public var sidebar = false
    /// Wide landscape (`width > height && width >= 1000`).
    @Published public var canSplit = false
    @Published public var singlePane = false
    /// Focused pane's entry ID (`nil` defaults to `history.current.id`).
    @Published public var focused: UUID?
    /// History currently sliding or dragged.
    @Published public private(set) var moving: HistoryKey?
    /// Recently visited pages (mirrored with `OutlineStore.recentPages`).
    @Published public private(set) var recentPages: [PageRef] = []

    // Window-level sheets & actions
    @Published public var jumpPresented = false
    @Published public var jumpInitialQuery = ""
    @Published public var jumpAutoFocus = true
    @Published public var capturePresented = false
    @Published public var calendarPresented = false
    @Published public var trashPresented = false
    @Published public var settingsPresented = false

    @Published private(set) var pageModelsRevision = 0
    private var pageModels: [UUID: PageModel] = [:]

    private var expandedFromLeft: UUID?
    private var settle: DispatchWorkItem?
    public weak var store: OutlineStore? {
        didSet {
            if let store {
                recentPages = store.recentPages
            }
        }
    }

    public init(store: OutlineStore? = nil) {
        self.store = store
        if let store {
            self.recentPages = store.recentPages
        }
    }

    /// Unified history key.
    public var key: HistoryKey { .window }

    /// Current width-only layout mode for `windowSize` and `singlePane`.
    public var layoutMode: ShellLayoutMode {
        ShellLayoutMode.classify(size: windowSize, singlePane: singlePane)
    }

    /// Whether two panes show side by side.
    public var twoPanes: Bool { wide && canSplit && !singlePane }

    public func history(_ key: HistoryKey = .window) -> PageHistory {
        histories[.window] ?? PageHistory(.home)
    }

    func registerPageModel(_ model: PageModel, for entryID: UUID) {
        pageModels[entryID] = model
        pageModelsRevision += 1
    }

    func unregisterPageModel(_ model: PageModel, for entryID: UUID) {
        if pageModels[entryID] === model {
            pageModels.removeValue(forKey: entryID)
            pageModelsRevision += 1
        }
    }

    public var focusedEntry: PageEntry {
        let h = history(.window)
        let pos = min(max(0, focusedPosition(.window)), h.entries.count - 1)
        return h.entries[pos]
    }

    public var focusedPageRef: PageRef {
        focusedEntry.page
    }

    public var focusedPageModel: PageModel? {
        let _ = pageModelsRevision
        return pageModels[focusedEntry.id]
    }

    private func recordVisit(_ page: PageRef) {
        if let store {
            store.recordRecent(page)
            recentPages = store.recentPages
        } else {
            switch page {
            case .bullet, .day:
                if page == .day(LaunchMemory.today) { return }
                var next = recentPages.filter { $0 != page }
                next.insert(page, at: 0)
                recentPages = Array(next.prefix(OutlineStore.recentLimit))
            case .home, .stars, .search:
                break
            }
        }
    }

    private func recordVisiblePages() {
        let h = history(.window)
        let first = firstShown(.window)
        if first <= h.index {
            for idx in first...h.index where h.entries.indices.contains(idx) {
                recordVisit(h.entries[idx].page)
            }
        }
    }

    private func change(_ key: HistoryKey, _ body: (inout PageHistory) -> Void) {
        let before = history(.window)
        var next = before
        body(&next)
        if next.index != before.index || next.current.id != before.current.id {
            expandedFromLeft = nil
            move(.window)
        }
        histories[.window] = next
        recordVisiblePages()
    }

    /// Keep neighboring pages mounted while sliding or dragged.
    public func move(_ key: HistoryKey = .window, settling: Bool = true) {
        settle?.cancel()
        if moving != .window { moving = .window }
        guard settling else { return }
        let task = DispatchWorkItem { [weak self] in self?.moving = nil }
        settle = task
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.6, execute: task)
    }

    /// Update regular-width state (`windowWidth >= 680`) without losing any history.
    public func setWide(_ wide: Bool) {
        guard wide != self.wide else { return }
        if !wide {
            sidebar = false
        }
        self.wide = wide
        focused = nil
    }

    /// Update container size purely by width/aspect (`wide` at `>= 680`, `canSplit` at `width > height && width >= 1000`).
    public func updateWindowSize(_ size: CGSize) {
        windowSize = size
        let mode = ShellLayoutMode.classify(size: size, singlePane: singlePane)
        let isWide = mode != .compact
        let split = size.width > size.height && size.width >= 1000
        if wide != isWide {
            setWide(isWide)
        }
        if canSplit != split {
            canSplit = split
            if !split {
                focused = nil
            }
        }
    }

    /// Index of the leftmost visible pane (`index - 1` when two panes show, otherwise `index`).
    public func firstShown(_ key: HistoryKey = .window) -> Int {
        let h = history(.window)
        return twoPanes ? max(0, h.index - 1) : h.index
    }

    /// History position of the focused pane.
    public func focusedPosition(_ key: HistoryKey = .window) -> Int {
        let h = history(.window)
        if let focused, let position = h.position(of: focused), position >= firstShown(.window), position <= h.index {
            return position
        }
        return h.index
    }

    /// Open a page from `position` (Rule 1 when `position == firstShown`, Rule 2 when `position == index`).
    public func open(_ entry: PageEntry, from position: Int, in key: HistoryKey = .window) {
        navigate(.window) { $0.open(entry, from: position) }
    }

    private func navigate(_ key: HistoryKey, animated: Bool = true, _ update: (inout PageHistory) -> Void) {
        withAnimation(animated ? Motion.slideAnimation : nil) {
            change(.window, update)
            focused = nil
        }
    }

    /// Open a destination from Jump, Sidebar, Today, Home cards, or an internal `[[link]]`.
    /// In 2-pane mode (`twoPanes && history.index > 0`), opens in the right pane while leaving
    /// the left pane untouched (`from: history.index - 1`).
    public func openDestination(_ page: PageRef, opener: String? = nil, reveal: String? = nil) {
        sidebar = false
        let h = history(.window)
        if twoPanes && h.index > 0 {
            let leftPos = h.index - 1
            if h.entries[leftPos].page == page {
                if leftPos > 0 {
                    // Shift left so `page` lands in the right pane and `entries[leftPos - 1]` sits on the left.
                    navigate(.window) { hist in
                        if let reveal {
                            hist.replace(at: leftPos, with: page, opener: opener ?? hist.entries[leftPos].opener, reveal: reveal)
                        }
                        hist.go(to: leftPos)
                    }
                } else {
                    // `leftPos == 0`: keep both panes open and focus the left pane rather than collapsing to 1 pane.
                    focused = h.entries[0].id
                    if let reveal {
                        change(.window) { $0.replace(at: 0, with: page, opener: opener ?? h.entries[0].opener, reveal: reveal) }
                    }
                }
                if let reveal, let model = pageModels[h.entries[leftPos].id] {
                    model.reveal = reveal
                    model.reload()
                }
                return
            }
            if h.current.page == page {
                focused = h.current.id
                if let reveal {
                    change(.window) { $0.replace(at: h.index, with: page, opener: opener ?? h.current.opener, reveal: reveal) }
                    if let model = pageModels[h.current.id] {
                        model.reveal = reveal
                        model.reload()
                    }
                }
                return
            }
            open(PageEntry(page, opener: opener, reveal: reveal), from: leftPos, in: .window)
        } else {
            if h.current.page == page {
                if let reveal {
                    change(.window) { $0.replace(at: h.index, with: page, opener: opener, reveal: reveal) }
                    if let model = pageModels[h.current.id] {
                        model.reveal = reveal
                        model.reload()
                    }
                }
                return
            }
            open(PageEntry(page, opener: opener, reveal: reveal), from: h.index, in: .window)
        }
    }

    /// Switch the entry at `position` in place (breadcrumbs, journal prev/next day, Up a Level).
    public func replace(at position: Int, with page: PageRef, opener: String? = nil, reveal: String? = nil, in key: HistoryKey = .window) {
        let h = history(.window)
        if h.entries.indices.contains(position), h.entries[position].page != page {
            memories[h.entries[position].id] = nil
        }
        change(.window) { $0.replace(at: position, with: page, opener: opener, reveal: reveal) }
    }

    public func clearReveal(_ id: UUID, in key: HistoryKey = .window) {
        guard var h = histories[.window], let pos = h.position(of: id), h.entries[pos].reveal != nil else { return }
        h.update(id) { $0.reveal = nil }
        histories[.window] = h
    }

    private func prune(_ history: inout PageHistory) {
        guard let store else { return }
        history.prune { page in
            if case .bullet(let id) = page { return store.bullet(id) != nil }
            return true
        }
    }

    public var canGoBack: Bool { history(.window).canGoBack }
    public var canGoForward: Bool { history(.window).canGoForward }

    public func back() {
        let current = history(.window)
        guard current.canGoBack else { return }
        navigate(.window) { history in
            prune(&history)
            history.goBack()
        }
    }

    public func forward() {
        let current = history(.window)
        guard current.canGoForward else { return }
        navigate(.window) { history in
            prune(&history)
            history.goForward()
        }
    }

    public func go(to position: Int) {
        let current = history(.window)
        let clamped = min(max(0, position), current.entries.count - 1)
        guard clamped != current.index else { return }
        let id = current.entries[clamped].id
        navigate(.window, animated: abs(current.index - clamped) == 1) { history in
            prune(&history)
            history.go(to: history.position(of: id) ?? history.index)
        }
    }

    /// Zoom out one level on the focused pane (Bullet or Journal page). If the focused pane is the
    /// right pane in 2-pane mode and its parent is already in the left pane, shift both panes left.
    public func upLevel() {
        let h = history(.window)
        let position = focusedPosition(.window)
        guard h.entries.indices.contains(position) else { return }
        let currentRef = h.entries[position].page
        let parent: PageRef
        let revealID: String?

        switch currentRef {
        case .bullet(let id):
            guard let store, let bullet = store.bullet(id) else {
                parent = .home
                revealID = id
                break
            }
            parent = bullet.path.last.map { store.pageRef(bullet: $0.id) } ?? .home
            revealID = id
        case .day(let day):
            if let store,
               let dayID = (try? store.outline.journalDay(date: day)) ?? nil,
               let bullet = store.bullet(dayID) {
                parent = bullet.path.last.map { store.pageRef(bullet: $0.id) } ?? .home
                revealID = dayID
            } else {
                parent = .home
                revealID = nil
            }
        case .home, .stars, .search:
            return
        }

        if twoPanes && position == h.index && h.index > 0 && h.entries[h.index - 1].page == parent {
            let leftPos = h.index - 1
            navigate(.window) { hist in
                if let revealID {
                    hist.replace(at: leftPos, with: parent, opener: hist.entries[leftPos].opener, reveal: revealID)
                }
                hist.goBack()
            }
            return
        }

        let keptFocus = h.entries[position].id
        let opener: String? = if case .bullet(let pid) = parent { pid } else { nil }
        replace(at: position, with: parent, opener: opener, reveal: revealID, in: .window)
        if twoPanes && position == firstShown(.window) {
            focused = keptFocus
        }
    }

    public func zoomOut() {
        upLevel()
    }

    public var canExpandToSinglePane: Bool {
        twoPanes && history(.window).index > 0
    }

    public var canCollapseToTwoPanes: Bool {
        guard wide && canSplit && singlePane else { return false }
        let h = history(.window)
        return h.index > 0 || h.canGoForward
    }

    public func expandPane(left: Bool) {
        guard canExpandToSinglePane else { return }
        let current = history(.window)
        let rememberedRight = left ? current.current.id : nil
        move(.window)
        withAnimation(Motion.slideAnimation) {
            if left {
                var next = current
                next.goBack()
                histories[.window] = next
            }
            expandedFromLeft = rememberedRight
            singlePane = true
            focused = nil
        }
    }

    public func collapseToTwoPanes() {
        guard canCollapseToTwoPanes else { return }
        let current = history(.window)
        let restoreRight: Bool
        if let rightID = expandedFromLeft, current.index + 1 < current.entries.count, current.entries[current.index + 1].id == rightID {
            restoreRight = true
        } else {
            restoreRight = current.index == 0 && current.canGoForward
        }
        move(.window)
        withAnimation(Motion.slideAnimation) {
            if restoreRight {
                var next = current
                next.goForward()
                histories[.window] = next
            }
            expandedFromLeft = nil
            singlePane = false
            focused = nil
        }
    }

    public func focusPane(left: Bool) {
        guard twoPanes else { return }
        let h = history(.window)
        guard h.index > 0 else { return }
        focused = h.entries[left ? h.index - 1 : h.index].id
    }

    public func openFromSidebar(_ page: PageRef) {
        openDestination(page)
    }

    public func presentJump(query: String = "", autoFocus: Bool = true) {
        store?.finishEditing()
        sidebar = false
        jumpInitialQuery = query
        jumpAutoFocus = autoFocus
        jumpPresented = true
    }

    public func triggerCaptureTap() {
        sidebar = false
        if focusedPageRef == .day(LaunchMemory.today) {
            try? store?.captureToday()
        } else {
            store?.finishEditing()
            capturePresented = true
        }
    }

    public func triggerCaptureLongPress() {
        sidebar = false
        focusedPageModel?.appendAndFocusAtEnd()
    }

    public func title(_ page: PageRef) -> String {
        switch page {
        case .home: return NSLocalizedString("Home", comment: "Title of the outline's top page")
        case .bullet(let id): return store?.bullet(id)?.title ?? NSLocalizedString("Untitled", comment: "Title of a page whose bullet has no text")
        case .day(let day): return DayNames.title(day)
        case .stars: return NSLocalizedString("Stars", comment: "Title of the Stars tab")
        case .search(let query):
            return query.isEmpty ? NSLocalizedString("Search", comment: "Title of the Search tab") : query
        }
    }

    public func showSearch(_ query: String, from position: Int? = nil) {
        presentJump(query: query, autoFocus: query.isEmpty)
    }

    public func showDay(_ day: String) {
        openDestination(.day(day))
    }

    public func showToday() {
        showDay(LaunchMemory.today)
    }

    public func show(_ page: PageRef) {
        switch page {
        case .search(let query):
            presentJump(query: query, autoFocus: query.isEmpty)
        case .stars:
            openDestination(.home)
        case .day, .home, .bullet:
            openDestination(page)
        }
    }

    private var memories: [UUID: PageMemory] = [:]

    public func remember(_ id: UUID, _ memory: PageMemory) {
        memories[id] = memory
    }

    public func memory(of entry: PageEntry) -> PageMemory {
        memories[entry.id] ?? entry.memory
    }

    private func remembered() -> PageHistory {
        var h = history(.window)
        for entry in h.entries {
            if let memory = memories[entry.id] {
                h.update(entry.id) { $0.memory = memory }
            }
        }
        return h
    }

    public var place: LaunchMemory.Place {
        let h = remembered()
        return LaunchMemory.Place(tab: AppTab(for: h.current.page).rawValue, history: h, singlePane: singlePane)
    }

    public func start(_ start: LaunchMemory.Start, store: OutlineStore) {
        self.store = store
        recentPages = store.recentPages
        switch start {
        case .new:
            tab = .home
            histories[.window] = PageHistory(.home)
        case .today:
            tab = .today
            histories[.window] = PageHistory(.day(LaunchMemory.today))
        case .place(let place):
            var h = place.history
            for i in h.entries.indices {
                if h.entries[i].page == .stars {
                    h.replace(at: i, with: .home)
                }
            }
            h.prune { page in
                if case .bullet(let id) = page { return store.bullet(id) != nil }
                return true
            }
            tab = AppTab(rawValue: place.tab) ?? AppTab(for: h.current.page)
            histories[.window] = h
            singlePane = place.singlePane
            for entry in h.entries {
                recordVisit(entry.page)
            }
        }
        recordVisiblePages()
    }
}

#if canImport(UIKit)

/// Unified Flowie shell: full-bleed outline panes with floating top chrome, one window-centered
/// bottom navigation pill + `+` capture button, Jump command palette, Capture card, and Sidebar drawer.
public struct FlowieShell: View {
    @ObservedObject var store: OutlineStore
    let showsSelfHosted: Bool
    @StateObject private var nav = Navigation()
    @StateObject private var started = Local(false)
    @StateObject private var opened = Local<PageRef?>(nil)
    @StateObject private var batchMoving = Local(false)
    @StateObject private var batchMirroring = Local(false)
    @StateObject private var importingDocument = Local(false)
    @StateObject private var exportingDocument = Local(false)
    @Environment(\.scenePhase) private var scenePhase
    @SceneStorage("flowie.window") private var window = ""
    @AppStorage("appearance") private var appearance = "system"
    @AppStorage("compactDensity") private var compactDensity = false
    @State private var measuredSafeArea: EdgeInsets?
    @State private var themeRevision = FlowieTheme.revision

    public init(store: OutlineStore, showsSelfHosted: Bool) {
        self.store = store
        self.showsSelfHosted = showsSelfHosted
    }

    private static func windowSafeArea() -> EdgeInsets {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let activeScene = scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
        let uiInsets = (activeScene?.keyWindow ?? activeScene?.windows.first)?.safeAreaInsets ?? .zero
        return EdgeInsets(top: uiInsets.top, leading: uiInsets.left, bottom: uiInsets.bottom, trailing: uiInsets.right)
    }

    private func scheduleModal(_ present: @escaping () -> Void) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) {
            present()
        }
    }

    public var body: some View {
        let _ = themeRevision
        ZStack {
            Color(uiColor: FlowieTheme.bg).ignoresSafeArea()

            GeometryReader { safeGeo in
                Color.clear
                    .onAppear { measuredSafeArea = safeGeo.safeAreaInsets }
                    .onChange(of: safeGeo.safeAreaInsets) { _, next in measuredSafeArea = next }
            }
            .allowsHitTesting(false)
            .accessibilityHidden(true)

            GeometryReader { geometry in
                let safeArea = measuredSafeArea ?? Self.windowSafeArea()
                #if DEBUG
                let effectiveWidth = ScreenshotArguments.testWidthOverride.map { min($0, geometry.size.width) } ?? geometry.size.width
                let size = CGSize(width: effectiveWidth, height: geometry.size.height)
                #else
                let effectiveWidth = geometry.size.width
                let size = geometry.size
                #endif
                let widthConstrained = effectiveWidth < geometry.size.width - 0.5

                ZStack {
                    PagesView(
                        store: store,
                        nav: nav,
                        safeArea: safeArea,
                        showsSidebarButton: size.width >= 680,
                        onOpenSettings: { scheduleModal { nav.settingsPresented = true } },
                        onOpenTrash: { scheduleModal { nav.trashPresented = true } },
                        onOpenImport: { scheduleModal { importingDocument.value = true } },
                        onOpenExport: { scheduleModal { exportingDocument.value = true } }
                    )

                    VStack(spacing: 0) {
                        Spacer(minLength: 0)
                        BottomNavigationPill(
                            store: store,
                            nav: nav,
                            focusedPage: nav.focusedPageModel,
                            safeAreaBottom: safeArea.bottom,
                            onToday: { nav.showToday() },
                            onChooseDate: { nav.calendarPresented = true },
                            onUpLevel: { nav.upLevel() },
                            onSelectAncestor: { target, reveal in
                                let pos = nav.focusedPosition(.window)
                                let opener: String? = if case .bullet(let pid) = target { pid } else { nil }
                                nav.replace(at: pos, with: target, opener: opener, reveal: reveal, in: .window)
                            },
                            onJump: { nav.presentJump() },
                            onCaptureTap: { nav.triggerCaptureTap() },
                            onCaptureLongPress: { nav.triggerCaptureLongPress() },
                            onBatchMoveTo: { batchMoving.value = true },
                            onBatchMirrorTo: { batchMirroring.value = true }
                        )
                        .frame(maxWidth: .infinity)
                    }

                    Sidebar(
                        store: store,
                        nav: nav,
                        safeArea: safeArea,
                        onJump: { nav.presentJump() },
                        onRecentlyDeleted: { scheduleModal { nav.trashPresented = true } },
                        onSettings: { scheduleModal { nav.settingsPresented = true } }
                    )
                }
                .frame(width: size.width, height: size.height)
                .modifier(OptionalWidthClipModifier(clipped: widthConstrained))
                .frame(width: geometry.size.width, height: geometry.size.height)
                .onAppear { nav.updateWindowSize(size) }
                .onChange(of: size) { _, newSize in nav.updateWindowSize(newSize) }
            }
            .ignoresSafeArea(.container)
        }
        .ignoresSafeArea(.keyboard)
        .onReceive(NotificationCenter.default.publisher(for: FlowieTheme.didChangeNotification)) { _ in
            themeRevision = FlowieTheme.revision
        }
        .sheet(isPresented: $nav.jumpPresented) {
            JumpSheet(
                store: store,
                nav: nav,
                focusedPage: nav.focusedPageModel,
                initialQuery: nav.jumpInitialQuery,
                autoFocus: nav.jumpAutoFocus,
                onOpenPage: { target, reveal in
                    nav.openDestination(target, reveal: reveal)
                },
                onImport: { scheduleModal { importingDocument.value = true } },
                onExport: { scheduleModal { exportingDocument.value = true } },
                onRecentlyDeleted: { scheduleModal { nav.trashPresented = true } },
                onSettings: { scheduleModal { nav.settingsPresented = true } },
                onClose: { nav.jumpPresented = false }
            )
            .preferredColorScheme(scheme)
        }
        .sheet(isPresented: $nav.capturePresented) {
            CaptureSheet(
                store: store,
                currentPage: nav.focusedPageModel,
                currentPageTitle: nav.title(nav.focusedPageRef),
                onClose: { nav.capturePresented = false }
            )
            .preferredColorScheme(scheme)
        }
        .sheet(isPresented: $nav.calendarPresented) {
            let currentDay: String? = if case .day(let d) = nav.focusedPageRef { d } else { nil }
            CalendarPickerSheet(
                store: store,
                selectedDay: currentDay,
                onSelectDay: { date in
                    let target = store.openJournalDay(date)
                    nav.calendarPresented = false
                    if case .day = nav.focusedPageRef {
                        nav.replace(at: nav.focusedPosition(.window), with: target, in: .window)
                    } else {
                        nav.openDestination(target)
                    }
                },
                onSearchMentions: { date in
                    nav.calendarPresented = false
                    scheduleModal {
                        nav.presentJump(query: "date:\(date)", autoFocus: false)
                    }
                },
                onClose: { nav.calendarPresented = false }
            )
            .preferredColorScheme(scheme)
        }
        .sheet(isPresented: $nav.trashPresented) {
            RecentlyDeletedSheet(store: store) { nav.trashPresented = false }
                .preferredColorScheme(scheme)
        }
        .sheet(isPresented: $nav.settingsPresented) {
            SettingsView(store: store, showsSelfHosted: showsSelfHosted) { nav.settingsPresented = false }
                .preferredColorScheme(scheme)
        }
        .sheet(isPresented: $batchMoving.value) {
            let selected = Array(nav.focusedPageModel?.selectedIDs ?? [])
            BulletPickerSheet(store: store, mode: .moveTo(excluding: selected)) { target in
                batchMoving.value = false
                if let target {
                    nav.focusedPageModel?.moveSelected(to: target.id)
                }
            }
            .preferredColorScheme(scheme)
        }
        .sheet(isPresented: $batchMirroring.value) {
            BulletPickerSheet(store: store, mode: .mirrorTo) { target in
                batchMirroring.value = false
                if let target {
                    nav.focusedPageModel?.mirrorSelected(to: target.id)
                }
            }
            .preferredColorScheme(scheme)
        }
        .sheet(isPresented: $importingDocument.value) {
            ImportDocumentPicker(
                store: store,
                resolveTargetParent: {
                    guard let page = nav.focusedPageModel else { return (nil, nil) }
                    let pageTitle = nav.title(nav.focusedPageRef)
                    if case .day(let day) = page.kind {
                        if page.root == nil {
                            _ = store.openJournalDay(day)
                        }
                        let resolved = (try? store.outline.journalDay(date: day)) ?? page.root
                        return (resolved, pageTitle)
                    }
                    return (page.root, page.root == nil ? nil : pageTitle)
                },
                onDismiss: { importingDocument.value = false }
            )
            .preferredColorScheme(scheme)
        }
        .sheet(isPresented: $exportingDocument.value) {
            ExportSheet(
                store: store,
                pageRoot: nav.focusedPageModel?.root,
                pageTitle: nav.title(nav.focusedPageRef),
                onClose: { exportingDocument.value = false }
            )
            .preferredColorScheme(scheme)
        }
        .sheet(item: Binding(
            get: { store.pendingPackageImport },
            set: { if $0 == nil { store.dismissPendingPackageImport() } }
        )) { item in
            PackageImportSheet(store: store, item: item)
                .preferredColorScheme(scheme)
        }
        .onOpenURL { url in
            if url.isFileURL, url.pathExtension.lowercased() == "flowie" {
                store.openImportedPackage(url)
            }
        }
        .tint(Color(uiColor: FlowieTheme.accent))
        .preferredColorScheme(scheme)
        .focusedSceneObject(nav)
        .onChange(of: compactDensity) { _, value in
            store.setCompactDensity(value)
        }
        .onAppear {
            guard !started.value else { return }
            started.value = true
            nav.store = store
            store.syncCompactDensityFromDefaults()
            if window.isEmpty { window = UUID().uuidString }
            nav.start(LaunchMemory.start(window: window), store: store)
            if let page = opened.value {
                opened.value = nil
                nav.start(.place(LaunchMemory.Place(tab: AppTab(for: page).rawValue, history: PageHistory(page))), store: store)
            }
            #if DEBUG
            ScreenshotArguments.apply(to: nav, store: store)
            #endif
            showCapture()
            showOpening()
        }
        .onChange(of: store.capture) { _, _ in showCapture() }
        .onChange(of: store.opening) { _, _ in showOpening() }
        .userActivity(PageActivity.type, element: PageActivity.handsOff(handedOff) ? handedOff : nil) { page, activity in
            PageActivity.fill(activity, page: page, title: nav.title(page))
        }
        .onContinueUserActivity(PageActivity.type) { activity in
            guard let page = PageActivity.page(of: activity) else { return }
            if case .bullet(let id) = page, store.bullet(id) == nil { return }
            if PageActivity.opensWindow(activity) {
                if started.value {
                    nav.start(.place(LaunchMemory.Place(tab: AppTab(for: page).rawValue, history: PageHistory(page))), store: store)
                } else {
                    opened.value = page
                }
            } else {
                store.show(page)
            }
        }
        .onChange(of: scenePhase) { old, phase in
            switch phase {
            case .background:
                LaunchMemory.leave(nav.place, window: window)
            case .active where old == .background:
                if case .today = LaunchMemory.start(window: window) {
                    nav.showToday()
                }
            default:
                break
            }
        }
    }

    private func showCapture() {
        guard started.value, let capture = store.capture else { return }
        nav.settingsPresented = false
        nav.trashPresented = false
        nav.jumpPresented = false
        nav.sidebar = false
        if capture.caret > 0 || nav.focusedPageRef == .day(capture.day) {
            nav.openDestination(.day(capture.day))
        } else {
            _ = store.consumePendingCapture()
            nav.capturePresented = true
        }
    }

    private var handedOff: PageRef {
        nav.focusedPageRef
    }

    private func showOpening() {
        guard started.value, let page = store.takeOpening() else { return }
        nav.settingsPresented = false
        nav.trashPresented = false
        nav.jumpPresented = false
        nav.capturePresented = false
        nav.sidebar = false
        nav.show(page)
    }

    private var scheme: ColorScheme? {
        switch appearance {
        case "light": return .light
        case "dark": return .dark
        default: return nil
        }
    }
}

/// Handoff and multi-window user activity support.
enum PageActivity {
    static let type = "flowie.spokey.cn.page"

    static func handsOff(_ page: PageRef) -> Bool {
        switch page {
        case .home, .bullet, .day: return true
        case .search(let query): return !query.trimmingCharacters(in: .whitespaces).isEmpty
        case .stars: return false
        }
    }

    static func fill(_ activity: NSUserActivity, page: PageRef, title: String) {
        activity.title = title
        activity.isEligibleForHandoff = true
        activity.isEligibleForSearch = false
        activity.isEligibleForPrediction = false
        var info: [String: Any] = [:]
        if let data = try? JSONEncoder().encode(page) {
            info["page"] = data
        }
        if case .bullet(let id) = page {
            info["id"] = id
            activity.targetContentIdentifier = "flowie:\(id)"
        } else {
            activity.targetContentIdentifier = nil
        }
        activity.userInfo = info
        activity.requiredUserInfoKeys = Set(info.keys)
        activity.needsSave = true
    }

    static func newWindow(_ page: PageRef, title: String) -> NSUserActivity {
        let activity = NSUserActivity(activityType: type)
        fill(activity, page: page, title: title)
        activity.isEligibleForHandoff = false
        activity.userInfo?["window"] = true
        activity.requiredUserInfoKeys?.insert("window")
        return activity
    }

    static func opensWindow(_ activity: NSUserActivity) -> Bool {
        activity.userInfo?["window"] as? Bool ?? false
    }

    @MainActor static var opensWindows: Bool {
        UIDevice.current.userInterfaceIdiom == .pad && UIApplication.shared.supportsMultipleScenes
    }

    @MainActor static func openWindow(_ page: PageRef, title: String, from scene: UIScene?) {
        let options = UIScene.ActivationRequestOptions()
        options.requestingScene = scene
        let request = UISceneSessionActivationRequest(role: .windowApplication, userActivity: newWindow(page, title: title), options: options)
        UIApplication.shared.activateSceneSession(for: request) { error in
            NSLog("Flowie: couldn't open a window: \(error)")
        }
    }

    static func page(of activity: NSUserActivity) -> PageRef? {
        if let data = activity.userInfo?["page"] as? Data, let page = try? JSONDecoder().decode(PageRef.self, from: data) {
            return page
        }
        return (activity.userInfo?["id"] as? String).map { .bullet($0) }
    }
}

private struct OptionalWidthClipModifier: ViewModifier {
    let clipped: Bool

    @ViewBuilder
    func body(content: Content) -> some View {
        if clipped {
            content.clipped()
        } else {
            content
        }
    }
}

/// Horizontal page strip supporting single-pane and landscape two-pane layout, sideways swipe
/// Back/Forward (`PageSwipe`), and two-finger pane pinch (`PagePinch`).
struct PagesView: View {
    @ObservedObject var store: OutlineStore
    @ObservedObject var nav: Navigation
    let safeArea: EdgeInsets
    let showsSidebarButton: Bool
    let onOpenSettings: () -> Void
    let onOpenTrash: () -> Void
    let onOpenImport: () -> Void
    let onOpenExport: () -> Void

    @StateObject private var drag = Local<CGFloat>(0)
    @Environment(\.displayScale) private var displayScale
    @State private var themeRevision = FlowieTheme.revision

    var body: some View {
        let _ = themeRevision
        GeometryReader { geometry in
            let size = geometry.size
            let history = nav.history(.window)
            let layout = PaneLayout(width: size.width, twoUp: nav.twoPanes)
            let two = layout.twoUp && history.index > 0
            let first = two ? history.index - 1 : history.index
            let step = layout.step
            let target = drag.value > 0 ? (history.canGoBack ? history.index - 1 : nil) : (drag.value < 0 && history.canGoForward ? history.index + 1 : nil)
            let root = layout.place(0, at: history.index, dragged: drag.value, towards: target)
            let moving = nav.moving == .window
            let mounted = moving ? max(0, first - 1)...min(history.entries.count - 1, history.index + 1) : first...history.index

            HStack(spacing: 0) {
                ForEach(Array(history.entries.enumerated()), id: \.element.id) { position, entry in
                    let shown = (first...history.index).contains(position)
                    Color.clear
                        .frame(width: position == 0 ? root.width : step, height: size.height)
                        .overlay(alignment: .topLeading) {
                            if mounted.contains(position) {
                                PaneContent(
                                    store: store,
                                    nav: nav,
                                    slot: PaneSlot(
                                        position: position,
                                        leading: position == first,
                                        trailing: position == history.index,
                                        safeArea: safeArea,
                                        showsSidebarButton: showsSidebarButton,
                                        highlight: two && position == first ? history.current.opener : nil,
                                        focused: shown && nav.focusedPosition(.window) == position,
                                        twoPanes: two,
                                        maxContentWidth: (!two && size.width >= 680) ? ShellLayoutMode.columnMaxWidth : nil,
                                        onOpenSettings: onOpenSettings,
                                        onOpenTrash: onOpenTrash,
                                        onOpenImport: onOpenImport,
                                        onOpenExport: onOpenExport
                                    ),
                                    entry: entry
                                )
                                .frame(width: layout.place(position, at: history.index).width, height: size.height)
                                .background(Color(uiColor: FlowieTheme.bg))
                                .overlay(alignment: .leading) {
                                    if layout.twoUp && position > 0 {
                                        Rectangle().fill(Color(uiColor: FlowieTheme.guide)).frame(width: 1 / displayScale)
                                    }
                                }
                                .transition(.identity)
                            }
                        }
                        .clipped()
                        .geometryGroup()
                        .allowsHitTesting(shown)
                        .accessibilityHidden(!shown)
                        .transition(.identity)
                }
            }
            .fixedSize(horizontal: true, vertical: false)
            .geometryGroup()
            .offset(x: root.x)
            .frame(width: size.width, height: size.height, alignment: .topLeading)
            .clipped()
            .contentShape(Rectangle())
            .gesture(PageSwipe(changed: { dx in dragged(dx, width: step) }, ended: { dx, speed in
                let feedback = UISelectionFeedbackGenerator()
                if let back = settle(dx, speed: speed, width: step) {
                    feedback.selectionChanged()
                    withAnimation(Motion.slideAnimation) {
                        drag.value = 0
                        if back {
                            if nav.history(.window).canGoBack { nav.back() } else if nav.wide { nav.sidebar = true }
                        } else {
                            nav.forward()
                        }
                    }
                } else {
                    withAnimation(Motion.slideAnimation) { drag.value = 0 }
                    nav.move(.window)
                }
            }))
            .gesture(PagePinch(
                canExpand: { nav.canExpandToSinglePane },
                canCollapse: { nav.canCollapseToTwoPanes },
                trigger: { expand, leftHalf in
                    UISelectionFeedbackGenerator().selectionChanged()
                    if expand {
                        nav.expandPane(left: leftHalf)
                    } else {
                        nav.collapseToTwoPanes()
                    }
                }
            ))
            .accessibilityScrollAction { edge in
                switch edge {
                case .leading: if nav.history(.window).canGoBack { nav.back() }
                case .trailing: if nav.history(.window).canGoForward { nav.forward() }
                default: break
                }
            }
        }
        .ignoresSafeArea(.container)
        .ignoresSafeArea(.keyboard)
        .onReceive(NotificationCenter.default.publisher(for: FlowieTheme.didChangeNotification)) { _ in
            themeRevision = FlowieTheme.revision
        }
    }

    private func dragged(_ dx: CGFloat, width: CGFloat) {
        nav.move(.window, settling: false)
        let history = nav.history(.window)
        let open = dx > 0 ? (history.canGoBack || nav.wide) : history.canGoForward
        drag.value = open ? max(-width, min(width, dx)) : rubberBand(dx, width: width)
    }

    private func settle(_ dx: CGFloat, speed: CGFloat, width: CGFloat) -> Bool? {
        let history = nav.history(.window)
        let far = abs(dx) > width / 2 || (abs(speed) > 600 && speed * dx > 0)
        guard far else { return nil }
        if dx > 0 { return history.canGoBack || nav.wide ? true : nil }
        return history.canGoForward ? false : nil
    }
}

struct PaneSlot {
    let position: Int
    let leading: Bool
    let trailing: Bool
    let safeArea: EdgeInsets
    let showsSidebarButton: Bool
    let highlight: String?
    let focused: Bool
    let twoPanes: Bool
    let maxContentWidth: CGFloat?
    let onOpenSettings: () -> Void
    let onOpenTrash: () -> Void
    let onOpenImport: () -> Void
    let onOpenExport: () -> Void
}

struct PaneContent: View {
    @ObservedObject var store: OutlineStore
    @ObservedObject var nav: Navigation
    let slot: PaneSlot
    let entry: PageEntry

    var body: some View {
        Group {
            switch entry.page {
            case .home, .bullet, .day:
                PageScreen(store: store, entry: entry, nav: nav, slot: slot)
            case .stars, .search:
                PageScreen(store: store, entry: PageEntry(.home), nav: nav, slot: slot)
            }
        }
        .id(entry.page.identity)
    }
}

/// Full-bleed outline pane overlaid with `FloatingTopBar` at its top edge.
struct PageScreen: View {
    @ObservedObject var store: OutlineStore
    @StateObject private var page: PageModel
    @StateObject private var showingPageMenu = Local(false)
    @StateObject private var movingPage = Local(false)
    @ObservedObject var nav: Navigation
    let slot: PaneSlot
    let entry: PageEntry
    @State private var themeRevision = FlowieTheme.revision

    init(store: OutlineStore, entry: PageEntry, nav: Navigation, slot: PaneSlot) {
        self.entry = entry
        self.store = store
        _page = StateObject(wrappedValue: {
            let page = store.page(entry.page.kind ?? .home)
            page.reveal = nav.memory(of: entry).topRow == nil ? entry.reveal : nil
            return page
        }())
        self.nav = nav
        self.slot = slot
    }

    private var pageTitle: String {
        switch page.kind {
        case .home: return NSLocalizedString("Home", comment: "Title of the outline's top page")
        case .bullet: return page.info?.title ?? NSLocalizedString("Untitled", comment: "Title of a page whose bullet has no text")
        case .day(let day): return DayNames.title(day)
        }
    }

    private func replaceWith(_ target: PageRef, reveal: String? = nil) {
        let opener: String? = if case .bullet(let id) = target { id } else { nil }
        nav.replace(at: slot.position, with: target, opener: opener, reveal: reveal, in: .window)
    }

    var body: some View {
        let _ = themeRevision
        ZStack(alignment: .top) {
            OutlinePage(
                page: page,
                open: { id, opener in
                    nav.open(PageEntry(store.pageRef(bullet: id), opener: opener), from: slot.position, in: .window)
                },
                openLink: { target, opener in
                    let linkOpener = (slot.twoPanes && slot.leading) ? opener : (!slot.twoPanes ? opener : nil)
                    nav.openDestination(target, opener: linkOpener)
                },
                search: { query in
                    nav.presentJump(query: query, autoFocus: false)
                },
                openHome: {
                    nav.openDestination(.home)
                },
                highlight: slot.highlight,
                focused: slot.focused,
                maxContentWidth: slot.maxContentWidth,
                safeAreaTop: slot.safeArea.top,
                safeAreaBottom: slot.safeArea.bottom,
                onFocus: { [nav, entry] in
                    if nav.focused != entry.id { nav.focused = entry.id }
                },
                memory: nav.memory(of: entry),
                remember: { [nav, entry] memory in nav.remember(entry.id, memory) }
            )
            .ignoresSafeArea(.container)
            .ignoresSafeArea(.keyboard)

            VStack(spacing: 6) {
                FloatingTopBar(
                    store: store,
                    page: page,
                    nav: nav,
                    leadingPane: slot.leading,
                    showsSidebarButton: slot.showsSidebarButton,
                    isPaneFocused: !slot.twoPanes || slot.focused,
                    safeAreaTop: slot.safeArea.top,
                    leadingSafeInset: slot.leading ? slot.safeArea.leading : 0,
                    trailingSafeInset: slot.trailing ? slot.safeArea.trailing : 0,
                    onReplacePage: { target, reveal in
                        if nav.focused != entry.id { nav.focused = entry.id }
                        replaceWith(target, reveal: reveal)
                    },
                    onChooseDate: {
                        if nav.focused != entry.id { nav.focused = entry.id }
                        nav.calendarPresented = true
                    },
                    onOpenPageMenu: {
                        if nav.focused != entry.id { nav.focused = entry.id }
                        store.finishEditing()
                        showingPageMenu.value = true
                    }
                )

                statusBanner
            }

            if slot.twoPanes && slot.focused {
                Rectangle()
                    .fill(Color(uiColor: FlowieTheme.accent))
                    .frame(height: 1.5)
                    .allowsHitTesting(false)
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: FlowieTheme.didChangeNotification)) { _ in
            themeRevision = FlowieTheme.revision
        }
        .onAppear {
            nav.registerPageModel(page, for: entry.id)
            if entry.reveal != nil {
                nav.clearReveal(entry.id, in: .window)
            }
        }
        .onDisappear {
            nav.unregisterPageModel(page, for: entry.id)
        }
        .sheet(isPresented: $showingPageMenu.value) {
            PageMenuSheet(
                store: store,
                page: page,
                nav: nav,
                pageTitle: pageTitle,
                onMovePage: {
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) {
                        movingPage.value = true
                    }
                },
                onEditNote: {
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) {
                        page.onEditPageNote?()
                    }
                },
                onImport: slot.onOpenImport,
                onExport: slot.onOpenExport,
                onRecentlyDeleted: slot.onOpenTrash,
                onSettings: slot.onOpenSettings,
                onClose: { showingPageMenu.value = false }
            )
            .preferredColorScheme(FlowieTheme.preferredColorScheme)
        }
        .sheet(isPresented: $movingPage.value) {
            if let rootID = page.root {
                BulletPickerSheet(store: store, mode: .moveTo(excluding: [rootID])) { target in
                    movingPage.value = false
                    if let target {
                        page.move(rootID, to: target.id)
                        page.readInfo()
                    }
                }
                .preferredColorScheme(FlowieTheme.preferredColorScheme)
            }
        }
    }

    @ViewBuilder
    private var statusBanner: some View {
        if let problem = store.problem {
            Text(problem)
                .font(.footnote)
                .foregroundStyle(Color(uiColor: FlowieTheme.danger))
                .padding(.horizontal, 14)
                .padding(.vertical, 6)
                .background(Capsule().fill(Color(uiColor: FlowieTheme.surface)))
                .overlay(Capsule().strokeBorder(Color(uiColor: FlowieTheme.stroke), lineWidth: 1))
        } else if let notice = store.notice {
            Text(notice)
                .font(.footnote.weight(.medium))
                .foregroundStyle(Color(uiColor: FlowieTheme.accent))
                .padding(.horizontal, 14)
                .padding(.vertical, 6)
                .background(Capsule().fill(Color(uiColor: FlowieTheme.accentSoft)))
        } else if store.fetchingFirst && page.kind == .home {
            HStack(spacing: 8) {
                ProgressView()
                Text("Syncing your outline from iCloud…")
            }
            .font(.footnote)
            .foregroundStyle(Color(uiColor: FlowieTheme.muted))
            .padding(.horizontal, 14)
            .padding(.vertical, 6)
            .background(Capsule().fill(Color(uiColor: FlowieTheme.surface)))
        }
    }
}

// MARK: - Sidebar Drawer

struct Sidebar: View {
    @ObservedObject var store: OutlineStore
    @ObservedObject var nav: Navigation
    let safeArea: EdgeInsets
    let onJump: () -> Void
    let onRecentlyDeleted: () -> Void
    let onSettings: () -> Void

    static let width: CGFloat = 308
    @State private var themeRevision = FlowieTheme.revision

    var body: some View {
        let _ = themeRevision
        ZStack(alignment: .leading) {
            if nav.sidebar {
                Color.black.opacity(0.22)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .onTapGesture { withAnimation(Motion.slideAnimation) { nav.sidebar = false } }
                    .accessibilityAddTraits(.isButton)
                    .accessibilityLabel(NSLocalizedString("Hide Sidebar", comment: "Puts the sidebar drawer away"))
                    .transition(.opacity)

                drawerContent
                    .padding(.top, safeArea.top)
                    .padding(.leading, safeArea.leading)
                    .padding(.bottom, max(0, safeArea.bottom))
                    .frame(width: Self.width + safeArea.leading)
                    .frame(maxHeight: .infinity)
                    .background(Color(uiColor: FlowieTheme.bg))
                    .overlay(alignment: .trailing) {
                        Rectangle().fill(Color(uiColor: FlowieTheme.guide)).frame(width: 1)
                    }
                    .transition(.move(edge: .leading))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        .onReceive(NotificationCenter.default.publisher(for: FlowieTheme.didChangeNotification)) { _ in
            themeRevision = FlowieTheme.revision
        }
    }

    private var drawerContent: some View {
        let _ = store.revision
        let stars = store.starred()
        let recent = store.validRecentPages(excludingStarred: true)
        let searches = store.savedSearches()

        return VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("Flowie")
                    .font(.headline)
                    .foregroundStyle(Color(uiColor: FlowieTheme.text))
                Spacer()
                Button {
                    withAnimation(Motion.slideAnimation) { nav.sidebar = false }
                } label: {
                    Image(systemName: "sidebar.leading")
                        .font(.system(size: 17, weight: .medium))
                        .foregroundStyle(Color(uiColor: FlowieTheme.muted))
                        .tapTarget()
                }
                .buttonStyle(.plain)
                .accessibilityLabel(NSLocalizedString("Hide Sidebar", comment: "Puts the sidebar drawer away"))
            }
            .padding(.horizontal, 18)
            .padding(.top, 12)
            .padding(.bottom, 8)

            Button {
                nav.sidebar = false
                onJump()
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 14, weight: .medium))
                    Text(NSLocalizedString("Jump", comment: "Sidebar Jump button"))
                        .font(.subheadline)
                    Spacer()
                    Text("⌘K")
                        .font(.caption)
                        .foregroundStyle(Color(uiColor: FlowieTheme.faint))
                }
                .foregroundStyle(Color(uiColor: FlowieTheme.muted))
                .padding(.horizontal, 12)
                .frame(height: 40)
                .background(
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .fill(Color(uiColor: FlowieTheme.surface))
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .strokeBorder(Color(uiColor: FlowieTheme.stroke), lineWidth: 1)
                )
            }
            .buttonStyle(.plain)
            .padding(.horizontal, 14)
            .padding(.bottom, 8)

            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    sidebarRow(
                        title: NSLocalizedString("Today", comment: "Title of today's journal page"),
                        symbol: "sun.max",
                        shortcut: "⌘⇧T",
                        active: nav.focusedPageRef == .day(LaunchMemory.today)
                    ) {
                        nav.openFromSidebar(.day(LaunchMemory.today))
                    }

                    sidebarRow(
                        title: NSLocalizedString("Home", comment: "Title of the outline's top page"),
                        symbol: "house",
                        shortcut: nil,
                        active: nav.focusedPageRef == .home
                    ) {
                        nav.openFromSidebar(.home)
                    }

                    if !stars.isEmpty {
                        sidebarHeading(NSLocalizedString("Starred", comment: "Sidebar section for starred pages"))
                        ForEach(stars, id: \.id) { bullet in
                            let ref = store.pageRef(bullet: bullet.id)
                            sidebarRow(
                                title: bullet.title,
                                symbol: "circle.fill",
                                dotColor: Color(uiColor: FlowieTheme.accent),
                                active: nav.focusedPageRef == ref
                            ) {
                                nav.openFromSidebar(ref)
                            }
                        }
                    }

                    if !recent.isEmpty {
                        sidebarHeading(NSLocalizedString("Recent", comment: "Sidebar section for recent pages"))
                        ForEach(recent, id: \.self) { ref in
                            sidebarRow(
                                title: nav.title(ref),
                                symbol: "circle.fill",
                                dotColor: Color(uiColor: FlowieTheme.faint),
                                active: nav.focusedPageRef == ref
                            ) {
                                nav.openFromSidebar(ref)
                            }
                        }
                    }

                    if !searches.isEmpty {
                        sidebarHeading(NSLocalizedString("Saved Searches", comment: "Sidebar section: the searches saved on the desktop"))
                        ForEach(searches, id: \.self) { saved in
                            sidebarRow(
                                title: saved,
                                symbol: "magnifyingglass",
                                shortcut: nil,
                                active: false
                            ) {
                                nav.presentJump(query: saved, autoFocus: false)
                            }
                        }
                    }
                }
                .padding(.horizontal, 14)
                .padding(.bottom, 12)
            }

            HStack(spacing: 8) {
                Button {
                    nav.sidebar = false
                    onRecentlyDeleted()
                } label: {
                    Label(NSLocalizedString("Recently Deleted", comment: "Settings row"), systemImage: "trash")
                        .font(.footnote.weight(.medium))
                        .foregroundStyle(Color(uiColor: FlowieTheme.text))
                        .frame(maxWidth: .infinity)
                        .frame(minHeight: 44)
                        .background(
                            RoundedRectangle(cornerRadius: 11, style: .continuous)
                                .fill(Color(uiColor: FlowieTheme.surface))
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 11, style: .continuous)
                                .strokeBorder(Color(uiColor: FlowieTheme.stroke), lineWidth: 1)
                        )
                }
                .buttonStyle(.plain)

                Button {
                    nav.sidebar = false
                    onSettings()
                } label: {
                    Label(NSLocalizedString("Settings", comment: "Opens the settings sheet"), systemImage: "gearshape")
                        .font(.footnote.weight(.medium))
                        .foregroundStyle(Color(uiColor: FlowieTheme.text))
                        .frame(maxWidth: .infinity)
                        .frame(minHeight: 44)
                        .background(
                            RoundedRectangle(cornerRadius: 11, style: .continuous)
                                .fill(Color(uiColor: FlowieTheme.surface))
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 11, style: .continuous)
                                .strokeBorder(Color(uiColor: FlowieTheme.stroke), lineWidth: 1)
                        )
                }
                .buttonStyle(.plain)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
        }
    }

    private func sidebarHeading(_ text: String) -> some View {
        Text(text)
            .font(.caption.weight(.semibold))
            .foregroundStyle(Color(uiColor: FlowieTheme.muted))
            .padding(.horizontal, 10)
            .padding(.top, 14)
            .padding(.bottom, 4)
    }

    private func sidebarRow(
        title: String,
        symbol: String,
        dotColor: Color? = nil,
        shortcut: String? = nil,
        active: Bool,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 10) {
                if let dotColor {
                    Circle()
                        .fill(dotColor)
                        .frame(width: 7, height: 7)
                        .frame(width: 18)
                } else {
                    Image(systemName: symbol)
                        .font(.system(size: 15, weight: .medium))
                        .foregroundStyle(active ? Color(uiColor: FlowieTheme.accent) : Color(uiColor: FlowieTheme.muted))
                        .frame(width: 18)
                }
                Text(verbatim: title)
                    .font(.subheadline.weight(active ? .semibold : .regular))
                    .foregroundStyle(active ? Color(uiColor: FlowieTheme.accent) : Color(uiColor: FlowieTheme.text))
                    .lineLimit(1)
                Spacer(minLength: 4)
                if let shortcut {
                    Text(shortcut)
                        .font(.caption)
                        .foregroundStyle(Color(uiColor: FlowieTheme.faint))
                }
            }
            .padding(.horizontal, 10)
            .frame(minHeight: 44)
            .background {
                if active {
                    RoundedRectangle(cornerRadius: 11, style: .continuous)
                        .fill(Color(uiColor: FlowieTheme.accentSoft))
                }
            }
            .contentShape(RoundedRectangle(cornerRadius: 11, style: .continuous))
        }
        .buttonStyle(.plain)
    }
}

// MARK: - Hardware Commands

public struct FlowieCommands: Commands {
    @FocusedObject private var nav: Navigation?

    public init() {}

    public var body: some Commands {
        CommandMenu(Text("Go", comment: "Menu bar menu with navigation commands")) {
            Button(NSLocalizedString("Jump", comment: "Menu bar item: open Jump palette")) {
                nav?.presentJump()
            }
            .keyboardShortcut("k", modifiers: .command)

            Button(NSLocalizedString("Commands", comment: "Jump sheet section header for matching commands")) {
                nav?.presentJump(query: ">")
            }
            .keyboardShortcut("k", modifiers: [.command, .shift])

            Button(NSLocalizedString("New Bullet", comment: "Menu bar item: quick capture")) {
                nav?.triggerCaptureTap()
            }
            .keyboardShortcut("n", modifiers: .command)

            Button(NSLocalizedString("Today", comment: "Title of today's journal page")) {
                nav?.showToday()
            }
            .keyboardShortcut("t", modifiers: [.command, .shift])

            Button(NSLocalizedString("Home", comment: "Title of the outline's top page")) {
                nav?.openDestination(.home)
            }
            .keyboardShortcut("h", modifiers: [.command, .shift])

            Button(NSLocalizedString("Up a Level", comment: "Opens the page above the current one")) {
                nav?.upLevel()
            }
            .keyboardShortcut("[", modifiers: .command)

            Divider()

            Button(NSLocalizedString("Back", comment: "Goes back to the page before in the history")) {
                nav?.back()
            }
            .keyboardShortcut(.leftArrow, modifiers: [.command, .option])
            .disabled(!(nav?.canGoBack ?? false))

            Button(NSLocalizedString("Forward", comment: "Goes forward to the next page in the history")) {
                nav?.forward()
            }
            .keyboardShortcut(.rightArrow, modifiers: [.command, .option])
            .disabled(!(nav?.canGoForward ?? false))

            Divider()

            Button(NSLocalizedString("Focus Left Pane", comment: "Menu bar item: the keyboard acts on the left pane")) {
                nav?.focusPane(left: true)
            }
            .keyboardShortcut(.leftArrow, modifiers: [.command, .control])
            .disabled(!(nav?.twoPanes ?? false))

            Button(NSLocalizedString("Focus Right Pane", comment: "Menu bar item: the keyboard acts on the right pane")) {
                nav?.focusPane(left: false)
            }
            .keyboardShortcut(.rightArrow, modifiers: [.command, .control])
            .disabled(!(nav?.twoPanes ?? false))

            Button(nav?.sidebar == true
                   ? NSLocalizedString("Hide Sidebar", comment: "Puts the sidebar drawer away")
                   : NSLocalizedString("Show Sidebar", comment: "Opens the sidebar drawer")) {
                if let nav { withAnimation(Motion.slideAnimation) { nav.sidebar.toggle() } }
            }
            .keyboardShortcut("\\", modifiers: .command)
            .disabled(!(nav?.wide ?? false))
        }
    }
}

// MARK: - Shared Lists & Pickers

struct BulletLine: View {
    let bullet: BulletView

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(verbatim: bullet.title)
                .strikethrough(bullet.completed)
                .foregroundStyle(bullet.completed ? Color(uiColor: FlowieTheme.faint) : Color(uiColor: FlowieTheme.text))
                .lineLimit(2)
            Text(verbatim: bullet.pathLine())
                .font(.caption)
                .foregroundStyle(Color(uiColor: FlowieTheme.muted))
                .lineLimit(1)
                .truncationMode(.middle)
        }
    }
}

/// Destination or source bullet chosen from `BulletPickerSheet` (`id == nil` represents Home).
public struct BulletPickTarget: Equatable {
    public let id: String?

    public init(id: String?) {
        self.id = id
    }
}

/// Shared searchable bullet picker supporting Move To, Mirror To, and Pick Mirror Source modes.
public struct BulletPickerSheet: View {
    public enum Mode: Equatable {
        case moveTo(excluding: [String])
        case mirrorTo
        case pickMirrorSource(excluding: [String])
        case pickLinkTarget(excluding: [String])

        var title: String {
            switch self {
            case .moveTo:
                return NSLocalizedString("Move To", comment: "Title of the Move To picker")
            case .mirrorTo:
                return NSLocalizedString("Mirror To", comment: "Title of the Mirror To destination picker")
            case .pickMirrorSource:
                return NSLocalizedString("Insert Mirror", comment: "Title of the picker choosing a bullet to mirror")
            case .pickLinkTarget:
                return NSLocalizedString("Link To", comment: "Title of the picker choosing the bullet a link goes to")
            }
        }

        var allowsHome: Bool {
            switch self {
            case .moveTo, .mirrorTo:
                return true
            case .pickMirrorSource, .pickLinkTarget:
                return false
            }
        }

        var excludedIDs: [String] {
            switch self {
            case .moveTo(let ids), .pickMirrorSource(let ids), .pickLinkTarget(let ids):
                return ids
            case .mirrorTo:
                return []
            }
        }
    }

    @ObservedObject var store: OutlineStore
    let mode: Mode
    let done: (BulletPickTarget?) -> Void
    @StateObject private var query = Local("")
    @State private var themeRevision = FlowieTheme.revision

    public init(store: OutlineStore, mode: Mode, done: @escaping (BulletPickTarget?) -> Void) {
        self.store = store
        self.mode = mode
        self.done = done
    }

    private var showsHome: Bool {
        guard mode.allowsHome else { return false }
        let q = query.value.trimmingCharacters(in: .whitespaces).lowercased()
        let home = NSLocalizedString("Home", comment: "Title of the outline's top page").lowercased()
        return q.isEmpty || "home".hasPrefix(q) || home.contains(q)
    }

    public var body: some View {
        let _ = themeRevision
        let bullets = store.quickFind(query.value, excluding: mode.excludedIDs)
        return NavigationStack {
            List {
                if showsHome {
                    Button {
                        done(BulletPickTarget(id: nil))
                    } label: {
                        Label(NSLocalizedString("Home", comment: "Title of the outline's top page"), systemImage: "house")
                    }
                    .foregroundStyle(Color(uiColor: FlowieTheme.text))
                    .listRowBackground(Color.clear)
                }
                ForEach(bullets, id: \.id) { bullet in
                    Button {
                        done(BulletPickTarget(id: bullet.id))
                    } label: {
                        BulletLine(bullet: bullet)
                    }
                    .foregroundStyle(Color(uiColor: FlowieTheme.text))
                    .listRowBackground(Color.clear)
                }
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .background(Color(uiColor: FlowieTheme.bg).ignoresSafeArea())
            .overlay {
                if !showsHome && bullets.isEmpty {
                    ContentUnavailableView.search(text: query.value)
                }
            }
            .navigationTitle(mode.title)
            .navigationBarTitleDisplayMode(.inline)
            .searchable(text: $query.value, placement: .navigationBarDrawer(displayMode: .always), prompt: Text("Find a bullet"))
            .autocorrectionDisabled()
            .textInputAutocapitalization(.never)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(NSLocalizedString("Cancel", comment: "Closes a picker without choosing"), systemImage: "xmark") { done(nil) }
                }
            }
        }
        .tint(Color(uiColor: FlowieTheme.accent))
        .presentationCornerRadius(FlowieTheme.sheetCornerRadius)
        .presentationBackground(Color(uiColor: FlowieTheme.bg))
        .onReceive(NotificationCenter.default.publisher(for: FlowieTheme.didChangeNotification)) { _ in
            themeRevision = FlowieTheme.revision
        }
    }
}

// MARK: - Settings & Recently Deleted

struct RecentlyDeletedSheet: View {
    @ObservedObject var store: OutlineStore
    let close: () -> Void
    @State private var themeRevision = FlowieTheme.revision

    var body: some View {
        let _ = themeRevision
        NavigationStack {
            RecentlyDeletedView(store: store)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button(NSLocalizedString("Done", comment: "Closes a sheet"), systemImage: "checkmark", action: close)
                    }
                }
        }
        .tint(Color(uiColor: FlowieTheme.accent))
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationCornerRadius(FlowieTheme.sheetCornerRadius)
        .presentationBackground(Color(uiColor: FlowieTheme.bg))
        .onReceive(NotificationCenter.default.publisher(for: FlowieTheme.didChangeNotification)) { _ in
            themeRevision = FlowieTheme.revision
        }
    }
}

/// A real, locally rendered sample from the currently selected formula backend.
private struct MathFontPreview: View {
    let choice: MathFontChoice
    @Environment(\.displayScale) private var scale

    private let source = #"\int_0^1 x^2\,dx=\frac{1}{3}"#

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(NSLocalizedString("Formula Font Preview", comment: "Preview of the selected formula typography"))
                .font(.caption)
                .foregroundStyle(Color(uiColor: FlowieTheme.muted))
            if let result = layoutMathWithFont(source: source, display: true, font: choice) {
                let picture = MathAttachment.picture(
                    math: .init(resolved: result, requestedFont: choice, display: true, raw: source),
                    font: .preferredFont(forTextStyle: .body),
                    foreground: FlowieTheme.text,
                    scale: scale
                )
                Image(uiImage: picture.image)
                    .resizable()
                    .scaledToFit()
                    .frame(maxWidth: picture.size.width, maxHeight: picture.size.height)
                    .accessibilityLabel(Text(verbatim: source))
                    .frame(maxWidth: .infinity)
            } else {
                Text(verbatim: source)
                    .font(.body.monospaced())
            }
            Text(NSLocalizedString("Unsupported formulas use Classic automatically. This setting stays on this device.", comment: "Experimental formula font fallback and local preference explanation"))
                .font(.caption)
                .foregroundStyle(Color(uiColor: FlowieTheme.muted))
        }
        .padding(.vertical, 4)
    }
}

struct SettingsView: View {
    @ObservedObject var store: OutlineStore
    let showsSelfHosted: Bool
    let close: () -> Void
    @AppStorage("appearance") private var appearance = "system"
    @State private var lightThemeID = FlowieTheme.lightThemeID
    @State private var darkThemeID = FlowieTheme.darkThemeID
    @State private var headingFace = HeadingFace.current
    @State private var themeRevision = FlowieTheme.revision

    private var version: String {
        let info = Bundle.main.infoDictionary
        let short = info?["CFBundleShortVersionString"] as? String ?? "?"
        let build = info?["CFBundleVersion"] as? String ?? "?"
        return "\(short) (\(build))"
    }

    /// Optional distribution-specific registration notice injected at build time via Info.plist.
    private var filingNotice: (text: String, url: URL)? {
        guard let info = Bundle.main.infoDictionary,
              let rawText = info["FlowieFilingNumber"] as? String,
              let rawURL = info["FlowieFilingURL"] as? String
        else { return nil }
        let text = rawText.trimmingCharacters(in: .whitespacesAndNewlines)
        let urlString = rawURL.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, let url = URL(string: urlString), url.scheme != nil else { return nil }
        return (text, url)
    }

    private var iCloudStatus: String {
        switch store.iCloud {
        case .off: return NSLocalizedString("Off", comment: "iCloud sync status")
        case .checking: return NSLocalizedString("Checking…", comment: "iCloud sync status")
        case .syncing: return NSLocalizedString("Syncing…", comment: "iCloud sync status")
        case .synced: return NSLocalizedString("Up to Date", comment: "iCloud sync status")
        case .failed: return NSLocalizedString("Waiting to Sync", comment: "iCloud sync status")
        case .unavailable(let access):
            switch access {
            case .noAccount: return NSLocalizedString("Not Signed In", comment: "iCloud sync status")
            case .restricted: return NSLocalizedString("Restricted", comment: "iCloud sync status")
            case .notEntitled: return NSLocalizedString("Unavailable in This Build", comment: "iCloud sync status")
            default: return NSLocalizedString("Unavailable", comment: "iCloud sync status")
            }
        }
    }

    private var iCloudFooter: String {
        switch store.iCloud {
        case .off:
            return NSLocalizedString("Your outline syncs across your devices through iCloud when this device is signed in to iCloud.", comment: "Settings footer")
        case .checking, .syncing:
            return NSLocalizedString("Your outline syncs across your devices through your iCloud account.", comment: "Settings footer")
        case .synced(let date):
            return String(format: NSLocalizedString("Your outline syncs across your devices through your iCloud account. Last synced %@.", comment: "Settings footer; %@ is a time"),
                          date.formatted(date: .omitted, time: .shortened))
        case .failed(let error):
            return String(format: NSLocalizedString("Can’t reach iCloud right now (%@). Your edits are kept on this device and sent when it can.", comment: "Settings footer; %@ is the error"), error)
        case .unavailable(let access):
            switch access {
            case .noAccount:
                return NSLocalizedString("Sign in to iCloud in the Settings app to sync your outline across your devices. Your outline stays on this device meanwhile.", comment: "Settings footer")
            case .restricted:
                return NSLocalizedString("iCloud is restricted on this device (Screen Time or a device profile), so your outline stays on this device.", comment: "Settings footer")
            case .notEntitled:
                return NSLocalizedString("This build of Flowie isn’t signed for iCloud, so your outline stays on this device.", comment: "Settings footer")
            case .unsupported:
                return NSLocalizedString("iCloud sync needs a newer version of iOS.", comment: "Settings footer")
            case .temporarilyUnavailable:
                return NSLocalizedString("iCloud is temporarily unavailable. Flowie tries again by itself.", comment: "Settings footer")
            case .failed(let error):
                return String(format: NSLocalizedString("Couldn’t check iCloud (%@). Flowie tries again by itself.", comment: "Settings footer; %@ is the error"), error)
            case .available:
                return ""
            }
        }
    }

    var body: some View {
        let _ = themeRevision
        NavigationStack {
            Form {
                Section {
                    LabeledContent(NSLocalizedString("iCloud Sync", comment: "Settings row")) {
                        Text(iCloudStatus).foregroundStyle(Color(uiColor: FlowieTheme.muted))
                    }
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    if showsSelfHosted {
                        NavigationLink(NSLocalizedString("Self-Hosted Server", comment: "Settings row")) {
                            SyncSettingsView(store: store)
                                .navigationTitle(NSLocalizedString("Self-Hosted Server", comment: "Settings row"))
                        }
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    }
                } header: {
                    Text("Sync")
                } footer: {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(iCloudFooter)
                        if showsSelfHosted {
                            Text("The self-hosted server is for testing, and isn’t in App Store builds. While it syncs, iCloud is off.")
                        }
                    }
                }
                Section {
                    NavigationLink {
                        RecentlyDeletedView(store: store)
                    } label: {
                        Label(NSLocalizedString("Recently Deleted", comment: "Settings row"), systemImage: "trash")
                    }
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))
                }
                Section(NSLocalizedString("Appearance", comment: "Settings section")) {
                    Picker(NSLocalizedString("Appearance", comment: "Settings section"), selection: $appearance) {
                        Text("System").tag("system")
                        Text("Light").tag("light")
                        Text("Dark").tag("dark")
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))

                    ThemePaletteStrip(
                        title: NSLocalizedString("Light Theme", comment: "Settings row header for light theme picker"),
                        themes: FlowieTheme.lightThemes,
                        selectedID: lightThemeID,
                        onSelect: { id in
                            lightThemeID = id
                            FlowieTheme.lightThemeID = id
                        }
                    )
                    .listRowInsets(EdgeInsets(top: 12, leading: 0, bottom: 12, trailing: 0))
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))

                    ThemePaletteStrip(
                        title: NSLocalizedString("Dark Theme", comment: "Settings row header for dark theme picker"),
                        themes: FlowieTheme.darkThemes,
                        selectedID: darkThemeID,
                        onSelect: { id in
                            darkThemeID = id
                            FlowieTheme.darkThemeID = id
                        }
                    )
                    .listRowInsets(EdgeInsets(top: 12, leading: 0, bottom: 12, trailing: 0))
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))

                    Picker(NSLocalizedString("Heading Font", comment: "Settings row: the face of titles and headings"), selection: $headingFace) {
                        ForEach(HeadingFace.allCases, id: \.self) { face in
                            Text(face.name).tag(face)
                        }
                    }
                    .onChange(of: headingFace) { _, face in HeadingFace.current = face }
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))

                    Picker(NSLocalizedString("Formula Font", comment: "Settings row: the math typeface"), selection: Binding(
                        get: { mathFontChoiceId(choice: store.mathFontChoice) },
                        set: { store.setMathFontChoice(mathFontChoiceFromId(id: $0)) }
                    )) {
                        Text(NSLocalizedString("Classic (KaTeX)", comment: "Default formula font"))
                            .tag(mathFontChoiceId(choice: .classic))
                        Text(NSLocalizedString("STIX Two Math (Experimental)", comment: "Experimental formula font"))
                            .tag(mathFontChoiceId(choice: .stix))
                    }
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))

                    MathFontPreview(choice: store.mathFontChoice)
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                }
                Section {
                    LabeledContent(NSLocalizedString("Version", comment: "Settings row"), value: version)
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    Button {
                        let id = store.openTutorial()
                        close()
                        if let id {
                            store.show(.bullet(id))
                        }
                    } label: {
                        Text(NSLocalizedString("Flowie Tutorial", comment: "Settings row: add a fresh copy of the onboarding tutorial to Home and open it"))
                    }
                    .disabled(store.readingMode)
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    Link(NSLocalizedString("Website", comment: "Settings row"), destination: URL(string: "https://flowie.org/")!)
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    Link(NSLocalizedString("Support", comment: "Settings row"), destination: URL(string: "https://flowie.org/#support")!)
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    Link(NSLocalizedString("Privacy Policy", comment: "Settings row"), destination: URL(string: "https://flowie.org/privacy/")!)
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    Link(NSLocalizedString("Terms of Use", comment: "Settings row"), destination: URL(string: "https://flowie.org/terms/")!)
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    NavigationLink(NSLocalizedString("Open-Source Notices", comment: "Settings row")) {
                        ThirdPartyNoticesView()
                    }
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))
                } header: {
                    Text(NSLocalizedString("About", comment: "Settings section"))
                } footer: {
                    if let filingNotice {
                        Link(filingNotice.text, destination: filingNotice.url)
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(Color(uiColor: FlowieTheme.bg).ignoresSafeArea())
            .navigationTitle(NSLocalizedString("Settings", comment: "Opens the settings sheet"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(NSLocalizedString("Done", comment: "Closes the settings sheet"), systemImage: "checkmark", action: close)
                }
            }
        }
        .tint(Color(uiColor: FlowieTheme.accent))
        .presentationCornerRadius(FlowieTheme.sheetCornerRadius)
        .presentationBackground(Color(uiColor: FlowieTheme.bg))
        .onReceive(NotificationCenter.default.publisher(for: FlowieTheme.didChangeNotification)) { _ in
            lightThemeID = FlowieTheme.lightThemeID
            darkThemeID = FlowieTheme.darkThemeID
            themeRevision = FlowieTheme.revision
        }
    }
}

private struct ThemePaletteStrip: View {
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @ScaledMetric(relativeTo: .caption) private var scaledNameWidth: CGFloat = 84

    let title: String
    let themes: [FlowieThemeInfo]
    let selectedID: String
    let onSelect: (String) -> Void

    private var activeThemeName: String? {
        themes.first { $0.id == selectedID }?.localizedName
    }

    @ViewBuilder private var heading: some View {
        let label = Text(title)
            .font(.subheadline.weight(.medium))
            .foregroundStyle(Color(uiColor: FlowieTheme.text))
        if let activeThemeName {
            let name = Text(verbatim: activeThemeName)
                .font(.footnote)
                .foregroundStyle(Color(uiColor: FlowieTheme.muted))
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .firstTextBaseline) {
                    label.fixedSize()
                    Spacer(minLength: 8)
                    name.fixedSize()
                }
                VStack(alignment: .leading, spacing: 4) {
                    label
                    name
                }
                .fixedSize(horizontal: false, vertical: true)
            }
        } else {
            label
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            heading
                .padding(.horizontal, 16)
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(.isHeader)

            ScrollViewReader { proxy in
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(alignment: .top, spacing: 10) {
                        ForEach(themes) { theme in
                            ThemeSwatchCard(theme: theme, isSelected: theme.id == selectedID) {
                                guard theme.id != selectedID else { return }
                                UISelectionFeedbackGenerator().selectionChanged()
                                onSelect(theme.id)
                            }
                            // The preview stays 124 pt. Give long names about seven em at
                            // accessibility sizes, without making a card wider than the strip.
                            .containerRelativeFrame(.horizontal, alignment: .leading) { width, _ in
                                guard dynamicTypeSize.isAccessibilitySize else { return 124 }
                                return max(124, min(scaledNameWidth.rounded(.up), width - 32))
                            }
                            .id(theme.id)
                        }
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 2)
                }
                // Reveal a saved choice without recentering cards already in view.
                .onChange(of: selectedID, initial: true) { _, id in
                    proxy.scrollTo(id)
                }
                .onChange(of: dynamicTypeSize) {
                    proxy.scrollTo(selectedID)
                }
            }
        }
    }
}

private struct ThemeSwatchCard: View {
    let theme: FlowieThemeInfo
    let isSelected: Bool
    let onTap: () -> Void

    private var eyeCareLabel: String {
        NSLocalizedString("Eye-Care", comment: "Badge shown on eye-care themes")
    }

    private var spokenName: String {
        let name = theme.localizedName
        guard theme.eyeCare, !name.localizedCaseInsensitiveContains(eyeCareLabel) else { return name }
        return "\(name), \(eyeCareLabel)"
    }

    private func previewLine(_ length: CGFloat) -> some View {
        HStack(spacing: 5) {
            Circle()
                .fill(theme.mutedColor)
                .frame(width: 4, height: 4)
            Capsule()
                .fill(theme.textColor.opacity(0.62))
                .frame(width: length, height: 3)
        }
        .padding(.leading, 5)
        .frame(width: 84, height: 12, alignment: .leading)
    }

    var body: some View {
        Button(action: onTap) {
            VStack(alignment: .leading, spacing: 6) {
                ZStack(alignment: .topTrailing) {
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .fill(theme.bgColor)
                        .frame(width: 124, height: 56)
                        .overlay(alignment: .topLeading) {
                            HStack(alignment: .top, spacing: 4) {
                                // The guide runs from below the parent dot to the last child's center.
                                Rectangle()
                                    .fill(theme.mutedColor.opacity(0.35))
                                    .frame(width: 1, height: 24)
                                VStack(alignment: .leading, spacing: 2) {
                                    previewLine(56)
                                        .background {
                                            RoundedRectangle(cornerRadius: 4, style: .continuous)
                                                .fill(theme.surfaceColor)
                                        }
                                    previewLine(34)
                                }
                                .padding(.top, 4)
                            }
                            .padding(.leading, 12.5)
                            .padding(.top, 20)
                            .allowsHitTesting(false)
                            .accessibilityHidden(true)
                        }
                        .overlay(
                            RoundedRectangle(cornerRadius: 12, style: .continuous)
                                .strokeBorder(theme.textColor.opacity(0.14), lineWidth: 1)
                        )

                    HStack(alignment: .top, spacing: 4) {
                        HStack(spacing: 5) {
                            Circle()
                                .fill(theme.accentColor)
                                .frame(width: 6, height: 6)
                            Capsule()
                                .fill(theme.textColor.opacity(0.82))
                                .frame(maxWidth: theme.eyeCare ? 18 : 52)
                                .frame(height: 4.5)
                        }
                        .padding(.leading, 4)
                        .frame(maxWidth: .infinity, minHeight: 16, maxHeight: 16, alignment: .leading)
                        .layoutPriority(-1)
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)

                        if theme.eyeCare {
                            Text(eyeCareLabel)
                                .font(.system(size: 9.5, weight: .semibold))
                                .foregroundStyle(theme.accentColor)
                                .padding(.horizontal, 5)
                                .padding(.vertical, 2)
                                .background(
                                    Capsule()
                                        .fill(theme.surfaceColor.opacity(0.94))
                                )
                                .overlay(
                                    Capsule()
                                        .strokeBorder(theme.accentColor.opacity(0.35), lineWidth: 0.75)
                                )
                        }
                        if isSelected {
                            Image(systemName: "checkmark.circle.fill")
                                .font(.system(size: 15, weight: .semibold))
                                .symbolRenderingMode(.palette)
                                .foregroundStyle(theme.onAccentColor, theme.accentColor)
                        }
                    }
                    .padding(6)
                    .frame(width: 124)
                }

                Text(verbatim: theme.localizedName)
                    .font(.caption.weight(isSelected ? .semibold : .regular))
                    .foregroundStyle(isSelected ? Color(uiColor: FlowieTheme.accent) : Color(uiColor: FlowieTheme.text))
                    .lineLimit(nil)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("theme.\(theme.id)")
        .accessibilityLabel(Text(verbatim: spokenName))
        .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
    }
}

struct RecentlyDeletedView: View {
    @ObservedObject var store: OutlineStore

    var body: some View {
        let _ = store.revision
        let entries = store.trashed()
        List {
            Section {
                ForEach(entries, id: \.id) { entry in
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(verbatim: entry.text.trimmingCharacters(in: .whitespaces).isEmpty
                                ? NSLocalizedString("Untitled", comment: "Title of a page whose bullet has no text") : entry.text)
                                .foregroundStyle(Color(uiColor: FlowieTheme.text))
                                .lineLimit(2)
                            Text(verbatim: detail(entry))
                                .font(.caption)
                                .foregroundStyle(Color(uiColor: FlowieTheme.muted))
                        }
                        Spacer()
                        Button(NSLocalizedString("Restore", comment: "Brings back a deleted bullet")) {
                            store.restore(entry.id)
                        }
                        .buttonStyle(.borderless)
                        .disabled(store.readingMode)
                    }
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    .swipeActions {
                        Button(NSLocalizedString("Restore", comment: "Brings back a deleted bullet"), systemImage: "arrow.uturn.backward") {
                            store.restore(entry.id)
                        }
                        .tint(Color(uiColor: FlowieTheme.accent))
                        .disabled(store.readingMode)
                    }
                }
            } footer: {
                Text("Deleted bullets are kept for 30 days.")
            }
        }
        .scrollContentBackground(.hidden)
        .background(Color(uiColor: FlowieTheme.bg).ignoresSafeArea())
        .overlay {
            if entries.isEmpty {
                ContentUnavailableView(NSLocalizedString("Nothing Deleted", comment: "Recently Deleted when empty"), systemImage: "trash")
            }
        }
        .navigationTitle(NSLocalizedString("Recently Deleted", comment: "Settings row"))
    }

    private func detail(_ entry: TrashView) -> String {
        let when = RelativeDateTimeFormatter().localizedString(for: Date(timeIntervalSince1970: Double(entry.deletedAt) / 1000), relativeTo: Date())
        let count = String.localizedStringWithFormat(NSLocalizedString("%lld bullets", comment: "How many bullets a deleted entry holds"), Int(entry.count))
        return "\(count) · \(when)"
    }
}
#endif
