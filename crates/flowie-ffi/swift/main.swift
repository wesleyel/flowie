// A Swift program over the generated bindings: opens an outline, edits it, reads a page.
// Built and run by scripts/apple/ffi-swift-smoke.sh; exits non-zero if anything is off.
import Foundation

func check(_ ok: Bool, _ what: String) {
    if !ok {
        FileHandle.standardError.write("FAILED: \(what)\n".data(using: .utf8)!)
        exit(1)
    }
}

final class Waker: SyncObserver {
    func wake() {}
}

let dir = FileManager.default.temporaryDirectory.appendingPathComponent("flowie-ffi-smoke-\(UUID().uuidString)")
try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
let db = dir.appendingPathComponent("outline.sqlite").path

let outline = try Outline.open(db: db)
let first = try outline.create(parent: nil, index: 0, text: "From Swift").focus!.id
let child = try outline.create(parent: first, index: 0, text: "A child, 中文 ✓").focus!.id
let done = try outline.setCompleted(id: child, completed: true)
// An edit says what it changed: here one row, read back on its own.
check(done.changedIds == [child] && !done.structureChanged, "outcome: \(done)")
check(try outline.rows(ids: done.changedIds, root: nil).map(\.completed) == [true], "rows")
let page = try outline.page(root: nil)
check(page.map(\.text) == ["From Swift", "A child, 中文 ✓"], "page rows: \(page.map(\.text))")
check(page[1].depth == 1 && page[1].completed && page[0].hasChildren, "row details")
_ = try outline.delete(id: child)
check(try outline.page(root: nil).count == 1, "delete")
check(outline.undo().structureChanged, "undo")
check(try outline.page(root: nil).count == 2, "undo brings it back")
do {
    _ = try outline.setText(id: "not-an-id", text: "x")
    check(false, "an unknown id throws")
} catch FlowieError.NoSuchBullet {
}
// Return splits at the caret (UTF-16 offsets), Backspace at the start joins back.
let caret = try outline.enter(id: first, start: 4, end: 4, root: nil).focus!
// The children stay with the first half; the rest goes after them.
check(try outline.page(root: nil).map(\.text) == ["From", "A child, 中文 ✓", " Swift"], "Return splits")
// Backspace joins it to the row shown above it: the child.
let joined = try outline.backspaceAtStart(id: caret.id, root: nil).focus!
// The caret goes after "A child, 中文 ✓": 13 UTF-16 units.
check(joined.id == child && joined.start == 13, "Backspace joins: \(joined)")
check(try outline.page(root: nil).map(\.text) == ["From", "A child, 中文 ✓ Swift"], "joined")
check(outline.undo().structureChanged && outline.undo().structureChanged, "two undo steps")
check(try outline.page(root: nil)[0].text == "From Swift", "undone")
check(outline.syncStatus() == .off, "sync is off")

// The app's shell: the journal, folding, stars, search, Move To, Recently Deleted.
check(try outline.journalDay(date: "2026-11-27") == nil, "no day until written in")
let day = try outline.openDay(date: "2026-11-27")
check(try outline.journalDay(date: "2026-11-27") != nil && day.focus != nil, "the day is made, the caret on it")
// Quick capture: the day's empty first line takes the caret, then text replaces it.
let capture = try outline.journalCapture(date: "2026-11-27")
check(capture.focus?.id == day.focus?.id, "capture reuses the day's empty line")
let added = try outline.journalAppend(date: "2026-11-27", text: "captured 日😀")
let dayRows = try outline.page(root: outline.journalDay(date: "2026-11-27"))
check(dayRows.map(\.text) == ["captured 日😀"] && added.focus?.end == 12, "capture appends to the day")
_ = try outline.setCollapsed(id: first, collapsed: true)
check(try outline.page(root: nil).first?.collapsed == true, "folded")
try outline.setStarred(id: first, starred: true)
check(outline.starred().map(\.id) == [first], "starred")
check(outline.search(query: "中文 is:open", limit: 10).isEmpty && outline.search(query: "中文", limit: 10).count == 1, "search with filters")
_ = try outline.moveTo(id: child, parent: nil)
check(try outline.page(root: nil).last?.id == child, "moved to the end of Home")
_ = try outline.delete(id: child)
check(outline.trashed().map(\.id) == [child], "in Recently Deleted")
_ = try outline.restore(id: child)
check(outline.trashed().isEmpty, "restored")
check(try outline.link(id: first, untitled: "Untitled").hasSuffix("(flowie:\(first))"), "copy link")
// Rendering: markup runs in UTF-16 offsets; rows say whether they have a picture.
let runs = markup(text: "😀 **粗** [it](flowie:\(first)) #tag")
let bold = runs.first { $0.bold && $0.kind == .text }
check(bold?.start == 5 && bold?.end == 6, "markup offsets count UTF-16 past an emoji")
check(runs.contains { if case .link(_, let bullet) = $0.kind { return bullet == first }; return false }, "a flowie: link names its bullet")
check(runs.contains { $0.kind == .tag }, "a tag")
check(try outline.page(root: nil).allSatisfy { $0.image == nil }, "no pictures")
let saved = try outline.page(root: nil).map(\.text)
try outline.flush()

// Reopened, it has what was saved.
let again = try Outline.open(db: db)
check(try again.page(root: nil).map(\.text) == saved, "reopened")

// Extended API & RaTeX math scene over UniFFI.
let colored = recolorText(text: "😀彩色", start: 2, end: 4, color: 0)
check(colored.text == "😀{red}彩色{/}" && activeTextColor(text: colored.text, start: 7, end: 9) == 0, "recolorText & activeTextColor")
let trigger = detectInlineTrigger(text: "see [[From", caretUtf16: 10)
check(trigger?.kind == .link && trigger?.start == 4 && trigger?.query == "From", "detectInlineTrigger")
let mathFormatted = toggleFormat(text: "x", start: 0, end: 1, format: .math)
check(mathFormatted.text == "$x$", "math format")

let frac = layoutMath(source: #"\frac{a}{b} + \text{中文}"#, display: true)
check(frac != nil && frac!.width > 0 && frac!.height > 0, "layoutMath valid")
check(frac!.items.contains { if case .rule = $0 { return true }; return false }, "layoutMath emits fraction rule")
// The iOS renderer calls this shared paint-only geometry, including fractional display scales.
for scale in [1.0, 1.25, 1.5, 2.0, 3.0] {
    let span = mathRuleRasterSpan(center: 2.3 / scale, thickness: 0.4 / scale, scale: scale)!
    check(abs(span.top * scale - 2.0) < 1e-9 && abs(span.height * scale - 1.0) < 1e-9, "thin math rule covers one pixel")
    let thick = mathRuleRasterSpan(center: 2.3 / scale, thickness: 1.4 / scale, scale: scale)!
    check(abs(thick.height * scale - 1.4) < 1e-9, "thick math rule is unchanged")
}
check(mathRuleRasterSpan(center: 0, thickness: 0, scale: 1) == nil, "zero math rule is not painted")

// The same explicit selection used by the appearance picker, over the generated ABI.
let supportedMath = #"\int_0^1 x^2\,dx+\frac{a}{b}"#
let classicMath = layoutMathWithFont(source: supportedMath, display: true, font: .classic)!
let stixMath = layoutMathWithFont(source: supportedMath, display: true, font: .stix)!
check(classicMath.scene == layoutMath(source: supportedMath, display: true), "legacy layoutMath is Classic")
check(classicMath.resolvedFont == .classic && stixMath.resolvedFont == .stix, "explicit math font resolves")
check(classicMath.scene != stixMath.scene && classicMath.renderRevision != stixMath.renderRevision, "STIX scene and revision differ")
check(stixMath.scene.items.contains { if case .rule = $0 { return true }; return false }, "STIX rules use common raster policy")
check(!stixMath.scene.items.contains { if case .text = $0 { return true }; return false }, "STIX GIDs resolve to vector paths")
for source in [#"\frac{x}{y} + \text{中文}"#, #"\sqrt{x + \foo"#] {
    let fallback = layoutMathWithFont(source: source, display: false, font: .stix)
    check(fallback == layoutMathWithFont(source: source, display: false, font: .classic), "STIX whole-formula Classic fallback")
}
check(mathFontChoiceId(choice: .classic) == "katex_classic" && mathFontChoiceId(choice: .stix) == "stix_two_math", "stable preference IDs")
check(mathFontChoiceFromId(id: "stix_two_math") == .stix && mathFontChoiceFromId(id: "future-font") == .classic, "unknown preferences use Classic")
check(mathFontChoiceFromId(id: "cambria_math") == .classic, "Windows-only preference is Classic on the Apple bridge")
check(mathFontStixLicense().contains("SIL OPEN FONT LICENSE") && mathFontStixLicense().contains("STIX Fonts Project Authors"), "STIX license included")
check(frac!.items.contains { if case .text(_, _, _, let s, _, _, _) = $0 { return s == "中" }; return false }, "layoutMath CJK fallback")
check(layoutMath(source: #"\frac{1"#, display: false) != nil, "layoutMath repairs incomplete LaTeX")
check(validateMath(source: #"\frac{1"#, display: false) != nil, "validateMath still flags invalid LaTeX")
let overNested = String(repeating: "{", count: 40) + "x" + String(repeating: "}", count: 40)
check(layoutMath(source: overNested, display: false) == nil, "layoutMath hard limit returns nil")

let numA = try again.create(parent: nil, index: 0, text: "Step A").focus!.id
let numB = try again.createAfter(sibling: numA, text: "Step B").focus!.id
_ = try again.setKindMany(ids: [numA, numB], kind: "numbered")
let mirrorOut = try again.mirrorTo(ids: [numA], parent: nil)
let mirrorId = mirrorOut.focus!.id
let rowsCheck = try again.rows(ids: [numA, numB, mirrorId], root: nil)
check(rowsCheck[0].number == 1 && rowsCheck[1].number == 2 && rowsCheck[2].isMirror, "numbered & mirror rows")
let dupBatch = try again.duplicateMany(ids: [numA, numB])
check(dupBatch.ids.count == 2, "duplicateMany")
_ = try again.deleteMany(ids: dupBatch.ids)

let pkgPath = dir.appendingPathComponent("export.flowie").path
try again.exportPackageToPath(root: first, destPath: pkgPath, includeCompletion: true, includeNotes: true, includeImages: true, authorName: "Swift")
let targetDb = dir.appendingPathComponent("imported.sqlite").path
let receiver = try Outline.open(db: targetDb)
let inspected = try receiver.inspectPackageAtPath(path: pkgPath)
check(inspected.author == "Swift" && !inspected.alreadyImported, "inspectPackageAtPath")
let importedPkg = try receiver.importPackageAtPath(path: pkgPath, parent: nil, keepCompletion: true)
check(importedPkg.count >= 1, "importPackageAtPath")

// Sync against a server that isn't there: offline, the edits kept.
outline.startSync(server: "http://127.0.0.1:9", token: "t", observer: Waker())
let deadline = Date().addingTimeInterval(10)
var offline = false
while Date() < deadline && !offline {
    _ = outline.pumpSync()
    if case .offline = outline.syncStatus() { offline = true }
    Thread.sleep(forTimeInterval: 0.1)
}
check(offline, "an unreachable server shows as offline")
outline.stopSync()
print("flowie-ffi Swift smoke test: ok")
