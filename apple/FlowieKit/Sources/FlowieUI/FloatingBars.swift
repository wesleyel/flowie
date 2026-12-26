#if canImport(UIKit)
import SwiftUI
import UIKit
import FlowieFFI

/// Frosted glass surface used exclusively on floating chrome (`FloatingTopBar` and `BottomNavigationPill`).
/// Falls back to solid `FlowieTheme.surface` when Reduce Transparency is enabled, and drops shadows in dark mode.
struct FloatingGlass<S: InsettableShape>: ViewModifier {
    let shape: S
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorScheme) private var colorScheme
    @State private var themeRevision = FlowieTheme.revision

    func body(content: Content) -> some View {
        let _ = themeRevision
        content
            .background {
                if reduceTransparency {
                    shape.fill(Color(uiColor: FlowieTheme.surface))
                } else {
                    shape
                        .fill(.ultraThinMaterial)
                        .overlay {
                            if colorScheme == .dark {
                                shape.fill(Color(uiColor: FlowieTheme.accent).opacity(0.06))
                            } else {
                                shape.fill(Color(uiColor: FlowieTheme.surface).opacity(0.68))
                            }
                        }
                }
            }
            .overlay {
                shape.strokeBorder(Color(uiColor: FlowieTheme.stroke), lineWidth: 1)
            }
            .shadow(
                color: colorScheme == .dark ? .clear : Color(red: 28 / 255, green: 27 / 255, blue: 34 / 255).opacity(0.08),
                radius: colorScheme == .dark ? 0 : 12,
                x: 0,
                y: colorScheme == .dark ? 0 : 4
            )
            .onReceive(NotificationCenter.default.publisher(for: FlowieTheme.didChangeNotification)) { _ in
                themeRevision = FlowieTheme.revision
            }
    }
}

/// Subtle tactile press-scale feedback (`0.95`) for floating chrome controls.
struct FloatingPressButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.95 : 1.0)
            .animation(Motion.pressAnimation, value: configuration.isPressed)
    }
}

extension View {
    func floatingGlass<S: InsettableShape>(_ shape: S) -> some View {
        modifier(FloatingGlass(shape: shape))
    }
}

// MARK: - Custom Component 1: FloatingTopBar

/// Floating top navigation bar for a pane: subtle non-fading top gradient, constant-position Back
/// button (with Back + Forward history menu), center Title Capsule (with path / journal menu), and
/// trailing `⋯` Page Menu button. Morphs in-place during multi-select.
struct FloatingTopBar: View {
    @ObservedObject var store: OutlineStore
    @ObservedObject var page: PageModel
    @ObservedObject var nav: Navigation
    let leadingPane: Bool
    let showsSidebarButton: Bool
    var isPaneFocused: Bool = true
    var safeAreaTop: CGFloat = 0
    var leadingSafeInset: CGFloat = 0
    var trailingSafeInset: CGFloat = 0
    let onReplacePage: (PageRef, String?) -> Void
    let onChooseDate: () -> Void
    let onOpenPageMenu: () -> Void

    static let barHeight: CGFloat = 46
    static let contentClearance: CGFloat = 62

    @State private var themeRevision = FlowieTheme.revision

    private var pageTitle: String {
        switch page.kind {
        case .home:
            return NSLocalizedString("Home", comment: "Title of the outline's top page")
        case .bullet:
            return page.info?.title ?? NSLocalizedString("Untitled", comment: "Title of a page whose bullet has no text")
        case .day(let day):
            return DayNames.title(day)
        }
    }

    private var parentSubtitle: String? {
        switch page.kind {
        case .home:
            return nil
        case .bullet:
            guard let last = page.info?.path.last else { return nil }
            return last.text.trimmingCharacters(in: .whitespaces).isEmpty
                ? NSLocalizedString("Untitled", comment: "Title of a page whose bullet has no text")
                : last.text
        case .day(let day):
            return day == LaunchMemory.today ? day : NSLocalizedString("Journal", comment: "Subtitle for journal day in title capsule")
        }
    }

    var body: some View {
        let _ = themeRevision
        let history = nav.history(.window)
        let canGoBack = history.canGoBack
        let canGoForward = history.canGoForward
        let leadingPad = max(16, leadingSafeInset + 16)
        let trailingPad = max(16, trailingSafeInset + 16)

        Group {
            if page.isSelecting {
                selectionTopBar
                    .padding(.leading, leadingPad)
                    .padding(.trailing, trailingPad)
                    .padding(.top, safeAreaTop + 6)
            } else {
                HStack(spacing: 8) {
                    leftCluster(history: history, canGoBack: canGoBack, canGoForward: canGoForward)
                        .opacity(page.isEditing ? 0 : 1)
                        .allowsHitTesting(!page.isEditing)
                        .accessibilityHidden(page.isEditing)

                    Spacer(minLength: 4)

                    titleCapsule
                        .scaleEffect(page.isEditing ? 0.88 : 1.0)
                        .opacity(isPaneFocused ? 1.0 : 0.55)

                    Spacer(minLength: 4)

                    rightCluster
                        .opacity(page.isEditing ? 0 : 1)
                        .allowsHitTesting(!page.isEditing)
                        .accessibilityHidden(page.isEditing)
                }
                .padding(.leading, leadingPad)
                .padding(.trailing, trailingPad)
                .padding(.top, safeAreaTop + 6)
            }
        }
        .frame(height: safeAreaTop + Self.barHeight + 6, alignment: .top)
        .background(alignment: .top) {
            LinearGradient(
                stops: [
                    .init(color: Color(uiColor: FlowieTheme.bg), location: 0),
                    .init(color: Color(uiColor: FlowieTheme.bg).opacity(0.96), location: 0.50),
                    .init(color: Color(uiColor: FlowieTheme.bg).opacity(0.80), location: 0.76),
                    .init(color: Color(uiColor: FlowieTheme.bg).opacity(0), location: 1),
                ],
                startPoint: .top,
                endPoint: .bottom
            )
            .frame(height: max(128, safeAreaTop + Self.barHeight + 28))
            .allowsHitTesting(false)
        }
        .animation(Motion.standardAnimation, value: page.isEditing)
        .animation(Motion.standardAnimation, value: page.isSelecting)
        .onReceive(NotificationCenter.default.publisher(for: FlowieTheme.didChangeNotification)) { _ in
            themeRevision = FlowieTheme.revision
        }
    }

    private var selectionTopBar: some View {
        let allSelected = !page.rows.isEmpty && page.selectedIDs.count == page.rows.count
        return HStack(spacing: 8) {
            Button {
                if allSelected {
                    page.selectedIDs = []
                } else {
                    page.selectAll()
                }
            } label: {
                Text(allSelected
                    ? NSLocalizedString("Deselect All", comment: "Multi-select toolbar button")
                    : NSLocalizedString("Select All", comment: "Multi-select toolbar button")
                )
                .font(.subheadline.weight(.medium))
                .foregroundStyle(Color(uiColor: FlowieTheme.text))
                .padding(.horizontal, 14)
                .frame(height: Self.barHeight)
                .floatingGlass(Capsule())
            }
            .buttonStyle(FloatingPressButtonStyle())
            .hoverEffect()

            Spacer(minLength: 4)

            Text(String.localizedStringWithFormat(
                NSLocalizedString("%lld Selected", comment: "Navigation title during multi-select mode"),
                page.selectedIDs.count
            ))
            .font(.subheadline.weight(.semibold))
            .monospacedDigit()
            .foregroundStyle(Color(uiColor: FlowieTheme.text))
            .padding(.horizontal, 16)
            .frame(height: Self.barHeight)
            .floatingGlass(Capsule())

            Spacer(minLength: 4)

            Button {
                page.exitSelection()
            } label: {
                Text(NSLocalizedString("Done", comment: "Exits multi-select mode"))
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Color(uiColor: FlowieTheme.accent))
                    .padding(.horizontal, 16)
                    .frame(height: Self.barHeight)
                    .floatingGlass(Capsule())
            }
            .buttonStyle(FloatingPressButtonStyle())
            .hoverEffect()
        }
    }

    @ViewBuilder
    private func leftCluster(history: PageHistory, canGoBack: Bool, canGoForward: Bool) -> some View {
        if leadingPane {
            HStack(spacing: 8) {
                if showsSidebarButton {
                    Button {
                        withAnimation(Motion.slideAnimation) { nav.sidebar.toggle() }
                    } label: {
                        Image(systemName: "sidebar.leading")
                            .font(.system(size: 17, weight: .medium))
                            .foregroundStyle(Color(uiColor: FlowieTheme.text))
                            .frame(width: Self.barHeight, height: Self.barHeight)
                            .floatingGlass(Circle())
                    }
                    .buttonStyle(FloatingPressButtonStyle())
                    .hoverEffect()
                    .accessibilityIdentifier("nav.sidebar")
                    .accessibilityLabel(NSLocalizedString("Show Sidebar", comment: "Opens the sidebar drawer"))
                }

                if !canGoBack && !canGoForward {
                    ZStack {
                        Color.clear
                            .frame(width: Self.barHeight, height: Self.barHeight)
                            .floatingGlass(Circle())
                        Button(action: {}) {
                            Image(systemName: "chevron.backward")
                                .font(.system(size: 17, weight: .semibold))
                                .offset(x: -1)
                                .foregroundStyle(Color(uiColor: FlowieTheme.text).opacity(0.35))
                                .frame(width: Self.barHeight, height: Self.barHeight)
                        }
                        .buttonStyle(.plain)
                        .disabled(true)
                        .accessibilityIdentifier("nav.back")
                        .accessibilityLabel(NSLocalizedString("Back", comment: "Goes back to the page before in the history"))
                    }
                } else {
                    Menu {
                        if !history.backList.isEmpty {
                            Section(NSLocalizedString("Back", comment: "Back history menu section")) {
                                ForEach(history.backList, id: \.entry.id) { item in
                                    Button(nav.title(item.entry.page), systemImage: HistorySymbols.symbol(item.entry.page)) {
                                        nav.go(to: item.position)
                                    }
                                }
                            }
                        }
                        if canGoForward {
                            Section(NSLocalizedString("Forward", comment: "Forward history menu section")) {
                                ForEach(history.forwardList, id: \.entry.id) { item in
                                    Button(nav.title(item.entry.page), systemImage: HistorySymbols.symbol(item.entry.page)) {
                                        nav.go(to: item.position)
                                    }
                                }
                            }
                        }
                    } label: {
                        Image(systemName: "chevron.backward")
                            .font(.system(size: 17, weight: .semibold))
                            .offset(x: -1)
                            .foregroundStyle(Color(uiColor: FlowieTheme.text).opacity(canGoBack ? 1 : 0.35))
                            .frame(width: Self.barHeight, height: Self.barHeight)
                            .floatingGlass(Circle())
                    } primaryAction: {
                        if canGoBack {
                            nav.back()
                        }
                    }
                    .hoverEffect()
                    .accessibilityIdentifier("nav.back")
                    .accessibilityLabel(NSLocalizedString("Back", comment: "Goes back to the page before in the history"))
                }
            }
        } else {
            Color.clear.frame(width: Self.barHeight, height: Self.barHeight)
        }
    }

    private var titleCapsule: some View {
        Menu {
            titleMenuItems
        } label: {
            HStack(spacing: 9) {
                ZStack {
                    Circle()
                        .fill(Color(uiColor: FlowieTheme.accentSoft))
                        .frame(width: 32, height: 32)
                    capsuleIcon
                }

                VStack(alignment: .leading, spacing: 1) {
                    Text(verbatim: pageTitle)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(Color(uiColor: FlowieTheme.text))
                        .lineLimit(1)

                    if let subtitle = parentSubtitle, !subtitle.isEmpty {
                        Text(verbatim: subtitle)
                            .font(.caption2)
                            .foregroundStyle(Color(uiColor: FlowieTheme.muted))
                            .lineLimit(1)
                    }
                }
            }
            .padding(.leading, 7)
            .padding(.trailing, 15)
            .frame(height: Self.barHeight)
            .frame(maxWidth: 260)
            .floatingGlass(Capsule())
        }
        .hoverEffect()
        .accessibilityIdentifier("nav.title")
        .accessibilityLabel(parentSubtitle.map { "\(pageTitle), \($0)" } ?? pageTitle)
    }

    @ViewBuilder
    private var capsuleIcon: some View {
        switch page.kind {
        case .home:
            Image(systemName: "house.fill")
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(Color(uiColor: FlowieTheme.accent))
        case .day(let day):
            Image(systemName: "sun.max.fill")
                .font(.system(size: 15, weight: .semibold))
                .foregroundStyle(Color(uiColor: day == LaunchMemory.today ? FlowieTheme.accent : FlowieTheme.date))
        case .bullet:
            Circle()
                .fill(Color(uiColor: FlowieTheme.accent))
                .frame(width: 9, height: 9)
        }
    }

    @ViewBuilder
    private var titleMenuItems: some View {
        switch page.kind {
        case .bullet:
            if let info = page.info {
                Button(NSLocalizedString("Home", comment: "Title of the outline's top page"), systemImage: "house") {
                    onReplacePage(.home, info.path.first?.id ?? info.id)
                }
                ForEach(Array(info.path.enumerated()), id: \.element.id) { index, crumb in
                    let label = crumb.text.isEmpty
                        ? NSLocalizedString("Untitled", comment: "Title of a page whose bullet has no text")
                        : crumb.text
                    let reveal = index + 1 < info.path.count ? info.path[index + 1].id : info.id
                    Button(label, systemImage: "smallcircle.filled.circle") {
                        onReplacePage(store.pageRef(bullet: crumb.id), reveal)
                    }
                }
            } else {
                Button(NSLocalizedString("Home", comment: "Title of the outline's top page"), systemImage: "house") {
                    onReplacePage(.home, nil)
                }
            }
        case .day(let day):
            if let info = page.info {
                Section {
                    Button(NSLocalizedString("Home", comment: "Title of the outline's top page"), systemImage: "house") {
                        onReplacePage(.home, info.path.first?.id ?? info.id)
                    }
                    ForEach(Array(info.path.enumerated()), id: \.element.id) { index, crumb in
                        let label = crumb.text.isEmpty
                            ? NSLocalizedString("Untitled", comment: "Title of a page whose bullet has no text")
                            : crumb.text
                        let reveal = index + 1 < info.path.count ? info.path[index + 1].id : info.id
                        Button(label, systemImage: "smallcircle.filled.circle") {
                            onReplacePage(store.pageRef(bullet: crumb.id), reveal)
                        }
                    }
                }
            } else {
                Section {
                    Button(NSLocalizedString("Home", comment: "Title of the outline's top page"), systemImage: "house") {
                        onReplacePage(.home, nil)
                    }
                }
            }
            Section {
                Button(NSLocalizedString("Previous Day", comment: "Journal toolbar button"), systemImage: "calendar.day.timeline.left") {
                    onReplacePage(.day(LaunchMemory.day(day, offset: -1)), nil)
                }
                Button(NSLocalizedString("Next Day", comment: "Journal toolbar button"), systemImage: "calendar.day.timeline.right") {
                    onReplacePage(.day(LaunchMemory.day(day, offset: 1)), nil)
                }
                if day != LaunchMemory.today {
                    Button(NSLocalizedString("Go to Today", comment: "Menu item"), systemImage: "sun.max") {
                        onReplacePage(.day(LaunchMemory.today), nil)
                    }
                }
                Button(NSLocalizedString("Choose Date…", comment: "Journal toolbar button to open calendar"), systemImage: "calendar") {
                    onChooseDate()
                }
            }
        case .home:
            Button(NSLocalizedString("Today", comment: "Title of today's journal page"), systemImage: "sun.max") {
                nav.openDestination(.day(LaunchMemory.today))
            }
            Button(NSLocalizedString("Choose Date…", comment: "Menu item to open the calendar date picker"), systemImage: "calendar") {
                onChooseDate()
            }
        }
    }

    private var rightCluster: some View {
        HStack(spacing: 8) {
            if leadingPane && showsSidebarButton {
                Color.clear.frame(width: Self.barHeight, height: Self.barHeight)
            }
            Button(action: onOpenPageMenu) {
                Image(systemName: "ellipsis")
                    .font(.system(size: 17, weight: .semibold))
                    .foregroundStyle(Color(uiColor: FlowieTheme.text))
                    .frame(width: Self.barHeight, height: Self.barHeight)
                    .floatingGlass(Circle())
            }
            .buttonStyle(FloatingPressButtonStyle())
            .hoverEffect()
            .accessibilityIdentifier("nav.more")
            .accessibilityLabel(NSLocalizedString("Page Menu", comment: "Opens the page options sheet"))
        }
    }
}

// MARK: - Custom Component 2: BottomNavigationPill

/// Window-level bottom navigation bar: 3-icon frosted pill (`Today | Up | Jump`) + standalone
/// `62×62pt` brand `+` button. Morphs in-place during multi-select so chrome never stacks.
struct BottomNavigationPill: View {
    @ObservedObject var store: OutlineStore
    @ObservedObject var nav: Navigation
    let focusedPage: PageModel?
    var safeAreaBottom: CGFloat = 0
    let onToday: () -> Void
    let onChooseDate: () -> Void
    let onUpLevel: () -> Void
    let onSelectAncestor: (PageRef, String?) -> Void
    let onJump: () -> Void
    let onCaptureTap: () -> Void
    let onCaptureLongPress: () -> Void
    let onBatchMoveTo: () -> Void
    let onBatchMirrorTo: () -> Void

    static let height: CGFloat = 62

    @StateObject private var suppressedTodayTap = Local(false)
    @StateObject private var suppressedCaptureTap = Local(false)
    @Environment(\.colorScheme) private var colorScheme
    @State private var themeRevision = FlowieTheme.revision

    private var activePageRef: PageRef {
        nav.focusedPageRef
    }

    private var isTodayActive: Bool {
        activePageRef == .day(LaunchMemory.today)
    }

    private var isAtRoot: Bool {
        activePageRef == .home
    }

    /// Ancestors ordered from immediate parent at top down to **Home at the bottom closest to the thumb**.
    private var thumbOrderedAncestors: [(title: String, symbol: String, target: PageRef, reveal: String?)] {
        let _ = store.revision
        switch activePageRef {
        case .home, .stars, .search:
            return []
        case .bullet(let id):
            guard let info = store.bullet(id) else {
                return [(NSLocalizedString("Home", comment: "Title of the outline's top page"), "house", .home, id)]
            }
            var items: [(String, String, PageRef, String?)] = []
            for (index, crumb) in info.path.enumerated().reversed() {
                let name = crumb.text.isEmpty
                    ? NSLocalizedString("Untitled", comment: "Title of a page whose bullet has no text")
                    : crumb.text
                let reveal = index + 1 < info.path.count ? info.path[index + 1].id : info.id
                items.append((name, "smallcircle.filled.circle", store.pageRef(bullet: crumb.id), reveal))
            }
            items.append((NSLocalizedString("Home", comment: "Title of the outline's top page"), "house", .home, info.path.first?.id ?? info.id))
            return items
        case .day(let day):
            if let dayID = (try? store.outline.journalDay(date: day)) ?? nil,
               let info = store.bullet(dayID) {
                var items: [(String, String, PageRef, String?)] = []
                for (index, crumb) in info.path.enumerated().reversed() {
                    let name = crumb.text.isEmpty
                        ? NSLocalizedString("Untitled", comment: "Title of a page whose bullet has no text")
                        : crumb.text
                    let reveal = index + 1 < info.path.count ? info.path[index + 1].id : info.id
                    items.append((name, "smallcircle.filled.circle", store.pageRef(bullet: crumb.id), reveal))
                }
                items.append((NSLocalizedString("Home", comment: "Title of the outline's top page"), "house", .home, info.path.first?.id ?? info.id))
                return items
            }
            return [(NSLocalizedString("Home", comment: "Title of the outline's top page"), "house", .home, nil)]
        }
    }

    var body: some View {
        let _ = themeRevision
        let globalEditing = store.isAnyPageEditing
        Group {
            if let selectingPage = focusedPage {
                ObservedBottomPill(
                    store: store,
                    nav: nav,
                    page: selectingPage,
                    defaultContent: { defaultPillRow },
                    selectionContent: { selectionPill(page: selectingPage) }
                )
            } else {
                defaultPillRow
                    .opacity(globalEditing ? 0 : 1)
                    .allowsHitTesting(!globalEditing)
                    .accessibilityHidden(globalEditing)
                    .animation(Motion.standardAnimation, value: globalEditing)
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: FlowieTheme.didChangeNotification)) { _ in
            themeRevision = FlowieTheme.revision
        }
    }

    private var threeIconPill: some View {
        HStack(spacing: 4) {
            todayButton
            upButton
            jumpButton
        }
        .padding(6)
        .frame(width: 248, height: Self.height)
        .floatingGlass(Capsule())
    }

    @ViewBuilder
    private var defaultPillRow: some View {
        let bottomPad = max(8, safeAreaBottom + 4)
        if nav.wide {
            ZStack {
                threeIconPill
                HStack {
                    Spacer(minLength: 0)
                    captureButton
                }
            }
            .padding(.horizontal, 24)
            .padding(.bottom, bottomPad)
        } else {
            HStack(spacing: 12) {
                threeIconPill
                captureButton
            }
            .padding(.horizontal, 16)
            .padding(.bottom, bottomPad)
        }
    }

    private var todayButton: some View {
        Button {
            if suppressedTodayTap.value {
                suppressedTodayTap.value = false
                return
            }
            onToday()
        } label: {
            pillSlot(
                symbol: isTodayActive ? "sun.max.fill" : "sun.max",
                active: isTodayActive
            )
        }
        .buttonStyle(FloatingPressButtonStyle())
        .simultaneousGesture(
            LongPressGesture(minimumDuration: 0.45).onEnded { _ in
                suppressedTodayTap.value = true
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                onChooseDate()
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) {
                    suppressedTodayTap.value = false
                }
            }
        )
        .hoverEffect()
        .accessibilityIdentifier("pill.today")
        .accessibilityLabel(NSLocalizedString("Today", comment: "Title of today's journal page"))
    }

    @ViewBuilder
    private var upButton: some View {
        let ancestors = thumbOrderedAncestors
        if isAtRoot || ancestors.isEmpty {
            Button {
                onUpLevel()
            } label: {
                pillSlot(symbol: isAtRoot ? "house.fill" : "arrow.up", active: isAtRoot)
            }
            .buttonStyle(FloatingPressButtonStyle())
            .hoverEffect()
            .accessibilityIdentifier("pill.up")
            .accessibilityLabel(NSLocalizedString("Up a Level", comment: "Bottom pill button: zoom out one level"))
            .accessibilityValue(isAtRoot ? NSLocalizedString("Home", comment: "Title of the outline's top page") : "")
        } else {
            Menu {
                ForEach(Array(ancestors.enumerated()), id: \.offset) { _, item in
                    Button(item.title, systemImage: item.symbol) {
                        onSelectAncestor(item.target, item.reveal)
                    }
                }
            } label: {
                pillSlot(symbol: "arrow.up", active: false)
            } primaryAction: {
                onUpLevel()
            }
            .hoverEffect()
            .accessibilityIdentifier("pill.up")
            .accessibilityLabel(NSLocalizedString("Up a Level", comment: "Bottom pill button: zoom out one level"))
        }
    }

    private var jumpButton: some View {
        Button(action: onJump) {
            pillSlot(symbol: "magnifyingglass", active: false)
        }
        .buttonStyle(FloatingPressButtonStyle())
        .hoverEffect()
        .accessibilityIdentifier("pill.jump")
        .accessibilityLabel(NSLocalizedString("Jump", comment: "Bottom pill button: opens Jump and Command Palette"))
    }

    private func pillSlot(symbol: String, active: Bool) -> some View {
        Image(systemName: symbol)
            .font(.system(size: 20, weight: active ? .semibold : .medium))
            .foregroundStyle(active ? Color(uiColor: FlowieTheme.accent) : Color(uiColor: FlowieTheme.muted))
            .frame(maxWidth: .infinity)
            .frame(height: 50)
            .background {
                if active {
                    Capsule().fill(Color(uiColor: FlowieTheme.accentSoft))
                }
            }
            .contentShape(Capsule())
    }

    private var captureButton: some View {
        Button {
            if suppressedCaptureTap.value {
                suppressedCaptureTap.value = false
                return
            }
            onCaptureTap()
        } label: {
            Image(systemName: "plus")
                .font(.system(size: 24, weight: .semibold))
                .foregroundStyle(Color(uiColor: FlowieTheme.onAccent))
                .frame(width: Self.height, height: Self.height)
                .background(Circle().fill(Color(uiColor: FlowieTheme.accent)))
                .overlay {
                    if colorScheme == .dark {
                        Circle().strokeBorder(Color(uiColor: FlowieTheme.stroke), lineWidth: 1)
                    }
                }
                .shadow(
                    color: colorScheme == .dark ? .clear : Color(uiColor: FlowieTheme.accent).opacity(0.35),
                    radius: colorScheme == .dark ? 0 : 12,
                    x: 0,
                    y: colorScheme == .dark ? 0 : 6
                )
        }
        .buttonStyle(FloatingPressButtonStyle())
        .simultaneousGesture(
            LongPressGesture(minimumDuration: 0.45).onEnded { _ in
                suppressedCaptureTap.value = true
                UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                onCaptureLongPress()
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) {
                    suppressedCaptureTap.value = false
                }
            }
        )
        .hoverEffect()
        .accessibilityIdentifier("pill.capture")
        .accessibilityLabel(NSLocalizedString("New Bullet", comment: "Bottom capture button"))
    }

    /// In-place morph for multi-select: `[Complete | Indent | Outdent | Move To… | More | Delete]`.
    private func selectionPill(page: PageModel) -> some View {
        let empty = page.selectedIDs.isEmpty
        return HStack(spacing: 4) {
            batchButton(NSLocalizedString("Complete", comment: "Batch action"), "checkmark.circle", disabled: empty) {
                page.completeSelected()
            }
            batchButton(NSLocalizedString("Indent", comment: "Batch action"), "increase.indent", disabled: empty) {
                page.indentSelected()
            }
            batchButton(NSLocalizedString("Outdent", comment: "Batch action"), "decrease.indent", disabled: empty) {
                page.outdentSelected()
            }
            batchButton(NSLocalizedString("Move To…", comment: "Batch action"), "arrow.turn.down.right", disabled: empty, action: onBatchMoveTo)

            Menu {
                Button(NSLocalizedString("Move Up", comment: "Batch action"), systemImage: "arrow.up") {
                    page.moveUpSelected()
                }
                Button(NSLocalizedString("Move Down", comment: "Batch action"), systemImage: "arrow.down") {
                    page.moveDownSelected()
                }
                Button(NSLocalizedString("Duplicate", comment: "Batch action"), systemImage: "plus.square.on.square") {
                    page.duplicateSelected()
                }
                Button(NSLocalizedString("Mirror To…", comment: "Batch action"), systemImage: "square.on.square", action: onBatchMirrorTo)
                Menu(NSLocalizedString("Block Type", comment: "Batch submenu for block kinds"), systemImage: "square.grid.2x2") {
                    ForEach(BlockKindOption.allCases, id: \.self) { opt in
                        Button(opt.title, systemImage: opt.symbol) {
                            page.setKindSelected(opt.rawValue)
                        }
                    }
                }
                Menu(NSLocalizedString("Text Color", comment: "Batch submenu for semantic text colors"), systemImage: "paintpalette") {
                    ForEach(Array(TextColorOption.allCases.enumerated()), id: \.offset) { _, opt in
                        Button {
                            page.setColorSelected(opt.colorIndex)
                        } label: {
                            if let swatch = opt.swatchImage {
                                Label { Text(opt.title) } icon: { Image(uiImage: swatch) }
                            } else {
                                Label(opt.title, systemImage: "circle.slash")
                            }
                        }
                    }
                }
            } label: {
                Image(systemName: "ellipsis.circle")
                    .font(.system(size: 18, weight: .medium))
                    .foregroundStyle(empty ? Color(uiColor: FlowieTheme.faint) : Color(uiColor: FlowieTheme.text))
                    .frame(maxWidth: .infinity)
                    .frame(height: 50)
                    .contentShape(Rectangle())
            }
            .disabled(empty)
            .hoverEffect()
            .accessibilityLabel(NSLocalizedString("More Actions", comment: "Batch actions overflow menu"))

            Button(role: .destructive) {
                page.deleteSelected()
            } label: {
                Image(systemName: "trash")
                    .font(.system(size: 18, weight: .medium))
                    .foregroundStyle(empty ? Color(uiColor: FlowieTheme.faint) : Color(uiColor: FlowieTheme.danger))
                    .frame(maxWidth: .infinity)
                    .frame(height: 50)
                    .contentShape(Rectangle())
            }
            .buttonStyle(FloatingPressButtonStyle())
            .disabled(empty)
            .hoverEffect()
            .accessibilityLabel(NSLocalizedString("Delete", comment: "Batch delete action"))
        }
        .padding(.horizontal, 10)
        .frame(maxWidth: 380, minHeight: Self.height, maxHeight: Self.height)
        .floatingGlass(Capsule())
        .padding(.horizontal, 16)
        .padding(.bottom, max(8, safeAreaBottom + 4))
    }

    private func batchButton(_ label: String, _ symbol: String, disabled: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: 18, weight: .medium))
                .foregroundStyle(disabled ? Color(uiColor: FlowieTheme.faint) : Color(uiColor: FlowieTheme.text))
                .frame(maxWidth: .infinity)
                .frame(height: 50)
                .contentShape(Rectangle())
        }
        .buttonStyle(FloatingPressButtonStyle())
        .disabled(disabled)
        .hoverEffect()
        .accessibilityLabel(label)
    }
}

private struct ObservedBottomPill<DefaultContent: View, SelectionContent: View>: View {
    @ObservedObject var store: OutlineStore
    @ObservedObject var nav: Navigation
    @ObservedObject var page: PageModel
    @ViewBuilder let defaultContent: () -> DefaultContent
    @ViewBuilder let selectionContent: () -> SelectionContent

    var body: some View {
        let yields = page.isEditing || store.isAnyPageEditing
        Group {
            if page.isSelecting {
                selectionContent()
            } else {
                defaultContent()
                    .opacity(yields ? 0 : 1)
                    .allowsHitTesting(!yields)
                    .accessibilityHidden(yields)
            }
        }
        .animation(Motion.standardAnimation, value: yields)
        .animation(Motion.standardAnimation, value: page.isSelecting)
    }
}

// MARK: - Standard System Sheets Styled with FlowieTheme

enum HistorySymbols {
    static func symbol(_ page: PageRef) -> String {
        switch page {
        case .home: return "house"
        case .bullet: return "smallcircle.filled.circle"
        case .day: return "sun.max"
        case .stars: return "star"
        case .search: return "magnifyingglass"
        }
    }
}

/// Page options sheet (`⋯`), built on standard SwiftUI `NavigationStack` + `List` + `Picker` + `Toggle`.
struct PageMenuSheet: View {
    @ObservedObject var store: OutlineStore
    @ObservedObject var page: PageModel
    @ObservedObject var nav: Navigation
    let pageTitle: String
    let onMovePage: () -> Void
    let onEditNote: () -> Void
    let onImport: () -> Void
    let onExport: () -> Void
    let onRecentlyDeleted: () -> Void
    let onSettings: () -> Void
    let onClose: () -> Void

    @AppStorage("compactDensity") private var compactDensity = false
    @State private var themeRevision = FlowieTheme.revision

    private var foldBinding: Binding<PageFoldDepth> {
        Binding(
            get: { page.effectiveFoldDepth },
            set: { page.setFoldDepth($0) }
        )
    }

    var body: some View {
        let _ = store.revision
        let _ = themeRevision
        NavigationStack {
            List {
                Section(NSLocalizedString("Fold Level", comment: "Page menu section for fold depth")) {
                    Picker(NSLocalizedString("Fold Level", comment: "Page menu section for fold depth"), selection: foldBinding) {
                        ForEach(PageFoldDepth.allCases, id: \.self) { depth in
                            Text(depth.segmentLabel).tag(depth)
                        }
                    }
                    .pickerStyle(.segmented)
                    .disabled(!page.canFold || page.isUnmadeDay)
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))
                }

                Section(NSLocalizedString("View Options", comment: "Page menu section for display toggles")) {
                    Toggle(isOn: Binding(
                        get: { store.hideCompleted },
                        set: { store.setHideCompleted($0) }
                    )) {
                        Label(NSLocalizedString("Hide Completed", comment: "Menu item"), systemImage: "checklist")
                    }
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))

                    Toggle(isOn: Binding(
                        get: { compactDensity },
                        set: { value in
                            compactDensity = value
                            store.setCompactDensity(value)
                        }
                    )) {
                        Label(NSLocalizedString("Compact Density", comment: "Page menu toggle for tighter row spacing"), systemImage: "rectangle.compress.vertical")
                    }
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))

                    Toggle(isOn: Binding(
                        get: { store.readingMode },
                        set: { store.setReadingMode($0) }
                    )) {
                        Label(NSLocalizedString("Reading Mode", comment: "Page menu toggle: nothing can be edited while on"), systemImage: "book")
                    }
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))

                    if nav.canSplit {
                        Toggle(isOn: Binding(
                            get: { !nav.singlePane },
                            set: { two in withAnimation(Motion.slideAnimation) { nav.singlePane = !two } }
                        )) {
                            Label(NSLocalizedString("Two Panes", comment: "Page menu toggle: the page before shows beside the current one (iPad landscape)"), systemImage: "rectangle.split.2x1")
                        }
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    }
                }

                Section(NSLocalizedString("Current Page", comment: "Page menu section for actions on the current page")) {
                    if let info = page.info {
                        Button {
                            store.setStarred(info.id, !info.starred)
                        } label: {
                            Label(
                                info.starred ? NSLocalizedString("Unstar", comment: "Menu item") : NSLocalizedString("Star", comment: "Menu item"),
                                systemImage: info.starred ? "star.fill" : "star"
                            )
                        }
                        .foregroundStyle(Color(uiColor: info.starred ? FlowieTheme.accent : FlowieTheme.text))
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    }

                    if let rootID = page.root {
                        Button {
                            if let link = store.link(rootID) {
                                UIPasteboard.general.string = link
                                store.showNotice(NSLocalizedString("Copied Link", comment: "Confirmation banner after copying a page link"))
                            }
                            onClose()
                        } label: {
                            Label(NSLocalizedString("Copy Link", comment: "Menu item"), systemImage: "link")
                        }
                        .foregroundStyle(Color(uiColor: FlowieTheme.text))
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    }

                    if case .bullet = page.kind, page.root != nil, !store.readingMode {
                        Button {
                            onClose()
                            onMovePage()
                        } label: {
                            Label(NSLocalizedString("Move To…", comment: "Menu item"), systemImage: "arrow.turn.down.right")
                        }
                        .foregroundStyle(Color(uiColor: FlowieTheme.text))
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    }

                    if page.kind != .home {
                        Button {
                            onClose()
                            onEditNote()
                        } label: {
                            Label(NSLocalizedString("Note", comment: "Menu item and title of the sheet with a bullet's note"), systemImage: "note.text")
                        }
                        .foregroundStyle(Color(uiColor: FlowieTheme.text))
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    }

                    if !store.readingMode && !page.rows.isEmpty {
                        Button {
                            onClose()
                            page.enterSelection()
                        } label: {
                            Label(NSLocalizedString("Select Bullets", comment: "Page menu item: enter multi-select mode"), systemImage: "checkmark.circle")
                        }
                        .foregroundStyle(Color(uiColor: FlowieTheme.text))
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    }

                    if !store.readingMode {
                        Button {
                            onClose()
                            onImport()
                        } label: {
                            Label(NSLocalizedString("Import…", comment: "Page menu item: import Markdown, Plain Text, OPML, or Flowie package"), systemImage: "square.and.arrow.down")
                        }
                        .foregroundStyle(Color(uiColor: FlowieTheme.text))
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    }

                    Button {
                        onClose()
                        onExport()
                    } label: {
                        Label(NSLocalizedString("Export…", comment: "Page menu item: export or share current page or outline"), systemImage: "square.and.arrow.up")
                    }
                    .foregroundStyle(Color(uiColor: FlowieTheme.text))
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))
                }

                Section {
                    Button {
                        onClose()
                        onRecentlyDeleted()
                    } label: {
                        Label(NSLocalizedString("Recently Deleted", comment: "Settings row"), systemImage: "trash")
                    }
                    .foregroundStyle(Color(uiColor: FlowieTheme.text))
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))

                    Button {
                        onClose()
                        onSettings()
                    } label: {
                        Label(NSLocalizedString("Settings", comment: "Opens the settings sheet"), systemImage: "gearshape")
                    }
                    .foregroundStyle(Color(uiColor: FlowieTheme.text))
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))
                }
            }
            .scrollContentBackground(.hidden)
            .background(Color(uiColor: FlowieTheme.bg).ignoresSafeArea())
            .navigationTitle(pageTitle)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(NSLocalizedString("Done", comment: "Closes a sheet"), systemImage: "xmark", action: onClose)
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

/// Quick capture card (`+` on non-Today pages, or external capture while browsing another page).
/// Appends to Today's journal by default without leaving the current page, or to Current Page.
struct CaptureSheet: View {
    enum Destination: Equatable {
        case today
        case currentPage
    }

    @ObservedObject var store: OutlineStore
    let currentPage: PageModel?
    let currentPageTitle: String
    let onClose: () -> Void

    @StateObject private var destination = Local<Destination>(.today)
    @StateObject private var text = Local("")
    @FocusState private var fieldFocused: Bool
    @State private var themeRevision = FlowieTheme.revision

    private var canTargetCurrentPage: Bool {
        guard let currentPage else { return false }
        return currentPage.kind != .day(LaunchMemory.today)
    }

    private var destinationName: String {
        switch destination.value {
        case .today:
            return NSLocalizedString("Today", comment: "Title of today's journal page")
        case .currentPage:
            return currentPageTitle
        }
    }

    private var canSave: Bool {
        !text.value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func save() {
        let trimmed = text.value.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        store.setReadingMode(false)
        switch destination.value {
        case .today:
            do {
                if try store.appendToToday(trimmed) {
                    store.showNotice(NSLocalizedString("Added to Today", comment: "Confirmation banner after quick capture to Today"))
                }
            } catch {
                store.problem = String(describing: error)
            }
        case .currentPage:
            if currentPage?.appendLines(trimmed) == true {
                store.showNotice(String(
                    format: NSLocalizedString("Added to “%@”", comment: "Confirmation banner after quick capture to current page"),
                    currentPageTitle
                ))
            }
        }
        onClose()
    }

    var body: some View {
        let _ = themeRevision
        NavigationStack {
            VStack(alignment: .leading, spacing: 14) {
                HStack {
                    if canTargetCurrentPage {
                        Menu {
                            Button {
                                destination.value = .today
                            } label: {
                                Label(
                                    NSLocalizedString("Today", comment: "Title of today's journal page"),
                                    systemImage: destination.value == .today ? "checkmark" : "sun.max"
                                )
                            }
                            Button {
                                destination.value = .currentPage
                            } label: {
                                Label(
                                    currentPageTitle,
                                    systemImage: destination.value == .currentPage ? "checkmark" : "doc.text"
                                )
                            }
                        } label: {
                            destinationChip(showsChevron: true)
                        }
                        .accessibilityIdentifier("capture.destination")
                    } else {
                        destinationChip(showsChevron: false)
                    }
                    Spacer()
                }

                HStack(alignment: .bottom, spacing: 10) {
                    TextField(
                        NSLocalizedString("Write a thought…", comment: "Placeholder in quick capture sheet"),
                        text: $text.value,
                        axis: .vertical
                    )
                    .lineLimit(2...4)
                    .scrollBounceBehavior(.basedOnSize)
                    .focused($fieldFocused)
                    .font(.body)
                    .foregroundStyle(Color(uiColor: FlowieTheme.text))
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)
                    .background(
                        RoundedRectangle(cornerRadius: 22, style: .continuous)
                            .fill(Color(uiColor: FlowieTheme.surface))
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 22, style: .continuous)
                            .strokeBorder(Color(uiColor: FlowieTheme.stroke), lineWidth: 1)
                    )
                    .accessibilityIdentifier("capture.field")

                    Button(action: save) {
                        Image(systemName: "arrow.up")
                            .font(.system(size: 18, weight: .bold))
                            .foregroundStyle(Color(uiColor: canSave ? FlowieTheme.onAccent : FlowieTheme.bg))
                            .frame(width: 48, height: 48)
                            .background(
                                Circle().fill(canSave ? Color(uiColor: FlowieTheme.accent) : Color(uiColor: FlowieTheme.faint))
                            )
                    }
                    .buttonStyle(FloatingPressButtonStyle())
                    .disabled(!canSave)
                    .accessibilityIdentifier("capture.save")
                    .accessibilityLabel(NSLocalizedString("Add", comment: "Quick capture submit button"))
                }

                Spacer(minLength: 0)
            }
            .padding(.horizontal, 20)
            .padding(.top, 8)
            .background(Color(uiColor: FlowieTheme.bg).ignoresSafeArea())
            .navigationTitle(NSLocalizedString("New Bullet", comment: "Title of the quick capture sheet"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(NSLocalizedString("Cancel", comment: "Closes a sheet"), systemImage: "xmark", action: onClose)
                }
            }
            .onAppear {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) {
                    fieldFocused = true
                }
            }
        }
        .tint(Color(uiColor: FlowieTheme.accent))
        .presentationDetents([.height(260), .medium, .large])
        .presentationDragIndicator(.visible)
        .presentationCornerRadius(FlowieTheme.sheetCornerRadius)
        .presentationBackground(Color(uiColor: FlowieTheme.bg))
        .onReceive(NotificationCenter.default.publisher(for: FlowieTheme.didChangeNotification)) { _ in
            themeRevision = FlowieTheme.revision
        }
    }

    private func destinationChip(showsChevron: Bool) -> some View {
        HStack(spacing: 6) {
            Image(systemName: destination.value == .today ? "sun.max.fill" : "circle.fill")
                .font(.system(size: destination.value == .today ? 13 : 8, weight: .semibold))
            Text(String(
                format: NSLocalizedString("Record to: %@", comment: "Quick capture target capsule"),
                destinationName
            ))
            .lineLimit(1)
            if showsChevron {
                Image(systemName: "chevron.down")
                    .font(.system(size: 11, weight: .bold))
            }
        }
        .font(.footnote.weight(.semibold))
        .foregroundStyle(Color(uiColor: FlowieTheme.accent))
        .padding(.horizontal, 12)
        .frame(height: 32)
        .background(Capsule().fill(Color(uiColor: FlowieTheme.accentSoft)))
    }
}
#endif
