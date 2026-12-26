#if canImport(UIKit)
import UIKit
import FlowieFFI

// MARK: - 7-Key Editing Pill + Hide Keyboard Bar

/// Non-scrolling keyboard accessory bar shared across row editors on iPhone and iPad:
/// - When the software keyboard (or `CommandGridView`) is docked: a 7-key frosted pill
///   (`Outdent | Indent | Complete | [[ | # | Undo | ⊞`) + standalone round `⌄` Hide Keyboard button.
/// - When typing on a hardware keyboard without an on-screen keyboard: a slim 1-row pill
///   (`Complete | Outdent | Indent | ⊞ | Hide Keyboard`).
final class KeyboardBar: UIInputView {
    static let barHeight: CGFloat = 52
    private static let pillHeight: CGFloat = 44
    private static let slimPillHeight: CGFloat = 44
    /// How far the grid key's highlight stays inside the pill. The key itself fills its height.
    private static let highlightInset: CGFloat = 3

    private weak var controller: OutlinePageController?

    private let pillBlur = UIVisualEffectView(effect: UIBlurEffect(style: .systemUltraThinMaterial))
    private let pillTint = UIView()
    private let pillSurface = UIView()

    private let hideBlur = UIVisualEffectView(effect: UIBlurEffect(style: .systemUltraThinMaterial))
    private let hideTint = UIView()
    private let hideSurface = UIView()

    private let outdentButton = UIButton(type: .system)
    private let indentButton = UIButton(type: .system)
    private let completeButton = UIButton(type: .system)
    private let linkButton = UIButton(type: .system)
    private let tagButton = UIButton(type: .system)
    private let undoButton = UIButton(type: .system)
    private let gridButton = UIButton(type: .system)
    private let hideButton = UIButton(type: .system)
    private let gridHighlight = UIView()

    private var softwareKeyboardDocked = true
    private var commandGridActive = false
    private var readOnly = false

    private var bottomPad: CGFloat = 0 {
        didSet {
            if abs(bottomPad - oldValue) > 0.5 {
                invalidateIntrinsicContentSize()
            }
        }
    }

    init(controller: OutlinePageController) {
        self.controller = controller
        super.init(frame: CGRect(x: 0, y: 0, width: 390, height: Self.barHeight), inputViewStyle: .default)
        autoresizingMask = [.flexibleWidth, .flexibleHeight]
        allowsSelfSizing = true
        backgroundColor = .clear
        isOpaque = false

        setupGlassContainer(surface: pillSurface, blur: pillBlur, tint: pillTint)
        addSubview(pillSurface)

        setupGlassContainer(surface: hideSurface, blur: hideBlur, tint: hideTint)
        addSubview(hideSurface)

        configureSymbolButton(
            outdentButton,
            symbol: "decrease.indent",
            label: NSLocalizedString("Outdent", comment: "Keyboard bar button"),
            id: "kb.outdent",
            action: #selector(outdentTapped)
        )
        configureSymbolButton(
            indentButton,
            symbol: "increase.indent",
            label: NSLocalizedString("Indent", comment: "Keyboard bar button"),
            id: "kb.indent",
            action: #selector(indentTapped)
        )
        configureSymbolButton(
            completeButton,
            symbol: "checkmark.circle",
            label: NSLocalizedString("Complete", comment: "Keyboard bar button"),
            id: "kb.complete",
            action: #selector(completeTapped)
        )
        configureSymbolButton(
            linkButton,
            symbol: "link",
            label: NSLocalizedString("Insert Link", comment: "Keyboard bar button: insert [[ link trigger"),
            id: "kb.link",
            action: #selector(linkTapped)
        )
        configureSymbolButton(
            tagButton,
            symbol: "number",
            label: NSLocalizedString("Insert Tag", comment: "Keyboard bar button: insert # tag trigger"),
            id: "kb.tag",
            action: #selector(tagTapped)
        )
        configureSymbolButton(
            undoButton,
            symbol: "arrow.uturn.backward",
            label: NSLocalizedString("Undo", comment: "Keyboard bar button; hold to redo"),
            id: "kb.undo",
            action: #selector(undoTapped)
        )
        undoButton.accessibilityHint = NSLocalizedString("Hold to redo", comment: "VoiceOver hint of the Undo button")
        undoButton.addGestureRecognizer(UILongPressGestureRecognizer(target: self, action: #selector(heldUndo(_:))))

        configureSymbolButton(
            gridButton,
            symbol: "square.grid.2x2",
            label: NSLocalizedString("Commands", comment: "Keyboard bar button: toggle 4x3 command grid"),
            id: "kb.grid",
            action: #selector(gridTapped)
        )
        gridHighlight.layer.cornerCurve = .continuous
        gridHighlight.isUserInteractionEnabled = false
        addSubview(gridHighlight)

        configureSymbolButton(
            hideButton,
            symbol: "chevron.down",
            label: NSLocalizedString("Hide Keyboard", comment: "Keyboard bar button"),
            id: "kb.hide",
            action: #selector(hideTapped)
        )

        for button in [outdentButton, indentButton, completeButton, linkButton, tagButton, undoButton, gridButton, hideButton] {
            addSubview(button)
        }

        NotificationCenter.default.addObserver(
            self,
            selector: #selector(reduceTransparencyChanged),
            name: UIAccessibility.reduceTransparencyStatusDidChangeNotification,
            object: nil
        )
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(themeChanged),
            name: FlowieTheme.didChangeNotification,
            object: nil
        )
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: Self, _) in
            self.applyTheme()
        }
        applyTheme()
    }

    deinit {
        NotificationCenter.default.removeObserver(self)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    override var intrinsicContentSize: CGSize {
        CGSize(width: UIView.noIntrinsicMetric, height: Self.barHeight + bottomPad)
    }

    override func safeAreaInsetsDidChange() {
        super.safeAreaInsetsDidChange()
        bottomPad = safeAreaInsets.bottom
        setNeedsLayout()
    }

    func setSoftwareKeyboardDocked(_ docked: Bool) {
        guard softwareKeyboardDocked != docked else { return }
        softwareKeyboardDocked = docked
        setNeedsLayout()
    }

    func setCommandGridActive(_ active: Bool) {
        guard commandGridActive != active else { return }
        commandGridActive = active
        applyGridHighlight()
    }

    func setFormatHidden(_ hidden: Bool) {
        readOnly = hidden
        gridButton.isEnabled = !hidden
        linkButton.isEnabled = !hidden
        tagButton.isEnabled = !hidden
        linkButton.tintColor = hidden ? FlowieTheme.faint : FlowieTheme.text
        tagButton.tintColor = hidden ? FlowieTheme.faint : FlowieTheme.text
        applyGridHighlight()
    }

    private func setupGlassContainer(surface: UIView, blur: UIVisualEffectView, tint: UIView) {
        surface.clipsToBounds = true
        surface.layer.cornerCurve = .continuous
        surface.layer.borderWidth = 1
        blur.isUserInteractionEnabled = false
        tint.isUserInteractionEnabled = false
        surface.addSubview(blur)
        surface.addSubview(tint)
    }

    private func configureSymbolButton(_ button: UIButton, symbol: String, label: String, id: String, action: Selector) {
        let config = UIImage.SymbolConfiguration(pointSize: 16, weight: .medium)
        button.setImage(UIImage(systemName: symbol, withConfiguration: config), for: .normal)
        button.tintColor = FlowieTheme.text
        button.accessibilityLabel = label
        button.accessibilityIdentifier = id
        button.isPointerInteractionEnabled = true
        button.addTarget(self, action: action, for: .touchUpInside)
    }

    @objc private func reduceTransparencyChanged() {
        applyTheme()
    }

    @objc private func themeChanged() {
        applyTheme()
    }

    private func applyTheme() {
        let reduce = UIAccessibility.isReduceTransparencyEnabled
        let dark = traitCollection.userInterfaceStyle == .dark

        for (surface, blur, tint) in [(pillSurface, pillBlur, pillTint), (hideSurface, hideBlur, hideTint)] {
            blur.isHidden = reduce
            tint.isHidden = reduce
            surface.backgroundColor = reduce ? FlowieTheme.surface : .clear
            tint.backgroundColor = dark
                ? FlowieTheme.accent.withAlphaComponent(0.06)
                : FlowieTheme.surface.withAlphaComponent(0.68)
            surface.layer.borderColor = FlowieTheme.stroke.cgColor
        }

        for button in [outdentButton, indentButton, completeButton, undoButton, hideButton] {
            button.tintColor = FlowieTheme.text
        }
        linkButton.tintColor = readOnly ? FlowieTheme.faint : FlowieTheme.text
        tagButton.tintColor = readOnly ? FlowieTheme.faint : FlowieTheme.text
        applyGridHighlight()
    }

    private func applyGridHighlight() {
        if commandGridActive {
            gridHighlight.backgroundColor = FlowieTheme.accentSoft
            gridButton.tintColor = FlowieTheme.accent
            gridButton.accessibilityValue = NSLocalizedString("Selected", comment: "VoiceOver multi-select status")
        } else {
            gridHighlight.backgroundColor = .clear
            gridButton.tintColor = readOnly ? FlowieTheme.faint : FlowieTheme.text
            gridButton.accessibilityValue = nil
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        bottomPad = safeAreaInsets.bottom

        let scale = max(1, window?.screen.scale ?? traitCollection.displayScale)
        let fullMode = softwareKeyboardDocked
        let horizontalMargin: CGFloat = max(12, safeAreaInsets.left + 12)
        let availableWidth = max(220, bounds.width - horizontalMargin * 2)

        if fullMode {
            linkButton.isHidden = false
            tagButton.isHidden = false
            undoButton.isHidden = false
            hideSurface.isHidden = false

            let gap: CGFloat = 8
            let hideSize = Self.pillHeight
            let maxClusterWidth = min(availableWidth, 468)
            let clusterX = floor((bounds.width - maxClusterWidth) / 2)
            let pillWidth = max(180, maxClusterWidth - hideSize - gap)
            // Keep a crisp 4pt bottom gap above the docked software keyboard (`4 + 44 + 4 = 52`).
            let y = Self.barHeight - Self.pillHeight - 4

            pillSurface.frame = CGRect(x: clusterX, y: y, width: pillWidth, height: Self.pillHeight)
            pillSurface.layer.cornerRadius = Self.pillHeight / 2
            pillBlur.frame = pillSurface.bounds
            pillTint.frame = pillSurface.bounds

            let hideFrame = CGRect(x: pillSurface.frame.maxX + gap, y: y, width: hideSize, height: hideSize)
            hideSurface.frame = hideFrame
            hideSurface.layer.cornerRadius = hideSize / 2
            hideBlur.frame = hideSurface.bounds
            hideTint.frame = hideSurface.bounds
            hideButton.frame = hideFrame

            let innerPad: CGFloat = 4
            let keys: [UIButton] = [outdentButton, indentButton, completeButton, linkButton, tagButton, undoButton, gridButton]
            let startX = pillSurface.frame.minX + innerPad
            let rawSlotW = (pillWidth - innerPad * 2) / CGFloat(keys.count)
            for (idx, key) in keys.enumerated() {
                let x0 = ((startX + CGFloat(idx) * rawSlotW) * scale).rounded() / scale
                let x1 = ((startX + CGFloat(idx + 1) * rawSlotW) * scale).rounded() / scale
                let slotW = x1 - x0
                key.frame = CGRect(x: x0, y: y, width: slotW, height: Self.pillHeight)
            }
        } else {
            // Hardware keyboard slim mode: Complete, Outdent, Indent, ⊞, Hide Keyboard in one stable compact pill.
            linkButton.isHidden = true
            tagButton.isHidden = true
            undoButton.isHidden = true
            hideSurface.isHidden = true

            let pillH = Self.slimPillHeight
            let pillW = min(availableWidth, 300)
            let pillX = floor((bounds.width - pillW) / 2)
            let y = Self.barHeight - pillH - 4

            pillSurface.frame = CGRect(x: pillX, y: y, width: pillW, height: pillH)
            pillSurface.layer.cornerRadius = pillH / 2
            pillBlur.frame = pillSurface.bounds
            pillTint.frame = pillSurface.bounds

            let innerPad: CGFloat = 6
            let keys: [UIButton] = [completeButton, outdentButton, indentButton, gridButton, hideButton]
            let startX = pillSurface.frame.minX + innerPad
            let rawSlotW = (pillW - innerPad * 2) / CGFloat(keys.count)
            for (idx, key) in keys.enumerated() {
                let x0 = ((startX + CGFloat(idx) * rawSlotW) * scale).rounded() / scale
                let x1 = ((startX + CGFloat(idx + 1) * rawSlotW) * scale).rounded() / scale
                let slotW = x1 - x0
                key.frame = CGRect(x: x0, y: y, width: slotW, height: pillH)
            }
        }
        gridHighlight.frame = gridButton.frame.insetBy(dx: 0, dy: Self.highlightInset)
        gridHighlight.layer.cornerRadius = gridHighlight.frame.height / 2
    }

    @objc private func outdentTapped() { controller?.outdent() }
    @objc private func indentTapped() { controller?.indent() }
    @objc private func completeTapped() { controller?.complete() }
    @objc private func linkTapped() { controller?.insertLinkTrigger() }
    @objc private func tagTapped() { controller?.insertTagTrigger() }
    @objc private func undoTapped() { controller?.undo() }
    @objc private func gridTapped() { controller?.toggleCommandGrid() }
    @objc private func hideTapped() { controller?.dismissKeyboard() }

    @objc private func heldUndo(_ recognizer: UILongPressGestureRecognizer) {
        if recognizer.state == .began {
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
            controller?.redo()
        }
    }
}

// MARK: - Non-Scrolling 4x3 Command Grid & In-Place Format Sub-Panel

/// Non-scrolling replacement `inputView` toggled by `⊞` (`kb.grid`).
/// Displays a fixed 4×3 grid of 12 outline commands, and flips in-place to a Format sub-panel
/// (inline styles, block types, and 7 semantic text colors + `‹ Back`) when Tile 10 (`Format`) is tapped.
final class CommandGridView: UIInputView {
    private static let panelHeight: CGFloat = 280

    private weak var controller: OutlinePageController?
    private let topHairline = UIView()
    private let mainContainer = UIView()
    private let formatContainer = UIView()

    private var mainTiles: [CommandTileButton] = []
    private var starTile: CommandTileButton?
    private var formatTile: CommandTileButton?

    private let backButton = UIButton(type: .system)
    private let formatHeaderLabel = UILabel()
    private var inlineButtons: [(TextFormat, CommandTileButton)] = []
    private var headingButton: CommandTileButton!
    private var blockButtons: [(String, CommandTileButton)] = []
    private var colorButtons: [(TextColorOption, UIButton)] = []

    private var showingFormat = false
    private var bottomPad: CGFloat = 0 {
        didSet {
            if abs(bottomPad - oldValue) > 0.5 {
                invalidateIntrinsicContentSize()
            }
        }
    }

    init(controller: OutlinePageController) {
        self.controller = controller
        super.init(frame: CGRect(x: 0, y: 0, width: 390, height: Self.panelHeight), inputViewStyle: .default)
        autoresizingMask = [.flexibleWidth, .flexibleHeight]
        allowsSelfSizing = true
        isOpaque = true
        backgroundColor = FlowieTheme.bg

        topHairline.backgroundColor = FlowieTheme.stroke
        addSubview(topHairline)
        addSubview(mainContainer)
        addSubview(formatContainer)
        formatContainer.isHidden = true

        buildMainGrid()
        buildFormatPanel()

        NotificationCenter.default.addObserver(
            self,
            selector: #selector(themeChanged),
            name: FlowieTheme.didChangeNotification,
            object: nil
        )
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: Self, _) in
            self.applyTheme()
        }
        applyTheme()
    }

    deinit {
        NotificationCenter.default.removeObserver(self)
    }

    @objc private func themeChanged() {
        applyTheme()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    override var intrinsicContentSize: CGSize {
        CGSize(width: UIView.noIntrinsicMetric, height: Self.panelHeight + bottomPad)
    }

    override func safeAreaInsetsDidChange() {
        super.safeAreaInsetsDidChange()
        bottomPad = safeAreaInsets.bottom
        setNeedsLayout()
    }

    func resetToMainGrid() {
        showingFormat = false
        mainContainer.isHidden = false
        formatContainer.isHidden = true
        setNeedsLayout()
    }

    func refreshFromController() {
        guard let state = controller?.editingRowState() else { return }
        formatTile?.isEnabled = !state.readOnly && state.kind != "image"
        if let starTile {
            starTile.configure(
                symbol: state.isStarred ? "star.fill" : "star",
                title: state.isStarred
                    ? NSLocalizedString("Unstar", comment: "Menu item")
                    : NSLocalizedString("Star", comment: "Menu item"),
                active: state.isStarred
            )
        }
        let isHeading = state.kind == "h1" || state.kind == "h2" || state.kind == "h3"
        let headingLabel: String
        switch state.kind {
        case "h1": headingLabel = "H1"
        case "h2": headingLabel = "H2"
        case "h3": headingLabel = "H3"
        default: headingLabel = NSLocalizedString("Heading", comment: "Format sub-panel button: cycle heading level")
        }
        headingButton.configure(symbol: "number", title: headingLabel, active: isHeading)

        for (kind, button) in blockButtons {
            button.setActive(state.kind == kind)
        }
        for (option, swatch) in colorButtons {
            let selected = state.activeColor == option.colorIndex
            swatch.layer.borderWidth = selected ? 2.5 : 1
            swatch.layer.borderColor = (selected ? FlowieTheme.accent : FlowieTheme.stroke).cgColor
            swatch.accessibilityTraits = selected ? [.button, .selected] : .button
        }
    }

    private func buildMainGrid() {
        let specs: [(symbol: String, title: String, id: String, destructive: Bool, action: () -> Void)] = [
            ("arrow.up", NSLocalizedString("Move Up", comment: "Keyboard bar button"), "grid.moveUp", false, { [weak self] in
                self?.controller?.moveUp()
            }),
            ("arrow.down", NSLocalizedString("Move Down", comment: "Keyboard bar button"), "grid.moveDown", false, { [weak self] in
                self?.controller?.moveDown()
            }),
            ("arrow.uturn.forward", NSLocalizedString("Redo", comment: "Command grid button"), "grid.redo", false, { [weak self] in
                self?.controller?.redo()
            }),
            ("at", NSLocalizedString("Mention", comment: "Command grid button: insert @ mention trigger"), "grid.mention", false, { [weak self] in
                self?.controller?.insertMentionTrigger()
            }),
            ("calendar", NSLocalizedString("Date", comment: "Command grid button: insert today's date"), "grid.date", false, { [weak self] in
                self?.controller?.insertTodayDate()
            }),
            ("note.text", NSLocalizedString("Note", comment: "Menu item and title of the sheet with a bullet's note"), "grid.note", false, { [weak self] in
                self?.controller?.editEditedNote()
            }),
            ("arrow.up.left.and.arrow.down.right", NSLocalizedString("Zoom In", comment: "Opens a bullet as the page, for VoiceOver"), "grid.zoom", false, { [weak self] in
                self?.controller?.zoomIntoEdited()
            }),
            ("arrow.turn.down.right", NSLocalizedString("Move To…", comment: "Keyboard bar button"), "grid.moveTo", false, { [weak self] in
                self?.controller?.moveTo()
            }),
            ("photo", NSLocalizedString("Image", comment: "Command grid button: insert image"), "grid.image", false, { [weak self] in
                self?.controller?.pickImageForEdited()
            }),
            ("textformat", NSLocalizedString("Format", comment: "Keyboard bar button: the menu of bold, italic, …"), "grid.format", false, { [weak self] in
                self?.showFormatPanel()
            }),
            ("star", NSLocalizedString("Star", comment: "Menu item"), "grid.star", false, { [weak self] in
                self?.controller?.toggleStarEdited()
                self?.refreshFromController()
            }),
            ("trash", NSLocalizedString("Delete", comment: "Menu item: move a bullet to Recently Deleted"), "grid.delete", true, { [weak self] in
                self?.controller?.deleteEdited()
            }),
        ]

        for spec in specs {
            let tile = CommandTileButton(
                symbol: spec.symbol,
                title: spec.title,
                destructive: spec.destructive,
                identifier: spec.id,
                onTap: spec.action
            )
            mainContainer.addSubview(tile)
            mainTiles.append(tile)
            if spec.id == "grid.star" { starTile = tile }
            if spec.id == "grid.format" { formatTile = tile }
        }
    }

    private func buildFormatPanel() {
        var backConfig = UIButton.Configuration.plain()
        backConfig.image = UIImage(systemName: "chevron.backward", withConfiguration: UIImage.SymbolConfiguration(pointSize: 13, weight: .semibold))
        backConfig.title = NSLocalizedString("Back", comment: "Return from Format sub-panel to Command Grid")
        backConfig.imagePadding = 4
        backConfig.contentInsets = NSDirectionalEdgeInsets(top: 6, leading: 10, bottom: 6, trailing: 12)
        backButton.configuration = backConfig
        backButton.layer.cornerRadius = 15
        backButton.layer.cornerCurve = .continuous
        backButton.layer.borderWidth = 1
        backButton.accessibilityIdentifier = "grid.format.back"
        backButton.isPointerInteractionEnabled = true
        backButton.addAction(UIAction { [weak self] _ in
            self?.resetToMainGrid()
        }, for: .touchUpInside)
        formatContainer.addSubview(backButton)

        formatHeaderLabel.text = NSLocalizedString("Format", comment: "Keyboard bar button: the menu of bold, italic, …")
        formatHeaderLabel.font = .systemFont(ofSize: 13, weight: .semibold)
        formatHeaderLabel.textAlignment = .center
        formatContainer.addSubview(formatHeaderLabel)

        let inlineFormats: [(TextFormat, String)] = [
            (.bold, NSLocalizedString("Bold", comment: "Format menu item")),
            (.italic, NSLocalizedString("Italic", comment: "Format menu item")),
            (.strikethrough, NSLocalizedString("Strike", comment: "Compact format sub-panel label for Strikethrough")),
            (.highlight, NSLocalizedString("Highlight", comment: "Format menu item")),
            (.code, NSLocalizedString("Code", comment: "Format menu item")),
            (.math, NSLocalizedString("Math", comment: "Format menu item: inline LaTeX math")),
        ]
        for (fmt, shortTitle) in inlineFormats {
            let tile = CommandTileButton(
                symbol: fmt.symbol,
                title: shortTitle,
                compact: true,
                identifier: "grid.fmt.\(fmt)",
                onTap: { [weak self] in
                    self?.controller?.format(fmt)
                }
            )
            formatContainer.addSubview(tile)
            inlineButtons.append((fmt, tile))
        }

        headingButton = CommandTileButton(
            symbol: "number",
            title: NSLocalizedString("Heading", comment: "Format sub-panel button: cycle heading level"),
            compact: true,
            identifier: "grid.kind.heading",
            onTap: { [weak self] in
                self?.controller?.cycleEditedHeading()
                self?.refreshFromController()
            }
        )
        formatContainer.addSubview(headingButton)

        let blocks: [(String, String, String)] = [
            ("todo", "checkmark.square", NSLocalizedString("To-do", comment: "Block type menu item")),
            ("quote", "text.quote", NSLocalizedString("Quote", comment: "Block type menu item")),
            ("code", "curlybraces", NSLocalizedString("Code", comment: "Compact format sub-panel label for Code Block")),
            ("numbered", "list.number", NSLocalizedString("Numbered", comment: "Compact format sub-panel label for Numbered List")),
        ]
        for (kind, symbol, label) in blocks {
            let tile = CommandTileButton(
                symbol: symbol,
                title: label,
                compact: true,
                identifier: "grid.kind.\(kind)",
                onTap: { [weak self] in
                    self?.controller?.setEditedKind(kind)
                    self?.refreshFromController()
                }
            )
            formatContainer.addSubview(tile)
            blockButtons.append((kind, tile))
        }

        for option in TextColorOption.allCases {
            let btn = UIButton(type: .custom)
            btn.layer.cornerCurve = .continuous
            btn.accessibilityLabel = option.title
            btn.isPointerInteractionEnabled = true
            let idx = option.colorIndex
            if idx == nil {
                let cfg = UIImage.SymbolConfiguration(pointSize: 14, weight: .medium)
                btn.setImage(UIImage(systemName: "circle.slash", withConfiguration: cfg), for: .normal)
            }
            btn.addAction(UIAction { [weak self] _ in
                self?.controller?.applyTextColor(idx)
                self?.refreshFromController()
            }, for: .touchUpInside)
            formatContainer.addSubview(btn)
            colorButtons.append((option, btn))
        }
    }

    private func showFormatPanel() {
        showingFormat = true
        refreshFromController()
        mainContainer.isHidden = true
        formatContainer.isHidden = false
        setNeedsLayout()
    }

    private func applyTheme() {
        backgroundColor = FlowieTheme.bg
        topHairline.backgroundColor = FlowieTheme.stroke

        backButton.backgroundColor = FlowieTheme.surface
        backButton.tintColor = FlowieTheme.accent
        backButton.layer.borderColor = FlowieTheme.stroke.cgColor
        formatHeaderLabel.textColor = FlowieTheme.muted

        for tile in mainTiles {
            tile.applyTheme()
        }
        headingButton.applyTheme()
        for (_, tile) in inlineButtons {
            tile.applyTheme()
        }
        for (_, tile) in blockButtons {
            tile.applyTheme()
        }
        for (option, swatch) in colorButtons {
            if option.colorIndex != nil {
                swatch.backgroundColor = option.uiColor
            } else {
                swatch.backgroundColor = FlowieTheme.surface
                swatch.tintColor = FlowieTheme.muted
            }
        }
        refreshFromController()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        bottomPad = safeAreaInsets.bottom

        let scale = max(1, window?.screen.scale ?? traitCollection.displayScale)
        topHairline.frame = CGRect(x: 0, y: 0, width: bounds.width, height: 1 / scale)

        let sideMargin: CGFloat = max(10, safeAreaInsets.left + 10)
        let maxW = min(bounds.width - sideMargin * 2, 520)
        let contentX = floor((bounds.width - maxW) / 2)
        let contentFrame = CGRect(x: contentX, y: 8, width: maxW, height: Self.panelHeight - 14)

        mainContainer.frame = contentFrame
        formatContainer.frame = contentFrame

        // 4 columns × 3 rows non-scrolling command grid
        let cols = 4
        let rows = 3
        let colGap: CGFloat = 8
        let rowGap: CGFloat = 8
        let tileW = (contentFrame.width - colGap * CGFloat(cols - 1)) / CGFloat(cols)
        let tileH = (contentFrame.height - rowGap * CGFloat(rows - 1)) / CGFloat(rows)
        for (index, tile) in mainTiles.enumerated() {
            let r = index / cols
            let c = index % cols
            tile.frame = CGRect(
                x: CGFloat(c) * (tileW + colGap),
                y: CGFloat(r) * (tileH + rowGap),
                width: tileW,
                height: tileH
            )
        }

        // Format sub-panel layout: Header + 6 inline styles + 5 block types + 8 color dots
        let headerH: CGFloat = 30
        backButton.sizeToFit()
        let backW = max(72, backButton.bounds.width)
        backButton.frame = CGRect(x: 0, y: 0, width: backW, height: headerH)
        formatHeaderLabel.frame = CGRect(x: backW, y: 0, width: max(0, contentFrame.width - backW * 2), height: headerH)

        let sectionGap: CGFloat = 7
        let swatchBandH: CGFloat = 38
        let row1Y = headerH + sectionGap
        let rowH: CGFloat = floor((contentFrame.height - row1Y - sectionGap * 2 - swatchBandH) / 2)

        let compactGap: CGFloat = 5
        let inlineCount = inlineButtons.count
        let inlineW = (contentFrame.width - compactGap * CGFloat(inlineCount - 1)) / CGFloat(inlineCount)
        for (idx, (_, tile)) in inlineButtons.enumerated() {
            let x = ((CGFloat(idx) * (inlineW + compactGap)) * scale).rounded() / scale
            let w = (inlineW * scale).rounded() / scale
            tile.frame = CGRect(x: x, y: row1Y, width: w, height: rowH)
        }

        let row2Y = row1Y + rowH + sectionGap
        let allBlockTiles = [headingButton!] + blockButtons.map(\.1)
        let blockGap: CGFloat = 6
        let blockW = (contentFrame.width - blockGap * CGFloat(allBlockTiles.count - 1)) / CGFloat(allBlockTiles.count)
        for (idx, tile) in allBlockTiles.enumerated() {
            let x = ((CGFloat(idx) * (blockW + blockGap)) * scale).rounded() / scale
            let w = (blockW * scale).rounded() / scale
            tile.frame = CGRect(x: x, y: row2Y, width: w, height: rowH)
        }

        let row3Y = row2Y + rowH + sectionGap
        let swatchSize: CGFloat = 34
        let colorCount = CGFloat(colorButtons.count)
        let totalSwatchW = colorCount * swatchSize
        let swatchGap = min(14, max(6, (contentFrame.width - totalSwatchW) / max(1, colorCount - 1)))
        let rowTotalW = totalSwatchW + swatchGap * (colorCount - 1)
        let startX = floor((contentFrame.width - rowTotalW) / 2)
        for (idx, (_, swatch)) in colorButtons.enumerated() {
            swatch.frame = CGRect(
                x: startX + CGFloat(idx) * (swatchSize + swatchGap),
                y: row3Y + floor((swatchBandH - swatchSize) / 2),
                width: swatchSize,
                height: swatchSize
            )
            swatch.layer.cornerRadius = swatchSize / 2
        }
    }
}

private final class CommandTileButton: UIControl {
    private let iconView = UIImageView()
    private let titleLabel = UILabel()
    private let onTap: () -> Void
    private let destructive: Bool
    private let compact: Bool
    private var active = false

    init(
        symbol: String,
        title: String,
        destructive: Bool = false,
        compact: Bool = false,
        identifier: String,
        onTap: @escaping () -> Void
    ) {
        self.onTap = onTap
        self.destructive = destructive
        self.compact = compact
        super.init(frame: .zero)

        layer.cornerRadius = compact ? 12 : 14
        layer.cornerCurve = .continuous
        layer.borderWidth = 1

        iconView.contentMode = .scaleAspectFit
        iconView.isUserInteractionEnabled = false
        addSubview(iconView)

        titleLabel.font = .systemFont(ofSize: compact ? 11 : 12, weight: .medium)
        titleLabel.textAlignment = .center
        titleLabel.lineBreakMode = .byTruncatingTail
        titleLabel.adjustsFontSizeToFitWidth = true
        titleLabel.minimumScaleFactor = 0.85
        titleLabel.isUserInteractionEnabled = false
        addSubview(titleLabel)

        isAccessibilityElement = true
        accessibilityTraits = .button
        accessibilityIdentifier = identifier
        addInteraction(UIPointerInteraction())

        configure(symbol: symbol, title: title, active: false)
        addTarget(self, action: #selector(tapped), for: .touchUpInside)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    override var isHighlighted: Bool {
        didSet { alpha = isHighlighted ? 0.72 : (isEnabled ? 1.0 : 0.45) }
    }

    override var isEnabled: Bool {
        didSet { alpha = isEnabled ? 1.0 : 0.45 }
    }

    func configure(symbol: String, title: String, active: Bool) {
        var cfg: UIImage.Configuration = UIImage.SymbolConfiguration(pointSize: compact ? 15 : 18, weight: .medium)
        if symbol == "textformat" {
            // Keep the Latin `Aa` glyph across non-Latin locales so the tile does not repeat "格式".
            cfg = cfg.applying(UIImage.Configuration(locale: Locale(identifier: "en")))
        }
        iconView.image = UIImage(systemName: symbol, withConfiguration: cfg)
        titleLabel.text = title
        accessibilityLabel = title
        setActive(active)
    }

    func setActive(_ active: Bool) {
        self.active = active
        accessibilityTraits = active ? [.button, .selected] : .button
        applyTheme()
    }

    func applyTheme() {
        if active {
            backgroundColor = FlowieTheme.accentSoft
            layer.borderColor = FlowieTheme.accent.withAlphaComponent(0.35).cgColor
            iconView.tintColor = FlowieTheme.accent
            titleLabel.textColor = FlowieTheme.accent
        } else {
            backgroundColor = FlowieTheme.surface
            layer.borderColor = FlowieTheme.stroke.cgColor
            let fg = destructive ? FlowieTheme.danger : FlowieTheme.text
            iconView.tintColor = fg
            titleLabel.textColor = destructive ? FlowieTheme.danger : FlowieTheme.muted
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let iconH: CGFloat = compact ? 18 : 22
        let labelH: CGFloat = compact ? 14 : 16
        let gap: CGFloat = compact ? 3 : 5
        let padX: CGFloat = compact ? 2 : 4
        let total = iconH + gap + labelH
        let topY = floor((bounds.height - total) / 2)
        iconView.frame = CGRect(x: padX, y: topY, width: max(0, bounds.width - padX * 2), height: iconH)
        titleLabel.frame = CGRect(x: padX, y: topY + iconH + gap, width: max(0, bounds.width - padX * 2), height: labelH)
    }

    @objc private func tapped() {
        onTap()
    }
}
#endif
