import XCTest

final class NavigationTests: XCTestCase {
    // The native segmented control keeps its own accessibility children. Match their
    // stable image/action IDs or their localized English labels, not UIKit subviews.
    @MainActor
    private func pill(_ app: XCUIApplication, _ identifier: String, label: String) -> XCUIElement {
        app.segmentedControls["pill.navigation"].buttons
            .matching(NSPredicate(format: "identifier == %@ OR label == %@", identifier, label))
            .firstMatch
    }

    @MainActor
    private func screenshot(_ name: String) {
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    @MainActor
    func testNativeBottomNavigationHoldAndScrub() throws {
        #if !targetEnvironment(simulator)
        throw XCTSkip("Uses a Simulator-only journal fixture")
        #endif
        continueAfterFailure = false
        let app = XCUIApplication()
        let isPad = UIDevice.current.userInterfaceIdiom == .pad
        XCUIDevice.shared.orientation = isPad ? .landscapeLeft : .portrait
        app.launchEnvironment["FLOWIE_UI_TEST_ENTRY"] = "Native Liquid Glass journal fixture"
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()

        let bar = app.segmentedControls["pill.navigation"]
        XCTAssertTrue(bar.waitForExistence(timeout: 8), "Use a native three-segment control")
        XCTAssertEqual(bar.buttons.count, 3)
        let today = pill(app, "pill.today", label: "Today")
        let up = pill(app, "pill.up", label: "Up a Level")
        let jump = pill(app, "pill.jump", label: "Jump")
        let homeTitle = app.buttons.matching(NSPredicate(format: "identifier == 'nav.title' AND label == 'Home'")).firstMatch
        let todayTitle = app.buttons.matching(NSPredicate(format: "identifier == 'nav.title' AND label BEGINSWITH 'Today'")).firstMatch
        XCTAssertTrue(homeTitle.waitForExistence(timeout: 5))
        XCTAssertTrue(up.isSelected)
        XCTAssertTrue(app.buttons["pill.capture"].isHittable, "Capture stays a separate button")
        screenshot("native-home")

        let center = CGVector(dx: 0.5, dy: 0.5)
        // Hold the current segment beyond the previous app-owned long-press duration,
        // then slide to a different segment. UIKit handles the visual transition.
        up.coordinate(withNormalizedOffset: center).press(
            forDuration: 0.65, thenDragTo: today.coordinate(withNormalizedOffset: center),
            withVelocity: .slow, thenHoldForDuration: 0.2
        )
        XCTAssertTrue(todayTitle.waitForExistence(timeout: 5))
        XCTAssertTrue(today.isSelected)
        XCTAssertFalse(app.navigationBars["Choose Date"].exists)
        screenshot("native-today")

        // Releasing outside the pill must not run an intermediate command.
        today.coordinate(withNormalizedOffset: center).press(
            forDuration: 0.65, thenDragTo: jump.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: -1.0)),
            withVelocity: .slow, thenHoldForDuration: 0.2
        )
        XCTAssertTrue(todayTitle.exists)
        XCTAssertTrue(today.isSelected)
        XCTAssertFalse(app.textFields["jump.field"].exists)

        // Drag from Today through Up to Jump; only the released destination may act.
        // If crossing Up navigates early, dismissing Jump would no longer show Today.
        today.coordinate(withNormalizedOffset: center).press(
            forDuration: 0.65, thenDragTo: jump.coordinate(withNormalizedOffset: center),
            withVelocity: .slow, thenHoldForDuration: 0.2
        )
        XCTAssertTrue(app.textFields["jump.field"].waitForExistence(timeout: 5))
        let hide = app.buttons["jump.hideKeyboard"]
        if hide.exists { hide.tap() }
        let close = app.buttons["jump.close"]
        XCTAssertTrue(close.waitForExistence(timeout: 4))
        close.tap()
        XCTAssertTrue(todayTitle.waitForExistence(timeout: 5))
        XCTAssertTrue(today.isSelected, "Transient Jump must not change the active page")
        XCTAssertFalse(jump.isSelected)

        // The calendar is still accessible, now via the title menu, rather than
        // competing for the selector's continuous hold-and-drag interaction.
        todayTitle.tap()
        let chooseDate = app.buttons["Choose Date…"]
        XCTAssertTrue(chooseDate.waitForExistence(timeout: 4))
        chooseDate.tap()
        XCTAssertTrue(app.navigationBars["Choose Date"].waitForExistence(timeout: 4))
        app.buttons["Done"].tap()
        XCTAssertTrue(todayTitle.waitForExistence(timeout: 5))

        // A simple tap and the shared Back history still work after a gesture.
        app.buttons["nav.back"].firstMatch.tap()
        XCTAssertTrue(todayTitle.waitForNonExistence(timeout: 5))
        XCTAssertTrue(homeTitle.exists)
        XCTAssertTrue(up.isSelected)
        XCTAssertEqual(app.segmentedControls.matching(identifier: "pill.navigation").count, 1)
        screenshot("native-back-home")
    }

    @MainActor
    func testNativeUpCanBeUsedRepeatedlyInsideOutline() throws {
        #if !targetEnvironment(simulator)
        throw XCTSkip("Uses a Simulator-only journal fixture")
        #endif
        continueAfterFailure = false
        let app = XCUIApplication()
        let isPad = UIDevice.current.userInterfaceIdiom == .pad
        XCUIDevice.shared.orientation = isPad ? .landscapeLeft : .portrait
        let suffix = String(UUID().uuidString.prefix(6))
        let parent = "GlassParent\(suffix)"
        let child = "GlassChild\(suffix)"
        app.launchEnvironment["FLOWIE_UI_TEST_ENTRY"] = "Navigation fixture"
        app.launchEnvironment["FLOWIE_UI_TEST_PAGES"] = "\(parent):\(child):Leaf\(suffix)"
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()

        let jump = pill(app, "pill.jump", label: "Jump")
        XCTAssertTrue(jump.waitForExistence(timeout: 8))
        jump.tap()
        let field = app.textFields["jump.field"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        if !app.keyboards.firstMatch.waitForExistence(timeout: 2) { field.tap() }
        field.typeText(child)
        let hit = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", child)).firstMatch
        XCTAssertTrue(hit.waitForExistence(timeout: 5))
        hit.tap()
        let childTitle = app.buttons.matching(NSPredicate(format: "identifier == 'nav.title' AND label BEGINSWITH %@", child)).firstMatch
        let parentTitle = app.buttons.matching(NSPredicate(format: "identifier == 'nav.title' AND label BEGINSWITH %@", parent)).firstMatch
        XCTAssertTrue(childTitle.waitForExistence(timeout: 5))
        let up = pill(app, "pill.up", label: "Up a Level")
        XCTAssertFalse(up.isSelected, "A nested page has no active destination")
        up.tap()
        XCTAssertTrue(parentTitle.waitForExistence(timeout: 5))
        XCTAssertFalse(up.isSelected, "Up is a command, not a tab")
        up.tap()
        XCTAssertTrue(parentTitle.waitForNonExistence(timeout: 5))
        XCTAssertTrue(up.isSelected, "Home alone selects the Up/Home segment")
    }

    @MainActor
    func testJumpKeyboardAndHistory() throws {
        #if !targetEnvironment(simulator)
        throw XCTSkip("Uses a Simulator-only journal fixture")
        #endif
        continueAfterFailure = false
        let app = XCUIApplication()
        let isPad = UIDevice.current.userInterfaceIdiom == .pad
        XCUIDevice.shared.orientation = isPad ? .landscapeLeft : .portrait

        let suffix = String(UUID().uuidString.prefix(6))
        let marker = "Fieldnotes\(suffix)"
        app.launchEnvironment["FLOWIE_UI_TEST_ENTRY"] = marker
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()

        let homeTitle = app.buttons.matching(NSPredicate(format: "identifier == 'nav.title' AND label == 'Home'")).firstMatch
        let todayTitle = app.buttons.matching(NSPredicate(format: "identifier == 'nav.title' AND label BEGINSWITH 'Today'")).firstMatch
        XCTAssertTrue(homeTitle.waitForExistence(timeout: 8))
        XCTAssertFalse(todayTitle.exists)

        let jumpButton = pill(app, "pill.jump", label: "Jump")
        XCTAssertTrue(jumpButton.waitForExistence(timeout: 4))
        jumpButton.tap()

        let field = app.textFields["jump.field"]
        XCTAssertTrue(field.waitForExistence(timeout: 6))
        let keyboard = app.keyboards.firstMatch
        if !keyboard.waitForExistence(timeout: 3) {
            field.tap()
            XCTAssertTrue(keyboard.waitForExistence(timeout: 4))
        }
        field.typeText(marker)

        let hide = app.buttons["jump.hideKeyboard"]
        XCTAssertTrue(hide.waitForExistence(timeout: 4))
        hide.tap()
        XCTAssertTrue(keyboard.waitForNonExistence(timeout: 4))
        XCTAssertEqual(field.value as? String, marker)

        field.tap()
        XCTAssertTrue(keyboard.waitForExistence(timeout: 4))
        let hit = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", marker)).firstMatch
        XCTAssertTrue(hit.waitForExistence(timeout: 4))
        hit.tap()

        XCTAssertTrue(keyboard.waitForNonExistence(timeout: 4))
        XCTAssertTrue(todayTitle.waitForExistence(timeout: 5))
        let row = app.cells.matching(NSPredicate(format: "label CONTAINS %@", marker)).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 5))

        if isPad {
            XCTAssertLessThan(homeTitle.frame.midX, app.frame.midX)
            XCTAssertGreaterThan(todayTitle.frame.midX, app.frame.midX)
        }

        // Back button steps window history back to Home.
        app.buttons["nav.back"].firstMatch.tap()
        XCTAssertTrue(todayTitle.waitForNonExistence(timeout: 4))
        XCTAssertTrue(homeTitle.exists)

        // Horizontal PageSwipe forward to Today and back to Home.
        let left = app.coordinate(withNormalizedOffset: CGVector(dx: 0.15, dy: 0.55))
        let right = app.coordinate(withNormalizedOffset: CGVector(dx: 0.85, dy: 0.55))
        right.press(forDuration: 0.05, thenDragTo: left, withVelocity: .fast, thenHoldForDuration: 0.05)
        XCTAssertTrue(todayTitle.waitForExistence(timeout: 4))
        XCTAssertFalse(keyboard.exists)

        left.press(forDuration: 0.05, thenDragTo: right, withVelocity: .fast, thenHoldForDuration: 0.05)
        XCTAssertTrue(todayTitle.waitForNonExistence(timeout: 4))
        XCTAssertTrue(homeTitle.exists)
    }

    @MainActor
    func testEditingSecondToLastRowAboveKeyboard() throws {
        #if !targetEnvironment(simulator)
        throw XCTSkip("Uses a Simulator-only journal fixture")
        #endif
        continueAfterFailure = false
        let app = XCUIApplication()
        let isPad = UIDevice.current.userInterfaceIdiom == .pad
        XCUIDevice.shared.orientation = isPad ? .landscapeLeft : .portrait

        let suffix = String(UUID().uuidString.prefix(6))
        let rows = (1...24).map { String(format: "Row %02d %@", $0, suffix) }
        let secondToLastText = rows[rows.count - 2]
        app.launchEnvironment["FLOWIE_UI_TEST_ENTRY"] = rows.joined(separator: "\n")
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()

        let pillToday = pill(app, "pill.today", label: "Today")
        XCTAssertTrue(pillToday.waitForExistence(timeout: 8))
        pillToday.tap()

        let todayTitle = app.buttons.matching(NSPredicate(format: "identifier == 'nav.title' AND label BEGINSWITH 'Today'")).firstMatch
        XCTAssertTrue(todayTitle.waitForExistence(timeout: 5))

        let targetCell = app.cells.matching(NSPredicate(format: "label CONTAINS %@", secondToLastText)).firstMatch
        let scrollX: CGFloat = isPad ? 0.75 : 0.50
        let bottomCoord = app.coordinate(withNormalizedOffset: CGVector(dx: scrollX, dy: 0.72))
        let topCoord = app.coordinate(withNormalizedOffset: CGVector(dx: scrollX, dy: 0.28))
        for _ in 0..<6 {
            if targetCell.exists && targetCell.isHittable { break }
            bottomCoord.press(forDuration: 0.02, thenDragTo: topCoord)
        }
        XCTAssertTrue(targetCell.waitForExistence(timeout: 4))
        targetCell.tap()

        let keyboard = app.keyboards.firstMatch
        XCTAssertTrue(keyboard.waitForExistence(timeout: 5))

        let hideBtn = app.buttons["kb.hide"]
        XCTAssertTrue(hideBtn.waitForExistence(timeout: 4))
        XCTAssertTrue(app.buttons["kb.grid"].exists)

        // Floating bottom pill yields cleanly while editing so chrome never stacks.
        XCTAssertFalse(pillToday.isHittable)

        // While editing, RowCell transfers accessibility focus to its inner BulletTextView;
        // verify the edited cell sits clear above the software keyboard.
        let editedCell = app.cells.containing(NSPredicate(format: "value CONTAINS %@", secondToLastText)).firstMatch
        XCTAssertTrue(editedCell.waitForExistence(timeout: 4))
        XCTAssertLessThanOrEqual(
            editedCell.frame.maxY,
            keyboard.frame.minY + 8,
            "Edited second-to-last cell (\(editedCell.frame)) must sit clear above keyboard (\(keyboard.frame))"
        )

        hideBtn.tap()
        XCTAssertTrue(keyboard.waitForNonExistence(timeout: 4))
        XCTAssertTrue(pillToday.isHittable)
    }

    @MainActor
    func testIPadWindowLayoutsAndTwoPaneRules() throws {
        #if !targetEnvironment(simulator)
        throw XCTSkip("Uses a Simulator-only journal fixture")
        #endif
        guard UIDevice.current.userInterfaceIdiom == .pad else { return }
        continueAfterFailure = false

        let suffix = String(UUID().uuidString.prefix(6))
        let alphaPage = "AlphaPage\(suffix)"
        let betaPage = "BetaPage\(suffix)"
        let betaChild = "BetaChild\(suffix)"
        let todayEntry = "TodayNote\(suffix)"

        // 1. Wide Landscape: 2-pane layout + Rule 3 + single centered bottom pill.
        XCUIDevice.shared.orientation = .landscapeLeft
        let app = XCUIApplication()
        app.launchEnvironment["FLOWIE_UI_TEST_PAGES"] = "\(alphaPage):AlphaChild\(suffix);\(betaPage):\(betaChild)"
        app.launchEnvironment["FLOWIE_UI_TEST_ENTRY"] = todayEntry
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()

        let bottomBars = app.segmentedControls.matching(identifier: "pill.navigation")
        let pillToday = pill(app, "pill.today", label: "Today")
        XCTAssertTrue(pillToday.waitForExistence(timeout: 8))
        XCTAssertGreaterThanOrEqual(app.frame.width, 1000)
        XCTAssertEqual(bottomBars.count, 1)

        // Open Today: pushes [Home, Today] so Home sits on the left and Today sits on the right.
        pillToday.tap()
        let homeTitle = app.buttons.matching(NSPredicate(format: "identifier == 'nav.title' AND label == 'Home'")).firstMatch
        let todayTitle = app.buttons.matching(NSPredicate(format: "identifier == 'nav.title' AND label BEGINSWITH 'Today'")).firstMatch
        XCTAssertTrue(homeTitle.waitForExistence(timeout: 5))
        XCTAssertTrue(todayTitle.waitForExistence(timeout: 5))
        XCTAssertLessThan(homeTitle.frame.midX, app.frame.midX)
        XCTAssertGreaterThan(todayTitle.frame.midX, app.frame.midX)
        XCTAssertEqual(bottomBars.count, 1)

        // Rule 3: Opening BetaPage from Jump replaces ONLY the right pane while Home stays in the left pane.
        pill(app, "pill.jump", label: "Jump").tap()
        let jumpField = app.textFields["jump.field"]
        XCTAssertTrue(jumpField.waitForExistence(timeout: 5))
        if !app.keyboards.firstMatch.waitForExistence(timeout: 2) {
            jumpField.tap()
        }
        jumpField.typeText(betaPage)
        let betaHit = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", betaPage)).firstMatch
        XCTAssertTrue(betaHit.waitForExistence(timeout: 4))
        betaHit.tap()

        let betaTitle = app.buttons.matching(NSPredicate(format: "identifier == 'nav.title' AND label CONTAINS %@", betaPage)).firstMatch
        let betaChildCell = app.cells.matching(NSPredicate(format: "label CONTAINS %@", betaChild)).firstMatch
        XCTAssertTrue(betaTitle.waitForExistence(timeout: 5))
        XCTAssertTrue(betaChildCell.waitForExistence(timeout: 5))
        XCTAssertLessThan(homeTitle.frame.midX, app.frame.midX, "Left pane (Home) must remain untouched on the left")
        XCTAssertGreaterThan(betaTitle.frame.midX, app.frame.midX, "Jump target must open in the right pane")
        XCTAssertGreaterThan(betaChildCell.frame.midX, app.frame.midX)

        // 2. Portrait: single-pane shell with centered 680pt outline column (`row.frame.width <= 720`).
        XCUIDevice.shared.orientation = .portrait
        let portraitSettled = NSPredicate { _, _ in
            app.frame.width < app.frame.height
        }
        expectation(for: portraitSettled, evaluatedWith: nil)
        waitForExpectations(timeout: 5)
        XCTAssertTrue(homeTitle.waitForNonExistence(timeout: 4))
        XCTAssertTrue(betaChildCell.exists)
        XCTAssertLessThanOrEqual(betaChildCell.frame.width, 720)
        XCTAssertLessThan(abs(betaChildCell.frame.midX - app.frame.midX), 24)
        app.terminate()

        // 3. Narrow Split View (`-FlowieTestWidth 375`): compact single-pane layout identical to iPhone.
        XCUIDevice.shared.orientation = .landscapeLeft
        let narrowApp = XCUIApplication()
        narrowApp.launchEnvironment["FLOWIE_UI_TEST_ENTRY"] = todayEntry
        narrowApp.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US", "-FlowieTestWidth", "375"]
        narrowApp.launch()

        let narrowTodayPill = pill(narrowApp, "pill.today", label: "Today")
        XCTAssertTrue(narrowTodayPill.waitForExistence(timeout: 8))
        XCTAssertFalse(narrowApp.buttons["nav.sidebar"].exists, "Compact 375pt width must not show regular sidebar button")
        narrowTodayPill.tap()

        let narrowRow = narrowApp.cells.matching(NSPredicate(format: "label CONTAINS %@", todayEntry)).firstMatch
        XCTAssertTrue(narrowRow.waitForExistence(timeout: 5))
        XCTAssertLessThanOrEqual(narrowRow.frame.width, 380)
        XCTAssertLessThan(abs(narrowRow.frame.midX - narrowApp.frame.midX), 24)
    }
}
