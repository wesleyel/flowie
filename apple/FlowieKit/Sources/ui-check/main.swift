// Checks FlowieUI's store without drawing anything: pages, edits, undo, the shell's journal,
// stars, search, Move To and Recently Deleted, the launch rule, the share extension's inbox, and
// sync to a server that isn't there. Run by scripts/apple/package-check.sh.
import FlowieFFI
import FlowieInbox
import FlowieUI
import Foundation

func check(_ ok: Bool, _ what: String) {
    if !ok {
        FileHandle.standardError.write("FAILED: \(what)\n".data(using: .utf8)!)
        exit(1)
    }
}

@MainActor
func run() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("flowie-ui-check-\(UUID().uuidString)")
    let docs = try OutlineStore.open(databaseAt: dir.appendingPathComponent("outline.sqlite"))
    let home = docs.page(.home)
    home.add("groceries")
    check(home.rows.map(\.text) == ["groceries"], "added at the end of Home")
    let groceries = home.rows[0]
    _ = try docs.outline.create(parent: groceries.id, index: 0, text: "milk")
    home.reload()
    check(home.rows.count == 2 && home.rows[0].hasChildren, "the child shows under it")

    var store = docs.page(.bullet(groceries.id))
    check(store.root == groceries.id && store.rows.map(\.text) == ["milk"], "a bullet opens as its page")
    check(store.info?.title == "groceries" && store.info?.path.isEmpty == true, "the page knows its bullet")
    store.add("bread")
    check(store.rows.map(\.text) == ["milk", "bread"], "adding goes to the page shown")
    store.toggle(store.rows[0])
    check(store.rows[0].completed, "ticked off")
    store.setText(store.rows[1], "rye bread")
    check(store.rows[1].text == "rye bread", "edited")
    // Typing reads back only its row: a bullet added behind the store's back doesn't show yet.
    _ = try docs.outline.create(parent: store.root, index: 2, text: "behind")
    store.setText(store.rows[1], "rye bread 中文 ✓")
    check(store.rows.map(\.text) == ["milk", "rye bread 中文 ✓"], "typing reads only its row: \(store.rows.map(\.text))")
    store.reload()
    check(store.rows.count == 3, "the page read again shows it")
    store.delete(store.rows[2])
    store.setText(store.rows[1], "rye bread")
    store.delete(store.rows[1])
    check(store.rows.count == 1, "deleted")
    store.undo()
    check(store.rows.count == 2, "undo brings it back")
    // Home took each edit made on the bullet's page.
    check(home.rows.map(\.text) == ["groceries", "milk", "rye bread"], "Home follows another page's edits: \(home.rows.map(\.text))")
    store = home
    check(store.root == nil, "Home")
    store.indent(store.rows[2])
    check(store.rows.map(\.depth) == [0, 1, 2], "indented under milk")
    store.outdent(store.rows[2])
    store.outdent(store.rows[2])
    check(store.rows.map(\.depth) == [0, 1, 0], "outdented to Home")
    store.undo()
    check(store.rows.map(\.depth) == [0, 1, 1], "undo outdents one step back")
    check(home.childCount(home.rows[0]) == 2 && home.childCount(home.rows[1]) == 0, "children counted")
    home.toggleFold(home.rows[0])
    check(home.childCount(home.rows[0]) == 2, "a collapsed row's children counted")
    check(try docs.outline.pageRows(root: nil) == docs.outline.page(root: nil), "the packed page reads as the page")
    home.toggleFold(home.rows[0])
    home.toggle(home.rows[1])
    home.setNote(home.rows[2], "a note, 中文")
    check(try docs.outline.pageRows(root: nil) == docs.outline.page(root: nil), "with a note and a completed row too")
    check(try docs.outline.pageRows(root: home.rows[0].id) == docs.outline.page(root: home.rows[0].id), "a bullet's page")
    home.undo()
    home.undo()

    // VoiceOver's rotors: siblings under the same parent, and the parent.
    let depths = [0, 1, 2, 1, 0, 1]
    check(RowNavigation.sibling(of: 1, in: depths, forward: true) == 3, "next sibling skips deeper rows")
    check(RowNavigation.sibling(of: 3, in: depths, forward: true) == nil, "no sibling past the parent's children")
    check(RowNavigation.sibling(of: 3, in: depths, forward: false) == 1, "previous sibling")
    check(RowNavigation.sibling(of: 0, in: depths, forward: true) == 4, "top-level sibling")
    check(RowNavigation.parent(of: 2, in: depths) == 1 && RowNavigation.parent(of: 5, in: depths) == 4, "parent")
    check(RowNavigation.parent(of: 4, in: depths) == nil, "no parent at the top")
    check(RowNavigation.childCount(of: 0, in: depths) == 2 && RowNavigation.childCount(of: 2, in: depths) == 0, "child count")

    // Return and Backspace, as on the desktop (UTF-16 offsets).
    store.enter(store.rows[2], from: 4, to: 4)
    check(store.rows.map(\.text) == ["groceries", "milk", "rye ", "bread"], "Return splits at the caret: \(store.rows.map(\.text))")
    check(store.focus == Focus(id: store.rows[3].id, start: 0, end: 0), "the caret goes to the new bullet")
    store.backspaceAtStart(store.rows[3])
    check(store.rows.map(\.text) == ["groceries", "milk", "rye bread"], "Backspace at the start joins it back")
    check(store.focus == Focus(id: store.rows[2].id, start: 4, end: 4), "the caret goes where they meet")
    store.undo()
    check(store.rows.map(\.text) == ["groceries", "milk", "rye ", "bread"], "undo of Backspace")
    store.undo()
    check(store.rows.map(\.text) == ["groceries", "milk", "rye bread"], "undo of Return")
    check(store.focus == Focus(id: store.rows[2].id, start: 4, end: 4), "undo puts the caret back")
    // Offsets count UTF-16, past CJK and emoji: 日 is one unit, 😀 two.
    store.setText(store.rows[1], "日😀milk")
    store.enter(store.rows[1], from: 3, to: 3)
    check(store.rows.map(\.text) == ["groceries", "日😀", "milk", "rye bread"], "Return after an emoji: \(store.rows.map(\.text))")
    store.backspaceAtStart(store.rows[2])
    check(store.focus == Focus(id: store.rows[1].id, start: 3, end: 3), "the caret after the emoji")

    // Move up and down, as the desktop's Move Up / Move Down.
    check(store.rows.map(\.text) == ["groceries", "日😀milk", "rye bread"], "before moving: \(store.rows.map(\.text))")
    store.moveUp(store.rows[2])
    check(store.rows.map(\.text) == ["groceries", "rye bread", "日😀milk"], "moved up: \(store.rows.map(\.text))")
    store.moveDown(store.rows[1])
    check(store.rows.map(\.text) == ["groceries", "日😀milk", "rye bread"], "moved down: \(store.rows.map(\.text))")

    // A page view hears each change inside the edit, with the caret's new place already
    // known: so a second Return right after the first goes to the new row.
    var heard: [(PageChange, Focus?)] = []
    store.onChange = { change in heard.append((change, store.focus)) }
    store.enter(store.rows[2], from: 9, to: 9)
    let first = store.rows[3]
    check(heard.count == 1 && heard[0].0 == .rows && heard[0].1 == Focus(id: first.id, start: 0, end: 0), "Return tells the page where the caret goes: \(heard)")
    store.enter(first, from: 0, to: 0)
    check(store.rows.count == 5 && heard.last?.1?.id == store.rows[4].id, "a second Return splits the new row: \(store.rows.map(\.text))")
    heard = []
    store.setText(store.rows[4], "jam")
    check(heard.count == 1 && heard[0].0 == .content([store.rows[4].id]), "typing tells only its row: \(heard)")
    store.onChange = nil
    store.add("", focus: true)
    check(store.focus?.id == store.rows.last?.id && store.rows.last?.text == "", "a row added at the end takes the caret")

    try checkShell(docs, home: home)
    try checkCapture(docs)

    docs.startSync(server: "http://127.0.0.1:9", token: "t")
    let deadline = Date().addingTimeInterval(10)
    while Date() < deadline {
        if case .offline = docs.syncStatus { break }
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
    }
    guard case .offline = docs.syncStatus else { check(false, "an unreachable server shows as offline: \(docs.syncStatus)"); return }
    docs.stopSync()
    check(docs.syncStatus == .off, "sync stops")
    print("FlowieUI check: ok")
}

/// Quick capture (step 6): the capture entries put the caret on an empty last row of today's
/// journal, made once; "Add to Today's Journal" appends text, which pages showing the day read.
@MainActor
func checkCapture(_ docs: OutlineStore) throws {
    let today = LaunchMemory.today
    let day = docs.page(.day(today))
    let before = day.rows.map(\.text)
    try docs.captureToday()
    guard let capture = docs.capture else { check(false, "a capture is asked for"); return }
    check(capture.day == today && day.rows.last?.id == capture.row && day.rows.last?.text == "", "capture goes to an empty last row: \(day.rows.map(\.text))")
    check(day.rows.count == before.count + (before.last == "" ? 0 : 1), "at most one row is made")
    try docs.captureToday()
    check(docs.capture?.row == capture.row && docs.capture != capture, "capturing again reuses the row, as a new capture")
    check(day.rows.count == before.count + (before.last == "" ? 0 : 1), "no second empty row")
    // Visiting the day neither adds nor focuses anything.
    let visit = docs.page(.day(today))
    check(visit.rows == day.rows && visit.focus == nil, "visiting Today changes nothing")

    // Typing in the capture row, then Add to Today's Journal: the row being typed in stays.
    day.editing(day.rows.last)
    let typed = day.rows.map(\.text)
    check(try docs.appendToToday("  from **Siri** 日😀  \n\nsecond line"), "text added")
    check(Array(day.rows.suffix(3).map(\.text)) == ["", "from **Siri** 日😀", "second line"], "one bullet a line, after the row being typed in: \(day.rows.map(\.text))")
    check(visit.rows.map(\.text) == day.rows.map(\.text), "other views of the day read it")
    check(try !docs.appendToToday(" \n "), "blank text adds nothing")
    docs.finishEditing()
    day.undo()
    check(day.rows.map(\.text) == typed, "Add to Today's Journal is one undo step: \(day.rows.map(\.text))")
    day.redo()
    try docs.flush()
}

/// What the shell (step 4) builds on: the journal, folding, stars, search, Move To, Hide
/// Completed, Recently Deleted, and pages off screen catching up.
@MainActor
func checkShell(_ docs: OutlineStore, home: PageModel) throws {
    // A day of the journal shows nothing, and makes nothing, until written in.
    let day = docs.page(.day("2026-11-27"))
    check(day.isUnmadeDay && day.rows.isEmpty && day.root == nil, "a day not made yet is empty")
    let before = home.rows.count
    day.add("", focus: true)
    check(!day.isUnmadeDay && day.rows.count == 1, "writing makes the day, with its blank first line: \(day.rows.map(\.text))")
    check(day.focus?.id == day.rows[0].id, "the caret goes to it")
    check(home.rows.count > before && home.rows.contains { $0.text == "Journal" }, "Home shows the journal")
    day.setText(day.rows[0], "wrote")
    // Opening the same day again (another tab, or the next launch) finds the same page.
    let again = docs.page(.day("2026-11-27"))
    check(again.root == day.root && again.rows.map(\.text) == ["wrote"], "one page per day")
    again.add("more")
    check(again.rows.map(\.text) == ["wrote", "more"], "added to the day")
    check(day.rows.map(\.text) == ["wrote", "more"], "the other view of the day follows")

    // Folding.
    let journalRow = home.rows.first { $0.text == "Journal" }!
    let shown = home.rows.count
    home.toggleFold(journalRow)
    check(home.rows.count < shown && home.rows.first { $0.text == "Journal" }!.collapsed, "folded: \(home.rows.map(\.text))")
    home.toggleFold(home.rows.first { $0.text == "Journal" }!)
    check(home.rows.count == shown, "unfolded")

    // Stars.
    let groceries = home.rows[0]
    docs.setStarred(groceries.id, true)
    check(docs.starred().map(\.id) == [groceries.id], "starred")
    let page = docs.page(.bullet(groceries.id))
    check(page.info?.starred == true, "the page shows it starred")
    docs.setStarred(groceries.id, false)
    check(page.info?.starred == false && docs.starred().isEmpty, "unstarred")

    // Search with filters; the path names where a hit is.
    let hits = docs.search("milk is:done")
    check(hits.map(\.title) == ["日😀milk"] && hits[0].pathLine() == "groceries", "search: \(hits.map(\.title))")
    check(BulletView.line(["a very long first bullet", "b", "c", "the last one"], limit: 30) == "a very long first bullet › … › the last one", "paths cut in the middle")

    // Move To: the picker leaves out the bullet itself; it moves as the last child.
    let rye = home.rows.first { $0.text == "rye bread" }!
    check(!docs.quickFind("", excluding: [groceries.id]).contains { $0.id == rye.id }, "not under itself")
    home.move(rye.id, to: day.root)
    check(day.rows.last?.text == "rye bread", "moved to the end of the day: \(day.rows.map(\.text))")
    check(!home.rows.contains { $0.id == rye.id && $0.depth == 1 }, "gone from under groceries")
    home.undo()
    check(home.rows.contains { $0.id == rye.id }, "undo moves it back")

    // Hide Completed: every page reads again.
    let milkRow = page.rows.first { $0.text == "日😀milk" }!
    check(milkRow.completed && docs.search("milk is:open").isEmpty, "milk was ticked off")
    docs.setHideCompleted(true)
    check(!page.rows.contains { $0.id == milkRow.id } && !home.rows.contains { $0.id == milkRow.id }, "completed rows hidden")
    docs.setHideCompleted(false)
    check(page.rows.contains { $0.id == milkRow.id }, "shown again")

    // Recently Deleted: restore only.
    page.delete(page.rows.first { $0.id == milkRow.id }!)
    let deleted = docs.trashed()
    check(deleted.first?.id == milkRow.id && deleted.first?.count == 1, "in Recently Deleted, newest first: \(deleted.map(\.text))")
    let restored = docs.restore(milkRow.id)
    check(restored?.path.first?.id == groceries.id && page.rows.contains { $0.id == milkRow.id }, "restored where it was")
    check(!docs.trashed().contains { $0.id == milkRow.id }, "gone from Recently Deleted")

    // A page off screen reads what changed when it shows again.
    page.isVisible = false
    home.add("while away")
    page.add("on the page")
    home.isVisible = false
    page.add("unseen by Home")
    check(!home.rows.contains { $0.text == "unseen by Home" }, "Home off screen waits")
    home.isVisible = true
    check(home.rows.contains { $0.text == "unseen by Home" }, "and catches up when shown")
    page.isVisible = true
    check(docs.link(groceries.id) == "[groceries](flowie:\(groceries.id))", "copy link")
    print("Shell check: ok")
}

/// The launch rule, for each window's history.
func checkLaunchRule() {
    let defaults = UserDefaults(suiteName: "flowie-launch-check-\(UUID().uuidString)")!
    LaunchMemory.defaults = defaults
    let noon = ISO8601DateFormatter().date(from: "2026-11-27T12:00:00Z")!
    let day = LaunchMemory.day(of: noon)
    check(LaunchMemory.start(window: "w1", at: noon) == .new, "a new user starts fresh")
    check(!LaunchMemory.homeHintGone, "and sees the hint")
    var history = PageHistory(.home)
    history.push(PageEntry(.bullet("abc")))
    history.update(history.current.id) { $0.memory = PageMemory(topRow: "r1", offset: 12.5, focus: "r2", caret: 3) }
    history.push(PageEntry(.bullet("def")))
    history.goBack()
    let place = LaunchMemory.Place(tab: "home", history: history, singlePane: true)
    LaunchMemory.leave(place, window: "w1", at: noon)
    check(LaunchMemory.start(window: "w1", at: noon.addingTimeInterval(1800)) == .place(place), "back within the hour: where it was, forward pages, scroll and caret too")
    if case .place(let back) = LaunchMemory.start(window: "w1", at: noon.addingTimeInterval(1800)) {
        check(back.history.current.memory == PageMemory(topRow: "r1", offset: 12.5, focus: "r2", caret: 3) && back.history.canGoForward && back.singlePane, "the page as it was left")
    }
    check(LaunchMemory.start(window: "w1", at: noon.addingTimeInterval(3700)) == .today, "away over an hour: today")
    // Each window has its own; a window not seen before takes the last one left.
    let other = LaunchMemory.Place(tab: "today", history: PageHistory(.day(day)))
    LaunchMemory.leave(other, window: "w2", at: noon.addingTimeInterval(60))
    check(LaunchMemory.start(window: "w1", at: noon.addingTimeInterval(600)) == .place(place), "a window's own history")
    check(LaunchMemory.start(window: "w3", at: noon.addingTimeInterval(600)) == .place(other), "a new window: the last one left")
    let nextDay = LaunchMemory.date(of: LaunchMemory.day(day, offset: 1))!.addingTimeInterval(60)
    LaunchMemory.leave(place, window: "w1", at: nextDay.addingTimeInterval(-120))
    check(LaunchMemory.start(window: "w1", at: nextDay) == .today, "the date changed: today")
    check(LaunchMemory.day("2026-12-31", offset: 1) == "2027-01-01" && LaunchMemory.day("2026-03-01", offset: -1) == "2026-02-28", "days around")
    LaunchMemory.defaults = .standard
    print("Launch rule check: ok")
}

/// A window's history: the desktop's Back and Forward, opening from
/// either pane, the journal's days replacing their entry, and pages since deleted left out.
func checkPageHistory() {
    let a = PageRef.bullet("a"), b = PageRef.bullet("b"), c = PageRef.bullet("c"), d = PageRef.bullet("d")
    var history = PageHistory(.home)
    check(!history.canGoBack && !history.canGoForward && history.previous == nil, "one page: nowhere to go")
    history.push(PageEntry(a, opener: "a"))
    history.push(PageEntry(b))
    check(history.entries.map(\.page) == [.home, a, b] && history.index == 2, "pushed")
    check(history.previous?.page == a && history.current.page == b, "two panes: the page before on the left")
    check(history.goBack() && history.current.page == a && history.canGoForward, "back")
    check(history.goBack() && !history.goBack() && history.current.page == .home, "back to the start, and no further")
    check(history.goForward() && history.goForward() && !history.goForward() && history.current.page == b, "forward to the end, and no further")
    check(history.backList.map(\.entry.page) == [a, .home] && history.forwardList.isEmpty, "back menu, nearest first")
    // Opening from the right pane (the current page) pushes and drops what was ahead.
    history.go(to: 1)
    history.push(PageEntry(c))
    check(history.entries.map(\.page) == [.home, a, c] && history.index == 2, "a new page drops the forward pages: \(history.entries.map(\.page))")
    // From the left pane: the right pane is replaced, the left one stays.
    history.open(PageEntry(d, opener: "x"), from: 1)
    check(history.entries.map(\.page) == [.home, a, d] && history.index == 2 && history.current.opener == "x", "the left pane replaces the right")
    history.goBack()
    history.goBack()
    history.open(PageEntry(a, opener: "y"), from: 0)
    check(history.entries.map(\.page) == [.home, a, d] && history.index == 1 && history.current.opener == "y", "the page already next is gone forward to, keeping the rest")
    history.open(PageEntry(a), from: 1)
    check(history.entries.count == 3 && history.index == 1, "a link to the page itself opens nothing")
    // The journal's days and Up a Level replace their entry in place, keeping the other pane.
    var days = PageHistory(.day("2026-11-27"))
    let id = days.current.id
    days.update(id) { $0.topRow = "r"; $0.offset = 4 }
    days.replace(at: 0, with: .day("2026-11-28"))
    check(days.entries.count == 1 && days.current.id == id && days.current.page == .day("2026-11-28") && days.current.topRow == nil, "another day, the same entry")
    var panes = PageHistory(.bullet("child"))
    panes.push(PageEntry(.bullet("essay"), opener: "essay"))
    let rightID = panes.current.id
    panes.replace(at: 0, with: .bullet("parent"), opener: nil, reveal: "child")
    check(panes.index == 1 && panes.current.id == rightID && panes.current.page == .bullet("essay"), "Up a Level on the left pane leaves the right pane alone")
    check(panes.previous?.page == .bullet("parent") && panes.previous?.reveal == "child", "and switches the left pane in place, pointing out the bullet left")
    // Pages since deleted are left out, and the same page twice in a row becomes one.
    var gone = PageHistory(.home)
    for page in [a, b, a, c] { gone.push(PageEntry(page)) }
    gone.go(to: 3)
    gone.prune { $0 != b }
    check(gone.entries.map(\.page) == [.home, a, c] && gone.current.page == a, "deleted pages left out: \(gone.entries.map(\.page)) at \(gone.index)")
    gone.prune { _ in false }
    check(gone.entries.map(\.page) == [.home], "never empty")
    // It keeps the last hundred pages.
    var long = PageHistory(.home)
    for i in 0..<150 { long.push(PageEntry(.bullet("\(i)"))) }
    check(long.entries.count == PageHistory.limit && long.current.page == .bullet("149") && long.index == PageHistory.limit - 1, "the oldest pages go")
    // Saved and read back (LaunchMemory).
    let data = try! JSONEncoder().encode(history)
    check(try! JSONDecoder().decode(PageHistory.self, from: data) == history, "saved and read back")
    check(PageHistory(entries: [], index: 0) == nil && PageHistory(entries: history.entries, index: 9)?.index == 2, "a saved history is checked")
    check(PageRef.search("x").identity == PageRef.search("y").identity && PageRef.day("1").identity != PageRef.day("2").identity, "a search stays one page while typed")
    print("Page history check: ok")
}

/// Where the panes go: one page fills the window, and narrows into
/// the left pane as the next comes in; a swipe goes part of the way.
func checkPaneLayout() {
    let two = PaneLayout(width: 1000, twoUp: true)
    check(two.place(0, at: 0) == (0, 1000) && two.place(1, at: 0) == (1000, 500), "alone, full width; the next waits past the edge")
    check(two.place(0, at: 1) == (0, 500) && two.place(1, at: 1) == (500, 500) && two.place(2, at: 1) == (1000, 500), "two panes")
    check(two.place(0, at: 1, dragged: 250, towards: 0) == (0, 750) && two.place(1, at: 1, dragged: 250, towards: 0) == (750, 500), "swiping back halfway widens the left pane halfway")
    check(two.place(0, at: 0, dragged: 80, towards: nil) == (80, 1000), "nowhere to go: the page moves with the finger")
    let one = PaneLayout(width: 800, twoUp: false)
    check(one.step == 800 && one.place(2, at: 1) == (800, 800) && one.place(1, at: 1, dragged: -400, towards: 2) == (-400, 800), "one pane slides a page at a time")
    print("Pane layout check: ok")
}

/// The iOS app's outline moves into the App Group container whole, and only when the
/// container has none.
@MainActor
func checkLocation() throws {
    let fm = FileManager.default
    let base = fm.temporaryDirectory.appendingPathComponent("flowie-location-check-\(UUID().uuidString)")
    let old = base.appendingPathComponent("support/Flowie")
    let new = base.appendingPathComponent("group/Library/Application Support/Flowie")
    do {
        let store = try OutlineStore.open(databaseAt: old.appendingPathComponent(OutlineLocation.fileName))
        store.page(.home).add("kept across the move")
        // Not flushed: what is queued is saved when the outline closes.
    }
    try fm.createDirectory(at: old.appendingPathComponent("flowie.sqlite.images/ab"), withIntermediateDirectories: true)
    try Data("img".utf8).write(to: old.appendingPathComponent("flowie.sqlite.images/ab/abcd"))
    let moved = OutlineLocation.adopt(from: old, to: new)
    check(moved == new.appendingPathComponent(OutlineLocation.fileName), "the database is in the container")
    check(!fm.fileExists(atPath: old.path), "the old folder moved")
    check(fm.fileExists(atPath: new.appendingPathComponent("flowie.sqlite.images/ab/abcd").path), "images moved with it")
    let store = try OutlineStore.open(databaseAt: moved).page(.home)
    check(store.rows.map(\.text) == ["kept across the move"], "the outline reads the same: \(store.rows.map(\.text))")

    // Both places have one: the container's is used, the old one is left alone.
    try fm.createDirectory(at: old, withIntermediateDirectories: true)
    try Data("old".utf8).write(to: old.appendingPathComponent(OutlineLocation.fileName))
    check(OutlineLocation.adopt(from: old, to: new) == moved, "the container's database wins")
    check(fm.fileExists(atPath: old.appendingPathComponent(OutlineLocation.fileName).path), "and the old one stays")

    // A container folder without a database is kept aside, not replaced.
    let other = base.appendingPathComponent("group2/Flowie")
    try fm.createDirectory(at: other, withIntermediateDirectories: true)
    try Data("x".utf8).write(to: other.appendingPathComponent("stray.txt"))
    OutlineLocation.adopt(from: old, to: other)
    check(fm.fileExists(atPath: other.appendingPathComponent(OutlineLocation.fileName).path), "moved into the container")
    let aside = try fm.contentsOfDirectory(atPath: other.deletingLastPathComponent().path).filter { $0.hasPrefix("Flowie (before move") }
    check(aside.count == 1, "the stray folder is kept aside: \(aside)")
    try? fm.removeItem(at: base)
    print("Outline location check: ok")
}

/// Rows not being edited show their markup rendered: syntax hidden, long addresses cut
/// in the middle, and a tap's place mapped back to the stored text; notes save as one step.
@MainActor
func checkRendering() throws {
    // 日 is one UTF-16 unit, 😀 two.
    let id = String(repeating: "ab", count: 16)
    let stored = "日😀 **粗体** [链接](flowie:\(id)) #标签 $x^2$"
    let shown = RenderedText(stored)
    check(shown.string == "日😀 粗体 链接 #标签 $x^2$", "syntax hidden, math kept as source: \(shown.string)")
    let bold = shown.pieces.first { $0.run.bold }
    check(bold?.text == "粗体" && bold?.shown == 4..<6 && bold?.stored == 6..<8, "bold maps back past the emoji and **")
    check(shown.storedOffset(0) == 0 && shown.storedOffset(3) == 3, "before the bold, as stored")
    check(shown.storedOffset(5) == 7, "inside the bold")
    check(shown.storedOffset(6) == 8, "at its end: before the closing **")
    let link = shown.pieces.first { if case .link(_, let bullet) = $0.run.kind { return bullet == id }; return false }
    check(link?.text == "链接", "a flowie: link shows its label")
    check(shown.storedOffset(shown.string.utf16.count) == stored.utf16.count, "the end is the end")
    check(shown.piece(at: 4)?.text == "粗体" && shown.piece(at: 99) == nil, "the piece under a place")

    // Long web addresses: about 28 characters, cut in the middle; a caret in the "…" goes
    // past the middle.
    let url = "https://example.com/a/very/long/path/to/some/page.html"
    let cut = RenderedText("see \(url) ok")
    let address = cut.pieces.filter { if case .link = $0.run.kind { return true }; return false }.map(\.text).joined()
    check(address.count == RenderedText.linkLimit && address.hasPrefix("https://example.co") && address.hasSuffix("page.html"), "cut: \(address)")
    check(address.contains("…"), "with an ellipsis")
    let ellipsis = cut.pieces.first { $0.text == "…" }!
    check(cut.storedOffset(ellipsis.shown.upperBound) == ellipsis.stored.upperBound, "after the ellipsis: past the middle")
    check(cut.storedOffset(cut.string.utf16.count) == ("see \(url) ok" as String).utf16.count, "the end after a cut address")
    check(RenderedText("https://short.example/x").string == "https://short.example/x", "short addresses stay whole")
    let longLabel = String(repeating: "中😀", count: 30)
    let longLink = RenderedText("[\(longLabel)](flowie:\(id))")
    check(longLink.string.count == 28 && longLink.storedOffset(longLink.string.utf16.count) == 1 + longLabel.utf16.count, "long label maps to its original end")
    check(RenderedText.webURL("https://example.org/页")?.host == "example.org" && RenderedText.webURL("HTTP://example.org") != nil, "web links")
    for unsupported in ["flowie:bad", "other:app", "file:///tmp/note", "//example.org", "https:"] {
        check(RenderedText.webURL(unsupported) == nil, "unsupported link: \(unsupported)")
    }
    let many = RenderedText(String(repeating: "**中😀** ", count: 1024))
    check(many.pieces.last?.shown.upperBound == 4 * 1024 && many.storedOffset(4 * 1024) == 8 * 1024, "many runs retain UTF-16 alignment")
    check(RenderedText("**not** markup", code: true).string == "**not** markup", "code blocks show as stored")
    check(RenderedText("").pieces.isEmpty && RenderedText("").storedOffset(0) == 0, "empty")

    // RaTeX math attachment UTF-16 invariant: valid formulas emit 1-unit `\u{FFFC}`, keeping
    // links and tags after the formula aligned to exact UTF-16 coordinates.
    let mathStored = "See $x^2 + y^2$ and [link](flowie:\(id)) #tag"
    let mathShown = RenderedText(mathStored, renderMath: true)
    check(mathShown.string == "See \u{FFFC} and link #tag", "math emits attachment placeholder: \(mathShown.string)")
    check(mathShown.hasMathAttachment && mathShown.accessibleString == "See $x^2 + y^2$ and link #tag", "accessible string preserves LaTeX")
    let mathPiece = mathShown.piece(at: 4)
    check(mathPiece?.math?.display == false && mathPiece?.shown == 4..<5 && mathPiece?.stored == 4..<15, "math piece shown=1 stored=11")
    let afterMathLink = mathShown.piece(at: 10)
    check(afterMathLink?.text == "link" && afterMathLink?.shown == 10..<14 && afterMathLink?.stored == 21..<25, "link after math keeps exact UTF-16 shown/stored ranges")
    let afterMathTag = mathShown.piece(at: 15)
    check(afterMathTag?.text == "#tag" && afterMathTag?.shown == 15..<19 && afterMathTag?.stored == (mathStored.utf16.count - 4)..<mathStored.utf16.count, "tag after math keeps exact UTF-16 shown/stored ranges")
    check(mathShown.storedOffset(4) == 4 && mathShown.storedOffset(5) == 15, "math attachment edges map to $...$ bounds")
    check(mathShown.storedOffset(10) == 20 && mathShown.storedOffset(11) == 22 && mathShown.storedOffset(14) == 25 && mathShown.storedOffset(15) == mathStored.utf16.count - 4, "storedOffset past math attachment stays exact")
    let stixShown = RenderedText(mathStored, renderMath: true, mathFont: .stix)
    check(stixShown.string == mathShown.string && stixShown.accessibleString == mathShown.accessibleString, "font selection preserves shown and accessible source")
    for offset in 0...mathShown.string.utf16.count {
        check(stixShown.storedOffset(offset) == mathShown.storedOffset(offset), "font selection preserves UTF-16 caret mapping")
    }
    let stixPiece = stixShown.piece(at: 4)?.math
    check(stixPiece?.requestedFont == .stix && stixPiece?.resolvedFont == .stix, "rendered text selects STIX")
    check(stixPiece?.scene != mathPiece?.math?.scene && stixPiece?.renderRevision != mathPiece?.math?.renderRevision, "font change replaces scene and render revision")
    let unsupported = #"See $\text{中文}$ #tag"#
    let fallbackClassic = RenderedText(unsupported, renderMath: true)
    let fallbackStix = RenderedText(unsupported, renderMath: true, mathFont: .stix)
    let classicItem = fallbackClassic.pieces.compactMap(\.math).first
    let stixFallback = fallbackStix.pieces.compactMap(\.math).first
    check(stixFallback?.requestedFont == .stix && stixFallback?.resolvedFont == .classic, "unsupported formula falls back as a whole")
    check(stixFallback?.scene == classicItem?.scene && fallbackStix.accessibleString == fallbackClassic.accessibleString, "fallback preserves scene and accessible source")
    check(stixFallback != classicItem, "requested font differentiates rendered attachment even when fallback scene is equal")
    let repairedMath = RenderedText(#"Broken $\sqrt{x$ and #tag"#, renderMath: true)
    check(repairedMath.hasMathAttachment && repairedMath.piece(at: repairedMath.string.utf16.count - 4)?.text == "#tag", "incomplete LaTeX renders tolerantly in place")
    let overNested = String(repeating: "{", count: 40) + "x" + String(repeating: "}", count: 40)
    let fallbackMath = RenderedText("Broken $\(overNested)$ and #tag", renderMath: true)
    let stixHardLimit = RenderedText("Broken $\(overNested)$ and #tag", renderMath: true, mathFont: .stix)
    check(!stixHardLimit.hasMathAttachment && stixHardLimit.string == fallbackMath.string, "STIX hard limit falls back to unchanged raw source")
    check(!fallbackMath.hasMathAttachment && fallbackMath.piece(at: fallbackMath.string.utf16.count - 4)?.text == "#tag", "hard-limit LaTeX falls back to raw source")

    // Thumbnails: at most 64pt high, the pixel size at 2×, and a placeholder of the same size
    // when the size isn't known.
    check(Thumbnail.size(width: 400, height: 100, maxWidth: 300) == CGSize(width: 200, height: 50), "small enough: half its pixels")
    check(Thumbnail.size(width: 1200, height: 900, maxWidth: 300) == CGSize(width: 85, height: 64), "at most 64pt high")
    check(Thumbnail.size(width: 4000, height: 200, maxWidth: 300) == CGSize(width: 300, height: 16), "at most the width, at least 16pt")
    check(Thumbnail.size(width: 0, height: 0, maxWidth: 300) == CGSize(width: 96, height: 64), "unknown: a placeholder")

    // The notes sheet saves through set_note: one undo step, the preview follows.
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("flowie-render-check-\(UUID().uuidString)")
    let docs = try OutlineStore.open(databaseAt: dir.appendingPathComponent("outline.sqlite"))
    let home = docs.page(.home)
    home.add("a bullet")
    home.setText(home.rows[0], "a bullet, typed")
    home.setNote(home.rows[0], "first line\nsecond \"line\"")
    check(home.rows[0].note == "first line\nsecond \"line\"", "the note is saved")
    home.setNote(home.rows[0], "又一条 -- \"备注\"")
    home.undo()
    check(home.rows[0].note == "first line\nsecond \"line\"", "a second sheet save is independent")
    home.undo()
    check(home.rows[0].note.isEmpty && home.rows[0].text == "a bullet, typed", "one undo step takes the note away only")
    home.undo()
    check(home.rows[0].text == "a bullet", "the previous undo step is the body edit")
    home.setText(home.rows[0], "**é**")
    home.setText(home.rows[0], "**e\u{301}**")
    check(home.rows[0].text.utf16.count == 6, "keep the stored spelling even for canonically equivalent input")
    try docs.outline.flush()
    try? FileManager.default.removeItem(at: dir)
    print("Rendering check: ok")
}

/// Extended bridge check: PackedRows (`isMirror`, `number`), `layoutMath`, `recolorText`,
/// `detectInlineTrigger`, batch edits, and `.flowie` share packages.
@MainActor
func checkExtendedBridge() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("flowie-bridge-check-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)

    let docs = try OutlineStore.open(databaseAt: dir.appendingPathComponent("outline.sqlite"))
    let o = docs.outline
    let a = try o.create(parent: nil, index: 0, text: "First\nLine 2").focus!.id
    let b = try o.createAfter(sibling: a, text: "Second #tag").focus!.id
    _ = try o.setKindMany(ids: [a, b], kind: "numbered")
    _ = try o.mirrorTo(ids: [a], parent: nil)

    // PackedRows decodes `isMirror` and `number` identically to `page(root:)`.
    let packed = try o.pageRows(root: nil)
    let unpacked = try o.page(root: nil)
    check(packed == unpacked, "pageRows matches page with numbered & mirror rows")
    check(packed[0].text == "First\nLine 2" && packed[0].number == 1 && packed[1].number == 2 && packed[2].isMirror, "multiline, numbers, and mirror flag")

    // Summaries: progress while open, the children while folded, and both kept by edits.
    let plan = try o.create(parent: nil, index: 3, text: "Plan").focus!.id
    let steps = try (0..<2).map { try o.create(parent: plan, index: UInt32($0), text: "step \($0)").focus!.id }
    _ = try o.setKindMany(ids: steps, kind: "todo")
    let page = docs.page(.home)
    page.reload()
    func planRow() -> RowView { page.rows.first { $0.id == plan }! }
    check(planRow().todosTotal == 2 && planRow().todosDone == 0, "to-dos counted")
    page.toggle(page.rows.first { $0.id == steps[0] }!)
    check(planRow().todosDone == 1, "the heading follows a to-do checked off below it")
    page.toggleFold(planRow())
    check(planRow().childCount == 2 && planRow().todosTotal == 0, "a folded row counts its children")
    check(try o.pageRows(root: nil) == o.page(root: nil), "pageRows matches page with summaries")
    _ = try o.delete(id: plan)

    // Editing with the syntax hidden: "中**粗体**x", markers at 1..<3 and 5..<7.
    let rich = "中**粗体**x"
    let hidden = HiddenMarkup(editedMarkup(text: rich, caret: 8))
    check(hidden.ranges == [1..<3, 5..<7], "hidden syntax")
    check(hidden.snapped(2) == 1 && hidden.snapped(4) == 4, "the caret stays out of hidden syntax")
    check(hidden.before(7, in: rich) == NSRange(location: 4, length: 1) && hidden.after(1, in: rich) == NSRange(location: 3, length: 1), "keys skip hidden syntax")
    check(HiddenMarkup(editedMarkup(text: "**粗**", caret: nil)).before(2, in: "**粗**") == nil, "Backspace at the start of what is shown")
    check(replaceText(text: rich, start: 3, end: 5, new: "", code: false, caret: nil).text == "中x", "formatting goes with its text")

    // The syntax the caret is in shows, and a formula opens as its source.
    let shown = HiddenMarkup(editedMarkup(text: rich, caret: 4))
    check(shown.ranges.isEmpty && shown.shown == [1..<3, 5..<7], "syntax shows at the caret")
    let sum = "和 $x^2$ 起"
    check(HiddenMarkup(editedMarkup(text: sum, caret: 4)).openFormula(at: 4) != nil, "a formula opens at the caret")
    check(HiddenMarkup(editedMarkup(text: sum, caret: 0)).openFormula(at: 0) == nil, "a formula stays laid out elsewhere")
    check(formulaKey(text: sum, start: 6, end: 6, key: .tab, oneLine: false)?.start == 7, "Tab leaves a formula")

    // What a card edits.
    let linked = "看 [说明](https://a.org) #项目"
    check(setLinkAddress(text: linked, at: 2, address: "b.org/x")?.text == "看 [说明](https://b.org/x) #项目", "a link's address")
    check(removeLink(text: linked, at: 2)?.text == "看 说明 #项目", "a link goes, its words stay")

    // Formatting, color, inline triggers, and RaTeX math scene.
    let recolored = recolorText(text: "hello", start: 0, end: 5, color: 4)
    check(recolored.text == "{blue}hello{/}" && activeTextColor(text: recolored.text, start: 6, end: 11) == 4, "recolorText & activeTextColor")
    let trig = detectInlineTrigger(text: "buy #ta", caretUtf16: 7)
    check(trig?.kind == .tag && trig?.query == "ta", "detectInlineTrigger")
    check(o.completeTags(sigil: "#", query: "ta", limit: 5).first?.tag == "#tag", "completeTags")
    let scene = layoutMath(source: #"\sqrt{x} + \sum_{i=1}^n i + \color{red}{y} + \text{中文}"#, display: true)
    check(scene != nil && !scene!.items.isEmpty, "layoutMath builds scene")
    let repairedScene = layoutMath(source: #"\sqrt{x + \foo"#, display: false)
    check(repairedScene != nil && !repairedScene!.items.isEmpty, "malformed math lays out tolerantly")
    check(validateMath(source: #"\sqrt{"#, display: false) != nil, "validateMath remains strict")
    let overNestedMath = String(repeating: "{", count: 40) + "x" + String(repeating: "}", count: 40)
    check(layoutMath(source: overNestedMath, display: false) == nil, "hard-limit math returns nil")

    // Templates surface synced custom display names, `/` abbreviations, and `is:template` search.
    docs.setTemplate(a, true)
    check(docs.isTemplate(a) && docs.templates().map(\.bullet.id) == [a], "setTemplate & templates()")
    check(docs.search("is:template").map(\.id) == [a], "is:template search on iOS")
    let customTpl = TemplateView(bullet: docs.templates()[0].bullet, name: "Aligned Equation", abbr: "align")
    check(customTpl.displayTitle == "Aligned Equation" && customTpl.slashSubtitle(templateLabel: "Template") == "/align · Template", "TemplateView title & subtitle")
    check(customTpl.slashMatchRank(query: "align", templateLabel: "Template") == 0, "exact abbreviation ranks first")
    check(customTpl.slashMatchRank(query: "ali", templateLabel: "Template") == 1, "abbreviation prefix matches")
    check(customTpl.slashMatchRank(query: "first", templateLabel: "Template") == 1, "underlying bullet title still matches")
    docs.setTemplate(a, false)
    check(docs.templates().isEmpty && docs.search("is:template").isEmpty, "unmark template")

    // Batch edits & `.flowie` package round-trip.
    let dups = try o.duplicateMany(ids: [a, b])
    check(dups.ids.count == 2, "duplicateMany")
    _ = try o.indentMany(ids: dups.ids, root: nil)
    _ = try o.outdentMany(ids: dups.ids, root: nil)
    _ = try o.deleteMany(ids: dups.ids)

    let pkgPath = dir.appendingPathComponent("shared.flowie").path
    try o.exportPackageToPath(root: a, destPath: pkgPath, includeCompletion: true, includeNotes: true, includeImages: true, authorName: "Tester")
    let other = try OutlineStore.open(databaseAt: dir.appendingPathComponent("other.sqlite")).outline
    let info = try other.inspectPackageAtPath(path: pkgPath)
    check(info.author == "Tester" && !info.alreadyImported, "inspectPackageAtPath")
    let imp = try other.importPackageAtPath(path: pkgPath, parent: nil, keepCompletion: true)
    let afterInfo = try other.inspectPackageAtPath(path: pkgPath)
    check(imp.count == 1 && afterInfo.alreadyImported, "importPackageAtPath")
    print("Extended bridge check: ok")
}

/// Reading mode: the page's edits do nothing, folding and stars still work, the setting is
/// kept for the next launch, and a capture turns it off ("Add to Today's Journal" writes past it).
@MainActor
func checkReadingMode() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("flowie-ui-check-\(UUID().uuidString)")
    let prefs = UserDefaults(suiteName: "flowie-prefs-check-\(UUID().uuidString)")!
    OutlineStore.defaults = prefs
    defer {
        OutlineStore.defaults = .standard
        LaunchMemory.defaults = .standard
        try? FileManager.default.removeItem(at: dir)
    }
    LaunchMemory.defaults = UserDefaults(suiteName: "flowie-hint-check-\(UUID().uuidString)")!
    let docs = try OutlineStore.open(databaseAt: dir.appendingPathComponent("outline.sqlite"))
    check(docs.showsHomeHint, "a new outline shows Home's hint")
    check(docs.toolbarActions == [.fold] && !docs.isToolbarCustomized, "only Fold is in the top-right toolbar by default")
    docs.setToolbar(.upLevel, true)
    docs.setToolbar(.fold, false)
    check(OutlineStore(outline: docs.outline).toolbarActions == [.upLevel], "toolbar choices persist across launches")
    docs.setToolbarOrder(pinned: [.star, .upLevel, .readingMode], menu: [.fold, .hideCompleted, .twoPanes, .copyLink])
    let reordered = OutlineStore(outline: docs.outline)
    check(reordered.toolbarActions == [.star, .upLevel, .readingMode], "toolbar priority order persists across launches")
    check(reordered.toolbarMenuActions == [.fold, .hideCompleted, .twoPanes, .copyLink], "menu order persists across launches")
    check(reordered.isToolbarCustomized, "reordered toolbar counts as customized")
    docs.setToolbarOrder(pinned: [], menu: ToolbarAction.sheetOrder)
    check(OutlineStore(outline: docs.outline).toolbarActions.isEmpty, "an empty toolbar stays empty rather than falling back to default")
    docs.resetToolbar()
    check(docs.toolbarActions == [.fold] && OutlineStore(outline: docs.outline).toolbarActions == [.fold] && !docs.isToolbarCustomized, "reset restores Fold alone")
    // A separate outline containing LaTeX proves that changing the device preference
    // doesn't write bullet text, alter the revision, or consume an undo step.
    let fontOutline = Outline.inMemory()
    let fontSource = #"See $\int_0^1 x^2\,dx$ #tag"#
    _ = try fontOutline.create(parent: nil, index: 0, text: fontSource)
    let fontStore = OutlineStore(outline: fontOutline)
    check(fontStore.mathFontChoice == .classic, "math font defaults to Classic")
    let beforeFontRevision = fontStore.revision
    let beforeFontUndo = fontOutline.canUndo()
    let beforeFontRows = try fontOutline.page(root: nil).map(\.text)
    fontStore.setMathFontChoice(.stix)
    check(fontStore.mathFontChoice == .stix && prefs.string(forKey: "mathFontChoice") == "stix_two_math", "STIX choice persisted locally")
    check(OutlineStore(outline: fontOutline).mathFontChoice == .stix, "STIX restored on reopen")
    let afterFontRows = try fontOutline.page(root: nil).map(\.text)
    check(fontStore.revision == beforeFontRevision && beforeFontRows == [fontSource] && afterFontRows == beforeFontRows && fontOutline.canUndo() == beforeFontUndo, "font preference does not edit the outline")
    fontStore.setMathFontChoice(.classic)
    check(prefs.string(forKey: "mathFontChoice") == "katex_classic", "return to Classic persisted")
    prefs.set("future-font", forKey: "mathFontChoice")
    check(OutlineStore(outline: fontOutline).mathFontChoice == .classic, "unknown stored font safely falls back")
    prefs.set("cambria_math", forKey: "mathFontChoice")
    check(OutlineStore(outline: fontOutline).mathFontChoice == .classic, "Windows-only stored font safely falls back on Apple")
    prefs.removeObject(forKey: "mathFontChoice")
    let home = docs.page(.home)
    check(!home.canFold && !home.hasDeepLevels, "an empty page can't fold")
    home.add("parent")
    check(!docs.showsHomeHint && !OutlineStore(outline: docs.outline).showsHomeHint, "an edit hides it for good")
    check(!home.canFold, "one flat level can't fold")
    _ = try docs.outline.create(parent: home.rows[0].id, index: 0, text: "child")
    home.reload()
    check(home.canFold && !home.hasDeepLevels, "two levels fold without Expand All")
    docs.setReadingMode(true)
    check(home.isReadOnly && prefs.bool(forKey: "readingMode"), "reading mode is on, and kept")
    check(OutlineStore(outline: docs.outline).readingMode, "a new launch is still in reading mode")
    let rows = home.rows
    home.add("new", focus: true)
    home.setText(rows[0], "changed")
    home.setNote(rows[0], "note")
    home.toggle(rows[0])
    home.indent(rows[1])
    home.outdent(rows[1])
    home.moveDown(rows[0])
    home.enter(rows[0], from: 0, to: 0)
    home.backspaceAtStart(rows[1])
    home.delete(rows[1])
    home.undo()
    check(home.rows.map(\.text) == ["parent", "child"] && home.rows == rows && home.focus == nil, "nothing edits in reading mode: \(home.rows.map(\.text))")
    home.toggleFold(rows[0])
    check(home.rows.count == 1 && home.rows[0].collapsed, "folding still works")
    check(home.canFold && !home.hasDeepLevels, "still knows its two levels while collapsed")
    check(home.foldState == nil, "folding a row by hand: the fold button goes neutral")
    home.fold(to: .expandAll)
    check(home.rows.count == 2 && home.foldState == .two, "on a two-level page, Expand All lands on Show 2 Levels")
    check(FoldLevel.after(nil, deep: false) == .collapseAll && FoldLevel.after(.collapseAll, deep: false) == .two && FoldLevel.after(.two, deep: false) == .collapseAll, "two levels step between Collapse All and Show 2 Levels")
    check(FoldLevel.after(nil, deep: true) == .collapseAll && FoldLevel.after(.collapseAll, deep: true) == .two && FoldLevel.after(.two, deep: true) == .expandAll && FoldLevel.after(.expandAll, deep: true) == .collapseAll, "deeper pages step through all three states")
    check(FoldLevel.available(deep: false) == [.collapseAll, .two] && FoldLevel.available(deep: true) == [.collapseAll, .two, .expandAll], "menu levels match page depth")
    docs.setStarred(rows[0].id, true)
    check(docs.bullet(rows[0].id)?.starred == true, "starring still works")
    check(try docs.appendToToday("from Siri") && docs.readingMode, "Add to Today's Journal writes, reading mode stays")
    try docs.captureToday()
    check(!docs.readingMode && !prefs.bool(forKey: "readingMode"), "a capture turns reading mode off")
    _ = try docs.outline.create(parent: rows[1].id, index: 0, text: "grandchild")
    home.reload()
    check(home.hasDeepLevels, "a third level brings in Expand All")
    home.fold(to: .expandAll)
    check(home.foldState == .expandAll, "Expand All kept on a three-level page")
    home.setText(home.rows[0], "edited")
    check(home.rows[0].text == "edited", "editing works again")
    try docs.flush()
    print("Reading mode check: ok")
}

/// The share extension's inbox: a share is written whole, goes into the journal page of its
/// day as a link named by its first line, and goes in once, also when the app was ended after
/// saving it but before deleting its file.
@MainActor
func checkShares() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("flowie-ui-check-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }
    let inbox = ShareInbox(directory: dir.appendingPathComponent("inbox"))
    let database = dir.appendingPathComponent("db/outline.sqlite")
    check(inbox.pending().isEmpty, "no inbox yet, nothing waiting")

    let day = "2026-11-20"
    let link = SharedItem(day: day, text: "Rust [book]\nread later", url: "https://doc.rust-lang.org/book/", created: Date(timeIntervalSince1970: 1))
    let note = SharedItem(day: "not a day", text: "  a thought  ", created: Date(timeIntervalSince1970: 2))
    try inbox.add(note)
    try inbox.add(link)
    let names = try FileManager.default.contentsOfDirectory(atPath: inbox.directory.path).sorted()
    check(names == ["\(link.id).json", "\(note.id).json"].sorted(), "one file a share, no temporary file left: \(names)")
    // Half a share being written (the temporary file) and a file that isn't one are left out.
    try Data("{\"id\":".utf8).write(to: inbox.directory.appendingPathComponent(".half.tmp"))
    try Data("garbage".utf8).write(to: inbox.directory.appendingPathComponent("bad.json"))
    check(inbox.pending() == [link, note], "the shares waiting, oldest first: \(inbox.pending())")
    check(FileManager.default.fileExists(atPath: inbox.directory.appendingPathComponent("bad.json.unreadable").path), "an unreadable file is set aside")
    check(note.journalDay == SharedItem.day(of: note.created), "a share without a day goes to the day it was made")
    let kept = try Data(contentsOf: inbox.directory.appendingPathComponent("\(link.id).json"))

    do {
        let docs = try OutlineStore.open(databaseAt: database)
        check(try docs.importShares(from: inbox) == 2, "both shares added")
        let page = docs.page(.day(day))
        check(page.rows.map(\.text) == ["[Rust (book)](https://doc.rust-lang.org/book/)", "read later"], "a link named by its first line, on its day: \(page.rows.map(\.text))")
        check(docs.page(.day(note.journalDay)).rows.map(\.text).last == "a thought", "plain text, trimmed")
        check(inbox.pending().isEmpty, "files deleted once saved")
        check(try docs.importShares(from: inbox) == 0, "nothing more to add")
    }

    // The app was ended after the save, before the file was deleted: the file is still there
    // at the next launch, and adds nothing.
    try kept.write(to: inbox.directory.appendingPathComponent("\(link.id).json"))
    let docs = try OutlineStore.open(databaseAt: database)
    let page = docs.page(.day(day))
    check(page.rows.count == 2, "the share was saved")
    check(try docs.importShares(from: inbox) == 0, "the share isn't added again")
    check(page.rows.map(\.text) == ["[Rust (book)](https://doc.rust-lang.org/book/)", "read later"], "no duplicate: \(page.rows.map(\.text))")
    check(inbox.pending().isEmpty, "its file is deleted now")
    // Deleted by the user, then its file turns up again: it stays deleted.
    page.delete(page.rows[0])
    try kept.write(to: inbox.directory.appendingPathComponent("\(link.id).json"))
    check(try docs.importShares(from: inbox) == 0 && page.rows.map(\.text) == ["read later"], "a share deleted since doesn't come back")
    print("Share inbox check: ok")
}

/// Deterministic checks for width-driven shell layout modes, the three iPad two-pane rules,
/// Up-a-Level deduplication, page fold depth (`1`, `2`, `3`, `All`), and `recentPages` tracking.
@MainActor
func checkShellRedesignAndTwoPaneRules() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("flowie-two-pane-check-\(UUID().uuidString)")
    let prefs = UserDefaults(suiteName: "flowie-two-pane-prefs-\(UUID().uuidString)")!
    OutlineStore.defaults = prefs
    defer {
        OutlineStore.defaults = .standard
        try? FileManager.default.removeItem(at: dir)
    }

    // 1. Width-only layout classification (`375×812` compact, `820×1180` portrait 680pt column, `1180×820` 2-pane).
    check(ShellLayoutMode.classify(size: CGSize(width: 375, height: 812)) == .compact, "375x812 classifies as compact")
    check(ShellLayoutMode.classify(size: CGSize(width: 820, height: 1180)) == .regularCentered, "820x1180 portrait classifies as centered 680pt single-pane")
    check(ShellLayoutMode.classify(size: CGSize(width: 1180, height: 820)) == .twoPane, "1180x820 landscape classifies as two-pane")
    check(ShellLayoutMode.classify(size: CGSize(width: 1180, height: 820), singlePane: true) == .regularCentered, "singlePane override keeps centered single-pane")
    check(ShellLayoutMode.columnMaxWidth == 680, "portrait column max width is 680pt")

    // Build an outline hierarchy for testing 2-pane rules, fold depth (1/2/3/All), and recentPages.
    let docs = try OutlineStore.open(databaseAt: dir.appendingPathComponent("outline.sqlite"))
    let home = docs.page(.home)
    home.add("Projects")
    home.add("Reading")
    let projectsID = home.rows[0].id
    let readingID = home.rows[1].id
    let iosID = try docs.outline.create(parent: projectsID, index: 0, text: "iOS Redesign").focus!.id
    let shellID = try docs.outline.create(parent: iosID, index: 0, text: "Floating Shell").focus!.id
    let leafID = try docs.outline.create(parent: shellID, index: 0, text: "7-Key Pill").focus!.id
    home.reload()

    // 2. Page fold depth (`1`, `2`, `3`, `All`) and stepFoldDepth.
    home.setFoldDepth(.one)
    check(home.effectiveFoldDepth == .one && home.rows.allSatisfy { $0.depth == 0 }, "fold depth 1 shows only depth 0")
    check(home.stepFoldDepth(expand: true) && home.effectiveFoldDepth == .two, "stepFoldDepth expands 1 -> 2")
    check(home.rows.contains { $0.id == iosID } && !home.rows.contains { $0.id == shellID }, "fold depth 2 shows 2 levels")
    check(home.stepFoldDepth(expand: true) && home.effectiveFoldDepth == .three, "stepFoldDepth expands 2 -> 3")
    check(home.rows.contains { $0.id == shellID } && !home.rows.contains { $0.id == leafID }, "fold depth 3 shows 3 levels")
    check(home.stepFoldDepth(expand: true) && home.effectiveFoldDepth == .all, "stepFoldDepth expands 3 -> All")
    check(home.rows.contains { $0.id == leafID }, "fold depth All unfolds all levels")
    check(home.stepFoldDepth(expand: false) && home.effectiveFoldDepth == .three, "stepFoldDepth collapses All -> 3")
    home.setFoldDepth(.all)

    // Active branch guide tracking.
    check(home.activeBranchID == nil || home.rows.contains { $0.id == home.activeBranchID }, "initial active branch valid")
    home.toggleFold(home.rows.first { $0.id == projectsID }!)
    check(home.activeBranchID == projectsID, "acting on a branch records activeBranchID")
    home.toggleFold(home.rows.first { $0.id == projectsID }!)

    // 3. All three 2-pane rules + Up-a-Level deduplication + recentPages tracking.
    let nav = Navigation(store: docs)
    nav.start(.new, store: docs)
    nav.updateWindowSize(CGSize(width: 1180, height: 820))
    check(nav.wide && nav.canSplit && nav.twoPanes && nav.layoutMode == .twoPane, "Navigation enters 2-pane mode at 1180x820")

    // Open Projects from Home (position 0 -> pushes `[Home, Projects]` at index 1).
    nav.open(PageEntry(.bullet(projectsID), opener: projectsID), from: 0, in: .window)
    check(nav.history(.window).entries.map(\.page) == [.home, .bullet(projectsID)] && nav.history(.window).index == 1, "initial open creates [Home, Projects]")

    // Rule 1: Left pane bullet dot (`position == firstShown == 0`) replaces ONLY the right pane, leaving Home on the left.
    nav.open(PageEntry(.bullet(readingID), opener: readingID), from: nav.firstShown(.window), in: .window)
    check(nav.history(.window).entries.map(\.page) == [.home, .bullet(readingID)] && nav.history(.window).index == 1, "Rule 1: left-pane dot replaces right pane only")
    check(nav.history(.window).current.opener == readingID, "Rule 1: opener recorded for left-pane highlight")

    // Switch right pane back to Projects, then test Rule 2 (Right pane bullet dot pushes and shifts both panes left).
    nav.open(PageEntry(.bullet(projectsID), opener: projectsID), from: nav.firstShown(.window), in: .window)
    nav.open(PageEntry(.bullet(iosID), opener: iosID), from: nav.history(.window).index, in: .window)
    check(nav.history(.window).entries.map(\.page) == [.home, .bullet(projectsID), .bullet(iosID)] && nav.history(.window).index == 2, "Rule 2: right-pane dot shifts both panes left to [Projects, iOS]")
    check(nav.history(.window).entries[nav.firstShown(.window)].page == .bullet(projectsID) && nav.history(.window).current.page == .bullet(iosID), "Rule 2: left=Projects, right=iOS")

    // Rule 3: Jump, Sidebar, Internal Link, and Today ALWAYS open in the right pane while leaving the left pane (`Projects`) untouched.
    let todayRef = PageRef.day(LaunchMemory.today)
    nav.showToday()
    check(nav.history(.window).entries[nav.firstShown(.window)].page == .bullet(projectsID) && nav.history(.window).current.page == todayRef, "Rule 3 (Today): opens in right pane, left stays Projects")

    nav.openFromSidebar(.bullet(readingID))
    check(nav.history(.window).entries[nav.firstShown(.window)].page == .bullet(projectsID) && nav.history(.window).current.page == .bullet(readingID), "Rule 3 (Sidebar): opens in right pane, left stays Projects")

    nav.openDestination(.bullet(shellID), opener: nil, reveal: leafID)
    check(nav.history(.window).entries[nav.firstShown(.window)].page == .bullet(projectsID) && nav.history(.window).current.page == .bullet(shellID) && nav.history(.window).current.reveal == leafID, "Rule 3 (Jump/Link): opens in right pane with reveal, left stays Projects")

    // Up-a-Level when right pane's parent is NOT in left pane (`shellID` -> `iosID`, left is `projectsID`): replaces right pane in place.
    nav.upLevel()
    check(nav.history(.window).entries[nav.firstShown(.window)].page == .bullet(projectsID) && nav.history(.window).current.page == .bullet(iosID), "Up a Level replaces right pane with parent iOS")

    // Up-a-Level when right pane's parent (`projectsID`) IS ALREADY in left pane: shifts both panes left (`[Home, Projects]`) so `projectsID` never appears twice!
    nav.upLevel()
    check(nav.history(.window).index == 1 && nav.history(.window).entries[0].page == .home && nav.history(.window).current.page == .bullet(projectsID), "Up a Level deduplicates when parent is already in left pane")

    // Recent pages tracking: visited bullet pages are deduplicated with most recent first, excluding Home and Today.
    check(!docs.recentPages.isEmpty && !docs.recentPages.contains(.home) && !docs.recentPages.contains(todayRef), "recentPages excludes Home and Today")
    check(docs.recentPages.contains(.bullet(projectsID)) && docs.recentPages.contains(.bullet(readingID)), "recentPages tracks visited pages: \(docs.recentPages)")

    // Width switch down to portrait (`820×1180`) and compact (`375×812`) preserves history while leaving 2-pane mode.
    nav.updateWindowSize(CGSize(width: 820, height: 1180))
    check(nav.wide && !nav.twoPanes && nav.layoutMode == .regularCentered, "820x1180 switches to regularCentered")
    nav.updateWindowSize(CGSize(width: 375, height: 812))
    check(!nav.wide && !nav.twoPanes && nav.layoutMode == .compact && !nav.sidebar, "375x812 switches to compact and closes sidebar")

    try docs.flush()
    print("Shell redesign & two-pane check: ok")
}

/// JSON-driven theme catalog & eye-care checks (`Themes/themes.json` -> `FlowieTheme`).
func checkThemes() {
    let originalDefaults = FlowieTheme.defaults
    let suiteName = "flowie-theme-check-\(UUID().uuidString)"
    let prefs = UserDefaults(suiteName: suiteName)!
    FlowieTheme.defaults = prefs
    defer {
        FlowieTheme.defaults = originalDefaults
        prefs.removePersistentDomain(forName: suiteName)
    }

    check(FlowieTheme.lightThemes.count == 6, "6 built-in light themes: \(FlowieTheme.lightThemes.map(\.id))")
    check(FlowieTheme.darkThemes.count == 6, "6 built-in dark themes: \(FlowieTheme.darkThemes.map(\.id))")

    let expectedLightIDs = [
        "flowie-light",
        "celadon-light",
        "daylight",
        "gruvbox-light",
        "rose-pine-dawn",
        "high-contrast-light",
    ]
    let expectedDarkIDs = [
        "flowie-dark",
        "amber-night",
        "everforest-dark",
        "catppuccin-mocha",
        "tokyonight",
        "high-contrast-dark",
    ]
    check(FlowieTheme.lightThemes.map(\.id) == expectedLightIDs, "light theme IDs match Desktop 1:1")
    check(FlowieTheme.darkThemes.map(\.id) == expectedDarkIDs, "dark theme IDs match Desktop 1:1")

    let lightEyeCare = FlowieTheme.lightThemes.filter(\.eyeCare).map(\.id)
    let darkEyeCare = FlowieTheme.darkThemes.filter(\.eyeCare).map(\.id)
    check(lightEyeCare == ["celadon-light"], "light eye-care theme is celadon-light: \(lightEyeCare)")
    check(darkEyeCare == ["amber-night", "everforest-dark"], "dark eye-care themes are amber-night and everforest-dark: \(darkEyeCare)")

    check(FlowieTheme.lightThemeID == "flowie-light" && FlowieTheme.darkThemeID == "flowie-dark", "defaults to flowie-light / flowie-dark")
    for info in FlowieTheme.lightThemes + FlowieTheme.darkThemes {
        check(!info.name.isEmpty && !info.zhName.isEmpty && !info.desktopDiff.isEmpty, "theme metadata populated for \(info.id)")
        check(info.bgHex.hasPrefix("#") && info.surfaceHex.hasPrefix("#") && info.accentHex.hasPrefix("#"), "swatch hexes valid for \(info.id)")
    }

    var notifications = 0
    let observer = NotificationCenter.default.addObserver(forName: FlowieTheme.didChangeNotification, object: nil, queue: nil) { _ in
        notifications += 1
    }
    defer { NotificationCenter.default.removeObserver(observer) }

    FlowieTheme.lightThemeID = "celadon-light"
    FlowieTheme.darkThemeID = "amber-night"
    check(FlowieTheme.lightThemeID == "celadon-light" && prefs.string(forKey: "flowie.lightTheme") == "celadon-light", "persists lightThemeID")
    check(FlowieTheme.darkThemeID == "amber-night" && prefs.string(forKey: "flowie.darkTheme") == "amber-night", "persists darkThemeID")
    check(notifications == 2, "posts FlowieTheme.didChangeNotification on change")

    // Unknown IDs are ignored safely.
    FlowieTheme.lightThemeID = "non-existent"
    check(FlowieTheme.lightThemeID == "celadon-light" && notifications == 2, "ignores unknown theme ID")
    print("Theme catalog check: ok")
}

func checkCalendarGrid() {
    let weekdays = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
    for month in 1...12 {
        let grid = CalendarGridCell.build(weekdaySymbols: weekdays, year: 2026, month: month)
        check(
            grid.cells.count == weekdays.count + grid.leading + grid.days,
            "calendar 2026-\(month) cell count matches headers + leading + days"
        )
        check(
            Set(grid.cells.map(\.id)).count == grid.cells.count,
            "calendar 2026-\(month) cell identifiers are globally unique inside LazyVGrid"
        )
        let days = grid.cells.compactMap { cell -> Int? in
            if case .day(let day) = cell { return day }
            return nil
        }
        check(days == Array(1...grid.days), "calendar 2026-\(month) preserves days 1...\(grid.days)")
        if month == 12 {
            // Dec 1, 2026 is Tuesday -> 1 leading Monday blank + 31 days + 7 weekday headers = 39 cells.
            check(grid.leading == 1 && grid.days == 31 && grid.cells.count == 39, "December 2026 has leading=1, days=31, cells=39")
        }
    }
    print("Calendar grid check: ok")
}

@MainActor
func checkTutorial() async throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("flowie-tutorial-check-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)

    let enLines = FlowieTutorial.source(locale: "en").split(separator: "\n", omittingEmptySubsequences: false).count
    let zhLines = FlowieTutorial.source(locale: "zh-Hans").split(separator: "\n", omittingEmptySubsequences: false).count
    check(enLines == zhLines && enLines >= 15, "en and zh-Hans tutorials have matching concise line counts (\(enLines) vs \(zhLines))")

    for locale in ["en", "zh-Hans"] {
        let db = dir.appendingPathComponent("tutorial-\(locale).sqlite")
        let docs = try OutlineStore.open(databaseAt: db)
        let seededID = docs.seedTutorialIfNeeded(locale: locale)
        check(seededID != nil, "\(locale): seeds on brand-new database")
        check(docs.seedTutorialIfNeeded(locale: locale) == nil, "\(locale): does not seed twice")
        check(!docs.outline.canUndo(), "\(locale): first-launch seed is not an undo step")
        check(docs.starred().map(\.id) == [seededID!], "\(locale): tutorial root is starred")

        // Unfold all rows inside the tutorial to verify directives stripped and template vars survived.
        _ = try docs.outline.expandToLevel(root: seededID, levels: 10)
        let rows = try docs.outline.page(root: seededID)
        let combined = rows.map(\.text).joined(separator: "\n")
        check(combined.contains("{{date}}") && combined.contains("{{time}}"), "\(locale): preserves template placeholders")
        for directive in ["[collapsed]", "[star]", "[id:", "[mirror:", "(flowie:@"] {
            check(!combined.contains(directive), "\(locale): stripped directive \(directive)")
        }
        check(rows.contains(where: \.isMirror), "\(locale): includes live mirror row")

        // Deleting the seeded tutorial and reopening never re-seeds automatically; Settings can reopen it as 1 undo step.
        let home = docs.page(.home)
        home.delete(home.rows[0])
        try docs.flush()
        let reopened = try OutlineStore.open(databaseAt: db)
        check(reopened.seedTutorialIfNeeded(locale: locale) == nil, "\(locale): deleted tutorial never re-seeds")
        let manualID = reopened.openTutorial(locale: locale)
        check(manualID != nil && reopened.outline.canUndo(), "\(locale): openTutorial is undoable")
        _ = reopened.outline.undo()
        check(reopened.outline.isEmpty(), "\(locale): single undo removes reopened tutorial")
    }

    // First iCloud sync discards an untouched seeded tutorial when remote records arrive.
    let remote = Outline.inMemory()
    _ = remote.beginNativeSync(remote: "icloud")
    _ = try remote.create(parent: nil, index: 0, text: "Existing iCloud Page")
    let remoteHost = OutlineCloudHost(outline: remote, store: nil)
    let remoteSaves = await remoteHost.nextSaves(limit: 10)

    let freshDocs = try OutlineStore.open(databaseAt: dir.appendingPathComponent("fresh-icloud.sqlite"))
    let seeded = freshDocs.seedTutorialIfNeeded(locale: "en")!
    _ = freshDocs.outline.beginNativeSync(remote: "icloud")
    let host = OutlineCloudHost(outline: freshDocs.outline, store: freshDocs, firstSyncTutorial: freshDocs.outline.untouchedTutorial())
    _ = await host.onFetched(remoteSaves)
    let topTitles = try freshDocs.outline.page(root: nil).filter { $0.depth == 0 }.map(\.text)
    check(topTitles == ["Existing iCloud Page"] && freshDocs.bullet(seeded) == nil, "first iCloud fetch discards untouched local tutorial: \(topTitles)")
    print("Tutorial check: ok")
}

try run()
try checkShares()
try checkLocation()
checkLaunchRule()
checkPageHistory()
checkPaneLayout()
try checkRendering()
try checkExtendedBridge()
try checkReadingMode()
try checkShellRedesignAndTwoPaneRules()
checkThemes()
checkCalendarGrid()
try await checkTutorial()
