import Foundation
import FlowieFFI
import FlowieInbox

/// The open outline, as the app's pages and lists share it: sync, stars, search, Recently
/// Deleted and the Hide Completed setting. Each page shown has its own `PageModel`; an edit on
/// one page reaches the others through here. Every read and write goes through flowie-ffi;
/// nothing is kept or merged here.
@MainActor
public final class OutlineStore: ObservableObject {
    public let outline: Outline
    @Published public private(set) var syncStatus: SyncStatus = .off
    /// Sync through iCloud (CloudSyncing.swift).
    @Published public internal(set) var iCloud: ICloudStatus = .off
    /// A new install fetching the outline from iCloud for the first time.
    @Published public internal(set) var fetchingFirst = false
    /// The running `CloudController` (iOS 17 and macOS 14 only, so kept untyped), and where
    /// its state is kept.
    var cloud: AnyObject?
    var cloudStateURL: URL?
    /// The last edit that failed, to show.
    @Published public var problem: String?
    /// Transient confirmation banner message (e.g. after importing bullets or updating a package).
    @Published public var notice: String?
    /// A `.flowie` share package inspected and waiting for user confirmation in `PackageImportSheet`.
    @Published public var pendingPackageImport: PendingPackageImport?
    private var lastOpenedPackageURL: (url: URL, time: Date)?
    /// Whether pages leave out completed rows (this device's setting, as on the desktop).
    @Published public private(set) var hideCompleted: Bool
    /// Reading mode: nothing on the pages can be edited (rows don't take the caret, menus leave
    /// out what edits), while links, zooming in, folding and stars still work. This device's
    /// view setting for the whole app, kept across launches; a capture turns it off.
    @Published public private(set) var readingMode: Bool
    /// Compact density (`15pt / 21pt` vs `17pt / 26pt` default, scaled with Dynamic Type).
    @Published public private(set) var compactDensity: Bool
    /// Formula typography is a device-local appearance preference, never outline data.
    @Published public private(set) var mathFontChoice: MathFontChoice
    /// Recently visited pages (most recent first, deduplicated, capped at `recentLimit`).
    @Published public private(set) var recentPages: [PageRef]
    public static let recentLimit = 12
    /// Which buttons stay in a page's top-right toolbar besides its "…" menu, in priority order
    /// (highest first), kept on this device ("…" → Customize Toolbar…). Only Fold is on by default.
    @Published public private(set) var toolbarActions: [ToolbarAction]
    /// Buttons kept only in the "…" menu (below the divider in Customize Toolbar…), in order.
    @Published public private(set) var toolbarMenuActions: [ToolbarAction]
    /// Where `readingMode` and `toolbarActions` are stored (swapped in tests).
    public static var defaults: UserDefaults = .standard
    /// Whether Home shows "Tap a bullet to open it" under its rows: only for an outline made
    /// on this device that nothing synced into. It goes for good once anything is edited here,
    /// sync (iCloud or a self-hosted server) brings changes, or a bullet is opened.
    @Published public private(set) var showsHomeHint: Bool
    /// Goes up with every change, so lists (stars, search results, Recently Deleted) read again.
    @Published public private(set) var revision = 0
    /// Whether any mounted `PageModel` is actively editing a bullet or page title.
    @Published public private(set) var isAnyPageEditing = false
    /// The pages alive now (weakly held).
    private let pages = NSHashTable<PageModel>.weakObjects()
    /// The last capture asked for (quick action, Control Center, Action Button): today's
    /// journal with the caret on a row. The shell shows the day;
    /// the page showing it puts the caret there once (`takeCapture`).
    @Published public private(set) var capture: JournalCapture?
    private var captureTaken = true
    /// The last page asked for from outside the window (the Open Page and Search intents,
    /// Spotlight, Handoff): the shell shows it.
    @Published public private(set) var opening: OpenRequest?
    private var openingTaken = true

    public init(outline: Outline) {
        self.outline = outline
        hideCompleted = outline.hideCompleted()
        readingMode = Self.defaults.bool(forKey: Self.readingModeKey)
        compactDensity = Self.defaults.bool(forKey: Self.compactDensityKey)
        mathFontChoice = mathFontChoiceFromId(id: Self.defaults.string(forKey: Self.mathFontChoiceKey) ?? "")
        if let data = Self.defaults.data(forKey: Self.recentPagesKey),
           let decoded = try? JSONDecoder().decode([PageRef].self, from: data) {
            recentPages = Array(decoded.prefix(Self.recentLimit))
        } else {
            recentPages = []
        }
        let pinned: [ToolbarAction]
        if let saved = Self.defaults.stringArray(forKey: Self.toolbarActionsKey) {
            var seen = Set<ToolbarAction>()
            pinned = saved.compactMap(ToolbarAction.init(rawValue:)).filter { seen.insert($0).inserted }
        } else {
            pinned = ToolbarAction.defaults
        }
        toolbarActions = pinned
        let savedMenu = Self.defaults.stringArray(forKey: Self.toolbarMenuActionsKey)?.compactMap(ToolbarAction.init(rawValue:)) ?? []
        var seen = Set(pinned)
        let validSavedMenu = savedMenu.filter { seen.insert($0).inserted }
        let remaining = ToolbarAction.sheetOrder.filter { seen.insert($0).inserted }
        toolbarMenuActions = validSavedMenu + remaining
        showsHomeHint = !LaunchMemory.homeHintGone
    }

    /// Hide Home's hint for new users, for good.
    func retireHomeHint() {
        guard showsHomeHint else { return }
        LaunchMemory.homeHintGone = true
        showsHomeHint = false
    }

    /// Sync brought changes: pages read them, and Home's hint for new users goes.
    func syncedIn() {
        retireHomeHint()
        reloadAll()
    }

    static let readingModeKey = "readingMode"
    static let compactDensityKey = "compactDensity"
    static let mathFontChoiceKey = "mathFontChoice"
    static let recentPagesKey = "recentPages"
    static let toolbarActionsKey = "toolbarActions"
    static let toolbarMenuActionsKey = "toolbarMenuActions"

    /// The outline in the database at `url` (made if it isn't there).
    public static func open(databaseAt url: URL) throws -> OutlineStore {
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        return OutlineStore(outline: try Outline.open(db: url.path))
    }

    /// A page to show.
    public func page(_ kind: PageKind) -> PageModel {
        let page = PageModel(store: self, kind: kind)
        pages.add(page)
        return page
    }

    /// An edit on `source` changed the outline: the other pages take what it changed (pages not
    /// on screen read it when they come back), and lists read again. `writes`: false for a
    /// view change (folding).
    func edited(_ outcome: EditOutcome, from source: PageModel?, writes: Bool = true) {
        if writes {
            retireHomeHint()
        }
        for page in pages.allObjects where page !== source {
            page.take(outcome)
        }
        revision += 1
        if outline.pumpSync() {
            syncedIn()
        }
        queueForICloud()
    }

    /// Seed the concise iOS onboarding tutorial on Home once for a brand-new database.
    @discardableResult
    public func seedTutorialIfNeeded(locale: String? = nil) -> String? {
        guard outline.shouldSeedTutorial() else { return nil }
        let id = outline.insertTutorial(text: FlowieTutorial.source(locale: locale), icon: nil, seed: true)
        reloadAll()
        return id
    }

    /// Append a fresh copy of the iOS tutorial at the end of Home as one undo step.
    @discardableResult
    public func openTutorial(locale: String? = nil) -> String? {
        guard !readingMode else { return nil }
        finishEditing()
        let id = outline.insertTutorial(text: FlowieTutorial.source(locale: locale), icon: nil, seed: false)
        edited(EditOutcome(changedIds: [], structureChanged: true, focus: nil), from: nil)
        return id
    }

    /// Every page reads its rows again (sync brought changes, or a setting changed).
    public func reloadAll() {
        for page in pages.allObjects {
            page.take(EditOutcome(changedIds: [], structureChanged: true, focus: nil))
        }
        syncStatus = outline.syncStatus()
        revision += 1
    }

    // MARK: Capture and leaving

    /// End typing on every page: text still being composed, and an open note, are saved; the
    /// keyboard goes; and other devices' changes held for the row being typed in are applied.
    public func finishEditing() {
        for page in pages.allObjects {
            page.finishEditor?()
        }
        try? outline.setEditing(id: nil)
        refreshAnyPageEditing()
    }

    func refreshAnyPageEditing() {
        let any = pages.allObjects.contains { $0.isEditing }
        if isAnyPageEditing != any {
            isAnyPageEditing = any
        }
    }

    /// Save everything so far (before the app may be ended, and after a write without the UI).
    public func flush() throws {
        try outline.flush()
    }

    /// "Add to Today's Journal" (Shortcuts, Siri): `text` at the end of today's journal, one
    /// bullet a line, and saved before returning. A row being typed in stays. Pages showing the
    /// day read it. False when `text` is blank (nothing changed). Reading mode stays as it is:
    /// asked for explicitly, this writes past it, and no row takes the caret.
    @discardableResult
    public func appendToToday(_ text: String) throws -> Bool {
        let outcome = try outline.journalAppend(date: LaunchMemory.today, text: text)
        guard outcome.focus != nil else { return false }
        edited(EditOutcome(changedIds: outcome.changedIds, structureChanged: outcome.structureChanged, focus: nil), from: nil)
        try outline.flush()
        return true
    }

    /// The share extension's shares waiting in `inbox`, each added to the end of the journal
    /// page of the day it was shared, oldest first, each one undo
    /// step. A file is deleted only once the outline has its share saved; a share already in
    /// the outline (its file outlived the save, say the app was ended between the two) adds
    /// nothing, as the outline knows it by its id. A row being typed in stays, as with
    /// `appendToToday`. Returns how many shares were added.
    @discardableResult
    public func importShares(from inbox: ShareInbox) throws -> Int {
        let items = inbox.pending()
        guard !items.isEmpty else { return 0 }
        var added = 0
        for item in items {
            let outcome = try outline.journalShare(date: item.journalDay, key: item.id, text: item.text, url: item.url ?? "")
            if outcome.focus != nil {
                edited(EditOutcome(changedIds: outcome.changedIds, structureChanged: outcome.structureChanged, focus: nil), from: nil)
                added += 1
            }
        }
        try outline.flush()
        for item in items {
            try inbox.remove(item)
        }
        return added
    }

    /// The capture entries: today's journal with the caret on its empty last row, made only
    /// when there isn't one (so two devices don't each add one). The user asked to write:
    /// reading mode turns off.
    public func captureToday() throws {
        try captureToday(typed: "")
    }

    /// A capture with `typed` already in its row and the caret after it (debug builds'
    /// screenshots, `ScreenshotArguments`).
    func captureToday(typed: String) throws {
        setReadingMode(false)
        finishEditing()
        let day = LaunchMemory.today
        var outcome = try outline.journalCapture(date: day)
        guard let focus = outcome.focus else {
            edited(EditOutcome(changedIds: outcome.changedIds, structureChanged: outcome.structureChanged, focus: nil), from: nil)
            return
        }
        if !typed.isEmpty {
            outcome.changedIds += try outline.setText(id: focus.id, text: typed).changedIds
        }
        edited(EditOutcome(changedIds: outcome.changedIds, structureChanged: outcome.structureChanged, focus: nil), from: nil)
        captureTaken = false
        capture = JournalCapture(day: day, row: focus.id, caret: typed.utf16.count, serial: (capture?.serial ?? 0) + 1)
        for page in pages.allObjects {
            page.onCapture?()
        }
    }

    /// The caret for a capture not yet shown, when `page` shows its row; taking it clears it.
    func takeCapture(on page: PageModel) -> Focus? {
        guard !captureTaken, let capture, page.kind == .day(capture.day), page.rows.contains(where: { $0.id == capture.row }) else {
            return nil
        }
        captureTaken = true
        return Focus(id: capture.row, start: capture.caret, end: capture.caret)
    }

    /// Mark a pending capture as handled by `CaptureSheet` so `Today` won't steal focus later.
    func consumePendingCapture() -> JournalCapture? {
        guard !captureTaken, let capture else { return nil }
        captureTaken = true
        return capture
    }

    // MARK: Opening from outside

    /// Show `page` in the window, as a new page of its history (the Open Page and Search
    /// intents, Spotlight, Handoff).
    public func show(_ page: PageRef) {
        openingTaken = false
        opening = OpenRequest(page: page, serial: (opening?.serial ?? 0) + 1)
    }

    /// The page asked for and not yet shown; taking it clears it.
    func takeOpening() -> PageRef? {
        guard !openingTaken, let opening else { return nil }
        openingTaken = true
        return opening.page
    }

    /// The page of bullet `id`: a journal page opens as its day.
    public func pageRef(bullet id: String) -> PageRef {
        outline.journalDate(id: id).map { .day($0) } ?? .bullet(id)
    }

    // MARK: Settings and lists

    /// Turn reading mode on or off. Turning it on ends typing first (the keyboard goes).
    public func setReadingMode(_ on: Bool) {
        guard on != readingMode else { return }
        if on {
            finishEditing()
            for page in pages.allObjects where page.isSelecting {
                page.exitSelection()
            }
        }
        readingMode = on
        Self.defaults.set(on, forKey: Self.readingModeKey)
    }

    /// Choose a math font for every renderer on this device without changing stored LaTeX.
    public func setMathFontChoice(_ choice: MathFontChoice) {
        guard mathFontChoice != choice else { return }
        mathFontChoice = choice
        Self.defaults.set(mathFontChoiceId(choice: choice), forKey: Self.mathFontChoiceKey)
    }

    /// Turn compact density on or off (`15pt / 21pt` vs `17pt / 26pt` default).
    public func setCompactDensity(_ on: Bool) {
        guard on != compactDensity else { return }
        compactDensity = on
        Self.defaults.set(on, forKey: Self.compactDensityKey)
    }

    /// Sync `compactDensity` from `UserDefaults` when `@AppStorage("compactDensity")` updates it.
    public func syncCompactDensityFromDefaults() {
        let current = Self.defaults.bool(forKey: Self.compactDensityKey)
        if current != compactDensity {
            compactDensity = current
        }
    }

    /// Record a visited page in `recentPages` (deduplicated, capped at `recentLimit`, excluding
    /// Home, Today, Stars, and Search).
    public func recordRecent(_ page: PageRef) {
        let normalized: PageRef
        switch page {
        case .bullet(let id):
            guard bullet(id) != nil else { return }
            normalized = pageRef(bullet: id)
            if normalized == .day(LaunchMemory.today) { return }
        case .day(let day):
            guard day != LaunchMemory.today else { return }
            normalized = .day(day)
        case .home, .stars, .search:
            return
        }
        var updated = recentPages.filter { $0 != normalized }
        updated.insert(normalized, at: 0)
        if updated.count > Self.recentLimit {
            updated = Array(updated.prefix(Self.recentLimit))
        }
        guard updated != recentPages else { return }
        recentPages = updated
        if let data = try? JSONEncoder().encode(updated) {
            Self.defaults.set(data, forKey: Self.recentPagesKey)
        }
    }

    /// Valid recent pages whose bullets still exist, optionally leaving out currently starred pages.
    public func validRecentPages(excludingStarred: Bool = false) -> [PageRef] {
        let starredIDs = excludingStarred ? Set(starred().map(\.id)) : []
        let today = LaunchMemory.today
        return recentPages.filter { ref in
            switch ref {
            case .bullet(let id):
                if excludingStarred && starredIDs.contains(id) { return false }
                return bullet(id) != nil
            case .day(let day):
                return day != today
            case .home, .stars, .search:
                return false
            }
        }
    }

    /// Whether the user has changed the toolbar actions or their order from the default.
    public var isToolbarCustomized: Bool {
        toolbarActions != ToolbarAction.defaults || toolbarMenuActions != ToolbarAction.defaultMenuOrder
    }

    /// Show or hide `action` in a page's top-right toolbar ("…" → Customize Toolbar…).
    public func setToolbar(_ action: ToolbarAction, _ shown: Bool) {
        var pinned = toolbarActions
        var menu = toolbarMenuActions
        if shown {
            if !pinned.contains(action) { pinned.append(action) }
            menu.removeAll { $0 == action }
        } else {
            pinned.removeAll { $0 == action }
            if !menu.contains(action) { menu.insert(action, at: 0) }
        }
        setToolbarOrder(pinned: pinned, menu: menu)
    }

    /// Update the priority order of buttons above the divider (`pinned`) and kept in the "…" menu (`menu`).
    public func setToolbarOrder(pinned: [ToolbarAction], menu: [ToolbarAction]) {
        var seen = Set<ToolbarAction>()
        let cleanPinned = pinned.filter { seen.insert($0).inserted }
        var cleanMenu = menu.filter { seen.insert($0).inserted }
        for action in ToolbarAction.sheetOrder where seen.insert(action).inserted {
            cleanMenu.append(action)
        }
        guard cleanPinned != toolbarActions || cleanMenu != toolbarMenuActions else { return }
        toolbarActions = cleanPinned
        toolbarMenuActions = cleanMenu
        Self.defaults.set(cleanPinned.map(\.rawValue), forKey: Self.toolbarActionsKey)
        Self.defaults.set(cleanMenu.map(\.rawValue), forKey: Self.toolbarMenuActionsKey)
    }

    /// Put the top-right toolbar back to its default (only Fold shown, default menu order).
    public func resetToolbar() {
        toolbarActions = ToolbarAction.defaults
        toolbarMenuActions = ToolbarAction.defaultMenuOrder
        Self.defaults.removeObject(forKey: Self.toolbarActionsKey)
        Self.defaults.removeObject(forKey: Self.toolbarMenuActionsKey)
    }

    public func setHideCompleted(_ hide: Bool) {
        outline.setHideCompleted(hide: hide)
        hideCompleted = hide
        reloadAll()
    }

    /// A bullet with the path to it; nil when it is gone.
    public func bullet(_ id: String) -> BulletView? {
        try? outline.bullet(id: id)
    }

    public func starred() -> [BulletView] {
        outline.starred()
    }

    /// The searches saved on the desktop (they sync), for the iPad sidebar.
    public func savedSearches() -> [String] {
        outline.savedSearches()
    }

    /// Star a bullet or unstar it (not an undo step, as on the desktop).
    public func setStarred(_ id: String, _ starred: Bool) {
        try? outline.setStarred(id: id, starred: starred)
        for page in pages.allObjects where page.root == id {
            page.readInfo()
        }
        revision += 1
        _ = outline.pumpSync()
    }

    /// Bullets matching `query`, with the desktop's filter syntax; the most recently changed
    /// first.
    public func search(_ query: String, limit: Int = 200) -> [BulletView] {
        outline.search(query: query, limit: UInt32(limit))
    }

    /// Bullets to pick by name (Move To), leaving out `exclude` and what is under them.
    public func quickFind(_ query: String, excluding exclude: [String], limit: Int = 40) -> [BulletView] {
        outline.quickFind(query: query, exclude: exclude, limit: UInt32(limit))
    }

    public func templates() -> [TemplateView] {
        outline.templates()
    }

    public func isTemplate(_ id: String) -> Bool {
        outline.isTemplate(id: id)
    }

    public func setTemplate(_ id: String, _ enabled: Bool) {
        guard !readingMode else { return }
        try? outline.setTemplate(id: id, enabled: enabled)
        revision += 1
        _ = outline.pumpSync()
        queueForICloud()
    }

    /// A Markdown link to a bullet, as the desktop's Copy Link makes it.
    public func link(_ id: String) -> String? {
        try? outline.link(id: id, untitled: NSLocalizedString("Untitled", comment: "Title of a page whose bullet has no text"))
    }

    /// What Recently Deleted lists, newest first.
    public func trashed() -> [TrashView] {
        outline.trashed()
    }

    public func calendarMarks() -> CalendarMarks {
        outline.calendarMarks()
    }

    /// Ensure the journal page for `date` (`YYYY-MM-DD`) exists when editable and return its page ref.
    @discardableResult
    public func openJournalDay(_ date: String) -> PageRef {
        if !readingMode, let outcome = try? outline.openDay(date: date),
           outcome.structureChanged || !outcome.changedIds.isEmpty {
            edited(EditOutcome(changedIds: outcome.changedIds, structureChanged: outcome.structureChanged, focus: nil), from: nil)
        }
        return .day(date)
    }

    /// Change a row's block kind, toggling back to `"bullet"` when re-selecting the same non-bullet kind.
    public func setKind(_ row: RowView, _ kind: String) {
        guard !readingMode, row.kind != "image" else { return }
        let target = (row.kind == kind && kind != "bullet") ? "bullet" : kind
        guard target != row.kind else { return }
        do {
            var outcome = try outline.setKind(id: row.id, kind: target)
            if row.kind == "numbered" || target == "numbered" {
                outcome.structureChanged = true
            }
            edited(outcome, from: nil)
        } catch {
            problem = String(describing: error)
        }
    }

    /// Duplicate a bullet (and its subtree) directly below itself.
    public func duplicate(_ row: RowView) {
        guard !readingMode else { return }
        do {
            let outcome = try outline.duplicate(id: row.id)
            edited(outcome, from: nil)
        } catch {
            problem = String(describing: error)
        }
    }

    // MARK: Import & Export

    public func showNotice(_ message: String) {
        notice = message
        DispatchQueue.main.asyncAfter(deadline: .now() + 3.2) { [weak self] in
            if self?.notice == message {
                self?.notice = nil
            }
        }
    }

    /// Inspect an incoming `.flowie` file (from Files picker or `.onOpenURL`) and stage `PackageImportSheet`.
    public func openImportedPackage(_ url: URL, targetParent: String? = nil, targetPageTitle: String? = nil) {
        let now = Date()
        if let last = lastOpenedPackageURL, last.url == url, now.timeIntervalSince(last.time) < 0.5 {
            return
        }
        lastOpenedPackageURL = (url, now)
        let accessing = url.startAccessingSecurityScopedResource()
        defer { if accessing { url.stopAccessingSecurityScopedResource() } }
        do {
            let tempURL = FileManager.default.temporaryDirectory
                .appendingPathComponent("flowie-import-\(UUID().uuidString).flowie")
            if FileManager.default.fileExists(atPath: tempURL.path) {
                try? FileManager.default.removeItem(at: tempURL)
            }
            try FileManager.default.copyItem(at: url, to: tempURL)
            let inspection = try outline.inspectPackageAtPath(path: tempURL.path)
            problem = nil
            pendingPackageImport = PendingPackageImport(
                path: tempURL.path,
                inspection: inspection,
                targetParent: targetParent,
                targetPageTitle: targetPageTitle
            )
        } catch {
            problem = String(describing: error)
        }
    }

    /// Import Markdown, Plain Text, or OPML at the end of `parent` (`nil`: Home).
    public func importText(_ content: String, parent: String?) {
        setReadingMode(false)
        finishEditing()
        do {
            let res = try outline.importText(content: content, parent: parent)
            problem = nil
            if res.count > 0 {
                edited(res.outcome, from: nil)
            }
            showNotice(String.localizedStringWithFormat(
                NSLocalizedString("Imported %lld bullets", comment: "Confirmation banner after importing text or package"),
                Int(res.count)
            ))
        } catch {
            problem = String(describing: error)
        }
    }

    /// Import a `.flowie` share package at the end of `parent` (`nil`: Home).
    public func importPackage(atPath path: String, parent: String?, keepCompletion: Bool) {
        setReadingMode(false)
        finishEditing()
        defer { try? FileManager.default.removeItem(atPath: path) }
        do {
            let res = try outline.importPackageAtPath(path: path, parent: parent, keepCompletion: keepCompletion)
            problem = nil
            pendingPackageImport = nil
            edited(res.outcome, from: nil)
            showNotice(String.localizedStringWithFormat(
                NSLocalizedString("Imported %lld bullets", comment: "Confirmation banner after importing text or package"),
                Int(res.count)
            ))
        } catch {
            problem = String(describing: error)
        }
    }

    /// Apply a 3-way merge update from the `.flowie` package at `path`.
    public func updatePackage(atPath path: String, takeTheirs: [String]) {
        setReadingMode(false)
        finishEditing()
        defer { try? FileManager.default.removeItem(atPath: path) }
        do {
            let outcome = try outline.updatePackageAtPath(path: path, takeTheirs: takeTheirs)
            problem = nil
            pendingPackageImport = nil
            edited(outcome, from: nil)
            showNotice(NSLocalizedString("Updated shared package", comment: "Confirmation banner after 3-way package update"))
        } catch {
            problem = String(describing: error)
        }
    }

    public func dismissPendingPackageImport() {
        if let pending = pendingPackageImport {
            try? FileManager.default.removeItem(atPath: pending.path)
            pendingPackageImport = nil
        }
    }

    /// Bring back a deleted bullet where it was (an undo step). Returns it, with the path to
    /// it, to go to. Nothing in reading mode.
    @discardableResult
    public func restore(_ id: String) -> BulletView? {
        guard !readingMode else { return nil }
        do {
            let outcome = try outline.restore(id: id)
            edited(EditOutcome(changedIds: outcome.changedIds, structureChanged: outcome.structureChanged, focus: nil), from: nil)
            return bullet(id)
        } catch {
            problem = String(describing: error)
            return nil
        }
    }

    // MARK: Sync

    /// Sync with a self-hosted server (`flowie-server`) from now on, instead of iCloud.
    public func startSync(server: String, token: String) {
        stopICloud()
        outline.startSync(server: server, token: token, observer: Pump(store: self))
        syncStatus = outline.syncStatus()
    }

    public func stopSync() {
        outline.stopSync()
        syncStatus = outline.syncStatus()
    }

    /// Sync through iCloud again, after a self-hosted server's sync stopped.
    public func resumeICloud() {
        if let url = cloudStateURL, iCloud == .off {
            startICloud(stateURL: url)
        }
    }

    /// Take what sync finished; the outline changed if it brought records.
    func pump() {
        if outline.pumpSync() {
            syncedIn()
        } else {
            syncStatus = outline.syncStatus()
        }
    }
}

/// Which page: Home, a bullet's, or a day of the journal (YYYY-MM-DD), which may not exist yet.
public enum PageKind: Hashable, Sendable {
    case home
    case bullet(String)
    case day(String)

    /// A short key for remembering the page (launch rule).
    public var key: String {
        switch self {
        case .home: return "home"
        case .bullet(let id): return "b:\(id)"
        case .day(let date): return "d:\(date)"
        }
    }
}

/// A capture asked for: the day of the journal, its row to put the caret on and where in the row
/// (UTF-16). `serial` tells one capture from the next on the same row.
public struct JournalCapture: Equatable, Sendable {
    public let day: String
    public let row: String
    public let caret: Int
    public let serial: Int
}

/// One page of the outline and its rows. An edit says what it changed (`EditOutcome`): typing
/// reads back only its row, and the page is read again when rows come, go or move. A day of the
/// journal that doesn't exist yet shows no rows, and is made (as on the desktop, with the same
/// ids on every device) only when something is written in it.
@MainActor
public final class PageModel: ObservableObject {
    public unowned let store: OutlineStore
    public let kind: PageKind
    /// The rows of the page.
    @Published public private(set) var rows: [RowView] = []
    /// How many levels of bullets the page has when unfolded (`0`..`3`, where `3` means three or
    /// more), leaving out completed ones when hidden: Fold shows at `2`+, Expand All only at `3`.
    @Published public private(set) var maxLevels = 0
    /// Whether the page has any foldable children (`2` or more visible levels).
    public var canFold: Bool { maxLevels >= 2 }
    /// Whether the page goes deeper than two levels (so Expand All goes further than Show 2 Levels).
    public var hasDeepLevels: Bool { maxLevels > 2 }
    /// The page's own bullet (none: Home, or a day not made yet): its title and the path to it.
    @Published public private(set) var info: BulletView?
    /// Raw row view of the page's own bullet (with stored markup and note), when available.
    @Published public private(set) var rootRow: RowView?
    /// What points at the page (the bullets linking to it, then its mirrors), listed read-only
    /// under its rows as on the desktop. Read again after every change: an edit anywhere can
    /// add or take away a link.
    @Published public private(set) var backlinks: [BacklinkView] = []
    /// Where the caret goes next, after a key moved it to another row: the page view takes it
    /// and clears it. Not published: the key's edit already updates the rows.
    public var focus: Focus?
    /// Whether a row of the page (or its header title) is being typed in.
    @Published public private(set) var isEditing = false
    /// Last structurally edited or acted-on branch parent ID on this page, whose guide line renders in `FlowieTheme.accent`.
    @Published public private(set) var activeBranchID: String?
    private var editingRowID: String?
    private var headerEditing = false
    /// Multi-select mode and the currently selected row IDs.
    @Published public var isSelecting = false
    @Published public var selectedIDs: Set<String> = []
    /// A row to scroll to and point out once shown (a search result); the page view clears it.
    public var reveal: String?
    /// Told right away, before the edit that changed the rows returns, so a page view can move
    /// the caret before the next key arrives (two quick Returns land on the new rows).
    public var onChange: ((PageChange) -> Void)?
    /// Set by the page view: end typing now (`OutlineStore.finishEditing`).
    var finishEditor: (() -> Void)?
    /// Set by the page view: a capture was asked for (`OutlineStore.captureToday`).
    var onCapture: (() -> Void)?
    /// Set by the page view: present the image picker for the current row or page.
    public var onPickImage: (() -> Void)?
    /// Set by the page view: present the note editor sheet for the page's own bullet.
    public var onEditPageNote: (() -> Void)?
    /// Set by the page view: append/focus an empty row at the end of the page.
    public var onAppendAtEnd: (() -> Void)?
    /// Reading mode (`OutlineStore.readingMode`): the page's edits do nothing, except folding.
    public var isReadOnly: Bool { store.readingMode }
    /// Whether the page is on screen. Pages off screen don't read changes as they happen: they
    /// read the page again when they come back.
    public var isVisible = true {
        didSet {
            if isVisible && stale {
                reload()
            }
        }
    }
    private var stale = false
    /// The journal page shown, once it exists.
    private var dayID: String?

    init(store: OutlineStore, kind: PageKind) {
        self.store = store
        self.kind = kind
        readPage()
    }

    /// The bullet whose page is shown; nil for Home (and a day not made yet).
    public var root: String? {
        switch kind {
        case .home: return nil
        case .bullet(let id): return id
        case .day: return dayID
        }
    }

    /// Whether this is a day of the journal that hasn't been written in yet.
    public var isUnmadeDay: Bool {
        if case .day = kind { return dayID == nil }
        return false
    }

    /// Read the page again.
    public func reload() {
        readPage()
        onChange?(.rows)
    }

    private func readPage() {
        stale = false
        if case .day(let date) = kind {
            dayID = (try? store.outline.journalDay(date: date)) ?? nil
            if dayID == nil {
                rows = []
                maxLevels = 0
                foldState = nil
                foldDepth = nil
                info = nil
                rootRow = nil
                readBacklinks()
                return
            }
        }
        do {
            rows = try store.outline.pageRows(root: root)
            maxLevels = Int((try? store.outline.pageLevels(root: root)) ?? 0)
        } catch {
            // The page's bullet is gone (deleted, maybe on another device).
            rows = []
            maxLevels = 0
        }
        if !hasDeepLevels, foldState == .expandAll {
            foldState = .two
        }
        if !selectedIDs.isEmpty {
            let valid = Set(rows.map(\.id))
            let pruned = selectedIDs.intersection(valid)
            if pruned != selectedIDs {
                selectedIDs = pruned
            }
        }
        if let activeBranchID, !rows.contains(where: { $0.id == activeBranchID }) {
            self.activeBranchID = nil
        }
        readInfo()
    }

    func readInfo() {
        info = root.flatMap { store.bullet($0) }
        if let root {
            let parentID = info?.path.last?.id
            rootRow = (try? store.outline.rows(ids: [root], root: parentID))?.first
        } else {
            rootRow = nil
        }
        readBacklinks()
    }

    private func readBacklinks() {
        let fresh = root.flatMap { try? store.outline.backlinks(id: $0) } ?? []
        if fresh != backlinks {
            backlinks = fresh
        }
    }

    /// Another page's edit, or sync, changed the outline.
    func take(_ outcome: EditOutcome) {
        guard isVisible else {
            stale = true
            return
        }
        apply(EditOutcome(changedIds: outcome.changedIds, structureChanged: outcome.structureChanged, focus: nil))
    }

    /// Run an edit, then show what it changed (or why it failed). In reading mode only a view
    /// change (folding: `writes` false) runs; this is the one gate every edit of the page's
    /// content goes through.
    private func edit(writes: Bool = true, _ change: () throws -> EditOutcome) {
        guard !writes || !isReadOnly else { return }
        do {
            let outcome = try change()
            store.problem = nil
            apply(outcome)
            store.edited(outcome, from: self, writes: writes)
        } catch {
            store.problem = String(describing: error)
            reload()
        }
    }

    /// Show what an edit changed: the page read again when rows came, went or moved, otherwise
    /// just the rows that changed. The caret moves when the edit says where.
    private func apply(_ outcome: EditOutcome) {
        if let focus = outcome.focus, !isSelecting {
            self.focus = Focus(focus)
        }
        if outcome.structureChanged {
            readPage()
            onChange?(.rows)
        } else {
            var shown = outcome.changedIds.filter { id in rows.contains { $0.id == id } }
            let before = Dictionary(shown.compactMap { id in rows.first { $0.id == id } }.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            if !shown.isEmpty, let fresh = try? store.outline.rows(ids: shown, root: root) {
                for row in fresh {
                    if let index = rows.firstIndex(where: { $0.id == row.id }) {
                        rows[index] = row
                    }
                }
                // A to-do checked off, made or unmade counts in the headings above it.
                let recounted = fresh.contains { row in before[row.id].map { $0.completed != row.completed || $0.kind != row.kind } ?? false }
                    ? recountSummaries(besides: shown) : []
                shown = fresh.map(\.id) + recounted
                onChange?(.content(shown))
            } else if outcome.focus != nil {
                onChange?(.content([]))
            }
            if let root, outcome.changedIds.contains(root) {
                readInfo()
            } else {
                readBacklinks()
            }
        }
    }

    /// Read again the rows that count to-dos, and return those whose numbers changed.
    private func recountSummaries(besides read: [String]) -> [String] {
        let counting = rows.filter { $0.depth < 2 && $0.hasChildren && !read.contains($0.id) }.map(\.id)
        guard !counting.isEmpty, let fresh = try? store.outline.rows(ids: counting, root: root) else { return [] }
        let byID = Dictionary(fresh.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        var changed: [String] = []
        for (index, row) in rows.enumerated() where row.depth < 2 {
            if let now = byID[row.id], now != row {
                rows[index] = now
                changed.append(row.id)
            }
        }
        return changed
    }

    /// Add a bullet at the end of the page. With `focus`, the caret goes to it; otherwise it
    /// stays where it is. On a day not made yet, the day is made first, as on the desktop: with
    /// a blank first line, which is the bullet added.
    public func add(_ text: String, focus: Bool = false) {
        if case .day(let date) = kind, dayID == nil {
            edit {
                var outcome = try store.outline.openDay(date: date)
                if let first = outcome.focus?.id, !text.isEmpty {
                    let typed = try store.outline.setText(id: first, text: text)
                    outcome.changedIds += typed.changedIds
                    outcome.focus = FocusView(id: first, start: UInt32(text.utf16.count), end: UInt32(text.utf16.count))
                }
                if !focus { outcome.focus = nil }
                return outcome
            }
            return
        }
        let index = UInt32(rows.filter { $0.depth == 0 }.count)
        edit {
            var outcome = try store.outline.create(parent: root, index: index, text: text)
            if !focus { outcome.focus = nil }
            return outcome
        }
    }

    /// Append or focus an empty row at the end of this page (long-press on `+` or tap below rows).
    public func appendAndFocusAtEnd() {
        store.setReadingMode(false)
        if isSelecting {
            exitSelection()
        }
        if let onAppendAtEnd {
            onAppendAtEnd()
            return
        }
        if let last = rows.last, last.depth == 0, last.text.isEmpty {
            focus = Focus(id: last.id, start: 0, end: 0)
            onChange?(.content([]))
        } else {
            add("", focus: true)
        }
    }

    /// Append non-empty lines as separate top-level bullets at the end of this page (`CaptureSheet`).
    @discardableResult
    public func appendLines(_ text: String) -> Bool {
        let lines = text
            .components(separatedBy: .newlines)
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        guard !lines.isEmpty else { return false }
        store.setReadingMode(false)
        for line in lines {
            add(line, focus: false)
        }
        try? store.flush()
        return true
    }

    /// Update the page's own bullet title (`kind == .bullet`).
    public func setPageTitle(_ text: String) {
        guard !isReadOnly, case .bullet(let id) = kind else { return }
        let current = rootRow?.text ?? info?.text ?? ""
        guard !text.utf8.elementsEqual(current.utf8) else { return }
        do {
            let outcome = try store.outline.setText(id: id, text: text)
            store.problem = nil
            readInfo()
            store.edited(outcome, from: self, writes: true)
        } catch {
            store.problem = String(describing: error)
        }
    }

    /// Update the page's own bullet note (`root != nil`).
    public func setPageNote(_ note: String) {
        guard !isReadOnly else { return }
        if case .day(let date) = kind, dayID == nil {
            guard !note.isEmpty else { return }
            _ = store.openJournalDay(date)
            readPage()
        }
        guard let id = root else { return }
        let current = rootRow?.note ?? ""
        guard !note.utf8.elementsEqual(current.utf8) else { return }
        do {
            let outcome = try store.outline.setNote(id: id, note: note)
            store.problem = nil
            readInfo()
            store.edited(outcome, from: self, writes: true)
        } catch {
            store.problem = String(describing: error)
        }
    }

    public func setText(_ row: RowView, _ text: String) {
        guard !text.utf8.elementsEqual(row.text.utf8) else { return }
        edit { try store.outline.setText(id: row.id, text: text) }
    }

    /// Rename a tag or a mention in every bullet, as one undo step.
    public func renameTag(_ tag: String, to new: String) {
        edit { store.outline.renameTag(tag: tag, new: new) }
    }

    /// Replace a bullet's note (the notes sheet saves once, as one undo step).
    public func setNote(_ row: RowView, _ note: String) {
        guard !note.utf8.elementsEqual(row.note.utf8) else { return }
        edit { try store.outline.setNote(id: row.id, note: note) }
    }

    public func toggle(_ row: RowView, allowInReadingMode: Bool = false) {
        edit(writes: !allowInReadingMode) { try store.outline.setCompleted(id: row.id, completed: !row.completed) }
        recordActiveBranch(for: row.id)
    }

    /// Change a row's block kind, toggling back to `"bullet"` when re-selecting the same non-bullet kind.
    public func setKind(_ row: RowView, _ kind: String) {
        guard row.kind != "image" else { return }
        let target = (row.kind == kind && kind != "bullet") ? "bullet" : kind
        guard target != row.kind else { return }
        edit {
            var outcome = try store.outline.setKind(id: row.id, kind: target)
            if row.kind == "numbered" || target == "numbered" {
                outcome.structureChanged = true
            }
            return outcome
        }
        recordActiveBranch(for: row.id)
    }

    /// Set or toggle a row's full-row text color (`nil` clears custom color).
    public func setColor(_ row: RowView, _ color: UInt8?) {
        let current = activeTextColor(text: row.text, start: 0, end: UInt32(row.text.utf16.count))
        let target: UInt8? = (color != nil && current == color) ? nil : color
        edit { try store.outline.setColorMany(ids: [row.id], color: target) }
        recordActiveBranch(for: row.id)
    }

    /// Duplicate a bullet (and its subtree) directly below itself.
    public func duplicate(_ row: RowView) {
        edit { try store.outline.duplicate(id: row.id) }
        recordActiveBranch(for: focus?.id ?? row.id)
    }

    /// Fold a bullet with children, or unfold it (one undo step). The fold button goes neutral.
    public func toggleFold(_ row: RowView) {
        guard row.hasChildren else { return }
        foldState = nil
        foldDepth = nil
        edit(writes: false) { try store.outline.setCollapsed(id: row.id, collapsed: !row.collapsed) }
        if rows.contains(where: { $0.id == row.id }) {
            activeBranchID = row.id
        }
    }

    /// The state the fold button shows: the last one it (or a ⌃-number key) folded the page to
    /// here, nil once a row was folded or unfolded by hand, or an undo may have changed folding.
    @Published public private(set) var foldState: FoldLevel?
    /// Active segmented fold depth (`1`, `2`, `3`, `All`), or `nil` when neutral.
    @Published public private(set) var foldDepth: PageFoldDepth?

    /// Fold the page to `level`, as the desktop's Show N Levels (`levels` deep: 1 folds every
    /// top-level row, `.max` unfolds everything). One undo step; works in reading mode.
    public func fold(to level: FoldLevel) {
        guard !isUnmadeDay else { return }
        edit(writes: false) { try store.outline.expandToLevel(root: root, levels: level.levels) }
        foldState = (!hasDeepLevels && level == .expandAll) ? .two : level
        switch level {
        case .collapseAll: foldDepth = .one
        case .two: foldDepth = .two
        case .expandAll: foldDepth = .all
        }
    }

    /// Set the page's fold depth (`1`, `2`, `3`, or `All`) across the current page subtree.
    public func setFoldDepth(_ depth: PageFoldDepth) {
        guard !isUnmadeDay else { return }
        edit(writes: false) { try store.outline.expandToLevel(root: root, levels: depth.levels) }
        foldDepth = depth
        switch depth {
        case .one: foldState = .collapseAll
        case .two: foldState = .two
        case .three: foldState = nil
        case .all: foldState = (!hasDeepLevels) ? .two : .expandAll
        }
    }

    /// Effective fold depth inferred from `foldDepth` or the current visible rows (`1`, `2`, `3`, `All`).
    public var effectiveFoldDepth: PageFoldDepth {
        if let foldDepth { return foldDepth }
        guard !rows.isEmpty else { return .all }
        let hasCollapsed0 = rows.contains { $0.depth == 0 && $0.hasChildren && $0.collapsed }
        let hasExpanded0 = rows.contains { $0.depth == 0 && $0.hasChildren && !$0.collapsed }
        if hasCollapsed0 && !hasExpanded0 { return .one }
        let hasCollapsed1 = rows.contains { $0.depth == 1 && $0.hasChildren && $0.collapsed }
        let hasExpanded1 = rows.contains { $0.depth == 1 && $0.hasChildren && !$0.collapsed }
        if hasCollapsed1 && !hasExpanded1 && !hasCollapsed0 { return .two }
        let hasCollapsed2 = rows.contains { $0.depth == 2 && $0.hasChildren && $0.collapsed }
        let hasExpanded2 = rows.contains { $0.depth == 2 && $0.hasChildren && !$0.collapsed }
        if hasCollapsed2 && !hasExpanded2 && !hasCollapsed0 && !hasCollapsed1 { return .three }
        return .all
    }

    /// Step fold depth one notch up (`1 → 2 → 3 → All`) or down (`All → 3 → 2 → 1`).
    @discardableResult
    public func stepFoldDepth(expand: Bool) -> Bool {
        guard canFold, !isUnmadeDay else { return false }
        let order = PageFoldDepth.allCases
        let current = effectiveFoldDepth
        guard let idx = order.firstIndex(of: current) else { return false }
        let nextIdx = expand ? min(order.count - 1, idx + 1) : max(0, idx - 1)
        guard nextIdx != idx else { return false }
        setFoldDepth(order[nextIdx])
        return true
    }

    /// How many children a row has as the page would show them (completed ones left out when
    /// hidden), for VoiceOver; a collapsed row's are read from the outline. Nil when unknown.
    public func childCount(_ row: RowView) -> Int? {
        guard row.hasChildren else { return 0 }
        if row.collapsed {
            return Int(row.childCount)
        }
        guard let index = rows.firstIndex(where: { $0.id == row.id }) else { return nil }
        return RowNavigation.childCount(of: index, in: rows.map { Int($0.depth) })
    }

    /// Return in a bullet's text with `start..<end` selected (UTF-16 offsets, as UIKit counts;
    /// equal for a caret), as on the desktop: the text after the caret moves to a new bullet
    /// below, and the caret goes there (`focus`). One undo step.
    public func enter(_ row: RowView, from start: Int, to end: Int) {
        edit { try store.outline.enter(id: row.id, start: UInt32(max(0, start)), end: UInt32(max(start, end)), root: root) }
        recordActiveBranch(for: focus?.id ?? row.id)
    }

    /// Backspace with the caret at the start of a bullet's text, as on the desktop: it joins the
    /// bullet above, or goes if it is empty, and the caret goes where they meet (`focus`). One
    /// undo step; nothing happens on the first bullet.
    public func backspaceAtStart(_ row: RowView) {
        edit { try store.outline.backspaceAtStart(id: row.id, root: root) }
        if let focusID = focus?.id {
            recordActiveBranch(for: focusID)
        }
    }

    /// Make a bullet the last child of the one above it.
    public func indent(_ row: RowView) {
        edit { try store.outline.indent(id: row.id) }
        recordActiveBranch(for: row.id)
    }

    /// Move a bullet out to follow its parent, staying on the page.
    public func outdent(_ row: RowView) {
        let previousParent = parentRowID(of: row.id)
        edit { try store.outline.outdent(id: row.id, root: root) }
        recordActiveBranch(for: row.id, fallbackBranchID: previousParent)
    }

    /// Move a bullet above the one before it, as the desktop's Move Up, staying on the page.
    public func moveUp(_ row: RowView) {
        edit { try store.outline.moveUp(id: row.id, root: root) }
        recordActiveBranch(for: row.id)
    }

    /// Move a bullet below the one after it, as the desktop's Move Down.
    public func moveDown(_ row: RowView) {
        edit { try store.outline.moveDown(id: row.id, root: root) }
        recordActiveBranch(for: row.id)
    }

    /// Move a bullet, with what is under it, to the end of `parent` (nil: Home), as the
    /// desktop's Move To. One undo step.
    public func move(_ id: String, to parent: String?) {
        edit { try store.outline.moveTo(id: id, parent: parent) }
    }

    /// Create mirrors of `ids` at the end of `parent` (nil: Home) as one undo step.
    public func mirror(_ ids: [String], to parent: String?) {
        edit { try store.outline.mirrorTo(ids: ids, parent: parent) }
    }

    /// Replace UTF-16 `replaceStart..<replaceEnd` on `rowID` and insert a live mirror of `sourceID`.
    public func insertMirror(at rowID: String, replaceStart: Int = 0, replaceEnd: Int = 0, sourceID: String) {
        edit {
            try store.outline.insertMirror(
                atId: rowID,
                replaceStart: UInt32(max(0, replaceStart)),
                replaceEnd: UInt32(max(replaceStart, replaceEnd)),
                sourceId: sourceID
            )
        }
    }

    /// Create a new page at the end of Home and replace UTF-16 `replaceStart..<replaceEnd` in `id` with its link.
    public func createPageAndLink(id: String, replaceStart: Int, replaceEnd: Int, title: String) {
        edit {
            try store.outline.createPageAndLink(
                id: id,
                replaceStart: UInt32(max(0, replaceStart)),
                replaceEnd: UInt32(max(replaceStart, replaceEnd)),
                title: title
            )
        }
    }

    /// Expand and insert user template `templateID` at `id`, replacing UTF-16 `replaceStart..<replaceEnd`.
    public func insertTemplate(id: String, replaceStart: Int, replaceEnd: Int, templateID: String) {
        let weekday = Date().formatted(.dateTime.weekday(.wide))
        edit {
            try store.outline.insertTemplate(
                id: id,
                replaceStart: UInt32(max(0, replaceStart)),
                replaceEnd: UInt32(max(replaceStart, replaceEnd)),
                templateId: templateID,
                root: root,
                weekday: weekday
            )
        }
    }

    /// Where a bullet dragged over the page lands in the gap below `above` (none: the top of
    /// the page), over `below` (none: the end), with its bullet `depth` levels in, as on the
    /// desktop. `id` is nil for something new (text from another app). Nil when it can't go
    /// there: under itself, on a day not made yet, or in reading mode.
    public func dropPlace(_ id: String?, above: RowView?, below: RowView?, depth: Int) -> DropPlace? {
        guard !isReadOnly, !isUnmadeDay else { return nil }
        return try? store.outline.dropPlace(
            root: root, dragged: id, above: above?.id, aboveDepth: above?.depth ?? 0,
            belowDepth: below?.depth, depth: UInt16(clamping: max(0, depth)))
    }

    /// Move a dragged bullet, with what is under it, to `place` (from this page or another),
    /// as the desktop's drag and drop: its new parent unfolds, it keeps its own folding. One
    /// undo step.
    public func drop(_ id: String, at place: DropPlace) {
        edit { try store.outline.dropBullet(id: id, place: place) }
        recordActiveBranch(for: id, fallbackBranchID: place.parent)
    }

    /// Add `texts` (dropped from another app) as new bullets at `place`, one per text, in
    /// order.
    public func insert(_ texts: [String], at place: DropPlace) {
        edit {
            var outcome = EditOutcome(changedIds: [], structureChanged: false, focus: nil)
            for (i, text) in texts.enumerated() {
                let made = try store.outline.create(parent: place.parent, index: place.index + UInt32(i), text: text)
                outcome.changedIds += made.changedIds
                outcome.structureChanged = outcome.structureChanged || made.structureChanged
            }
            return outcome
        }
    }

    /// Move a bullet and what is under it to the Trash.
    public func delete(_ row: RowView) {
        edit { try store.outline.delete(id: row.id) }
    }

    /// Insert one or more image files at `row` (replacing `row` when empty, or right after `row`),
    /// or at the end of the page when `row` is `nil`.
    public func insertImages(paths: [String], at row: RowView?) {
        guard !paths.isEmpty else { return }
        if case .day(let date) = kind, dayID == nil {
            edit {
                var outcome = try store.outline.openDay(date: date)
                let firstID = outcome.focus?.id
                let imgOutcome = try store.outline.insertImages(paths: paths, at: firstID, page: dayID)
                outcome.changedIds += imgOutcome.changedIds
                outcome.structureChanged = true
                outcome.focus = imgOutcome.focus
                return outcome
            }
            return
        }
        edit {
            try store.outline.insertImages(paths: paths, at: row?.id, page: root)
        }
    }

    // MARK: Multi-select & Batch Operations

    public func enterSelection(with id: String? = nil) {
        guard !isReadOnly else { return }
        store.finishEditing()
        isSelecting = true
        if let id, rows.contains(where: { $0.id == id }) {
            selectedIDs = [id]
        } else {
            selectedIDs = []
        }
    }

    public func exitSelection() {
        guard isSelecting || !selectedIDs.isEmpty else { return }
        isSelecting = false
        selectedIDs = []
    }

    public func toggleSelection(_ id: String) {
        guard isSelecting else { return }
        if selectedIDs.contains(id) {
            selectedIDs.remove(id)
        } else {
            selectedIDs.insert(id)
        }
    }

    public func selectAll() {
        guard isSelecting else { return }
        selectedIDs = Set(rows.map(\.id))
    }

    private var selectedBlockRoots: [String] {
        guard !selectedIDs.isEmpty else { return [] }
        let raw = Array(selectedIDs)
        return (try? store.outline.blockRoots(ids: raw, root: root)) ?? raw
    }

    public func completeSelected() {
        let roots = selectedBlockRoots
        guard !roots.isEmpty else { return }
        edit { try store.outline.setCompletedMany(ids: roots, completed: nil) }
    }

    public func indentSelected() {
        let roots = selectedBlockRoots
        guard !roots.isEmpty else { return }
        edit { try store.outline.indentMany(ids: roots, root: root) }
    }

    public func outdentSelected() {
        let roots = selectedBlockRoots
        guard !roots.isEmpty else { return }
        edit { try store.outline.outdentMany(ids: roots, root: root) }
    }

    public func moveUpSelected() {
        let roots = selectedBlockRoots
        guard !roots.isEmpty else { return }
        edit { try store.outline.moveUpMany(ids: roots, root: root) }
    }

    public func moveDownSelected() {
        let roots = selectedBlockRoots
        guard !roots.isEmpty else { return }
        edit { try store.outline.moveDownMany(ids: roots, root: root) }
    }

    public func moveSelected(to parent: String?) {
        let roots = selectedBlockRoots
        guard !roots.isEmpty else { return }
        edit { try store.outline.moveManyTo(ids: roots, parent: parent) }
        exitSelection()
    }

    public func mirrorSelected(to parent: String?) {
        let roots = selectedBlockRoots
        guard !roots.isEmpty else { return }
        edit { try store.outline.mirrorTo(ids: roots, parent: parent) }
        exitSelection()
    }

    public func setKindSelected(_ kind: String) {
        let roots = selectedBlockRoots
        guard !roots.isEmpty else { return }
        edit {
            var outcome = try store.outline.setKindMany(ids: roots, kind: kind)
            outcome.structureChanged = true
            return outcome
        }
    }

    public func setColorSelected(_ color: UInt8?) {
        let roots = selectedBlockRoots
        guard !roots.isEmpty else { return }
        edit { try store.outline.setColorMany(ids: roots, color: color) }
    }

    public func duplicateSelected() {
        guard !isReadOnly else { return }
        let roots = selectedBlockRoots
        guard !roots.isEmpty else { return }
        do {
            var batch = try store.outline.duplicateMany(ids: roots)
            batch.outcome.focus = nil
            store.problem = nil
            apply(batch.outcome)
            store.edited(batch.outcome, from: self, writes: true)
            selectedIDs = Set(batch.ids)
        } catch {
            store.problem = String(describing: error)
            reload()
        }
    }

    public func deleteSelected() {
        let roots = selectedBlockRoots
        guard !roots.isEmpty else { return }
        edit { try store.outline.deleteMany(ids: roots) }
        exitSelection()
    }

    /// Undo the last step; the caret goes back where it was, when that is known.
    public func undo() {
        foldState = nil
        foldDepth = nil
        edit { store.outline.undo() }
    }

    public func redo() {
        foldState = nil
        foldDepth = nil
        edit { store.outline.redo() }
    }

    private func parentRowID(of rowID: String) -> String? {
        guard let idx = rows.firstIndex(where: { $0.id == rowID }), rows[idx].depth > 0 else { return nil }
        let targetDepth = rows[idx].depth - 1
        var i = idx - 1
        while i >= 0 {
            if rows[i].depth == targetDepth {
                return rows[i].id
            }
            i -= 1
        }
        return nil
    }

    /// Track the last structurally edited or acted-on branch parent on this page so its vertical
    /// guide line renders with `FlowieTheme.accent`.
    public func recordActiveBranch(for rowID: String, fallbackBranchID: String? = nil) {
        guard let idx = rows.firstIndex(where: { $0.id == rowID }) else { return }
        let row = rows[idx]
        if let parentID = parentRowID(of: rowID) {
            if activeBranchID != parentID { activeBranchID = parentID }
        } else if row.hasChildren {
            if activeBranchID != row.id { activeBranchID = row.id }
        } else if let fallbackBranchID, rows.contains(where: { $0.id == fallbackBranchID && $0.hasChildren }) {
            if activeBranchID != fallbackBranchID { activeBranchID = fallbackBranchID }
        }
    }

    public func setHeaderEditing(_ active: Bool) {
        guard headerEditing != active else { return }
        headerEditing = active
        let next = (editingRowID != nil) || headerEditing
        if isEditing != next {
            isEditing = next
        }
        store.refreshAnyPageEditing()
    }

    /// The bullet being typed in (nil: none): what another device changes in it waits until
    /// editing ends, so the text under the caret never changes.
    public func editing(_ row: RowView?) {
        editingRowID = row?.id
        try? store.outline.setEditing(id: row?.id)
        let next = (editingRowID != nil) || headerEditing
        if isEditing != next {
            isEditing = next
        }
        store.refreshAnyPageEditing()
        if let row {
            recordActiveBranch(for: row.id)
        } else {
            reload()
        }
    }
}

/// How the rows of a page changed.
public enum PageChange: Equatable {
    /// Rows came, went or moved (or anything may have changed): the rows were read again.
    case rows
    /// Only these rows' content changed (none: only the caret moves).
    case content([String])
}

/// Where the caret goes: a row, and the selection in its text in UTF-16 offsets (as UIKit and
/// flowie-ffi count); a caret when `start == end`.
public struct Focus: Equatable {
    public let id: String
    public let start: Int
    public let end: Int

    public init(id: String, start: Int, end: Int) {
        self.id = id
        self.start = start
        self.end = end
    }

    init(_ focus: FocusView) {
        self.init(id: focus.id, start: Int(focus.start), end: Int(focus.end))
    }
}

/// A page asked for from outside the window; `serial` tells two asks for one page apart.
public struct OpenRequest: Equatable, Sendable {
    public let page: PageRef
    let serial: Int
}

/// A `.flowie` package inspected and ready to import or 3-way merge.
public struct PendingPackageImport: Identifiable, Equatable {
    public let id = UUID()
    public let path: String
    public let inspection: PackageInspection
    public let targetParent: String?
    public let targetPageTitle: String?
}

/// Sync's threads say when there is something to take; the store takes it on the main actor.
final class Pump: SyncObserver, @unchecked Sendable {
    weak var store: OutlineStore?

    init(store: OutlineStore) {
        self.store = store
    }

    func wake() {
        Task { @MainActor [weak store] in store?.pump() }
    }
}

extension BulletView {
    /// The text to show for it: "Untitled" when it has none.
    public var title: String {
        text.trimmingCharacters(in: .whitespaces).isEmpty ? NSLocalizedString("Untitled", comment: "Title of a page whose bullet has no text") : text
    }

    /// The path to it as one line ("Home" when it is at the top), cut in the middle to about
    /// `limit` characters: the first and the last bullets on the path stay.
    public func pathLine(limit: Int = 48) -> String {
        Self.line(path.map { $0.text.isEmpty ? NSLocalizedString("Untitled", comment: "Title of a page whose bullet has no text") : $0.text }, limit: limit)
    }

    /// `parts` joined with " › ", cut in the middle (with "…") to about `limit` characters.
    public static func line(_ parts: [String], limit: Int) -> String {
        guard !parts.isEmpty else { return NSLocalizedString("Home", comment: "Title of the outline's top page") }
        let sep = " › "
        let whole = parts.joined(separator: sep)
        guard whole.count > limit, parts.count > 1 else { return whole }
        // Keep the first and as many of the last as fit.
        let first = parts[0]
        var tail: [String] = []
        for part in parts.dropFirst().reversed() {
            let candidate = ([first, "…"] + [part] + tail).joined(separator: sep)
            if candidate.count > limit && !tail.isEmpty { break }
            tail.insert(part, at: 0)
            if candidate.count > limit { break }
        }
        if tail.count == parts.count - 1 { return whole }
        return ([first, "…"] + tail).joined(separator: sep)
    }
}

extension TemplateView {
    /// Custom display name when set, falling back to the template bullet's title.
    public var displayTitle: String {
        let custom = name.trimmingCharacters(in: .whitespacesAndNewlines)
        return custom.isEmpty ? bullet.title : custom
    }

    /// Subtitle shown in `/` completion: `"/abbr · Template"` when an abbreviation is set, else `"Template"`.
    public func slashSubtitle(templateLabel: String) -> String {
        let cleanAbbr = abbr.trimmingCharacters(in: .whitespacesAndNewlines)
        return cleanAbbr.isEmpty ? templateLabel : "/\(cleanAbbr) · \(templateLabel)"
    }

    /// Match rank against a lowercased, trimmed `/` query (`0`: exact abbreviation, `1`: prefix, `2`: substring).
    public func slashMatchRank(query q: String, templateLabel: String) -> Int? {
        if q.isEmpty { return 1 }
        let cleanAbbr = abbr.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if !cleanAbbr.isEmpty && cleanAbbr == q { return 0 }
        let lowerTitle = displayTitle.lowercased()
        let lowerFallback = bullet.title.lowercased()
        let lowerLabel = templateLabel.lowercased()
        if (!cleanAbbr.isEmpty && cleanAbbr.hasPrefix(q))
            || lowerTitle.hasPrefix(q)
            || lowerFallback.hasPrefix(q)
            || "template".hasPrefix(q)
            || lowerLabel.hasPrefix(q) {
            return 1
        }
        if (!cleanAbbr.isEmpty && cleanAbbr.contains(q))
            || lowerTitle.contains(q)
            || lowerFallback.contains(q)
            || "template 模板".contains(q)
            || lowerLabel.contains(q) {
            return 2
        }
        return nil
    }
}

/// The states of the page's fold button and ⌃-number keys, in the order a tap steps through
/// them: Collapse All (the desktop's Show 1 Level), Show 2 Levels, and — only when the page has
/// more than two levels — Expand All.
public enum FoldLevel: CaseIterable {
    case collapseAll, two, expandAll

    /// The states offered on a page (`deep`: more than two levels).
    public static func available(deep: Bool) -> [FoldLevel] {
        deep ? [.collapseAll, .two, .expandAll] : [.collapseAll, .two]
    }

    /// The state a tap on the fold button goes to from `state` (`nil`: rows were folded or
    /// unfolded by hand since, or the page wasn't folded from the button yet; `deep`: whether
    /// the page has more than two levels).
    public static func after(_ state: FoldLevel?, deep: Bool = true) -> FoldLevel {
        switch state {
        case nil, .expandAll: .collapseAll
        case .collapseAll: .two
        case .two: deep ? .expandAll : .collapseAll
        }
    }

    var levels: UInt32 {
        switch self {
        case .collapseAll: 1
        case .two: 2
        case .expandAll: .max
        }
    }

    var title: String {
        switch self {
        case .collapseAll: NSLocalizedString("Collapse All", comment: "Page menu item: fold every top-level bullet")
        case .two: NSLocalizedString("Show 2 Levels", comment: "Page menu item: show top-level bullets and their children")
        case .expandAll: NSLocalizedString("Expand All", comment: "Page menu item: unfold every bullet on the page")
        }
    }

    var symbol: String {
        switch self {
        case .collapseAll: "list.bullet"
        case .two: "list.bullet.indent"
        case .expandAll: "arrow.up.and.line.horizontal.and.arrow.down"
        }
    }

    /// The fold button's symbol when the page isn't in one of the states.
    static let neutralSymbol = "arrow.down.and.line.horizontal.and.arrow.up"

    /// The desktop's key, with ⌃.
    var key: String {
        switch self {
        case .collapseAll: "1"
        case .two: "2"
        case .expandAll: "0"
        }
    }
}

/// 4-way page fold depth used by `PageMenuSheet`, hardware shortcuts (`⌃1/2/3/0`), and iPhone pinch-to-fold.
public enum PageFoldDepth: String, CaseIterable, Sendable {
    case one
    case two
    case three
    case all

    public var levels: UInt32 {
        switch self {
        case .one: 1
        case .two: 2
        case .three: 3
        case .all: .max
        }
    }

    public var segmentLabel: String {
        switch self {
        case .one: "1"
        case .two: "2"
        case .three: "3"
        case .all: NSLocalizedString("All", comment: "Fold level picker segment: expand all levels")
        }
    }

    public var title: String {
        switch self {
        case .one: NSLocalizedString("Fold Level 1", comment: "Command palette item: fold page to 1 level")
        case .two: NSLocalizedString("Fold Level 2", comment: "Command palette item: fold page to 2 levels")
        case .three: NSLocalizedString("Fold Level 3", comment: "Command palette item: fold page to 3 levels")
        case .all: NSLocalizedString("Expand All", comment: "Page menu item: unfold every bullet on the page")
        }
    }

    public var key: String {
        switch self {
        case .one: "1"
        case .two: "2"
        case .three: "3"
        case .all: "0"
        }
    }
}

/// A button that can sit in a page's top-right toolbar besides its "…" menu, turned on or off
/// from "…" → Customize Toolbar… and kept on this device. Only Fold is on by default.
public enum ToolbarAction: String, CaseIterable, Sendable {
    case upLevel, star, readingMode, hideCompleted, twoPanes, copyLink, fold

    public static let defaults: [ToolbarAction] = [.fold]

    /// Order listed in the Customize Toolbar sheet (Fold first, as the default).
    public static let sheetOrder: [ToolbarAction] = [.fold, .upLevel, .star, .readingMode, .hideCompleted, .twoPanes, .copyLink]

    public static var defaultMenuOrder: [ToolbarAction] {
        sheetOrder.filter { !defaults.contains($0) }
    }

    public var title: String {
        switch self {
        case .fold: NSLocalizedString("Fold", comment: "Navigation bar button that folds the page a step further each tap")
        case .upLevel: NSLocalizedString("Up a Level", comment: "Navigation bar button that opens the page of the bullet above this one")
        case .star: NSLocalizedString("Star", comment: "Menu item")
        case .readingMode: NSLocalizedString("Reading Mode", comment: "Page menu toggle: nothing can be edited while on")
        case .hideCompleted: NSLocalizedString("Hide Completed", comment: "Menu item")
        case .twoPanes: NSLocalizedString("Two Panes", comment: "Page menu toggle: the page before shows beside the current one (iPad landscape)")
        case .copyLink: NSLocalizedString("Copy Link", comment: "Menu item")
        }
    }

    public var symbol: String {
        switch self {
        case .fold: FoldLevel.neutralSymbol
        case .upLevel: "arrow.turn.left.up"
        case .star: "star"
        case .readingMode: "book"
        case .hideCompleted: "checklist"
        case .twoPanes: "rectangle.split.2x1"
        case .copyLink: "link"
        }
    }
}
