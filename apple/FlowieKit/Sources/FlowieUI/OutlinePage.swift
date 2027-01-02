#if canImport(UIKit)
import Combine
import SwiftUI
import UIKit
import FlowieFFI

/// The outline page on iOS: a plain UICollectionView
/// list with a diffable data source, one UITextView per row. Dense: no cards or separators,
/// 28pt a line at the default text size. Typing reconfigures only its row; rows coming, going
/// or moving apply a new snapshot of ids; the row being edited is never reloaded, and the caret
/// moves before the edit returns, so the next key lands where the edit put it. Tapping a bullet
/// pushes its page (`open`). Rows not being edited show their markup rendered: tapping a
/// `flowie:` link opens its bullet, a web link the browser, a tag or a date a search (`search`).
public struct OutlinePage: UIViewControllerRepresentable {
    let page: PageModel
    /// Open a bullet as a page when its bullet dot is tapped (`(bulletID, openerRowID)`).
    let open: (String, String?) -> Void
    /// Open a page from an internal link, Home card, or backlink (`(targetPage, openerRowID)`).
    var openLink: ((PageRef, String?) -> Void)?
    /// Search for this (a tapped tag or date), as the desktop does.
    let search: (String) -> Void
    /// Open Home (a mirror at the top of the outline, under the rows' "Mirrored in").
    var openHome: () -> Void = {}
    /// The row that opened the page in the pane to the right, pointed out.
    var highlight: String?
    /// Whether the page's pane has the keyboard focus (the key commands act on it).
    var focused = true
    /// Optional centered column width cap (e.g. `680pt` on regular portrait single-pane windows).
    var maxContentWidth: CGFloat?
    /// Safe-area top/bottom clearance propagated from the full-bleed shell container.
    var safeAreaTop: CGFloat = 0
    var safeAreaBottom: CGFloat = 0
    /// Told when a row of the page starts being typed in: its pane takes the focus.
    var onFocus: () -> Void = {}
    /// How the page was left before (its history entry's), put back when it first shows.
    var memory: PageMemory?
    /// Told how the page is left as it changes: scrolled, or the caret taken away with the focus.
    var remember: (PageMemory) -> Void = { _ in }

    public init(page: PageModel, open: @escaping (String, String?) -> Void,
                openLink: ((PageRef, String?) -> Void)? = nil,
                search: @escaping (String) -> Void = { _ in },
                openHome: @escaping () -> Void = {}, highlight: String? = nil, focused: Bool = true,
                maxContentWidth: CGFloat? = nil,
                safeAreaTop: CGFloat = 0,
                safeAreaBottom: CGFloat = 0,
                onFocus: @escaping () -> Void = {},
                memory: PageMemory? = nil, remember: @escaping (PageMemory) -> Void = { _ in }) {
        self.page = page
        self.open = open
        self.openLink = openLink
        self.search = search
        self.openHome = openHome
        self.highlight = highlight
        self.focused = focused
        self.maxContentWidth = maxContentWidth
        self.safeAreaTop = safeAreaTop
        self.safeAreaBottom = safeAreaBottom
        self.onFocus = onFocus
        self.memory = memory
        self.remember = remember
    }

    public func makeUIViewController(context: Context) -> OutlinePageController {
        let controller = OutlinePageController(page: page, open: open, search: search)
        controller.openLink = openLink
        controller.openHome = openHome
        controller.highlight = highlight
        controller.focused = focused
        controller.maxContentWidth = maxContentWidth
        controller.safeAreaTop = safeAreaTop
        controller.safeAreaBottom = safeAreaBottom
        controller.memory = memory ?? PageMemory()
        controller.restore = memory
        return controller
    }

    public func updateUIViewController(_ controller: OutlinePageController, context: Context) {
        controller.open = open
        controller.openLink = openLink
        controller.search = search
        controller.openHome = openHome
        controller.onFocus = onFocus
        controller.remember = remember
        controller.highlight = highlight
        controller.focused = focused
        controller.maxContentWidth = maxContentWidth
        controller.safeAreaTop = safeAreaTop
        controller.safeAreaBottom = safeAreaBottom
    }
}

/// Sizes of a row at the current text size, density, and width.
/// Default density: `17pt / 26pt`; Compact density: `15pt / 21pt` (both scaled with Dynamic Type).
struct RowMetrics: Equatable {
    var font: UIFont
    var lineHeight: CGFloat
    var h1Font: UIFont
    var h1LineHeight: CGFloat
    var h1TopPad: CGFloat
    var h2Font: UIFont
    var h2LineHeight: CGFloat
    var h2TopPad: CGFloat
    var h3Font: UIFont
    var h3LineHeight: CGFloat
    var h3TopPad: CGFloat
    var codeFont: UIFont
    var codeLineHeight: CGFloat
    var summaryFont: UIFont
    var noteFont: UIFont
    var noteLineHeight: CGFloat
    var pad: CGFloat = 2
    var leading: CGFloat = 16
    var trailing: CGFloat = 16
    var slot: CGFloat
    var bullet: CGFloat
    var h1Bullet: CGFloat
    var h2Bullet: CGFloat
    var completedRing: CGFloat
    var checkboxSize: CGFloat
    var checkboxRadius: CGFloat
    var ring: CGFloat
    var indent: CGFloat
    var displayScale: CGFloat
    var compact: Bool
    var mathFontChoice: MathFontChoice
    var themeRevision: Int
    /// Rows deeper than this stop moving right, so the text keeps at least 55% of the width.
    var maxIndent: Int

    init(width: CGFloat, traits: UITraitCollection, compact: Bool = false, mathFontChoice: MathFontChoice = .classic) {
        self.compact = compact
        self.mathFontChoice = mathFontChoice
        self.displayScale = max(1, traits.displayScale)
        self.themeRevision = FlowieTheme.revision
        let body = UIFontMetrics(forTextStyle: .body)
        let footnote = UIFontMetrics(forTextStyle: .footnote)
        let regular = traits.horizontalSizeClass == .regular
        let basePointSize: CGFloat = compact ? 15 : 17
        let baseLineHeight: CGFloat = compact ? 21 : 26
        font = body.scaledFont(for: .systemFont(ofSize: basePointSize), compatibleWith: traits)
        lineHeight = ceil(body.scaledValue(for: baseLineHeight, compatibleWith: traits))
        h1Font = body.scaledFont(for: FlowieTheme.headingFont(ofSize: compact ? 22 : 24), compatibleWith: traits)
        h1LineHeight = ceil(body.scaledValue(for: compact ? 28 : 30, compatibleWith: traits))
        h1TopPad = ceil(body.scaledValue(for: compact ? 5 : 6, compatibleWith: traits))
        h2Font = body.scaledFont(for: FlowieTheme.headingFont(ofSize: compact ? 18 : 20), compatibleWith: traits)
        h2LineHeight = ceil(body.scaledValue(for: compact ? 24 : 26, compatibleWith: traits))
        h2TopPad = ceil(body.scaledValue(for: compact ? 4 : 5, compatibleWith: traits))
        h3Font = body.scaledFont(for: FlowieTheme.headingFont(ofSize: compact ? 16 : 18), compatibleWith: traits)
        h3LineHeight = ceil(body.scaledValue(for: compact ? 22 : 24, compatibleWith: traits))
        h3TopPad = ceil(body.scaledValue(for: compact ? 3 : 4, compatibleWith: traits))
        codeFont = .monospacedSystemFont(ofSize: font.pointSize * 0.92, weight: .regular)
        codeLineHeight = ceil(body.scaledValue(for: compact ? 19 : 22, compatibleWith: traits))
        summaryFont = footnote.scaledFont(for: .monospacedDigitSystemFont(ofSize: 13, weight: .regular), compatibleWith: traits)
        noteFont = footnote.scaledFont(for: .systemFont(ofSize: compact ? 12.5 : 13.5), compatibleWith: traits)
        noteLineHeight = ceil(footnote.scaledValue(for: compact ? 17 : 19, compatibleWith: traits))
        slot = body.scaledValue(for: 22, compatibleWith: traits)
        bullet = body.scaledValue(for: 7, compatibleWith: traits)
        h1Bullet = body.scaledValue(for: 9, compatibleWith: traits)
        h2Bullet = body.scaledValue(for: 8, compatibleWith: traits)
        completedRing = body.scaledValue(for: 8, compatibleWith: traits)
        checkboxSize = body.scaledValue(for: compact ? 15 : 16, compatibleWith: traits)
        checkboxRadius = body.scaledValue(for: 4.5, compatibleWith: traits)
        ring = body.scaledValue(for: 15, compatibleWith: traits)
        pad = compact ? 1.5 : 2.5
        indent = regular ? min(body.scaledValue(for: 15, compatibleWith: traits), 20) : min(body.scaledValue(for: 17, compatibleWith: traits), 22)
        let room = width * 0.45 - leading - trailing - slot
        maxIndent = max(0, Int(floor(room / indent)))
    }

    /// Whether everything except `maxIndent` (which depends on width) is the same.
    func sameStyle(as other: RowMetrics) -> Bool {
        compact == other.compact && mathFontChoice == other.mathFontChoice && themeRevision == other.themeRevision &&
        displayScale == other.displayScale &&
        font == other.font && lineHeight == other.lineHeight &&
        h1Font == other.h1Font && h2Font == other.h2Font && h3Font == other.h3Font &&
        noteFont == other.noteFont && noteLineHeight == other.noteLineHeight &&
        pad == other.pad && leading == other.leading && trailing == other.trailing &&
        slot == other.slot && bullet == other.bullet && h1Bullet == other.h1Bullet &&
        h2Bullet == other.h2Bullet && completedRing == other.completedRing &&
        checkboxSize == other.checkboxSize && ring == other.ring && indent == other.indent
    }

    /// How far right a row at `depth` sits, in levels.
    func shown(_ depth: Int) -> Int {
        min(depth, maxIndent)
    }

    /// The pixel-snapped x of the bullet center of a row at `depth`.
    func bulletX(_ depth: Int) -> CGFloat {
        let x = leading + CGFloat(shown(depth)) * indent + slot / 2
        return (x * displayScale).rounded() / displayScale
    }

    func bulletSize(for kind: String) -> CGFloat {
        switch kind {
        case "h1": return h1Bullet
        case "h2": return h2Bullet
        default: return bullet
        }
    }

    func textX(_ depth: Int) -> CGFloat {
        leading + CGFloat(shown(depth)) * indent + slot
    }

    func font(for kind: String) -> UIFont {
        switch kind {
        case "h1": return h1Font
        case "h2": return h2Font
        case "h3": return h3Font
        case "code": return codeFont
        default: return font
        }
    }

    func lineHeight(for kind: String) -> CGFloat {
        switch kind {
        case "h1": return h1LineHeight
        case "h2": return h2LineHeight
        case "h3": return h3LineHeight
        case "code": return codeLineHeight
        default: return lineHeight
        }
    }

    func topPad(for kind: String) -> CGFloat {
        switch kind {
        case "h1": return h1TopPad
        case "h2": return h2TopPad
        case "h3": return h3TopPad
        default: return pad
        }
    }

    func textAttributes(kind: String = "bullet", completed: Bool) -> [NSAttributedString.Key: Any] {
        let rowFont = font(for: kind)
        let rowLineHeight = lineHeight(for: kind)
        let paragraph = NSMutableParagraphStyle()
        paragraph.minimumLineHeight = rowLineHeight
        paragraph.maximumLineHeight = rowLineHeight
        let foreground: UIColor = completed
            ? FlowieTheme.faint
            : (kind == "quote" ? FlowieTheme.muted : FlowieTheme.text)
        var attributes: [NSAttributedString.Key: Any] = [
            .font: rowFont,
            .paragraphStyle: paragraph,
            .foregroundColor: foreground,
            .baselineOffset: max(0, (rowLineHeight - rowFont.lineHeight) / 2),
        ]
        if completed {
            attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
        }
        return attributes
    }
}

public final class OutlinePageController: UIViewController, UICollectionViewDelegate, UITextViewDelegate, UIGestureRecognizerDelegate {
    let page: PageModel
    var open: (String, String?) -> Void
    var openLink: ((PageRef, String?) -> Void)?
    var search: (String) -> Void
    var openHome: () -> Void = {}
    var onFocus: () -> Void = {}
    /// How the page was left before, put back when it first shows; and how it is left now.
    var restore: PageMemory?
    var memory = PageMemory()
    var remember: (PageMemory) -> Void = { _ in }
    /// The caret is taken away with the focus: where it was stays remembered.
    private var keepingFocus = false
    /// The row that opened the page in the pane to the right: marked, and kept on screen.
    var highlight: String? {
        didSet {
            guard highlight != oldValue, isViewLoaded, dataSource != nil else { return }
            var snapshot = dataSource.snapshot()
            let ids = [oldValue, highlight].compactMap { $0 }.filter { snapshot.indexOfItem($0) != nil }
            guard !ids.isEmpty else { return }
            snapshot.reconfigureItems(ids)
            placing = true
            dataSource.apply(snapshot, animatingDifferences: false)
            placing = false
            showHighlight()
        }
    }
    /// Whether the page's pane has the focus: given it (⌃⌘← ⌃⌘→), the page takes the key
    /// commands; losing it, typing ends.
    var focused = true {
        didSet {
            guard focused != oldValue, isViewLoaded, view.window != nil else { return }
            if focused {
                if editingID == nil { becomeFirstResponder() }
            } else if let id = editingID {
                // Leaving the page (Back, Forward) or its pane: the caret is remembered there.
                if let editor = cell(for: id)?.textView {
                    memory.focus = id
                    memory.caret = editor.selectedRange.location
                    remember(memory)
                }
                keepingFocus = true
                view.endEditing(true)
                keepingFocus = false
            }
        }
    }
    var maxContentWidth: CGFloat? {
        didSet {
            guard maxContentWidth != oldValue, isViewLoaded, collectionView != nil else { return }
            collectionView.collectionViewLayout.invalidateLayout()
            remeasure()
            layoutHint()
            layoutBacklinks()
        }
    }
    var safeAreaTop: CGFloat = 0 {
        didSet {
            if abs(safeAreaTop - oldValue) > 0.5, isViewLoaded {
                syncSafeAreaInsets()
            }
        }
    }
    var safeAreaBottom: CGFloat = 0 {
        didSet {
            if abs(safeAreaBottom - oldValue) > 0.5, isViewLoaded {
                syncSafeAreaInsets()
            }
        }
    }
    private var foldPinchTriggered = false
    private var collectionView: UICollectionView!
    private var dataSource: UICollectionViewDiffableDataSource<Int, String>!
    private var rowsByID: [String: RowView] = [:]
    private var order: [String] = []
    private var indexByID: [String: Int] = [:]
    private var metrics = RowMetrics(width: 390, traits: .current)
    /// The row being typed in.
    private var editingID: String?
    private weak var noteSheet: NoteSheet?
    /// For each row, how many of its guide lines (from the left) belong to the edited row's
    /// ancestors, drawn stronger.
    private var strong: [String: Int] = [:]
    /// Per-row bitmask of guide slot indices belonging to `page.activeBranchID` (drawn in solid `FlowieTheme.accent`).
    private var activeBranchMasks: [String: UInt32] = [:]
    /// While a snapshot is applied or the caret placed, rows leaving the screen keep the caret.
    private var placing = false
    private lazy var bar = KeyboardBar(controller: self)
    private lazy var commandGrid = CommandGridView(controller: self)
    private var isCommandGridOpen = false
    private var keyboardCovered: CGFloat = 0
    private var activeBranchWatch: AnyCancellable?
    /// The undo manager the rows' text views and the system (⌘Z, shake, three-finger swipe,
    /// the shortcuts bar) use: it undoes the outline's steps, not the text view's own.
    private lazy var pageUndo = PageUndoManager(page: page)
    /// Scrolling header at the top of the outline (Journal title, Bullet dot+title, or Home strip).
    private let headerView = PageHeaderView()
    private var headerRoom: CGFloat = 0
    private var headerWatch: AnyCancellable?
    private var densityWatch: AnyCancellable?
    private var mathFontWatch: AnyCancellable?
    private var themeWatch: AnyCancellable?
    /// A grey line below the rows: how to open a bullet (new users, on Home), or how to start a
    /// day of the journal.
    private let hint = UILabel()
    /// What links to the page, under the rows (and the hint): read-only, not part of the list.
    private let backlinksView = BacklinksView()
    private var backlinksWatch: AnyCancellable?
    /// How much taller the content is for the backlinks: the gap above them and their height.
    /// The room to tap for a new row stays below them, and so does the gap above.
    private var backlinksRoom: CGFloat = 0
    /// Whether the rows have been shown once (the remembered scroll position applies then).
    private var shownOnce = false
    /// Whether the outline syncs through iCloud, for image rows whose file is missing.
    private var iCloud = false
    private var iCloudWatch: AnyCancellable?
    private var readingWatch: AnyCancellable?
    private var hintWatch: AnyCancellable?
    private var selectionWatch: AnyCancellable?
    private var imagePickerCoordinator: ImagePickerCoordinator?
    /// "Deleted · Undo", after a bullet is deleted.
    private let undoToast = UndoToast()
    /// Keeps the toast above the docked keyboard (and its bar).
    private var toastBottom: NSLayoutConstraint!
    /// Floating card for `/`, `[[`, `#`, and `@` inline completions.
    private let completionView = InlineCompletionView()
    private var completionBottom: NSLayoutConstraint!
    /// Floating by the line being typed in: a formula's result, a link's address, a date.
    private let cards = LineCards()
    private var dismissedTrigger: (rowID: String, start: UInt32, kind: InlineTriggerKind)?
    /// Where a dragged bullet would land: a line at its depth between two rows.
    fileprivate let dropIndicator = DropIndicator()

    init(page: PageModel, open: @escaping (String, String?) -> Void, search: @escaping (String) -> Void) {
        self.page = page
        self.open = open
        self.search = search
        self.metrics = RowMetrics(width: 390, traits: .current, compact: page.store.compactDensity, mathFontChoice: page.store.mathFontChoice)
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        var config = UICollectionLayoutListConfiguration(appearance: .plain)
        config.showsSeparators = false
        config.backgroundColor = FlowieTheme.bg
        // Room below the last row to tap for a new one: part of the content, not an inset, so
        // UIKit's own scrolling to the caret doesn't count it as covered.
        // The backlinks sit in that room's top, above the part that is tapped.
        let layout = UICollectionViewCompositionalLayout { [weak self] _, environment in
            let section = NSCollectionLayoutSection.list(using: config, layoutEnvironment: environment)
            let sideInset = self?.horizontalColumnInset(for: environment.container.effectiveContentSize.width) ?? 0
            section.contentInsets.top = self?.headerRoom ?? 0
            section.contentInsets.leading = sideInset
            section.contentInsets.trailing = sideInset
            section.contentInsets.bottom = Self.roomBelow + (self?.backlinksRoom ?? 0)
            return section
        }
        collectionView = UICollectionView(frame: view.bounds, collectionViewLayout: layout)
        collectionView.backgroundColor = FlowieTheme.bg
        collectionView.contentInset.top = Self.topChromeInset
        collectionView.contentInset.bottom = Self.restingBottomInset
        collectionView.verticalScrollIndicatorInsets.top = Self.topChromeInset
        collectionView.verticalScrollIndicatorInsets.bottom = Self.restingBottomInset
        collectionView.keyboardDismissMode = .interactive
        // A row that gains or loses a line while typed in asks to be measured again.
        collectionView.selfSizingInvalidation = .enabled
        collectionView.alwaysBounceVertical = true
        collectionView.delegate = self
        collectionView.translatesAutoresizingMaskIntoConstraints = false
        // Bullets are moved by dragging them, within the page or to another.
        collectionView.dragDelegate = self
        collectionView.dropDelegate = self
        collectionView.dragInteractionEnabled = true
        view.backgroundColor = FlowieTheme.bg
        view.addSubview(collectionView)
        NSLayoutConstraint.activate([
            collectionView.topAnchor.constraint(equalTo: view.topAnchor),
            collectionView.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            collectionView.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            collectionView.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])

        let registration = UICollectionView.CellRegistration<RowCell, String> { [unowned self] cell, _, id in
            guard let row = rowsByID[id] else { return }
            configure(cell, row)
        }
        dataSource = UICollectionViewDiffableDataSource(collectionView: collectionView) { view, path, id in
            view.dequeueConfiguredReusableCell(using: registration, for: path, item: id)
        }

        let tap = UITapGestureRecognizer(target: self, action: #selector(tappedBelowRows))
        tap.delegate = self
        tap.cancelsTouchesInView = false
        collectionView.addGestureRecognizer(tap)

        let focusTap = UITapGestureRecognizer(target: self, action: #selector(paneTapped))
        focusTap.cancelsTouchesInView = false
        focusTap.delaysTouchesBegan = false
        focusTap.delaysTouchesEnded = false
        view.addGestureRecognizer(focusTap)

        if UIDevice.current.userInterfaceIdiom == .phone {
            let pinch = UIPinchGestureRecognizer(target: self, action: #selector(handleFoldPinch(_:)))
            collectionView.addGestureRecognizer(pinch)
        }

        // The rows stay above the keyboard by an inset as tall as the part of the page it covers.
        // (The keyboard layout guide sat at the top of the page inside the tab view.)
        // (Without an animation, as when the app starts with the caret in a row, only the
        // "did" notifications come.)
        NotificationCenter.default.addObserver(self, selector: #selector(keyboardMoved), name: UIResponder.keyboardWillChangeFrameNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(keyboardMoved), name: UIResponder.keyboardDidChangeFrameNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(keyboardMoved), name: UIResponder.keyboardWillHideNotification, object: nil)
        // A capture asked for while the app was away takes the caret once the app is back.
        NotificationCenter.default.addObserver(self, selector: #selector(takeCapture), name: UIApplication.didBecomeActiveNotification, object: nil)

        dropIndicator.isHidden = true
        collectionView.addSubview(dropIndicator)

        headerView.onOpenPage = { [weak self] target in
            guard let self else { return }
            self.view.endEditing(true)
            self.page.store.retireHomeHint()
            if let openLink = self.openLink {
                openLink(target, nil)
            } else if case .bullet(let id) = target {
                self.open(id, nil)
            } else if target == .home {
                self.openHome()
            }
        }
        headerView.onCommitTitle = { [weak self] updated in
            self?.page.setPageTitle(updated)
        }
        headerView.onReturnFromTitle = { [weak self] in
            guard let self else { return }
            if let first = self.order.first {
                self.place(Focus(id: first, start: 0, end: 0))
            } else {
                self.page.add("", focus: true)
            }
        }
        headerView.onTapNote = { [weak self] in
            self?.presentPageNote()
        }
        headerView.onHeightChange = { [weak self] in
            self?.layoutPageHeader()
        }
        headerView.onBeginEditingTitle = { [weak self] in
            self?.onFocus()
            self?.page.setHeaderEditing(true)
        }
        headerView.onEndEditingTitle = { [weak self] in
            self?.page.setHeaderEditing(false)
        }
        collectionView.addSubview(headerView)

        hint.font = .preferredFont(forTextStyle: .subheadline)
        hint.adjustsFontForContentSizeCategory = true
        hint.textColor = FlowieTheme.faint
        hint.numberOfLines = 0
        collectionView.addSubview(hint)

        backlinksView.isHidden = true
        backlinksView.onOpen = { [weak self] entry in self?.openBacklink(entry) }
        collectionView.addSubview(backlinksView)
        backlinksWatch = page.$backlinks.removeDuplicates().sink { [weak self] _ in
            // Published before it is set: laid out once it is.
            DispatchQueue.main.async { self?.layoutBacklinks() }
        }

        undoToast.translatesAutoresizingMaskIntoConstraints = false
        undoToast.onUndo = { [weak self] in self?.undo() }
        view.addSubview(undoToast)
        toastBottom = undoToast.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor, constant: -(Self.restingBottomInset + 8))
        NSLayoutConstraint.activate([
            toastBottom,
            undoToast.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            undoToast.widthAnchor.constraint(lessThanOrEqualTo: view.widthAnchor, constant: -32),
        ])

        completionView.onConfirm = { [weak self] item, trigger in
            self?.applyInlineCompletion(item, trigger: trigger)
        }
        setUpCards()
        view.addSubview(completionView)
        completionBottom = completionView.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor, constant: -8)
        let completionFill = completionView.widthAnchor.constraint(equalTo: view.widthAnchor, constant: -24)
        completionFill.priority = .defaultHigh
        NSLayoutConstraint.activate([
            completionBottom,
            completionView.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            completionView.leadingAnchor.constraint(greaterThanOrEqualTo: view.leadingAnchor, constant: 12),
            completionView.trailingAnchor.constraint(lessThanOrEqualTo: view.trailingAnchor, constant: -12),
            completionView.widthAnchor.constraint(lessThanOrEqualToConstant: 420),
            completionFill,
        ])

        // The text size, or the width class (Split View, Stage Manager, rotation): rows are
        // measured again with the metrics for it.
        registerForTraitChanges([UITraitPreferredContentSizeCategory.self, UITraitHorizontalSizeClass.self]) { (self: Self, _) in
            self.remeasure()
        }
        iCloud = page.store.iCloud.isOn
        iCloudWatch = page.store.$iCloud.map(\.isOn).removeDuplicates().dropFirst().sink { [weak self] on in
            self?.iCloudChanged(on)
        }
        // Home's hint for new users goes for good (an edit, sync, a bullet opened).
        hintWatch = page.store.$showsHomeHint.removeDuplicates().dropFirst().sink { [weak self] _ in
            DispatchQueue.main.async { self?.updateHint() }
        }
        // Reading mode (`page.isReadOnly`): the hint changes (no "tap here to write").
        readingWatch = page.store.$readingMode.removeDuplicates().dropFirst().sink { [weak self] on in
            DispatchQueue.main.async {
                guard let self else { return }
                self.updateHint()
                self.refreshPageHeader()
                // The command grid / format controls disable when nothing can be typed in.
                self.bar.setFormatHidden(on)
                self.commandGrid.refreshFromController()
            }
        }
        activeBranchWatch = page.$activeBranchID.removeDuplicates().dropFirst().sink { [weak self] _ in
            DispatchQueue.main.async { self?.refreshGuides() }
        }
        densityWatch = page.store.$compactDensity.removeDuplicates().dropFirst().sink { [weak self] _ in
            DispatchQueue.main.async { self?.remeasure() }
        }
        mathFontWatch = page.store.$mathFontChoice.removeDuplicates().dropFirst().sink { [weak self] _ in
            DispatchQueue.main.async { self?.remeasure() }
        }
        themeWatch = NotificationCenter.default.publisher(for: FlowieTheme.didChangeNotification)
            .receive(on: RunLoop.main)
            .sink { [weak self] _ in
                self?.applyThemeChange()
            }
        headerWatch = Publishers.CombineLatest4(
            page.$info,
            page.$rootRow,
            page.store.$revision,
            page.store.$recentPages
        )
        .sink { [weak self] _, _, _, _ in
            DispatchQueue.main.async { self?.refreshPageHeader() }
        }
        page.onChange = { [weak self] change in self?.pageChanged(change) }
        page.finishEditor = { [weak self] in self?.finishEditor() }
        page.onCapture = { [weak self] in self?.takeCapture() }
        page.onPickImage = { [weak self] in
            guard let self else { return }
            self.presentImagePicker(at: self.editingRow)
        }
        page.onEditPageNote = { [weak self] in
            self?.presentPageNote()
        }
        page.onAppendAtEnd = { [weak self] in
            self?.tappedBelowRows()
        }
        selectionWatch = Publishers.CombineLatest(page.$isSelecting, page.$selectedIDs)
            .dropFirst()
            .sink { [weak self] isSelecting, _ in
                DispatchQueue.main.async {
                    guard let self, self.isViewLoaded, self.dataSource != nil else { return }
                    if isSelecting {
                        self.view.endEditing(true)
                    }
                    var snapshot = self.dataSource.snapshot()
                    let all = snapshot.itemIdentifiers
                    if !all.isEmpty {
                        snapshot.reconfigureItems(all)
                        self.placing = true
                        self.dataSource.apply(snapshot, animatingDifferences: false)
                        self.placing = false
                    }
                }
            }
        read()
        syncSafeAreaInsets()
        refreshPageHeader()
        applySnapshot(reconfigure: [], animated: false)
    }

    private func syncSafeAreaInsets() {
        guard isViewLoaded else { return }
        let parentTop = view.safeAreaInsets.top - additionalSafeAreaInsets.top
        let parentBottom = view.safeAreaInsets.bottom - additionalSafeAreaInsets.bottom
        let neededTop = max(0, safeAreaTop - parentTop)
        let neededBottom = max(0, safeAreaBottom - parentBottom)
        if abs(additionalSafeAreaInsets.top - neededTop) > 0.5 || abs(additionalSafeAreaInsets.bottom - neededBottom) > 0.5 {
            additionalSafeAreaInsets = UIEdgeInsets(top: neededTop, left: 0, bottom: neededBottom, right: 0)
        }
    }

    private func applyThemeChange() {
        guard isViewLoaded else { return }
        view.backgroundColor = FlowieTheme.bg
        collectionView.backgroundColor = FlowieTheme.bg
        hint.textColor = FlowieTheme.faint
        dropIndicator.setNeedsDisplay()
        refreshPageHeader()
        remeasure()
    }

    public override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        page.isVisible = true
    }

    public override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        // The list is what the navigation bar's large title and the tab bar follow.
        var ancestor = parent
        while let vc = ancestor, !(vc is UINavigationController), !(vc is UITabBarController) {
            vc.setContentScrollView(collectionView, for: .top)
            vc.setContentScrollView(collectionView, for: .bottom)
            ancestor = vc.parent
        }
        if !shownOnce {
            shownOnce = true
            restoreMemory()
        }
        revealIfAsked()
        showHighlight()
        takeCapture()
    }

    public override var canBecomeFirstResponder: Bool { true }

    /// Put the page back as it was left (Back to it, or the next launch): scrolled to the same
    /// row, and the caret where it was if it was being typed in.
    private func restoreMemory() {
        guard let restore, page.reveal == nil else { return }
        self.restore = nil
        if let row = restore.topRow, let index = indexByID[row] {
            collectionView.layoutIfNeeded()
            if let frame = collectionView.layoutAttributesForItem(at: IndexPath(item: index, section: 0))?.frame {
                let inset = collectionView.adjustedContentInset
                let highest = max(-inset.top, collectionView.contentSize.height + inset.bottom - collectionView.bounds.height)
                let y = min(highest, max(-inset.top, frame.minY + restore.offset - inset.top))
                placing = true
                collectionView.setContentOffset(CGPoint(x: collectionView.contentOffset.x, y: y), animated: false)
                placing = false
            }
        }
        if let id = restore.focus, focused, !page.isReadOnly, indexByID[id] != nil {
            place(Focus(id: id, start: restore.caret, end: restore.caret))
        }
    }

    /// Scroll the row that opened the right pane into view, if it is off screen.
    private func showHighlight() {
        guard view.window != nil, let id = highlight, let index = indexByID[id] else { return }
        let path = IndexPath(item: index, section: 0)
        collectionView.layoutIfNeeded()
        guard let frame = collectionView.layoutAttributesForItem(at: path)?.frame, !frame.intersects(visibleRect) else { return }
        placing = true
        collectionView.scrollToItem(at: path, at: .centeredVertically, animated: !Motion.isReduced)
        placing = false
    }

    public override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        cards.hide(force: true)
        page.isVisible = false
    }

    public override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        // Before the page has appeared, size the list without inheriting an outer slide
        // animation, so a newly mounted pane never animates its rows from an initial width.
        if !shownOnce {
            UIView.performWithoutAnimation {
                layoutPageHeader()
                collectionView.layoutIfNeeded()
                layoutHint()
                layoutBacklinks()
            }
        } else {
            layoutPageHeader()
            collectionView.layoutIfNeeded()
            layoutHint()
            layoutBacklinks()
        }
    }

    /// Clearance at the top of the collection view for `FloatingTopBar`.
    private static let topChromeInset: CGFloat = FloatingTopBar.contentClearance
    /// Clearance at the bottom of the collection view so the last bullet scrolls above `BottomNavigationPill`.
    private static let restingBottomInset: CGFloat = 96
    /// Room below the last row, to tap for a new one and allow centering edited bottom rows above the keyboard.
    private static let roomBelow: CGFloat = 240

    /// Where the rows end, in the content (the room below them follows).
    private var rowsBottom: CGFloat {
        guard !order.isEmpty else { return headerRoom }
        // The last row's bottom, whatever the room below is while it changes (the backlinks).
        if let last = collectionView.collectionViewLayout.layoutAttributesForItem(at: IndexPath(item: order.count - 1, section: 0)) {
            return last.frame.maxY
        }
        return max(headerRoom, collectionView.collectionViewLayout.collectionViewContentSize.height - Self.roomBelow - backlinksRoom)
    }

    /// The keyboard covers the page only when it is docked: on the window's bottom edge and as
    /// wide as the window. A floating, split or undocked keyboard covers nothing; the
    /// page scrolls under it. The frame comes in the screen's coordinates, which aren't the
    /// window's under Stage Manager or Split View.
    @objc private func keyboardMoved(_ note: Notification) {
        guard let window = view.window else { return }
        var covered: CGFloat = 0
        var totalCoveredInView: CGFloat = 0
        if note.name != UIResponder.keyboardWillHideNotification,
           let end = (note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?.cgRectValue,
           !end.isEmpty {
            let space = window.windowScene?.screen.coordinateSpace ?? window.coordinateSpace
            let keyboard = window.convert(end, from: space)
            let bounds = window.bounds
            let docked = keyboard.maxY >= bounds.maxY - 2 && keyboard.width >= bounds.width - 4
            if docked {
                let inView = view.convert(keyboard, from: window)
                totalCoveredInView = max(0, view.bounds.maxY - inView.minY)
                // The safe area at the bottom (home indicator) is under the keyboard too.
                covered = max(0, totalCoveredInView - view.safeAreaInsets.bottom)
            }
        }
        if totalCoveredInView >= 10, !isCommandGridOpen {
            bar.setSoftwareKeyboardDocked(totalCoveredInView >= 140)
        }
        keyboardCovered = covered
        updateEditingBottomInsets()
        toastBottom.constant = covered > 0 ? (-12 - covered) : -(Self.restingBottomInset + 8)
        completionBottom.constant = -8 - covered
        defer { cards.place() }

        if (covered > 0 || !completionView.isHidden), !collectionView.isTracking, let id = editingID, let index = indexByID[id] {
            scrollRowToEditingCenter(at: IndexPath(item: index, section: 0), animated: false)
        }
    }

    private func updateEditingBottomInsets() {
        guard collectionView != nil else { return }
        let completionExtra: CGFloat = !completionView.isHidden ? (completionView.bounds.height + 12) : 0
        let bottomInset: CGFloat
        if keyboardCovered > 0 {
            bottomInset = keyboardCovered + completionExtra
        } else if completionExtra > 0 {
            bottomInset = max(Self.restingBottomInset, completionExtra)
        } else {
            bottomInset = Self.restingBottomInset
        }
        if abs(collectionView.contentInset.bottom - bottomInset) > 0.5 {
            collectionView.contentInset.bottom = bottomInset
        }
        let indicatorBottom = keyboardCovered > 0 ? keyboardCovered : Self.restingBottomInset
        if abs(collectionView.verticalScrollIndicatorInsets.bottom - indicatorBottom) > 0.5 {
            collectionView.verticalScrollIndicatorInsets.bottom = indicatorBottom
        }
    }

    private func horizontalColumnInset(for containerWidth: CGFloat) -> CGFloat {
        guard let maxW = maxContentWidth, containerWidth > maxW else { return 0 }
        return floor((containerWidth - maxW) / 2)
    }

    private var effectiveColumnWidth: CGFloat {
        let total = max(0, collectionView?.bounds.width ?? view.bounds.width)
        if let maxW = maxContentWidth, total > maxW {
            return maxW
        }
        return total
    }

    public override func viewWillLayoutSubviews() {
        super.viewWillLayoutSubviews()
        syncSafeAreaInsets()
        let next = RowMetrics(width: effectiveColumnWidth, traits: traitCollection, compact: page.store.compactDensity, mathFontChoice: page.store.mathFontChoice)
        if metrics != next {
            remeasure(to: next)
        }
    }

    /// The text size, density, math font, width or width class changed: rows whose metrics changed are measured again.
    private func remeasure(to next: RowMetrics? = nil) {
        guard isViewLoaded, dataSource != nil else { return }
        let old = metrics
        let next = next ?? RowMetrics(width: effectiveColumnWidth, traits: traitCollection, compact: page.store.compactDensity, mathFontChoice: page.store.mathFontChoice)
        let fontChanged = old.mathFontChoice != next.mathFontChoice
        metrics = next
        // Before the first layout no row is shown yet, so none was measured: reconfiguring them
        // all took 150 ms of opening a 20 000-row page.
        if !collectionView.visibleCells.isEmpty {
            let ids: [String]
            if old.sameStyle(as: next) {
                // Only the width changed: rows no deeper than both caps draw the same way.
                let cap = min(old.maxIndent, next.maxIndent)
                ids = order.filter { Int(rowsByID[$0]?.depth ?? 0) > cap }
            } else {
                ids = dataSource.snapshot().itemIdentifiers
            }
            if !ids.isEmpty {
                var snapshot = dataSource.snapshot()
                let valid = Set(snapshot.itemIdentifiers)
                let shown = ids.filter(valid.contains)
                if !shown.isEmpty {
                    snapshot.reconfigureItems(shown)
                    placing = true
                    UIView.performWithoutAnimation {
                        dataSource.apply(snapshot, animatingDifferences: false)
                    }
                    placing = false
                }
            }
        }
        if fontChanged {
            // Font choice changes widths/ascent/descent, not just paint. Rebuild the
            // title/header and backlink attachments and invalidate measured row heights.
            refreshPageHeader()
            collectionView.collectionViewLayout.invalidateLayout()
            if let editor = editingTextView {
                editor.updateMathFontChoice(next.mathFontChoice)
                if editor.markedTextRange == nil { refreshCard(editor, keepsItem: true) }
            }
        } else {
            layoutPageHeader()
        }
        layoutBacklinks()
    }

    // MARK: Rows

    /// Take the store's rows.
    private func read() {
        rowsByID = [:]
        order = []
        indexByID = [:]
        order.reserveCapacity(page.rows.count)
        for row in page.rows where rowsByID[row.id] == nil {
            indexByID[row.id] = order.count
            order.append(row.id)
            rowsByID[row.id] = row
        }
        computeStrongGuides()
        updateHint()
    }

    private func applySnapshot(reconfigure: [String], animated: Bool) {
        var snapshot = NSDiffableDataSourceSnapshot<Int, String>()
        snapshot.appendSections([0])
        snapshot.appendItems(order)
        if !reconfigure.isEmpty {
            snapshot.reconfigureItems(reconfigure)
        }
        placing = true
        dataSource.apply(snapshot, animatingDifferences: animated)
        placing = false
    }

    /// iCloud sync started or stopped: image rows say again whether their file is coming.
    private func iCloudChanged(_ on: Bool) {
        iCloud = on
        let images = order.filter { rowsByID[$0]?.image != nil }
        guard isViewLoaded, !images.isEmpty else { return }
        var snapshot = dataSource.snapshot()
        snapshot.reconfigureItems(images)
        placing = true
        dataSource.apply(snapshot, animatingDifferences: false)
        placing = false
    }

    /// The page changed its rows, inside the edit that changed them.
    private func pageChanged(_ change: PageChange) {
        let focus = page.focus
        page.focus = nil
        // The row taking the caret takes it first, while the one losing it is still there:
        // the keyboard stays up when the edited row goes (Backspace joining rows).
        if let focus, !page.isReadOnly, let cell = cell(for: focus.id), !cell.textView.isFirstResponder {
            placing = true
            cell.textView.becomeFirstResponder()
            placing = false
        }
        switch change {
        case .rows:
            let before = rowsByID
            let shown = order
            read()
            let changed = order.filter { id in before[id].map { $0 != rowsByID[id] } ?? false }
            // Undo would now undo something else than the delete. A page only read again (the
            // deleted row stops being edited) leaves it.
            if order != shown || !changed.isEmpty { undoToast.hide() }
            if focus == nil, order == shown, !changed.isEmpty, changed.allSatisfy({ before[$0]?.image != rowsByID[$0]?.image }) {
                // Only pictures changed (a file came through sync, with its size): the rows on
                // screen stay where they are.
                keepingTopRow { applySnapshot(reconfigure: changed, animated: false) }
            } else {
                applySnapshot(reconfigure: changed, animated: !Motion.isReduced)
            }
            refreshGuides()
        case .content(let ids):
            var shown: [String] = []
            for id in ids {
                if let row = page.rows.first(where: { $0.id == id }), rowsByID[id] != nil {
                    rowsByID[id] = row
                    shown.append(id)
                }
            }
            if !shown.isEmpty {
                undoToast.hide()
                var snapshot = dataSource.snapshot()
                snapshot.reconfigureItems(shown)
                placing = true
                dataSource.apply(snapshot, animatingDifferences: false)
                placing = false
                for id in shown {
                    if let cell = cell(for: id), cell.needsResize() {
                        cell.invalidateIntrinsicContentSize()
                    }
                }
            }
        }
        if let focus {
            place(focus)
        }
        // The shortcuts bar's Undo and Redo show whether there is something to undo.
        NotificationCenter.default.post(name: .NSUndoManagerCheckpoint, object: pageUndo)
        revealIfAsked()
        layoutHint()
        layoutPageHeader()
        layoutBacklinks()
    }

    /// Do `change` with the top row on screen kept at its place, whatever happened to the
    /// heights of the rows above it (a picture that came in at another size than its
    /// placeholder). Not while the list is being dragged, which moves it anyway.
    private func keepingTopRow(_ change: () -> Void) {
        collectionView.layoutIfNeeded()
        let top = visibleRect.minY
        let anchor = collectionView.indexPathsForVisibleItems
            .compactMap { path in collectionView.layoutAttributesForItem(at: path).map { (path: path, frame: $0.frame) } }
            .filter { $0.frame.maxY > top + 1 }
            .min { $0.path.item < $1.path.item }
        change()
        guard let anchor, !collectionView.isTracking else { return }
        collectionView.layoutIfNeeded()
        guard let now = collectionView.layoutAttributesForItem(at: anchor.path)?.frame.minY, abs(now - anchor.frame.minY) > 0.5 else { return }
        let lowest = -collectionView.adjustedContentInset.top
        let y = max(lowest, collectionView.contentOffset.y + now - anchor.frame.minY)
        placing = true
        collectionView.setContentOffset(CGPoint(x: collectionView.contentOffset.x, y: y), animated: false)
        placing = false
    }

    private func cell(for id: String) -> RowCell? {
        guard let index = indexByID[id] else { return nil }
        return collectionView.cellForItem(at: IndexPath(item: index, section: 0)) as? RowCell
    }

    /// Put the caret where an edit said, scrolling its row near the vertical center of the
    /// visible area above the keyboard. Never in reading mode.
    private func place(_ focus: Focus) {
        guard !page.isReadOnly, let index = indexByID[focus.id] else { return }
        let path = IndexPath(item: index, section: 0)
        placing = true
        defer { placing = false }
        collectionView.layoutIfNeeded()
        if let frame = collectionView.layoutAttributesForItem(at: path)?.frame {
            let visible = visibleRect
            if frame.intersects(visible.insetBy(dx: 0, dy: -visible.height)) {
                scrollToShow(frame)
                collectionView.layoutIfNeeded()
            }
        }
        var target = collectionView.cellForItem(at: path) as? RowCell
        if target == nil || !(target!.frame.intersects(visibleRect)) {
            collectionView.scrollToItem(at: path, at: .centeredVertically, animated: false)
            collectionView.layoutIfNeeded()
            target = collectionView.cellForItem(at: path) as? RowCell
        }
        guard let target else { return }
        let textView = target.textView
        if !textView.isFirstResponder {
            textView.becomeFirstResponder()
        }
        let length = (textView.text as NSString).length
        let start = min(focus.start, length)
        textView.selectedRange = NSRange(location: start, length: min(max(0, focus.end - focus.start), length - start))
        scrollRowToEditingCenter(at: path, animated: false)
    }

    /// Scroll `path` near the vertical center of `visibleRect` when editing, never pushing
    /// the active line under `FloatingTopBar` or `InlineCompletionView`.
    private func scrollRowToEditingCenter(at path: IndexPath, animated: Bool = false) {
        collectionView.layoutIfNeeded()
        guard let frame = collectionView.layoutAttributesForItem(at: path)?.frame else { return }
        let inset = collectionView.adjustedContentInset
        let visible = collectionView.bounds.inset(by: inset)
        guard visible.height > 32 else { return }

        let targetDy: CGFloat
        if frame.height + 16 >= visible.height {
            if let cell = collectionView.cellForItem(at: path) as? RowCell,
               cell.textView.isFirstResponder,
               let selectedRange = cell.textView.selectedTextRange {
                let caretInText = cell.textView.caretRect(for: selectedRange.end)
                if !caretInText.isNull && !caretInText.isInfinite {
                    let caretRect = collectionView.convert(caretInText, from: cell.textView)
                    targetDy = caretRect.midY - visible.midY
                } else {
                    targetDy = (frame.minY - 8) - visible.minY
                }
            } else {
                targetDy = (frame.minY - 8) - visible.minY
            }
        } else {
            targetDy = frame.midY - visible.midY
        }
        guard abs(targetDy) > 1 else { return }
        let lowest = -inset.top
        let contentHeight = max(collectionView.contentSize.height, collectionView.collectionViewLayout.collectionViewContentSize.height)
        let highest = max(lowest, contentHeight + inset.bottom - collectionView.bounds.height)
        let y = min(max(collectionView.contentOffset.y + targetDy, lowest), highest)
        guard abs(y - collectionView.contentOffset.y) > 0.5 else { return }
        let wasPlacing = placing
        placing = true
        collectionView.setContentOffset(CGPoint(x: collectionView.contentOffset.x, y: y), animated: animated)
        placing = wasPlacing
    }

    /// The part of the content not under the bars or the keyboard.
    private var visibleRect: CGRect {
        collectionView.bounds.inset(by: collectionView.adjustedContentInset)
    }

    /// Scroll as little as needed to show `frame` (with a little air), not at all if it shows.
    private func scrollToShow(_ frame: CGRect) {
        let visible = visibleRect
        let wanted = frame.insetBy(dx: 0, dy: -8)
        var dy: CGFloat = 0
        if wanted.minY < visible.minY {
            dy = wanted.minY - visible.minY
        } else if wanted.maxY > visible.maxY {
            // Never so far that the row's top goes under the top bar.
            dy = min(wanted.maxY - visible.maxY, max(0, wanted.minY - visible.minY))
        }
        guard abs(dy) > 0.5 else { return }
        let inset = collectionView.adjustedContentInset
        let lowest = -inset.top
        let highest = max(lowest, collectionView.contentSize.height + inset.bottom - collectionView.bounds.height)
        let y = min(max(collectionView.contentOffset.y + dy, lowest), highest)
        collectionView.setContentOffset(CGPoint(x: collectionView.contentOffset.x, y: y), animated: false)
    }

    private func configure(_ cell: RowCell, _ row: RowView) {
        let textView = cell.textView
        if textView.delegate == nil {
            textView.delegate = self
            textView.pageUndo = pageUndo
            // Reading mode or selection mode: the row's text never takes the caret.
            textView.isReadOnly = { [weak self] in
                guard let self else { return false }
                return page.isReadOnly || page.isSelecting
            }
            textView.inputAssistantItem.leadingBarButtonGroups = []
            textView.inputAssistantItem.trailingBarButtonGroups = []
            textView.inputAccessoryView = bar
            bar.setFormatHidden(page.isReadOnly)
            textView.onFormat = { [weak self] format in self?.format(format) }
            textView.onReveal = { [weak self, weak textView] in
                guard let self, let textView else { return }
                resizeRow(of: textView)
                refreshCard(textView, keepsItem: true)
            }
            textView.onTap = { [weak self, weak textView] offset, point in
                guard let self, let textView else { return }
                tappedWhileEditing(textView, at: offset, point)
            }
            textView.onBackspaceAtStart = { [weak self, weak textView] in
                guard let self, let id = textView?.rowID, let row = rowsByID[id] else { return }
                page.backspaceAtStart(row)
            }
            cell.accessibilityCustomRotors = rotors
            textView.accessibilityCustomRotors = rotors
            cell.accessibilityStatus = { [weak self, weak cell] in
                guard let self, let id = cell?.textView.rowID else { return nil }
                return accessibilityStatus(of: id)
            }
            cell.accessibilityActions = { [weak self, weak cell] in
                guard let self, let id = cell?.textView.rowID else { return [] }
                return accessibilityActions(for: id)
            }
        }
        cell.slot.onTap = { [weak self, weak cell] in
            guard let self, let id = cell?.textView.rowID, let row = rowsByID[id] else { return }
            zoom(into: row)
        }
        cell.slot.onSelectTap = { [weak self, weak cell] in
            guard let self, let id = cell?.textView.rowID else { return }
            page.toggleSelection(id)
        }
        cell.onSelectRow = { [weak self, weak cell] in
            guard let self, let id = cell?.textView.rowID else { return }
            page.toggleSelection(id)
        }
        cell.slot.onToggleTodo = { [weak self, weak cell] in
            guard let self, let id = cell?.textView.rowID, let row = rowsByID[id] else { return }
            page.toggle(row, allowInReadingMode: true)
        }
        cell.slot.onDoubleTap = { [weak self, weak cell] in
            guard let self, let id = cell?.textView.rowID, let row = rowsByID[id] else { return }
            page.toggleFold(row)
        }
        cell.onUnfold = { [weak self, weak cell] in
            guard let self, let id = cell?.textView.rowID, let row = rowsByID[id], row.collapsed else { return }
            page.toggleFold(row)
        }
        cell.onTextTap = { [weak self, weak cell] tap in
            guard let self, let id = cell?.textView.rowID else { return }
            tapped(tap, in: id)
        }
        cell.onNoteTap = { [weak self, weak cell] in
            guard let self, let id = cell?.textView.rowID, let row = rowsByID[id] else { return }
            presentNote(row)
        }
        cell.onImageTap = { [weak self] path in
            self?.presentImage(path)
        }
        cell.slot.onOpenWindow = { [weak self, weak cell] in
            guard let self, let id = cell?.textView.rowID else { return }
            openInNewWindow(id)
        }
        let isRowSelected = page.isSelecting && page.selectedIDs.contains(row.id)
        let (hasLowerGuide, lowerGuideHighlighted) = lowerGuideState(for: row.id)
        cell.configure(
            row: row,
            metrics: metrics,
            strong: strong[row.id] ?? 0,
            activeBranchMask: activeBranchMasks[row.id] ?? 0,
            hasLowerGuide: hasLowerGuide,
            lowerGuideHighlighted: lowerGuideHighlighted,
            iCloud: iCloud,
            selecting: page.isSelecting,
            selected: isRowSelected
        )
        cell.setMarked(row.id == highlight, selected: isRowSelected)
    }

    private func lowerGuideState(for id: String) -> (hasLower: Bool, highlighted: Bool) {
        guard let idx = indexByID[id], let row = rowsByID[id] else { return (false, false) }
        let depth = Int(row.depth)
        guard idx + 1 < order.count, depth < metrics.maxIndent else { return (false, false) }
        let nextID = order[idx + 1]
        guard Int(rowsByID[nextID]?.depth ?? 0) > depth else { return (false, false) }
        let isBranchActive = page.activeBranchID == id
            || (depth < 31 && ((activeBranchMasks[nextID] ?? 0) & (1 << UInt32(depth))) != 0)
        let isEditedAncestor = (strong[nextID] ?? 0) > depth
        return (true, isBranchActive || isEditedAncestor)
    }

    // MARK: Guide lines

    /// Compute both edited-ancestor guide counts (`strong`) and the active-branch guide mask (`activeBranchMasks`).
    private func computeStrongGuides() {
        strong = [:]
        activeBranchMasks = [:]

        if let branchID = page.activeBranchID,
           let branchIdx = indexByID[branchID],
           let branchRow = rowsByID[branchID] {
            let level = Int(branchRow.depth)
            if level >= 0 && level < 31 {
                let bit: UInt32 = 1 << UInt32(level)
                var j = branchIdx + 1
                while j < order.count, Int(rowsByID[order[j]]!.depth) > level {
                    activeBranchMasks[order[j], default: 0] |= bit
                    j += 1
                }
            }
        }

        guard let id = editingID, let index = indexByID[id], let row = rowsByID[id], row.depth > 0 else { return }
        var level = Int(row.depth) - 1
        var i = index - 1
        while i >= 0 && level >= 0 {
            let depth = Int(rowsByID[order[i]]!.depth)
            if depth == level {
                var j = i + 1
                while j < order.count, Int(rowsByID[order[j]]!.depth) > level {
                    if strong[order[j]] == nil {
                        strong[order[j]] = level + 1
                    }
                    j += 1
                }
                level -= 1
            }
            i -= 1
        }
    }

    private func refreshGuides() {
        computeStrongGuides()
        for case let cell as RowCell in collectionView.visibleCells {
            if let id = cell.textView.rowID {
                let (hasLower, lowerHighlighted) = lowerGuideState(for: id)
                cell.slot.setGuidesHighlight(
                    strong: strong[id] ?? 0,
                    activeBranchMask: activeBranchMasks[id] ?? 0,
                    hasLowerGuide: hasLower,
                    lowerGuideHighlighted: lowerHighlighted
                )
            }
        }
    }

    // MARK: Actions

    /// Open a bullet as a page (tapping its bullet or depth number), in the window's history.
    func zoom(into row: RowView) {
        view.endEditing(true)
        page.store.retireHomeHint()
        open(row.id, row.id)
    }

    /// Open a bullet's page in a new window of its own (iPad), its history starting there.
    func openInNewWindow(_ id: String) {
        guard PageActivity.opensWindows else { return }
        PageActivity.openWindow(page.store.pageRef(bullet: id), title: page.store.bullet(id)?.title ?? "", from: view.window?.windowScene)
    }

    /// A tap on a row's rendered text: on a link, a tag or a date it does what the desktop does;
    /// elsewhere the row is edited, the caret where the finger was (not in reading mode).
    private func tapped(_ tap: RowCell.TextTap, in id: String) {
        if page.isSelecting {
            page.toggleSelection(id)
            return
        }
        switch tap {
        case .caret(let offset):
            guard !page.isReadOnly else { return }
            place(Focus(id: id, start: offset, end: offset))
        case .bullet(let target):
            view.endEditing(true)
            if page.store.bullet(target) != nil {
                let targetRef = page.store.pageRef(bullet: target)
                if let openLink {
                    openLink(targetRef, id)
                } else {
                    open(target, id)
                }
            } else {
                page.store.problem = NSLocalizedString("That bullet was deleted.", comment: "Shown when a tapped link points to a deleted bullet")
            }
        case .url(let url):
            UIApplication.shared.open(url)
        case .search(let query):
            view.endEditing(true)
            search(query)
        }
    }

    // MARK: Note and picture

    /// Put the caret on the row a capture asked for (the quick action, Control Center, the
    /// Action Button), when this page is on screen and shows it.
    @objc private func takeCapture() {
        guard view.window != nil, UIApplication.shared.applicationState != .background,
              let focus = page.store.takeCapture(on: page) else { return }
        place(focus)
    }

    /// End typing (the app is leaving, or a capture moves the caret): text still being
    /// composed is kept, and so is an open note; the keyboard goes.
    private func finishEditor() {
        hideInlineCompletion()
        closeCommandGrid(reload: false)
        headerView.commitTitleIfEditing()
        page.setHeaderEditing(false)
        noteSheet?.saveDraft()
        guard let editingID else { return }
        if let editor = cell(for: editingID)?.textView {
            editor.inputView = nil
            if editor.isFirstResponder, let row = row(of: editor) {
                editor.unmarkText()
                page.setText(row, editor.text ?? "")
                editor.resignFirstResponder()
            }
        }
        self.editingID = nil
        page.editing(nil)
        refreshGuides()
    }

    /// A bullet's note in a sheet, to read and edit; saved as one undo step.
    /// In reading mode the note is only read.
    func presentNote(_ row: RowView) {
        view.endEditing(true)
        let page = self.page
        let title = page.store.bullet(row.id)?.title ?? ""
        let sheet = NoteSheet(note: row.note, title: title, readOnly: page.isReadOnly) { note in
            // The row as it is now (the sheet may have been open a while).
            let current = page.rows.first { $0.id == row.id } ?? row
            page.setNote(current, note)
        }
        noteSheet = sheet
        let controller = UINavigationController(rootViewController: sheet)
        controller.overrideUserInterfaceStyle = FlowieTheme.preferredInterfaceStyle
        controller.navigationBar.tintColor = FlowieTheme.accent
        if let presentation = controller.sheetPresentationController {
            presentation.detents = [.medium(), .large()]
            presentation.prefersGrabberVisible = true
            presentation.preferredCornerRadius = FlowieTheme.sheetCornerRadius
        }
        controller.presentationController?.delegate = sheet
        present(controller, animated: true)
    }

    /// Open `NoteSheet` for the current page's own bullet (`kind == .bullet` or `.day`).
    func presentPageNote() {
        guard page.kind != .home else { return }
        view.endEditing(true)
        let page = self.page
        let title: String
        switch page.kind {
        case .home: return
        case .bullet: title = page.info?.title ?? ""
        case .day(let day): title = DayNames.title(day)
        }
        let currentNote = page.rootRow?.note ?? ""
        let sheet = NoteSheet(note: currentNote, title: title, readOnly: page.isReadOnly) { note in
            page.setPageNote(note)
        }
        noteSheet = sheet
        let controller = UINavigationController(rootViewController: sheet)
        controller.overrideUserInterfaceStyle = FlowieTheme.preferredInterfaceStyle
        controller.navigationBar.tintColor = FlowieTheme.accent
        if let presentation = controller.sheetPresentationController {
            presentation.detents = [.medium(), .large()]
            presentation.prefersGrabberVisible = true
            presentation.preferredCornerRadius = FlowieTheme.sheetCornerRadius
        }
        controller.presentationController?.delegate = sheet
        present(controller, animated: true)
    }

    private func presentImage(_ path: String) {
        guard FileManager.default.fileExists(atPath: path) else { return }
        view.endEditing(true)
        present(ImageViewer(path: path), animated: true)
    }

    public func collectionView(_ collectionView: UICollectionView, didSelectItemAt indexPath: IndexPath) {
        collectionView.deselectItem(at: indexPath, animated: false)
        guard page.isSelecting, indexPath.item < order.count else { return }
        page.toggleSelection(order[indexPath.item])
    }

    @objc private func paneTapped() {
        onFocus()
    }

    @objc private func handleFoldPinch(_ recognizer: UIPinchGestureRecognizer) {
        switch recognizer.state {
        case .began:
            foldPinchTriggered = false
        case .changed:
            guard !foldPinchTriggered else { return }
            if recognizer.scale < 0.72 {
                foldPinchTriggered = true
                if page.stepFoldDepth(expand: false) {
                    UISelectionFeedbackGenerator().selectionChanged()
                }
            } else if recognizer.scale > 1.35 {
                foldPinchTriggered = true
                if page.stepFoldDepth(expand: true) {
                    UISelectionFeedbackGenerator().selectionChanged()
                }
            }
        case .ended, .cancelled, .failed:
            foldPinchTriggered = false
        default:
            break
        }
    }

    @objc private func tappedBelowRows() {
        onFocus()
        guard !page.isReadOnly, !page.isSelecting else { return }
        // A new row at the end of the page; an empty last row takes the caret instead.
        if let last = order.last, let row = rowsByID[last], row.depth == 0, row.text.isEmpty {
            place(Focus(id: last, start: 0, end: 0))
        } else {
            page.add("", focus: true)
        }
    }

    // MARK: Hint and reveal

    private func updateHint() {
        let text: String?
        if case .home = page.kind, page.store.showsHomeHint {
            text = NSLocalizedString("Tap a bullet to open it", comment: "Hint under the rows of Home for new users")
        } else if case .day = page.kind, order.isEmpty, !page.isReadOnly {
            text = NSLocalizedString("Tap here to write in this day", comment: "Hint on a day of the journal with nothing in it")
        } else {
            text = nil
        }
        hint.text = text
        hint.isHidden = text == nil
        layoutHint()
    }

    /// The hint sits just below the last row.
    private func layoutHint() {
        guard !hint.isHidden, collectionView != nil else { return }
        let sideInset = horizontalColumnInset(for: collectionView.bounds.width)
        let x = sideInset + metrics.textX(0)
        let width = max(0, effectiveColumnWidth - metrics.textX(0) - metrics.trailing)
        let size = hint.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude))
        let y = order.isEmpty ? headerRoom + metrics.pad + 4 : rowsBottom + 8
        hint.frame = CGRect(x: x, y: y, width: width, height: size.height)
    }

    // MARK: Page Header

    private func refreshPageHeader() {
        guard isViewLoaded else { return }
        headerView.configure(page: page, metrics: metrics, traits: traitCollection)
        layoutPageHeader()
    }

    private func layoutPageHeader() {
        guard collectionView != nil else { return }
        let width = max(0, collectionView.bounds.width)
        headerView.horizontalInset = horizontalColumnInset(for: width)
        let h = headerView.height(for: width, metrics: metrics, traits: traitCollection)
        headerView.frame = CGRect(x: 0, y: 0, width: width, height: h)
        if abs(h - headerRoom) > 0.5 {
            headerRoom = h
            collectionView.collectionViewLayout.invalidateLayout()
            layoutHint()
            layoutBacklinks()
        }
    }

    // MARK: Backlinks

    /// The gap between the rows (or the hint) and the backlinks: tapping it adds a row.
    private static let backlinksGap: CGFloat = 36

    /// The backlinks sit below the rows and the hint, the content growing by their height so
    /// the room to tap for a new row stays below them.
    private func layoutBacklinks() {
        guard collectionView != nil else { return }
        backlinksView.update(page.backlinks, metrics: metrics)
        var room: CGFloat = 0
        if !page.backlinks.isEmpty {
            let sideInset = horizontalColumnInset(for: collectionView.bounds.width)
            let localX = metrics.textX(0) - metrics.slot
            let x = sideInset + localX
            let width = max(0, effectiveColumnWidth - localX - metrics.trailing)
            let height = backlinksView.height(for: width)
            let bottom = rowsBottom
            let above = hint.isHidden ? (order.isEmpty ? headerRoom + metrics.pad : bottom) : hint.frame.maxY
            let y = above + Self.backlinksGap
            backlinksView.frame = CGRect(x: x, y: y, width: width, height: height)
            room = y + height - bottom
        }
        if room != backlinksRoom {
            backlinksRoom = room
            collectionView.collectionViewLayout.invalidateLayout()
        }
    }

    /// Open the page of an entry under the rows, in the window's history (pushed beside this
    /// page in the iPad's panes, as a link would).
    private func openBacklink(_ entry: BacklinkView) {
        view.endEditing(true)
        if let target = entry.target {
            if page.store.bullet(target) != nil {
                let targetRef = page.store.pageRef(bullet: target)
                if let openLink {
                    openLink(targetRef, nil)
                } else {
                    open(target, nil)
                }
            } else {
                page.store.problem = NSLocalizedString("That bullet was deleted.", comment: "Shown when a tapped link points to a deleted bullet")
            }
        } else {
            openHome()
        }
    }

    /// Scroll to the row the page was opened for (a search result) and point it out.
    private func revealIfAsked() {
        guard view.window != nil, let id = page.reveal, let index = indexByID[id] else { return }
        page.reveal = nil
        let path = IndexPath(item: index, section: 0)
        collectionView.layoutIfNeeded()
        collectionView.scrollToItem(at: path, at: .centeredVertically, animated: false)
        collectionView.layoutIfNeeded()
        guard let cell = collectionView.cellForItem(at: path) else { return }
        cell.contentView.backgroundColor = FlowieTheme.highlight
        UIView.animate(withDuration: 1.2, delay: 0.6, options: [.allowUserInteraction]) {
            cell.contentView.backgroundColor = .clear
        }
    }

    // MARK: Long-press menu

    // The list's own menu, not an interaction on the bullet: UIKit then lifts the row for a
    // drag when the finger moves on from the menu (dragging bullets, below).

    public func collectionView(_ collectionView: UICollectionView, contextMenuConfigurationForItemsAt indexPaths: [IndexPath], point: CGPoint) -> UIContextMenuConfiguration? {
        guard indexPaths.count == 1, let cell = collectionView.cellForItem(at: indexPaths[0]) as? RowCell,
              cell.slot.grabs(cell.slot.convert(point, from: collectionView)),
              let id = cell.textView.rowID, let row = rowsByID[id]
        else { return nil }
        let width = view.bounds.width
        let page = self.page
        return UIContextMenuConfiguration(identifier: row.id as NSString, previewProvider: {
            RowPreviewController(row: row, page: (try? page.store.outline.pageRows(root: row.id)) ?? [], width: width, mathFont: page.store.mathFontChoice)
        }) { [weak self] _ in
            self?.menu(for: row)
        }
    }

    /// Tapping the preview opens the bullet, as Zoom In.
    public func collectionView(_ collectionView: UICollectionView, willPerformPreviewActionForMenuWith configuration: UIContextMenuConfiguration, animator: any UIContextMenuInteractionCommitAnimating) {
        guard let id = configuration.identifier as? String else { return }
        animator.preferredCommitStyle = .dismiss
        animator.addCompletion { [weak self] in
            guard let self, let row = rowsByID[id] else { return }
            zoom(into: row)
        }
    }

    /// The whole row lifts with the menu, not just its bullet.
    public func collectionView(_ collectionView: UICollectionView, contextMenuConfiguration configuration: UIContextMenuConfiguration, highlightPreviewForItemAt indexPath: IndexPath) -> UITargetedPreview? {
        guard let cell = collectionView.cellForItem(at: indexPath) as? RowCell else { return nil }
        let parameters = UIPreviewParameters()
        parameters.backgroundColor = FlowieTheme.bg
        return UITargetedPreview(view: cell.contentView, parameters: parameters)
    }

    /// In reading mode, only what doesn't edit: folding, star (a mark, not content), the note
    /// (read only), Copy Link and Zoom In.
    private func menu(for row: RowView) -> UIMenu {
        let store = page.store
        let starred = store.bullet(row.id)?.starred ?? false
        let readOnly = page.isReadOnly
        var items: [UIMenuElement] = []

        if !readOnly {
            let quickBar = UIMenu(
                options: .displayInline,
                preferredElementSize: .small,
                children: [
                    UIAction(
                        title: row.completed
                            ? NSLocalizedString("Mark Not Completed", comment: "VoiceOver action: mark a completed bullet as not completed")
                            : NSLocalizedString("Complete", comment: "Keyboard bar button"),
                        image: UIImage(systemName: row.completed ? "circle" : "checkmark.circle")
                    ) { [weak self] _ in self?.page.toggle(row) },
                    UIAction(title: NSLocalizedString("Indent", comment: "Keyboard bar button"), image: UIImage(systemName: "increase.indent")) { [weak self] _ in
                        self?.page.indent(row)
                    },
                    UIAction(title: NSLocalizedString("Outdent", comment: "Keyboard bar button"), image: UIImage(systemName: "decrease.indent")) { [weak self] _ in
                        self?.page.outdent(row)
                    },
                    UIAction(
                        title: starred ? NSLocalizedString("Unstar", comment: "Menu item") : NSLocalizedString("Star", comment: "Menu item"),
                        image: UIImage(systemName: starred ? "star.slash" : "star")
                    ) { _ in store.setStarred(row.id, !starred) },
                    UIAction(title: NSLocalizedString("Copy Link", comment: "Menu item"), image: UIImage(systemName: "link")) { _ in
                        if let link = store.link(row.id) { UIPasteboard.general.string = link }
                    },
                ]
            )
            items.append(quickBar)
        } else {
            items.append(UIAction(
                title: starred ? NSLocalizedString("Unstar", comment: "Menu item") : NSLocalizedString("Star", comment: "Menu item"),
                image: UIImage(systemName: starred ? "star.slash" : "star")
            ) { _ in store.setStarred(row.id, !starred) })
            items.append(UIAction(title: NSLocalizedString("Copy Link", comment: "Menu item"), image: UIImage(systemName: "link")) { _ in
                if let link = store.link(row.id) { UIPasteboard.general.string = link }
            })
        }

        items.append(contentsOf: [
            UIAction(title: NSLocalizedString("Note", comment: "Menu item and title of the sheet with a bullet's note"), image: UIImage(systemName: "note.text")) { [weak self] _ in
                self?.presentNote(row)
            },
            UIAction(title: NSLocalizedString("Zoom In", comment: "Opens a bullet as the page, for VoiceOver"), image: UIImage(systemName: "arrow.up.left.and.arrow.down.right")) { [weak self] _ in
                self?.zoom(into: row)
            },
        ])
        if PageActivity.opensWindows {
            items.append(UIAction(title: NSLocalizedString("Open in New Window", comment: "Menu item: open a bullet's page in a window of its own (iPad)"), image: UIImage(systemName: "macwindow.badge.plus")) { [weak self] _ in
                self?.openInNewWindow(row.id)
            })
        }
        if !readOnly {
            if !page.isSelecting {
                items.insert(UIAction(title: NSLocalizedString("Select", comment: "Menu item: enter multi-select mode with this bullet"), image: UIImage(systemName: "checkmark.circle")) { [weak self] _ in
                    self?.view.endEditing(true)
                    self?.page.enterSelection(with: row.id)
                }, at: 0)
            }
            let insertAt = page.isSelecting ? 1 : 2
            items.insert(UIAction(title: NSLocalizedString("Duplicate", comment: "Menu item: duplicate bullet"), image: UIImage(systemName: "plus.square.on.square")) { [weak self] _ in
                self?.page.duplicate(row)
            }, at: insertAt)
            items.insert(UIAction(title: NSLocalizedString("Mirror To…", comment: "Menu item: create a live mirror in another page"), image: UIImage(systemName: "square.on.square")) { [weak self] _ in
                self?.presentMirrorTo(row)
            }, at: insertAt + 1)
            items.insert(UIAction(title: NSLocalizedString("Move To…", comment: "Menu item"), image: UIImage(systemName: "arrow.turn.down.right")) { [weak self] _ in
                self?.presentMoveTo(row)
            }, at: insertAt + 2)
            let imageSubmenu = UIMenu(
                title: NSLocalizedString("Insert Image…", comment: "Menu item: insert an image at this bullet"),
                image: UIImage(systemName: "photo.badge.plus"),
                children: [
                    UIAction(title: NSLocalizedString("Photo Library", comment: "Insert image from Photos"), image: UIImage(systemName: "photo.on.rectangle")) { [weak self] _ in
                        self?.presentPhotoLibraryPicker(at: row)
                    },
                    UIAction(title: NSLocalizedString("Choose Image File…", comment: "Insert image or SVG from Files"), image: UIImage(systemName: "folder")) { [weak self] _ in
                        self?.presentImageDocumentPicker(at: row)
                    },
                ]
            )
            items.insert(imageSubmenu, at: insertAt + 3)
            let isTpl = store.isTemplate(row.id)
            items.append(UIAction(
                title: isTpl
                    ? NSLocalizedString("Remove Template", comment: "Menu item: unmark bullet as template")
                    : NSLocalizedString("Make Template", comment: "Menu item: mark bullet as reusable slash template"),
                image: UIImage(systemName: isTpl ? "doc.badge.minus" : "doc.on.doc")
            ) { _ in
                store.setTemplate(row.id, !isTpl)
            })
            items.append(UIMenu(options: .displayInline, children: rowFormatMenus(for: row)))
            items.append(UIMenu(options: .displayInline, children: [
                UIAction(title: NSLocalizedString("Delete", comment: "Menu item: move a bullet to Recently Deleted"), image: UIImage(systemName: "trash"), attributes: .destructive) { [weak self] _ in
                    self?.delete(row)
                },
            ]))
        }
        if row.hasChildren {
            items.insert(
                UIAction(
                    title: row.collapsed ? NSLocalizedString("Expand", comment: "Menu item: show a bullet's children") : NSLocalizedString("Collapse", comment: "Menu item: hide a bullet's children"),
                    image: UIImage(systemName: row.collapsed ? "chevron.down" : "chevron.right")
                ) { [weak self] _ in self?.page.toggleFold(row) },
                at: 0
            )
        }
        return UIMenu(children: items)
    }

    // MARK: VoiceOver

    /// A row's level, children, folding and completion, read after its text.
    private func accessibilityStatus(of id: String) -> String? {
        guard let row = rowsByID[id] else { return nil }
        var parts = [String.localizedStringWithFormat(NSLocalizedString("Level %lld", comment: "VoiceOver: how deep a bullet sits on the page, 1 at the top"), Int(row.depth) + 1)]
        if row.hasChildren {
            if let count = page.childCount(row), count > 0 {
                parts.append(String.localizedStringWithFormat(NSLocalizedString("%lld children", comment: "VoiceOver: how many children a bullet has"), count))
            }
            parts.append(row.collapsed
                ? NSLocalizedString("Collapsed", comment: "VoiceOver: a bullet whose children are hidden")
                : NSLocalizedString("Expanded", comment: "VoiceOver: a bullet whose children show"))
        }
        if row.todosTotal > 0 {
            parts.append(String.localizedStringWithFormat(NSLocalizedString("%lld of %lld to-dos done", comment: "VoiceOver: progress of the to-dos below a bullet"), Int(row.todosDone), Int(row.todosTotal)))
        }
        if let kindOption = BlockKindOption(rawValue: row.kind), kindOption != .bullet {
            parts.append(kindOption.title)
        }
        if row.completed {
            parts.append(NSLocalizedString("Completed", comment: "A completed bullet, for VoiceOver"))
        }
        return parts.joined(separator: ", ")
    }

    /// What VoiceOver's actions rotor offers on a row: the keyboard bar's and the long-press
    /// menu's commands, on that row whether or not it is edited. In reading mode, only those that
    /// don't edit (as the menu).
    private func accessibilityActions(for id: String) -> [UIAccessibilityCustomAction] {
        guard let row = rowsByID[id] else { return [] }
        let store = page.store
        /// `stays`: the row stays on the page, and VoiceOver reads it again where it went.
        func action(_ name: String, _ symbol: String, stays: Bool = false, _ body: @escaping (OutlinePageController, RowView) -> Void) -> UIAccessibilityCustomAction {
            UIAccessibilityCustomAction(name: name, image: UIImage(systemName: symbol)) { [weak self] _ in
                guard let self, let row = rowsByID[id] else { return false }
                body(self, row)
                if stays {
                    DispatchQueue.main.async { [weak self] in self?.focusVoiceOver(on: id) }
                }
                return true
            }
        }
        let starred = store.bullet(id)?.starred ?? false
        let readOnly = page.isReadOnly
        var actions = readOnly ? [] : [
            action(NSLocalizedString("Indent", comment: "Keyboard bar button"), "increase.indent", stays: true) { $0.page.indent($1) },
            action(NSLocalizedString("Outdent", comment: "Keyboard bar button"), "decrease.indent", stays: true) { $0.page.outdent($1) },
            action(NSLocalizedString("Move Up", comment: "Keyboard bar button"), "arrow.up", stays: true) { $0.page.moveUp($1) },
            action(NSLocalizedString("Move Down", comment: "Keyboard bar button"), "arrow.down", stays: true) { $0.page.moveDown($1) },
            action(row.completed
                ? NSLocalizedString("Mark Not Completed", comment: "VoiceOver action: mark a completed bullet as not completed")
                : NSLocalizedString("Complete", comment: "Keyboard bar button"),
                row.completed ? "circle" : "checkmark.circle", stays: true) { $0.page.toggle($1) },
        ]
        if row.hasChildren {
            actions.append(action(row.collapsed
                ? NSLocalizedString("Expand", comment: "Menu item: show a bullet's children")
                : NSLocalizedString("Collapse", comment: "Menu item: hide a bullet's children"),
                row.collapsed ? "chevron.down" : "chevron.right", stays: true) { $0.page.toggleFold($1) })
        }
        actions += [
            action(NSLocalizedString("Zoom In", comment: "Opens a bullet as the page, for VoiceOver"), "arrow.up.left.and.arrow.down.right") { $0.zoom(into: $1) },
        ]
        if !readOnly {
            if !page.isSelecting {
                actions.append(action(NSLocalizedString("Select", comment: "Menu item: enter multi-select mode with this bullet"), "checkmark.circle") { $0.page.enterSelection(with: $1.id) })
            }
            actions.append(action(NSLocalizedString("Duplicate", comment: "Menu item: duplicate bullet"), "plus.square.on.square") { $0.page.duplicate($1) })
            actions.append(action(NSLocalizedString("Mirror To…", comment: "Menu item: create a live mirror in another page"), "square.on.square") { $0.presentMirrorTo($1) })
            actions.append(action(NSLocalizedString("Move To…", comment: "Menu item"), "arrow.turn.down.right") { $0.presentMoveTo($1) })
            actions.append(action(NSLocalizedString("Insert Image…", comment: "Menu item: insert an image at this bullet"), "photo.badge.plus") { $0.presentImagePicker(at: $1) })
        }
        actions += [
            action(starred ? NSLocalizedString("Unstar", comment: "Menu item") : NSLocalizedString("Star", comment: "Menu item"), starred ? "star.slash" : "star") { _, row in
                store.setStarred(row.id, !starred)
            },
            action(NSLocalizedString("Note", comment: "Menu item and title of the sheet with a bullet's note"), "note.text") { $0.presentNote($1) },
        ]
        if let path = row.image?.path, FileManager.default.fileExists(atPath: path) {
            actions.append(action(NSLocalizedString("View Image", comment: "VoiceOver action: show an image row's picture full screen"), "photo") { controller, _ in
                controller.presentImage(path)
            })
        }
        if !readOnly {
            actions.append(action(NSLocalizedString("Delete", comment: "Menu item: move a bullet to Recently Deleted"), "trash") { $0.delete($1) })
        }
        return actions
    }

    /// The 「同级」 and 「父级」 rotors: the next or previous row at the same depth under the same
    /// parent, and the row above this one.
    private lazy var rotors: [UIAccessibilityCustomRotor] = [
        UIAccessibilityCustomRotor(name: NSLocalizedString("Siblings", comment: "VoiceOver rotor: the next or previous bullet under the same parent")) { [weak self] predicate in
            self?.rotorTarget(predicate) { index, depths in
                RowNavigation.sibling(of: index, in: depths, forward: predicate.searchDirection == .next)
            }
        },
        UIAccessibilityCustomRotor(name: NSLocalizedString("Parent", comment: "VoiceOver rotor: the bullet this one sits under")) { [weak self] predicate in
            self?.rotorTarget(predicate) { index, depths in RowNavigation.parent(of: index, in: depths) }
        },
    ]

    private func rotorTarget(_ predicate: UIAccessibilityCustomRotorSearchPredicate, _ find: (Int, [Int]) -> Int?) -> UIAccessibilityCustomRotorItemResult? {
        let current = predicate.currentItem.targetElement ?? UIAccessibility.focusedElement(using: .notificationVoiceOver) as? NSObjectProtocol
        guard let id = rowID(of: current), let index = indexByID[id],
              let target = find(index, order.map { Int(rowsByID[$0]?.depth ?? 0) }),
              let element = voiceOverElement(for: order[target])
        else { return nil }
        return UIAccessibilityCustomRotorItemResult(targetElement: element, targetRange: nil)
    }

    /// The row an accessibility element belongs to: a row, or its text view while edited.
    private func rowID(of element: Any?) -> String? {
        guard let view = element as? UIView else { return nil }
        let cell = sequence(first: view, next: { $0.superview }).first { $0 is RowCell } as? RowCell
        return cell?.textView.rowID
    }

    /// What VoiceOver focuses for a row, scrolled on screen: the row, or its text view while it
    /// is edited.
    private func voiceOverElement(for id: String) -> NSObject? {
        guard let index = indexByID[id] else { return nil }
        let path = IndexPath(item: index, section: 0)
        collectionView.layoutIfNeeded()
        if let frame = collectionView.layoutAttributesForItem(at: path)?.frame, !frame.intersects(visibleRect) {
            placing = true
            collectionView.scrollToItem(at: path, at: .centeredVertically, animated: false)
            collectionView.layoutIfNeeded()
            placing = false
        }
        guard let cell = collectionView.cellForItem(at: path) as? RowCell else { return nil }
        return cell.textView.isFirstResponder ? cell.textView : cell
    }

    private func focusVoiceOver(on id: String) {
        guard UIAccessibility.isVoiceOverRunning, let element = voiceOverElement(for: id) else { return }
        UIAccessibility.post(notification: .layoutChanged, argument: element)
    }

    // MARK: Move To & Mirror

    private func presentBulletPicker(mode: BulletPickerSheet.Mode, onPick: @escaping (BulletPickTarget) -> Void) {
        view.endEditing(true)
        var host: UIViewController?
        let picker = BulletPickerSheet(store: page.store, mode: mode) { target in
            if let target {
                onPick(target)
            }
            host?.dismiss(animated: true)
        }
        .preferredColorScheme(FlowieTheme.preferredColorScheme)
        let controller = UIHostingController(rootView: picker)
        controller.overrideUserInterfaceStyle = FlowieTheme.preferredInterfaceStyle
        host = controller
        if let sheet = controller.sheetPresentationController {
            sheet.detents = [.medium(), .large()]
            sheet.prefersGrabberVisible = true
            sheet.preferredCornerRadius = FlowieTheme.sheetCornerRadius
        }
        present(controller, animated: true)
    }

    /// Pick where a bullet goes (built on search), then move it there as the last child.
    func presentMoveTo(_ row: RowView) {
        let page = self.page
        presentBulletPicker(mode: .moveTo(excluding: [row.id])) { target in
            page.move(row.id, to: target.id)
        }
    }

    /// Pick a destination page (including Home) and create a live mirror of `row` there.
    func presentMirrorTo(_ row: RowView) {
        let page = self.page
        presentBulletPicker(mode: .mirrorTo) { target in
            page.mirror([row.id], to: target.id)
        }
    }

    /// Pick any bullet to mirror at `row` (replacing `row` if empty, or inserting right below it).
    func presentInsertMirror(_ row: RowView) {
        let page = self.page
        presentBulletPicker(mode: .pickMirrorSource(excluding: [row.id])) { target in
            if let sourceID = target.id {
                page.insertMirror(at: row.id, sourceID: sourceID)
            }
        }
    }

    /// Present image source chooser (`PHPickerViewController` + `UIDocumentPickerViewController` for `[.image, .svg]`).
    public func presentImagePicker(at row: RowView?) {
        guard !page.isReadOnly else { return }
        view.endEditing(true)
        let sourceCell = row.flatMap { cell(for: $0.id) }
        let coordinator = ImagePickerCoordinator(page: page, targetRow: row) { [weak self] in
            self?.imagePickerCoordinator = nil
        }
        imagePickerCoordinator = coordinator
        coordinator.presentActionSheet(from: self, sourceView: sourceCell)
    }

    func presentPhotoLibraryPicker(at row: RowView?) {
        guard !page.isReadOnly else { return }
        view.endEditing(true)
        let coordinator = ImagePickerCoordinator(page: page, targetRow: row) { [weak self] in
            self?.imagePickerCoordinator = nil
        }
        imagePickerCoordinator = coordinator
        coordinator.presentPhotoPicker(from: self)
    }

    func presentImageDocumentPicker(at row: RowView?) {
        guard !page.isReadOnly else { return }
        view.endEditing(true)
        let coordinator = ImagePickerCoordinator(page: page, targetRow: row) { [weak self] in
            self?.imagePickerCoordinator = nil
        }
        imagePickerCoordinator = coordinator
        coordinator.presentDocumentPicker(from: self)
    }

    func moveTo() {
        if let row = editingRow { presentMoveTo(row) }
    }

    public func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        let point = touch.location(in: collectionView)
        if !headerView.isHidden && headerView.frame.contains(point) {
            return false
        }
        // Below the rows, except on the backlinks (their entries open pages).
        return point.y > rowsBottom && (backlinksView.isHidden || !backlinksView.frame.contains(point))
    }

    var editingRow: RowView? {
        editingID.flatMap { rowsByID[$0] }
    }

    @objc func outdent() { if let row = editingRow { page.outdent(row) } }
    @objc func indent() { if let row = editingRow { page.indent(row) } }
    /// Tab goes to the next bracket inside a formula, and indents elsewhere.
    @objc private func tabKey() { if editingTextView?.press(.tab) != true { indent() } }
    @objc private func backTabKey() { if editingTextView?.press(.backTab) != true { outdent() } }
    private var editingTextView: BulletTextView? { editingID.flatMap { cell(for: $0)?.textView }.flatMap { $0.isFirstResponder ? $0 : nil } }
    @objc func moveUp() { if let row = editingRow { page.moveUp(row) } }
    @objc func moveDown() { if let row = editingRow { page.moveDown(row) } }
    @objc func complete() { if let row = editingRow { page.toggle(row) } }
    @objc func collapse() { if let row = editingRow, row.hasChildren, !row.collapsed { page.toggleFold(row) } }
    @objc func expand() { if let row = editingRow, row.collapsed { page.toggleFold(row) } }
    @objc func zoomIntoEdited() { if let row = editingRow { zoom(into: row) } }
    @objc func duplicateEdited() { if let row = editingRow { page.duplicate(row) } }
    @objc func deleteEdited() { if let row = editingRow { delete(row) } }
    @objc func insertLineBreak() {
        guard !page.isReadOnly, let id = editingID, let editor = cell(for: id)?.textView,
              editor.isFirstResponder, editor.markedTextRange == nil else { return }
        if editor.press(.enter) { return }
        let range = editor.selectedRange
        let attrs = editor.typingAttributes
        editor.textStorage.replaceCharacters(in: range, with: NSAttributedString(string: "\n", attributes: attrs))
        editor.selectedRange = NSRange(location: range.location + 1, length: 0)
        textViewDidChange(editor)
    }

    /// Move a bullet to Recently Deleted, offering to undo it for a few seconds.
    func delete(_ row: RowView) {
        page.delete(row)
        if page.store.problem == nil {
            undoToast.show()
        }
    }
    @objc func moveToFromKeyboard() { moveTo() }

    // MARK: Format (Aa)

    /// Bold, italic, …: the desktop's markup around the edited row's selection, or a pair at
    /// its caret (`TextFormat.apply`), then saved as typing is.
    func format(_ format: TextFormat) {
        guard !page.isReadOnly, let id = editingID, let editor = cell(for: id)?.textView,
              editor.isFirstResponder, editor.markedTextRange == nil else { return }
        let (text, selection) = format.apply(to: editor.text ?? "", range: editor.selectedRange)
        let attributes = editor.typingAttributes
        editor.textStorage.replaceCharacters(in: NSRange(location: 0, length: editor.textStorage.length),
                                             with: NSAttributedString(string: text, attributes: attributes))
        editor.selectedRange = selection
        textViewDidChange(editor)
    }

    /// Set or toggle the selection's (or edited row's) semantic text color (`nil` clears color).
    public func applyTextColor(_ color: UInt8?) {
        guard !page.isReadOnly else { return }
        if let id = editingID, let editor = cell(for: id)?.textView,
           editor.isFirstResponder, editor.markedTextRange == nil {
            let (text, selection) = TextColorOption.apply(color: color, to: editor.text ?? "", range: editor.selectedRange)
            let attributes = editor.typingAttributes
            editor.textStorage.replaceCharacters(in: NSRange(location: 0, length: editor.textStorage.length),
                                                 with: NSAttributedString(string: text, attributes: attributes))
            editor.selectedRange = selection
            textViewDidChange(editor)
        } else if let row = editingRow {
            page.setColor(row, color)
        }
    }

    /// Change the edited row's block kind (`h1`, `todo`, `code`, …; toggles back to `bullet`).
    public func setEditedKind(_ kind: String) {
        guard !page.isReadOnly, let row = editingRow else { return }
        page.setKind(row, kind)
    }

    private func buildFormatMenus(currentKind: String?, activeColor: UInt8?, onKind: @escaping (String) -> Void, onFormat: @escaping (TextFormat) -> Void, onColor: @escaping (UInt8?) -> Void) -> [UIMenuElement] {
        var menus: [UIMenuElement] = []
        if currentKind != "image" {
            let kindActions = BlockKindOption.allCases.map { option in
                UIAction(
                    title: option.title,
                    image: UIImage(systemName: option.symbol),
                    state: currentKind == option.rawValue ? .on : .off
                ) { _ in onKind(option.rawValue) }
            }
            menus.append(UIMenu(
                title: NSLocalizedString("Block Type", comment: "Submenu for block kinds: H1, To-do, Code, …"),
                image: UIImage(systemName: "square.grid.2x2"),
                children: kindActions
            ))
        }
        let formatActions = TextFormat.allCases.map { fmt in
            UIAction(title: fmt.title, image: UIImage(systemName: fmt.symbol)) { _ in onFormat(fmt) }
        }
        menus.append(UIMenu(
            title: NSLocalizedString("Format", comment: "Submenu of inline text formatting commands"),
            image: UIImage(systemName: "textformat"),
            children: formatActions
        ))
        let colorActions = TextColorOption.allCases.map { option in
            UIAction(
                title: option.title,
                image: option.swatchImage,
                state: activeColor == option.colorIndex ? .on : .off
            ) { _ in onColor(option.colorIndex) }
        }
        menus.append(UIMenu(
            title: NSLocalizedString("Text Color", comment: "Submenu for semantic text colors"),
            image: UIImage(systemName: "paintpalette"),
            children: colorActions
        ))
        return menus
    }

    private func rowFormatMenus(for row: RowView) -> [UIMenuElement] {
        let active = activeTextColor(text: row.text, start: 0, end: UInt32(row.text.utf16.count))
        return buildFormatMenus(
            currentKind: row.kind,
            activeColor: active,
            onKind: { [weak self] kind in
                guard let self, let latest = rowsByID[row.id] else { return }
                page.setKind(latest, kind)
            },
            onFormat: { [weak self] fmt in
                guard let self, let latest = rowsByID[row.id] else { return }
                if editingID == latest.id {
                    format(fmt)
                } else {
                    let fullRange = NSRange(location: 0, length: (latest.text as NSString).length)
                    let (updated, sel) = fmt.apply(to: latest.text, range: fullRange)
                    page.setText(latest, updated)
                    if fmt == .link || latest.text.isEmpty {
                        place(Focus(id: latest.id, start: sel.location, end: sel.location + sel.length))
                    }
                }
            },
            onColor: { [weak self] color in
                guard let self, let latest = rowsByID[row.id] else { return }
                if editingID == latest.id {
                    applyTextColor(color)
                } else {
                    page.setColor(latest, color)
                }
            }
        )
    }

    /// The Aa menu: Block Type, Format, and Text Color with live checkmarks for the edited row.
    lazy var formatMenu: UIMenu = UIMenu(
        title: NSLocalizedString("Format", comment: "Keyboard bar button: the menu of bold, italic, …"),
        children: [
            UIDeferredMenuElement.uncached { [weak self] completion in
                guard let self else {
                    completion([])
                    return
                }
                let row = editingRow
                let active: UInt8?
                if let id = editingID, let editor = cell(for: id)?.textView, editor.isFirstResponder {
                    active = TextColorOption.activeColor(in: editor.text ?? "", range: editor.selectedRange)
                } else if let row {
                    active = activeTextColor(text: row.text, start: 0, end: UInt32(row.text.utf16.count))
                } else {
                    active = nil
                }
                let elements = buildFormatMenus(
                    currentKind: row?.kind,
                    activeColor: active,
                    onKind: { [weak self] kind in self?.setEditedKind(kind) },
                    onFormat: { [weak self] fmt in self?.format(fmt) },
                    onColor: { [weak self] color in self?.applyTextColor(color) }
                )
                completion(elements)
            }
        ]
    )

    @objc func formatFromKey(_ command: UIKeyCommand) {
        guard let index = command.propertyList as? Int, TextFormat.allCases.indices.contains(index) else { return }
        format(TextFormat.allCases[index])
    }
    func undo() {
        pageUndo.undo()
        commandGrid.refreshFromController()
    }
    func redo() {
        pageUndo.redo()
        commandGrid.refreshFromController()
    }
    @objc func dismissKeyboard() {
        finishEditor()
        view.endEditing(true)
    }

    func toggleCommandGrid() {
        guard !page.isReadOnly, let id = editingID, let editor = cell(for: id)?.textView, editor.isFirstResponder else { return }
        isCommandGridOpen.toggle()
        if isCommandGridOpen {
            hideInlineCompletion()
            commandGrid.resetToMainGrid()
            commandGrid.refreshFromController()
            editor.inputView = commandGrid
        } else {
            editor.inputView = nil
        }
        bar.setCommandGridActive(isCommandGridOpen)
        editor.reloadInputViews()
    }

    func closeCommandGrid(reload: Bool = true) {
        guard isCommandGridOpen else { return }
        isCommandGridOpen = false
        bar.setCommandGridActive(false)
        if let id = editingID, let editor = cell(for: id)?.textView {
            editor.inputView = nil
            if reload && editor.isFirstResponder {
                editor.reloadInputViews()
            }
        }
    }

    func insertLinkTrigger() {
        closeCommandGrid()
        insertTrigger("[[")
    }

    func insertTagTrigger() {
        closeCommandGrid()
        insertTrigger("#")
    }

    func insertMentionTrigger() {
        closeCommandGrid()
        insertTrigger("@")
    }

    func insertTodayDate() {
        closeCommandGrid()
        insertTrigger("\(LaunchMemory.today) ")
    }

    func editEditedNote() {
        if let row = editingRow {
            presentNote(row)
        }
    }

    func pickImageForEdited() {
        presentImagePicker(at: editingRow)
    }

    func toggleStarEdited() {
        guard let row = editingRow else { return }
        let current = page.store.bullet(row.id)?.starred ?? false
        page.store.setStarred(row.id, !current)
        page.recordActiveBranch(for: row.id)
    }

    func cycleEditedHeading() {
        guard !page.isReadOnly, let row = editingRow, row.kind != "image" else { return }
        let next: String
        switch row.kind {
        case "h1": next = "h2"
        case "h2": next = "h3"
        case "h3": next = "bullet"
        default: next = "h1"
        }
        page.setKind(row, next)
    }

    func editingRowState() -> (kind: String, isStarred: Bool, activeColor: UInt8?, isCompleted: Bool, readOnly: Bool) {
        let row = editingRow
        let activeColor: UInt8?
        if let id = editingID, let editor = cell(for: id)?.textView, editor.isFirstResponder {
            activeColor = TextColorOption.activeColor(in: editor.text ?? "", range: editor.selectedRange)
        } else if let row {
            activeColor = activeTextColor(text: row.text, start: 0, end: UInt32(row.text.utf16.count))
        } else {
            activeColor = nil
        }
        let starred = row.flatMap { page.store.bullet($0.id)?.starred } ?? false
        return (
            kind: row?.kind ?? "bullet",
            isStarred: starred,
            activeColor: activeColor,
            isCompleted: row?.completed ?? false,
            readOnly: page.isReadOnly
        )
    }

    public override var undoManager: UndoManager? { pageUndo }

    // MARK: Hardware keyboard

    /// The desktop's keys for the row being edited (https://flowie.org/guide/cheatsheet/), listed in the ⌘ overlay and
    /// the iPad menu bar. ⌘Z and ⇧⌘Z come from the system's Edit menu, through `pageUndo`.
    private lazy var rowKeyCommands: [UIKeyCommand] = {
        func key(_ title: String, _ input: String, _ flags: UIKeyModifierFlags, _ action: Selector) -> UIKeyCommand {
            let command = UIKeyCommand(title: title, action: action, input: input, modifierFlags: flags)
            command.discoverabilityTitle = title
            // Tab, Return and the arrows are the text view's otherwise.
            command.wantsPriorityOverSystemBehavior = true
            return command
        }
        return [
            key(NSLocalizedString("Indent", comment: "Keyboard bar button"), "\t", [], #selector(tabKey)),
            key(NSLocalizedString("Outdent", comment: "Keyboard bar button"), "\t", .shift, #selector(backTabKey)),
            key(NSLocalizedString("Insert Line Break", comment: "Hardware keyboard command: Shift-Return"), "\r", .shift, #selector(insertLineBreak)),
            key(NSLocalizedString("Complete", comment: "Keyboard bar button"), "\r", .command, #selector(complete)),
            key(NSLocalizedString("Duplicate", comment: "Menu item: duplicate bullet"), "d", .command, #selector(duplicateEdited)),
            key(NSLocalizedString("Move Up", comment: "Keyboard bar button"), UIKeyCommand.inputUpArrow, [.command, .shift], #selector(moveUp)),
            key(NSLocalizedString("Move Down", comment: "Keyboard bar button"), UIKeyCommand.inputDownArrow, [.command, .shift], #selector(moveDown)),
            key(NSLocalizedString("Collapse", comment: "Menu item: hide a bullet's children"), UIKeyCommand.inputUpArrow, .command, #selector(collapse)),
            key(NSLocalizedString("Expand", comment: "Menu item: show a bullet's children"), UIKeyCommand.inputDownArrow, .command, #selector(expand)),
            key(NSLocalizedString("Move To…", comment: "Keyboard bar button"), "m", [.command, .shift], #selector(moveToFromKeyboard)),
            key(NSLocalizedString("Zoom In", comment: "Opens a bullet as the page, for VoiceOver"), "]", .command, #selector(zoomIntoEdited)),
            key(NSLocalizedString("Delete", comment: "Menu item: move a bullet to Recently Deleted"), UIKeyCommand.inputDelete, [.command, .shift], #selector(deleteEdited)),
        ] + TextFormat.allCases.enumerated().compactMap { index, format in
            // ⌘B and ⌘I are the system's Bold and Italic: the text view takes them.
            guard let key = format.key, format != .bold, format != .italic else { return nil }
            let command = UIKeyCommand(title: format.title, action: #selector(formatFromKey(_:)), input: key.input, modifierFlags: key.flags, propertyList: index)
            command.discoverabilityTitle = format.title
            command.wantsPriorityOverSystemBehavior = true
            return command
        }
    }()

    /// The desktop's keys for folding the whole page to a level (⌃1 ⌃2 ⌃3 ⌃0), edited or not.
    private lazy var pageKeyCommands: [UIKeyCommand] = {
        let levels: [(PageFoldDepth, String, String)] = [
            (.one, "1", NSLocalizedString("Collapse All", comment: "Toolbar menu item: fold every bullet on the page")),
            (.two, "2", NSLocalizedString("Show 2 Levels", comment: "Toolbar menu item: unfold top-level bullets, fold their children")),
            (.three, "3", NSLocalizedString("Fold Level 3", comment: "Command palette item: fold page to 3 levels")),
            (.all, "0", NSLocalizedString("Expand All", comment: "Toolbar menu item: unfold every bullet on the page")),
        ]
        return levels.map { depth, key, title in
            let command = UIKeyCommand(title: title, action: #selector(foldPage(_:)), input: key, modifierFlags: .control, propertyList: depth.rawValue)
            command.discoverabilityTitle = title
            command.wantsPriorityOverSystemBehavior = true
            return command
        }
    }()

    @objc private func foldPage(_ command: UIKeyCommand) {
        guard let raw = command.propertyList as? String, let depth = PageFoldDepth(rawValue: raw) else { return }
        page.setFoldDepth(depth)
    }

    private lazy var completionKeyCommands: [UIKeyCommand] = {
        func key(_ input: String, _ action: Selector) -> UIKeyCommand {
            let cmd = UIKeyCommand(input: input, modifierFlags: [], action: action)
            cmd.wantsPriorityOverSystemBehavior = true
            return cmd
        }
        return [
            key(UIKeyCommand.inputUpArrow, #selector(completionMoveUp)),
            key(UIKeyCommand.inputDownArrow, #selector(completionMoveDown)),
            key("\r", #selector(completionConfirm)),
            key(UIKeyCommand.inputEscape, #selector(completionEscape)),
        ]
    }()

    @objc private func completionMoveUp() { completionView.moveSelection(delta: -1) }
    @objc private func completionMoveDown() { completionView.moveSelection(delta: 1) }
    @objc private func completionConfirm() { _ = completionView.confirmSelection() }
    @objc private func completionEscape() {
        if let id = editingID, let trigger = completionView.activeTrigger {
            dismissedTrigger = (rowID: id, start: trigger.start, kind: trigger.kind)
        }
        hideInlineCompletion()
    }

    public override var keyCommands: [UIKeyCommand]? {
        let activeCompletion = (!completionView.isHidden && editingID != nil) ? completionKeyCommands : []
        let card = cards.isShowing && activeCompletion.isEmpty ? [cardEscape] : []
        return activeCompletion + card + (editingID == nil ? super.keyCommands ?? [] : rowKeyCommands + [cardEdit]) + pageKeyCommands
    }

    // MARK: Scrolling

    public func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
        onFocus()
    }

    public func scrollViewDidScroll(_ scrollView: UIScrollView) {
        cards.place()
        // The edited row scrolled off screen: editing ends rather than holding the keyboard.
        // (The collection view keeps the cell holding the caret alive off screen, so it
        // never says the cell ended displaying.)
        guard !placing, scrollView.isTracking || scrollView.isDecelerating,
              let id = editingID, let index = indexByID[id],
              let frame = collectionView.layoutAttributesForItem(at: IndexPath(item: index, section: 0))?.frame
        else { return }
        let adjusted = collectionView.adjustedContentInset
        let keyboardBottom = keyboardCovered > 0 ? (view.safeAreaInsets.bottom + keyboardCovered) : adjusted.bottom
        let visible = collectionView.bounds.inset(by: UIEdgeInsets(top: adjusted.top, left: 0, bottom: keyboardBottom, right: 0))
        if !frame.intersects(visible) {
            view.endEditing(true)
        }
    }

    public func scrollViewDidEndDragging(_ scrollView: UIScrollView, willDecelerate decelerate: Bool) {
        if !decelerate { rememberScroll() }
    }

    public func scrollViewDidEndDecelerating(_ scrollView: UIScrollView) {
        rememberScroll()
    }

    /// Remember the top row on screen, to come back to it (Back, and the next launch).
    private func rememberScroll() {
        let top = collectionView.contentOffset.y + collectionView.adjustedContentInset.top
        let first = collectionView.indexPathsForVisibleItems
            .compactMap { path in collectionView.layoutAttributesForItem(at: path).map { (path, $0.frame) } }
            .filter { $0.1.maxY > top + 1 }
            .min { $0.0.item < $1.0.item }
        memory.topRow = first.flatMap { order.indices.contains($0.0.item) ? order[$0.0.item] : nil }
        memory.offset = first.map { Double(top - $0.1.minY) } ?? 0
        remember(memory)
    }

    // MARK: Typing

    private func row(of textView: UITextView) -> RowView? {
        (textView as? BulletTextView)?.rowID.flatMap { rowsByID[$0] }
    }

    public func textView(_ textView: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
        if text == "\n", textView.markedTextRange == nil, !completionView.isHidden {
            if completionView.confirmSelection() {
                return false
            }
        }
        if text == "\n", let editor = textView as? BulletTextView, editor.press(.enter) {
            return false
        }
        if let editor = textView as? BulletTextView, !text.contains(where: \.isNewline), !text.contains("\t"), editor.takesEdit(range, with: text) {
            return false
        }
        // While composing, the keyboard owns Return (it confirms the composition).
        guard (text.contains("\n") || text.contains("\r") || text.contains("\t")), textView.markedTextRange == nil, let row = row(of: textView) else { return true }
        if row.kind == "code" {
            if text == "\n" {
                return true
            }
            if text == "\t" {
                page.indent(row)
                return false
            }
            let normalized = text
                .replacingOccurrences(of: "\r\n", with: "\n")
                .replacingOccurrences(of: "\r", with: "\n")
                .replacingOccurrences(of: "\t", with: "    ")
            textView.textStorage.replaceCharacters(in: range, with: NSAttributedString(string: normalized, attributes: textView.typingAttributes))
            textView.selectedRange = NSRange(location: range.location + (normalized as NSString).length, length: 0)
            textViewDidChange(textView)
            return false
        }
        if text == "\n" {
            page.enter(row, from: range.location, to: range.location + range.length)
        } else if text == "\t" {
            // A Tab the key commands didn't take indents, as on the desktop; it is never text.
            page.indent(row)
        } else {
            // A bullet's text is one line: pasted newlines and tabs become spaces, as on the desktop.
            let line = text
                .replacingOccurrences(of: "\r\n", with: " ")
                .replacingOccurrences(of: "\r", with: " ")
                .replacingOccurrences(of: "\n", with: " ")
                .replacingOccurrences(of: "\t", with: " ")
            textView.textStorage.replaceCharacters(in: range, with: line)
            textView.selectedRange = NSRange(location: range.location + (line as NSString).length, length: 0)
            textViewDidChange(textView)
        }
        return false
    }

    public func textViewDidChange(_ textView: UITextView) {
        // Typing is saved as it goes (one undo step per bullet), once a composition ends.
        guard textView.markedTextRange == nil, let row = row(of: textView) else { return }
        let raw = textView.text ?? ""
        // Return never types a newline here, so any newline came from the desktop's Shift-Enter
        // line breaks: keep it rather than flatten the bullet on its first edit.
        (textView as? BulletTextView)?.restyle(code: row.kind == "code")
        page.setText(row, raw)
        resizeRow(of: textView)
        updateInlineCompletion(for: textView, row: rowsByID[row.id] ?? row)
        refreshCard(textView, keepsItem: false)
    }

    public func textViewDidChangeSelection(_ textView: UITextView) {
        guard textView.isFirstResponder, textView.markedTextRange == nil, let row = row(of: textView) else {
            hideInlineCompletion()
            return
        }
        (textView as? BulletTextView)?.caretMoved()
        updateInlineCompletion(for: textView, row: row)
        refreshCard(textView, keepsItem: true)
    }

    /// A line more or less, or a taller one: the row grows or shrinks.
    private func resizeRow(of textView: UITextView) {
        if let cell = row(of: textView).flatMap({ cell(for: $0.id) }), cell.needsResize() {
            cell.invalidateIntrinsicContentSize()
        }
    }

    // MARK: Cards by the line (formula results, links, dates, names)

    private func setUpCards() {
        view.addSubview(cards.view)
        cards.room = { [weak self] in
            guard let self else { return .zero }
            let top = collectionView.adjustedContentInset.top
            return CGRect(x: 0, y: top, width: view.bounds.width, height: max(0, view.bounds.height - view.safeAreaInsets.bottom - keyboardCovered - top))
        }
        cards.save = { [weak self] subject, field, entered in self?.save(entered, as: field, of: subject) }
        cards.finished = { [weak self] subject, isBack in
            guard let self, isBack, let row = rowsByID[subject.rowID] else { return }
            // After what was edited, wherever its new text ends.
            let start = subject.item.span.start
            let end = inlineItemAt(text: row.text, at: start)?.span.end ?? start
            place(Focus(id: row.id, start: Int(end), end: Int(end)))
        }
    }

    private func refreshCard(_ textView: UITextView, keepsItem: Bool) {
        guard let editor = textView as? BulletTextView, editor.isFirstResponder, let row = row(of: editor) else { return }
        guard completionView.isHidden, row.kind != "code" else {
            cards.hide()
            return
        }
        cards.refresh(editor, font: metrics.font(for: row.kind), keepsItem: keepsItem, mathFont: metrics.mathFontChoice)
    }

    /// The link, tag, mention or date at a place in the row being edited.
    private func subject(in editor: BulletTextView, at offset: Int) -> LineCards.Subject? {
        guard let row = row(of: editor), row.kind != "code", let text = editor.text else { return nil }
        // The end of one counts too.
        let item = [offset, offset - 1].lazy.filter { $0 >= 0 }.compactMap { inlineItemAt(text: text, at: UInt32($0)) }.first
        return item.map { LineCards.Subject(rowID: row.id, item: $0, editor: editor) }
    }

    /// A tap in the text being edited puts the caret there; on a link or a date it also shows
    /// what the text doesn't.
    private func tappedWhileEditing(_ editor: BulletTextView, at offset: Int, _ point: CGPoint) {
        guard !page.isReadOnly, completionView.isHidden, let subject = subject(in: editor, at: offset),
              editor.covers(subject.item.span.nsRange, point) else { return }
        typealias Button = LineCardView.Button
        let open = NSLocalizedString("Open", comment: "Button of the card by a link or a date being edited")
        let remove = Button(symbol: "personalhotspot.slash", title: NSLocalizedString("Remove Link", comment: "Button of the card by a link: keeps only its words")) { [weak self] in
            self?.rewrite(subject) { removeLink(text: $0, at: subject.item.span.start) }
        }
        switch subject.item.kind {
        case .webLink(let url, let brief, let bare):
            var buttons = [
                Button(symbol: "arrow.up.right", title: open) {
                    if let url = RenderedText.webURL(url) { UIApplication.shared.open(url) }
                },
                Button(symbol: "doc.on.doc", title: NSLocalizedString("Copy Address", comment: "Button of the card by a link")) { [weak self] in
                    UIPasteboard.general.string = url
                    self?.cards.hide()
                },
            ]
            // An address written out is edited in the text.
            if !bare { buttons.append(remove) }
            cards.show(subject, text: brief, buttons: buttons) { [weak self] in if !bare { self?.edit(subject) } }
        case .bulletLink(let bullet):
            let title = page.store.bullet(bullet)?.title ?? NSLocalizedString("That bullet was deleted.", comment: "Shown when a tapped link points to a deleted bullet")
            let buttons = [Button(symbol: "arrow.up.right", title: open) { [weak self] in
                guard let self else { return }
                cards.hide()
                tapped(.bullet(bullet), in: subject.rowID)
            }, remove]
            cards.show(subject, text: title, buttons: buttons) { [weak self] in self?.edit(subject) }
        case .date(let day):
            let buttons = [
                Button(symbol: "calendar", title: NSLocalizedString("Choose Date…", comment: "Slash command: pick and insert an ISO date")) { [weak self] in self?.edit(subject) },
                Button(symbol: "arrow.up.right", title: NSLocalizedString("Open Journal", comment: "Button of the card by a date being edited")) { [weak self] in
                    guard let self else { return }
                    cards.hide()
                    view.endEditing(true)
                    openLink?(.day(day), subject.rowID)
                },
            ]
            cards.show(subject, text: DayNames.journalHeadline(day), buttons: buttons) { [weak self] in self?.edit(subject) }
        case .tag, .mention:
            // Edited in the text; renamed everywhere from the edit menu.
            break
        }
    }

    /// Change what an item goes to: an address or a name in the card, a bullet or a day in a sheet.
    private func edit(_ subject: LineCards.Subject) {
        switch subject.item.kind {
        case .webLink(let url, _, let bare):
            guard !bare else { return }
            cards.edit(subject, .address, value: url, placeholder: NSLocalizedString("Web address", comment: "Placeholder of a link's address"),
                       done: NSLocalizedString("Save", comment: "Button of the card editing a link's address"))
        case .tag(let tag), .mention(let tag):
            let uses = Int(page.store.outline.tagUses(tag: tag))
            let done = NSLocalizedString("Rename %lld", comment: "Button that renames a tag; %lld is how many places have it")
            cards.edit(subject, .name(tag: tag), value: String(tag.dropFirst()), placeholder: NSLocalizedString("Name", comment: "Placeholder of a tag's name"),
                       done: String.localizedStringWithFormat(done, uses))
        case .bulletLink(let bullet):
            presentBulletPicker(mode: .pickLinkTarget(excluding: [bullet])) { [weak self] target in
                guard let self, let id = target.id else { return }
                rewrite(subject) { self.page.store.outline.retargetLink(text: $0, at: subject.item.span.start, id: id) }
            }
        case .date(let day):
            presentCalendar(day) { [weak self] picked in
                self?.rewrite(subject) { text in
                    let range = subject.item.span.nsRange
                    let end = UInt32(range.location + (picked as NSString).length)
                    return FormattedText(text: (text as NSString).replacingCharacters(in: range, with: picked), start: end, end: end)
                }
            }
        }
    }

    /// Whether `subject` is still where it was; sync or Undo can change the row meanwhile.
    private func current(_ subject: LineCards.Subject) -> RowView? {
        rowsByID[subject.rowID].flatMap { inlineItemAt(text: $0.text, at: subject.item.span.start) == subject.item ? $0 : nil }
    }

    /// Rewrite the row `subject` is in, as one edit, and put the caret where it ends.
    private func rewrite(_ subject: LineCards.Subject, _ change: (String) -> FormattedText?) {
        cards.hide()
        guard let row = current(subject), let out = change(row.text) else { return }
        if let editor = editingTextView, editor.rowID == row.id {
            editor.write(out.text, selecting: NSRange(location: Int(out.start), length: 0))
        } else {
            page.setText(row, out.text)
            place(Focus(id: row.id, start: Int(out.start), end: Int(out.end)))
        }
    }

    private func save(_ entered: String, as field: LineCards.Field, of subject: LineCards.Subject) -> String? {
        guard let row = current(subject) else {
            return NSLocalizedString("This text changed. Try again.", comment: "A link or tag being edited in the card changed meanwhile")
        }
        switch field {
        case .address:
            if case .webLink(entered, _, _) = subject.item.kind { return nil }
            guard let out = setLinkAddress(text: row.text, at: subject.item.span.start, address: entered) else {
                return NSLocalizedString("Enter an address like example.com", comment: "What was typed can't be a link's address")
            }
            page.setText(row, out.text)
        case .name(let tag):
            guard let new = renamedTag(tag: tag, entered: entered) else {
                return NSLocalizedString("No spaces or symbols except - _ /", comment: "What was typed can't be a tag's name")
            }
            page.renameTag(tag, to: new)
        }
        return nil
    }

    private lazy var cardEscape: UIKeyCommand = {
        let command = UIKeyCommand(input: UIKeyCommand.inputEscape, modifierFlags: [], action: #selector(escapeCard))
        command.wantsPriorityOverSystemBehavior = true
        return command
    }()

    private lazy var cardEdit: UIKeyCommand = {
        let title = NSLocalizedString("Edit Link, Date or Tag", comment: "Hardware keyboard command: F2")
        return UIKeyCommand(title: title, action: #selector(editAtCaret), input: UIKeyCommand.f2, modifierFlags: [], discoverabilityTitle: title)
    }()

    @objc private func escapeCard() { _ = cards.escape() }

    @objc private func editAtCaret() {
        guard !page.isReadOnly, let editor = editingTextView, let subject = subject(in: editor, at: editor.selectedRange.location) else { return }
        edit(subject)
    }

    /// The edit menu at a tag or a mention also renames it everywhere.
    public func textView(_ textView: UITextView, editMenuForTextIn range: NSRange, suggestedActions: [UIMenuElement]) -> UIMenu? {
        guard !page.isReadOnly, let editor = textView as? BulletTextView, let subject = subject(in: editor, at: range.location) else { return nil }
        switch subject.item.kind {
        case .tag, .mention: break
        default: return nil
        }
        let rename = UIAction(title: NSLocalizedString("Rename Everywhere…", comment: "Edit menu of a tag being edited")) { [weak self] _ in self?.edit(subject) }
        return UIMenu(children: [rename] + suggestedActions)
    }

    // MARK: Inline completions (`/`, `[[`, `#`, `@`)

    /// Insert `"[["`, `"#"`, `"@"`, or an ISO date at the caret and refresh `InlineCompletionView`.
    public func insertTrigger(_ text: String) {
        guard !page.isReadOnly, let id = editingID, let editor = cell(for: id)?.textView,
              editor.isFirstResponder, editor.markedTextRange == nil else { return }
        let range = editor.selectedRange
        let current = (editor.text ?? "") as NSString
        var prefix = ""
        if (text == "#" || text == "@") && range.location > 0 && range.location <= current.length {
            let prevScalar = current.character(at: range.location - 1)
            if let scalar = UnicodeScalar(prevScalar), !CharacterSet.whitespacesAndNewlines.contains(scalar) {
                prefix = " "
            }
        }
        let inserted = prefix + text
        dismissedTrigger = nil
        editor.textStorage.replaceCharacters(in: range, with: NSAttributedString(string: inserted, attributes: editor.typingAttributes))
        editor.selectedRange = NSRange(location: range.location + (inserted as NSString).length, length: 0)
        textViewDidChange(editor)
    }

    private func hideInlineCompletion() {
        let wasVisible = !completionView.isHidden
        completionView.hide()
        if wasVisible {
            updateEditingBottomInsets()
        }
    }

    private func updateInlineCompletion(for textView: UITextView, row: RowView) {
        guard !page.isReadOnly, textView.isFirstResponder, textView.markedTextRange == nil else {
            hideInlineCompletion()
            return
        }
        let selection = textView.selectedRange
        guard selection.length == 0 else {
            hideInlineCompletion()
            return
        }
        let raw = textView.text ?? ""
        guard let trigger = detectInlineTrigger(text: raw, caretUtf16: UInt32(max(0, selection.location))) else {
            dismissedTrigger = nil
            hideInlineCompletion()
            return
        }
        if row.kind == "code" && !(trigger.kind == .slash && trigger.start == 0) {
            hideInlineCompletion()
            return
        }
        if let dismissed = dismissedTrigger {
            if dismissed.rowID == row.id && dismissed.start == trigger.start && dismissed.kind == trigger.kind {
                hideInlineCompletion()
                return
            }
            dismissedTrigger = nil
        }

        let outline = page.store.outline
        var items: [InlineCompletionItem] = []
        switch trigger.kind {
        case .slash:
            items = SlashCatalog.filter(query: trigger.query, templates: outline.templates())
        case .link:
            let completion = outline.completeLinks(query: trigger.query, excludeId: row.id, limit: 8)
            items = completion.bullets.map { bullet in
                InlineCompletionItem(
                    id: "link:\(bullet.id)",
                    title: bullet.title,
                    subtitle: bullet.pathLine(),
                    badge: nil,
                    image: UIImage(systemName: "smallcircle.filled.circle"),
                    tintColor: FlowieTheme.accent,
                    action: .linkBullet(bullet)
                )
            }
            let trimmed = trigger.query.trimmingCharacters(in: .whitespacesAndNewlines)
            if completion.canCreate && !trimmed.isEmpty {
                let label = String(format: NSLocalizedString("New Page “%@”", comment: "Link completion option to create a new page and link to it"), trimmed)
                items.append(InlineCompletionItem(
                    id: "new:\(trimmed)",
                    title: label,
                    subtitle: NSLocalizedString("Create in Home and link", comment: "Subtitle for New Page option in [[ completion"),
                    badge: nil,
                    image: UIImage(systemName: "plus.circle.fill"),
                    tintColor: FlowieTheme.accent,
                    action: .createPageAndLink(trimmed)
                ))
            }
        case .tag, .mention:
            let sigil = trigger.kind == .mention ? "@" : "#"
            let tags = outline.completeTags(sigil: sigil, query: trigger.query, limit: 8)
            items = tags.map { entry in
                InlineCompletionItem(
                    id: "tag:\(entry.tag)",
                    title: entry.tag,
                    subtitle: nil,
                    badge: "\(entry.count)",
                    image: UIImage(systemName: trigger.kind == .mention ? "at" : "number"),
                    tintColor: FlowieTheme.muted,
                    action: .tag(entry.tag)
                )
            }
        }
        let wasHidden = completionView.isHidden
        let previousHeight = completionView.bounds.height
        completionView.show(items: items, trigger: trigger)
        if !completionView.isHidden {
            view.layoutIfNeeded()
            updateEditingBottomInsets()
            if (wasHidden || abs(completionView.bounds.height - previousHeight) > 0.5),
               let index = indexByID[row.id] {
                scrollRowToEditingCenter(at: IndexPath(item: index, section: 0), animated: !Motion.isReduced)
            }
        }
    }

    private static func defaultLinkLabel(_ raw: String) -> String {
        let firstLine = raw.split(whereSeparator: \.isNewline)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .first { !$0.isEmpty } ?? ""
        let stripped = firstLine
            .replacingOccurrences(of: "[", with: "")
            .replacingOccurrences(of: "]", with: "")
            .split(whereSeparator: \.isWhitespace)
            .joined(separator: " ")
        guard !stripped.isEmpty else { return "" }

        let separators = ["：", ": ", " — ", "——", " - "]
        var bestStem: String?
        var bestPos = stripped.endIndex
        for sep in separators {
            if let range = stripped.range(of: sep), range.lowerBound < bestPos {
                let prefix = stripped[..<range.lowerBound].trimmingCharacters(in: .whitespaces)
                if prefix.count >= 2 && prefix.count <= 28 && prefix.unicodeScalars.contains(where: CharacterSet.alphanumerics.contains) {
                    bestPos = range.lowerBound
                    bestStem = String(prefix)
                }
            }
        }
        if let stem = bestStem { return stem }
        if stripped.count <= 36 { return stripped }

        let limitIdx = stripped.index(stripped.startIndex, offsetBy: 36)
        let head = stripped[..<limitIdx]
        var cutIdx: String.Index?
        for (i, idx) in head.indices.enumerated() where i >= 14 {
            let ch = head[idx]
            if " ，。；、！？".contains(ch) {
                cutIdx = idx
            } else if ch == "）" || ch == ")" {
                cutIdx = head.index(after: idx)
            }
        }
        let slice = cutIdx.map { head[..<$0] } ?? stripped[..<stripped.index(stripped.startIndex, offsetBy: 32)]
        let trimmed = slice.trimmingCharacters(in: CharacterSet(charactersIn: " ，。；、！？\t"))
        return (trimmed.isEmpty ? String(stripped.prefix(32)) : trimmed) + "…"
    }

    private func replaceTrigger(_ trigger: InlineTrigger, with replacement: String, stripTrailingSpaceAtStart: Bool = false) -> (row: RowView, caret: Int)? {
        guard !page.isReadOnly, let id = editingID, let editor = cell(for: id)?.textView,
              let row = rowsByID[id] else { return nil }
        let nsText = (editor.text ?? "") as NSString
        let start = min(Int(trigger.start), nsText.length)
        var end = min(max(start, Int(trigger.end)), nsText.length)
        if stripTrailingSpaceAtStart && start == 0 && replacement.isEmpty && end < nsText.length {
            if nsText.character(at: end) == 0x20 {
                end += 1
            }
        }
        let range = NSRange(location: start, length: end - start)
        editor.textStorage.replaceCharacters(in: range, with: NSAttributedString(string: replacement, attributes: editor.typingAttributes))
        let newCaret = start + (replacement as NSString).length
        editor.selectedRange = NSRange(location: newCaret, length: 0)
        textViewDidChange(editor)
        return (rowsByID[id] ?? row, newCaret)
    }

    private func applyInlineCompletion(_ item: InlineCompletionItem, trigger: InlineTrigger) {
        guard !page.isReadOnly, let id = editingID, let row = rowsByID[id] else { return }
        dismissedTrigger = nil
        switch item.action {
        case .template(let tplID):
            page.insertTemplate(id: row.id, replaceStart: Int(trigger.start), replaceEnd: Int(trigger.end), templateID: tplID)
        case .createPageAndLink(let title):
            page.createPageAndLink(id: row.id, replaceStart: Int(trigger.start), replaceEnd: Int(trigger.end), title: title)
        case .linkBullet(let bullet):
            let cleanLabel = Self.defaultLinkLabel(bullet.title)
            let markdown = "[\(cleanLabel)](flowie:\(bullet.id))"
            _ = replaceTrigger(trigger, with: markdown)
        case .tag(let tag):
            _ = replaceTrigger(trigger, with: "\(tag) ")
        case .insertText(let text):
            _ = replaceTrigger(trigger, with: text)
        case .pickDate:
            guard let (updatedRow, caret) = replaceTrigger(trigger, with: "") else { return }
            presentDateInsertionSheet(for: updatedRow.id, at: caret)
        case .kind(let kind):
            guard let (updatedRow, _) = replaceTrigger(trigger, with: "", stripTrailingSpaceAtStart: true) else { return }
            if updatedRow.kind != kind {
                page.setKind(updatedRow, kind)
            }
        case .format(let fmt):
            guard replaceTrigger(trigger, with: "") != nil else { return }
            format(fmt)
        case .color(let color):
            guard replaceTrigger(trigger, with: "") != nil else { return }
            applyTextColor(color)
        case .note:
            guard let (updatedRow, _) = replaceTrigger(trigger, with: "") else { return }
            presentNote(updatedRow)
        case .duplicate:
            guard let (updatedRow, _) = replaceTrigger(trigger, with: "") else { return }
            page.duplicate(updatedRow)
        case .mirror:
            guard let (updatedRow, _) = replaceTrigger(trigger, with: "") else { return }
            presentInsertMirror(updatedRow)
        case .image:
            guard let (updatedRow, _) = replaceTrigger(trigger, with: "") else { return }
            presentImagePicker(at: updatedRow)
        case .moveTo:
            guard let (updatedRow, _) = replaceTrigger(trigger, with: "") else { return }
            presentMoveTo(updatedRow)
        case .star:
            guard let (updatedRow, _) = replaceTrigger(trigger, with: "") else { return }
            let starred = page.store.bullet(updatedRow.id)?.starred ?? false
            page.store.setStarred(updatedRow.id, !starred)
        case .complete:
            guard let (updatedRow, _) = replaceTrigger(trigger, with: "") else { return }
            page.toggle(updatedRow)
        case .delete:
            guard let (updatedRow, _) = replaceTrigger(trigger, with: "") else { return }
            delete(updatedRow)
        }
    }

    private func presentDateInsertionSheet(for rowID: String, at caret: Int) {
        presentCalendar(LaunchMemory.today) { [weak self] date in
            guard let self, let current = rowsByID[rowID] else { return }
            let ns = current.text as NSString
            let pos = min(max(0, caret), ns.length)
            let inserted = "\(date) "
            page.setText(current, ns.replacingCharacters(in: NSRange(location: pos, length: 0), with: inserted))
            let newCaret = pos + (inserted as NSString).length
            place(Focus(id: rowID, start: newCaret, end: newCaret))
        }
    }

    private func presentCalendar(_ day: String, onPick: @escaping (String) -> Void) {
        view.endEditing(true)
        var host: UIViewController?
        let sheet = CalendarPickerSheet(
            store: page.store,
            selectedDay: day,
            onSelectDay: { date in
                host?.dismiss(animated: true) { onPick(date) }
            },
            onSearchMentions: { [weak self] date in
                host?.dismiss(animated: true) {
                    self?.search("date:\(date)")
                }
            },
            onClose: {
                host?.dismiss(animated: true)
            }
        )
        .preferredColorScheme(FlowieTheme.preferredColorScheme)
        let controller = UIHostingController(rootView: sheet)
        controller.overrideUserInterfaceStyle = FlowieTheme.preferredInterfaceStyle
        host = controller
        present(controller, animated: true)
    }

    public func textViewDidBeginEditing(_ textView: UITextView) {
        guard let row = row(of: textView) else { return }
        if isCommandGridOpen {
            textView.inputView = commandGrid
            commandGrid.refreshFromController()
        } else {
            textView.inputView = nil
        }
        editingID = row.id
        page.editing(row)
        refreshGuides()
        onFocus()
        if keyboardCovered > 0, let index = indexByID[row.id] {
            scrollRowToEditingCenter(at: IndexPath(item: index, section: 0), animated: false)
        }
        // The row stops being one element while edited: VoiceOver goes to its text.
        if UIAccessibility.isVoiceOverRunning {
            UIAccessibility.post(notification: .layoutChanged, argument: textView)
        }
    }

    public func textViewDidEndEditing(_ textView: UITextView) {
        hideInlineCompletion()
        cards.hide()
        textView.inputView = nil
        // The row shows its markup rendered again.
        if let cell = sequence(first: textView as UIView, next: { $0.superview }).first(where: { $0 is RowCell }) as? RowCell {
            cell.showRendered()
        }
        guard let id = (textView as? BulletTextView)?.rowID, id == editingID else { return }
        let keep = keepingFocus
        // When the caret moved to another row, that row has begun editing by now.
        DispatchQueue.main.async { [weak self] in
            guard let self, editingID == id else { return }
            isCommandGridOpen = false
            bar.setCommandGridActive(false)
            if !keep, memory.focus != nil {
                memory.focus = nil
                remember(memory)
            }
            editingID = nil
            page.editing(nil)
            refreshGuides()
            // VoiceOver was on the text: it goes back to the row, one element again.
            if UIAccessibility.isVoiceOverRunning, let cell = cell(for: id),
               (UIAccessibility.focusedElement(using: .notificationVoiceOver) as? UIView).map({ $0 === textView || $0 === cell }) ?? true {
                UIAccessibility.post(notification: .layoutChanged, argument: cell)
            }
        }
    }
}

// MARK: Dragging bullets

/// A bullet being dragged, from this page or another (the pane beside, another window): what
/// it is, and how far right of its bullet the finger took it, so the depth it lands at follows
/// the bullet under the finger rather than the finger.
final class RowDrag: NSObject {
    let id: String
    let grab: CGFloat

    init(id: String, grab: CGFloat) {
        self.id = id
        self.grab = grab
    }
}

extension OutlinePageController: UICollectionViewDragDelegate, UICollectionViewDropDelegate {
    /// A row lifts by its bullet slot, or a long press outside its text (whose own drag moves
    /// selected text); never in reading mode. The row's text goes along as plain text, for
    /// other apps.
    public func collectionView(_ collectionView: UICollectionView, itemsForBeginning session: UIDragSession, at indexPath: IndexPath) -> [UIDragItem] {
        guard !page.isReadOnly, indexPath.item < order.count, let row = rowsByID[order[indexPath.item]],
              let cell = collectionView.cellForItem(at: indexPath) as? RowCell
        else { return [] }
        let point = session.location(in: cell)
        guard cell.slot.grabs(cell.slot.convert(point, from: cell)) || !cell.textView.frame.contains(point) else { return [] }
        let title = page.store.bullet(row.id)?.text ?? row.text
        let provider = NSItemProvider(object: title as NSString)
        if PageActivity.opensWindows {
            // Dropped at the screen's edge, the bullet opens in a new window.
            provider.registerObject(PageActivity.newWindow(page.store.pageRef(bullet: row.id), title: title), visibility: .all)
        }
        let item = UIDragItem(itemProvider: provider)
        item.localObject = RowDrag(id: row.id, grab: point.x - metrics.bulletX(Int(row.depth)))
        return [item]
    }

    /// The lifted row, on the page's background.
    public func collectionView(_ collectionView: UICollectionView, dragPreviewParametersForItemAt indexPath: IndexPath) -> UIDragPreviewParameters? {
        let parameters = UIDragPreviewParameters()
        parameters.backgroundColor = FlowieTheme.bg
        return parameters
    }

    /// Typing in the row ends as it lifts (what was typed is saved).
    public func collectionView(_ collectionView: UICollectionView, dragSessionWillBegin session: UIDragSession) {
        view.endEditing(true)
    }

    public func collectionView(_ collectionView: UICollectionView, canHandle session: UIDropSession) -> Bool {
        if Self.dragged(session) != nil { return true }
        return session.canLoadObjects(ofClass: NSString.self) || session.canLoadObjects(ofClass: URL.self)
    }

    public func collectionView(_ collectionView: UICollectionView, dropSessionDidUpdate session: UIDropSession, withDestinationIndexPath destinationIndexPath: IndexPath?) -> UICollectionViewDropProposal {
        let drag = Self.dragged(session)
        guard let target = dropTarget(at: session.location(in: collectionView), drag: drag) else {
            dropIndicator.isHidden = true
            return UICollectionViewDropProposal(operation: .forbidden)
        }
        showIndicator(target)
        return UICollectionViewDropProposal(operation: drag == nil ? .copy : .move, intent: .unspecified)
    }

    public func collectionView(_ collectionView: UICollectionView, performDropWith coordinator: UICollectionViewDropCoordinator) {
        dropIndicator.isHidden = true
        let session = coordinator.session
        let drag = Self.dragged(session)
        guard let target = dropTarget(at: session.location(in: collectionView), drag: drag) else { return }
        // The pane dropped on takes the focus, so ⌘Z there undoes the drop.
        onFocus()
        if editingID == nil { becomeFirstResponder() }
        if let drag {
            page.drop(drag.id, at: target.place)
            return
        }
        // Text or links from another app: a bullet each.
        let page = self.page
        if session.canLoadObjects(ofClass: NSString.self) {
            _ = session.loadObjects(ofClass: NSString.self) { items in
                let texts = items.compactMap { ($0 as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
                if !texts.isEmpty { page.insert(texts, at: target.place) }
            }
        } else {
            _ = session.loadObjects(ofClass: URL.self) { urls in
                if !urls.isEmpty { page.insert(urls.map(\.absoluteString), at: target.place) }
            }
        }
    }

    public func collectionView(_ collectionView: UICollectionView, dropSessionDidExit session: UIDropSession) {
        dropIndicator.isHidden = true
    }

    public func collectionView(_ collectionView: UICollectionView, dropSessionDidEnd session: UIDropSession) {
        dropIndicator.isHidden = true
    }

    /// The bullet dragged in a session from this app, if it is one.
    private static func dragged(_ session: UIDropSession) -> RowDrag? {
        guard let items = session.localDragSession?.items, items.count == 1 else { return nil }
        return items[0].localObject as? RowDrag
    }

    /// Where a drop at `location` (in the list) lands: the gap nearest the finger, before or
    /// after the row under it, and the depth of the dragged bullet under the finger, as on the
    /// desktop (`flowie_doc::drop`). `y` is the gap's line in the list.
    private func dropTarget(at location: CGPoint, drag: RowDrag?) -> (place: DropPlace, y: CGFloat)? {
        var gap = order.count
        var y = rowsBottom
        if let path = collectionView.indexPathForItem(at: location), let frame = collectionView.layoutAttributesForItem(at: path)?.frame {
            let below = location.y > frame.midY
            gap = below ? path.item + 1 : path.item
            y = below ? frame.maxY : frame.minY
        } else if let first = collectionView.layoutAttributesForItem(at: IndexPath(item: 0, section: 0))?.frame, !order.isEmpty, location.y < first.minY {
            gap = 0
            y = first.minY
        }
        let above = gap > 0 ? rowsByID[order[gap - 1]] : nil
        let below = gap < order.count ? rowsByID[order[gap]] : nil
        let bullet = location.x - (drag?.grab ?? 0)
        let depth = Int(((bullet - metrics.bulletX(0)) / metrics.indent).rounded())
        return page.dropPlace(drag?.id, above: above, below: below, depth: depth).map { ($0, y) }
    }

    private func showIndicator(_ target: (place: DropPlace, y: CGFloat)) {
        let x = metrics.bulletX(Int(target.place.depth))
        let ring: CGFloat = 8
        dropIndicator.frame = CGRect(x: x - ring / 2, y: target.y - ring / 2, width: max(ring, collectionView.bounds.width - metrics.trailing - x + ring / 2), height: ring)
        dropIndicator.isHidden = false
        collectionView.bringSubviewToFront(dropIndicator)
    }
}

/// The line a dragged bullet would land on: a ring where its bullet goes, and a line from it to
/// the right.
final class DropIndicator: UIView {
    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = false
        isUserInteractionEnabled = false
        contentMode = .redraw
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    override func draw(_ rect: CGRect) {
        FlowieTheme.accent.setStroke()
        let ring = UIBezierPath(ovalIn: CGRect(x: 1, y: 1, width: bounds.height - 2, height: bounds.height - 2))
        ring.lineWidth = 2
        ring.stroke()
        let line = UIBezierPath()
        line.move(to: CGPoint(x: bounds.height, y: bounds.midY))
        line.addLine(to: CGPoint(x: bounds.width, y: bounds.midY))
        line.lineWidth = 2
        line.stroke()
    }
}

/// One row: its bullet slot (with the guide lines), an image row's picture, its text and a line
/// of its note. While the row is edited its text is the stored markup; otherwise it shows
/// rendered, read-only, and a tap either follows what is under the finger (a link, a tag,
/// a date) or starts editing there.
final class RowCell: UICollectionViewCell {
    /// What a tap on the rendered text does.
    enum TextTap: Equatable {
        /// Edit the row, the caret at this offset of the stored text (UTF-16).
        case caret(Int)
        case bullet(String)
        case url(URL)
        case search(String)
    }

    let slot = SlotView()
    let textView = BulletTextView.make()
    private let note = UILabel()
    private let picture = UIImageView()
    private let placeholder = UIImageView(image: UIImage(systemName: "photo"))
    /// Under the placeholder, when the file isn't on this device and the outline syncs through
    /// iCloud: a file comes as a record of its own, maybe after its row, or not at all from a Mac
    /// too old to send it.
    private let notSynced = UILabel()
    var onTextTap: ((TextTap) -> Void)?
    var onNoteTap: (() -> Void)?
    /// A tap on the picture, with its file.
    var onImageTap: ((String) -> Void)?
    /// Toggles selection when `page.isSelecting` is active.
    var onSelectRow: (() -> Void)?
    private var isSelectingRow = false
    /// For VoiceOver: the row's level, children, folding and completion, and its actions.
    var accessibilityStatus: (() -> String?)? {
        didSet { textView.accessibilityStatus = accessibilityStatus }
    }
    var accessibilityActions: (() -> [UIAccessibilityCustomAction])? {
        didSet { textView.accessibilityActions = accessibilityActions }
    }
    private let textTap = UITapGestureRecognizer()
    /// Rounded highlight pill for the left-pane opener row or multi-selection.
    private let highlightBg = UIView()
    /// An accent bar inside the highlighted opener row.
    private let marker = UIView()
    /// Vertical bar along the left edge of `quote` rows.
    private let quoteBar = UIView()
    /// Rounded card behind `code` block rows.
    private let codeCard = UIView()
    private static let codeCardPad: CGFloat = 8
    private static let quoteTextIndent: CGFloat = 10
    private let summary = RowSummaryView()
    /// A tap on the number of children a fold hides.
    var onUnfold: (() -> Void)?
    private var metrics: RowMetrics?
    private var row: RowView?
    private var depth = 0
    private var hasNote = false
    /// What the stored text's attributes were made for (while edited).
    private var styled: (kind: String, completed: Bool, metrics: RowMetrics)?
    /// The text shown while the row isn't edited, and what it was made from.
    private var rendered: RenderedText?
    private var renderedFor: (text: String, kind: String, completed: Bool, metrics: RowMetrics, mathWidth: Int)?
    /// Whether the text view holds the stored text (the row is or was just edited).
    private var showsStored = false
    /// The picture's file shown (or loading).
    private var picturePath: String?
    /// Whether the outline syncs through iCloud (a missing file then says why).
    private var iCloud = false
    /// The picture's file isn't on this device.
    private var pictureMissing = false

    override init(frame: CGRect) {
        super.init(frame: frame)
        textView.isScrollEnabled = false
        // Tapping the status bar scrolls the page, not a row's text view.
        textView.scrollsToTop = false
        textView.backgroundColor = .clear
        textView.textContainerInset = .zero
        textView.textContainer.lineFragmentPadding = 0
        // Typed text is stored as markup: quotes and dashes stay as typed.
        textView.smartQuotesType = .no
        textView.smartDashesType = .no
        textView.smartInsertDeleteType = .no
        // Read-only until it is edited: taps come here.
        textView.isEditable = false
        textView.isSelectable = false
        textTap.addTarget(self, action: #selector(tappedText))
        textView.addGestureRecognizer(textTap)
        textView.watchTaps()
        textView.willEdit = { [weak self] in self?.showStored() }
        textView.onActivate = { [weak self] in
            guard let self else { return }
            onTextTap?(.caret(rendered?.storedLength ?? 0))
        }
        note.numberOfLines = 1
        note.lineBreakMode = .byTruncatingTail
        note.textColor = FlowieTheme.muted
        note.isUserInteractionEnabled = true
        note.addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(tappedNote)))
        note.accessibilityTraits = .button
        note.accessibilityHint = NSLocalizedString("Opens the note", comment: "VoiceOver hint of a bullet's note preview")
        picture.contentMode = .scaleAspectFill
        picture.clipsToBounds = true
        picture.layer.cornerRadius = 6
        picture.layer.cornerCurve = .continuous
        picture.backgroundColor = .secondarySystemFill
        picture.isUserInteractionEnabled = true
        picture.isAccessibilityElement = true
        picture.accessibilityLabel = NSLocalizedString("Image", comment: "VoiceOver label of an image row's picture")
        picture.addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(tappedPicture)))
        placeholder.tintColor = .tertiaryLabel
        placeholder.contentMode = .center
        picture.addSubview(placeholder)
        notSynced.text = NSLocalizedString("Image not downloaded from iCloud yet", comment: "Caption of an image row whose file hasn't come to this device through iCloud (yet); the picture replaces it when it does")
        notSynced.font = .preferredFont(forTextStyle: .caption1)
        notSynced.adjustsFontForContentSizeCategory = true
        notSynced.textColor = .secondaryLabel
        notSynced.textAlignment = .center
        notSynced.numberOfLines = 2
        notSynced.adjustsFontSizeToFitWidth = true
        notSynced.minimumScaleFactor = 0.7
        notSynced.isHidden = true
        picture.addSubview(notSynced)
        highlightBg.layer.cornerRadius = 10
        highlightBg.layer.cornerCurve = .continuous
        highlightBg.isUserInteractionEnabled = false
        highlightBg.isHidden = true
        contentView.addSubview(highlightBg)
        contentView.addSubview(slot)
        contentView.addSubview(picture)
        quoteBar.backgroundColor = FlowieTheme.accent.withAlphaComponent(0.35)
        quoteBar.layer.cornerRadius = 1.5
        quoteBar.isUserInteractionEnabled = false
        quoteBar.isHidden = true
        contentView.addSubview(quoteBar)
        codeCard.backgroundColor = FlowieTheme.surface
        codeCard.layer.cornerRadius = 10
        codeCard.layer.cornerCurve = .continuous
        codeCard.layer.borderWidth = 1
        codeCard.layer.borderColor = FlowieTheme.stroke.cgColor
        codeCard.isUserInteractionEnabled = false
        codeCard.isHidden = true
        contentView.addSubview(codeCard)
        contentView.addSubview(textView)
        contentView.addSubview(note)
        summary.addAction(UIAction { [weak self] _ in self?.onUnfold?() }, for: .touchUpInside)
        contentView.addSubview(summary)
        marker.backgroundColor = FlowieTheme.accent
        marker.layer.cornerRadius = 1.5
        marker.isHidden = true
        contentView.addSubview(marker)
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: Self, _) in
            self.codeCard.layer.borderColor = FlowieTheme.stroke.cgColor
            self.picture.layer.borderColor = FlowieTheme.stroke.cgColor
        }
    }

    /// Point the row out as the one that opened the page beside, or highlight multi-selection.
    func setMarked(_ marked: Bool, selected: Bool = false) {
        marker.isHidden = !marked || selected
        marker.backgroundColor = FlowieTheme.accent
        contentView.backgroundColor = .clear
        if selected {
            highlightBg.isHidden = false
            highlightBg.backgroundColor = FlowieTheme.accentSoft.withAlphaComponent(0.65)
        } else if marked {
            highlightBg.isHidden = false
            highlightBg.backgroundColor = FlowieTheme.accentSoft
        } else {
            highlightBg.isHidden = true
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        if textView.isFirstResponder {
            textView.resignFirstResponder()
        }
    }

    func configure(row: RowView, metrics: RowMetrics, strong: Int, activeBranchMask: UInt32 = 0, hasLowerGuide: Bool = false, lowerGuideHighlighted: Bool = false, iCloud: Bool, selecting: Bool = false, selected: Bool = false) {
        self.iCloud = iCloud
        self.isSelectingRow = selecting
        let rowChanged = textView.rowID != row.id
        textView.rowID = row.id
        self.row = row
        self.metrics = metrics
        depth = Int(row.depth)
        quoteBar.isHidden = row.kind != "quote"
        quoteBar.backgroundColor = FlowieTheme.accent.withAlphaComponent(0.35)
        codeCard.isHidden = row.kind != "code"
        codeCard.backgroundColor = FlowieTheme.surface
        codeCard.layer.borderColor = FlowieTheme.stroke.cgColor
        let attributes = metrics.textAttributes(kind: row.kind, completed: row.completed)
        if textView.isFirstResponder {
            // Store the new preference even during an unfinished composition, so the
            // next safe restyle uses it without resetting marked text or the caret.
            textView.updateMathFontChoice(metrics.mathFontChoice)
            // Never under an unfinished composition (pinyin).
            if textView.markedTextRange == nil {
                if rowChanged || !textView.text.utf8.elementsEqual(row.text.utf8) {
                    let selection = textView.selectedRange
                    textView.show(row.text, code: row.kind == "code", look: look(of: row, metrics))
                    if !rowChanged {
                        let length = (row.text as NSString).length
                        textView.selectedRange = NSRange(location: min(selection.location, length), length: 0)
                    }
                } else if styled.map({ $0.kind != row.kind || $0.completed != row.completed || $0.metrics != metrics }) ?? true {
                    textView.restyle(code: row.kind == "code", look: look(of: row, metrics))
                }
                styled = (row.kind, row.completed, metrics)
            }
        } else {
            showRendered(resize: false)
        }
        if !textView.isFirstResponder { textView.typingAttributes = attributes }
        textView.alpha = 1

        let preview = row.note.split(separator: "\n", maxSplits: 1, omittingEmptySubsequences: true).first.map(String.init) ?? ""
        hasNote = !preview.isEmpty
        note.attributedText = hasNote
            ? RenderedText(preview, mathFont: metrics.mathFontChoice).attributed(
                base: [.font: metrics.noteFont, .foregroundColor: row.completed ? FlowieTheme.faint : FlowieTheme.muted],
                font: metrics.noteFont,
                completed: row.completed
            )
            : nil
        note.alpha = 1
        note.isHidden = !hasNote

        picture.alpha = row.completed ? 0.55 : 1
        configurePicture(row.image)

        summary.update(row: row, metrics: metrics, selecting: selecting)

        let topPad = metrics.topPad(for: row.kind)
        let firstLineOffset: CGFloat = row.kind == "code" ? Self.codeCardPad : 0
        let deep = depth > metrics.maxIndent
        slot.update(
            guides: (0..<metrics.shown(depth)).map { metrics.bulletX($0) },
            strong: strong,
            activeBranchMask: activeBranchMask,
            hasLowerGuide: hasLowerGuide,
            lowerGuideHighlighted: lowerGuideHighlighted,
            bulletX: metrics.bulletX(depth),
            bulletY: topPad + firstLineOffset + metrics.lineHeight(for: row.kind) / 2,
            metrics: metrics,
            kind: row.kind,
            ordinal: row.kind == "numbered" ? max(1, Int(row.number)) : nil,
            ring: row.collapsed && row.hasChildren,
            number: deep ? String(depth + 1) : nil,
            completed: row.completed,
            isMirror: row.isMirror,
            foldable: row.hasChildren,
            selecting: selecting,
            selected: selected
        )
        setNeedsLayout()
    }

    // MARK: VoiceOver

    // The row is one element: its text (and a line of its note), then its level, children,
    // folding and completion, with the row's actions. While it is edited its parts are elements
    // instead, so VoiceOver reads and edits the text view's text.

    override var isAccessibilityElement: Bool {
        get { !textView.isFirstResponder }
        set {}
    }

    override var accessibilityLabel: String? {
        get {
            var parts: [String] = []
            if row?.image != nil {
                parts.append(picture.accessibilityLabel ?? "")
            }
            let text = (rendered?.accessibleString ?? row?.text ?? "").trimmingCharacters(in: .whitespaces)
            if !text.isEmpty { parts.append(text) }
            if hasNote, let note = note.attributedText?.string, !note.isEmpty { parts.append(note) }
            return parts.joined(separator: ", ")
        }
        set {}
    }

    override var accessibilityValue: String? {
        get {
            let status = accessibilityStatus?()
            guard let waiting = picture.accessibilityValue else { return status }
            return [status, waiting].compactMap { $0 }.joined(separator: ", ")
        }
        set {}
    }

    override var accessibilityCustomActions: [UIAccessibilityCustomAction]? {
        get { accessibilityActions?() }
        set {}
    }

    /// Double-tap edits the row, the caret at the end of its text.
    override func accessibilityActivate() -> Bool {
        onTextTap?(.caret(rendered?.storedLength ?? (row?.text as NSString?)?.length ?? 0))
        return true
    }

    // MARK: Stored and rendered text

    private func look(of row: RowView, _ metrics: RowMetrics) -> BulletTextView.Look {
        BulletTextView.Look(base: metrics.textAttributes(kind: row.kind, completed: row.completed), font: metrics.font(for: row.kind), completed: row.completed, mathFontChoice: metrics.mathFontChoice)
    }

    /// The row is about to be edited: its text view takes the stored text, editable.
    private func showStored() {
        guard let row, let metrics else { return }
        textView.isEditable = true
        textView.isSelectable = true
        textTap.isEnabled = false
        guard !showsStored else { return }
        showsStored = true
        textView.show(row.text, code: row.kind == "code", look: look(of: row, metrics))
        styled = (row.kind, row.completed, metrics)
        resizeIfNeeded()
    }

    /// The row isn't edited (any more): its text shows rendered, read-only.
    func showRendered(resize: Bool = true) {
        guard let row, let metrics, !textView.isFirstResponder else { return }
        textView.isEditable = false
        textView.isSelectable = false
        textTap.isEnabled = true
        let containerWidth = bounds.width > 0 ? bounds.width : (window?.bounds.width ?? 390)
        let innerWidth = textLayoutWidth(totalWidth: containerWidth, kind: row.kind)
        let currentMathW = (rendered?.hasMathAttachment == true) ? Int(innerWidth.rounded()) : 0
        let current = renderedFor.map {
            $0.kind == row.kind && $0.completed == row.completed && $0.metrics == metrics
                && $0.mathWidth == currentMathW && $0.text.utf8.elementsEqual(row.text.utf8)
        }
        if showsStored || current != true {
            showsStored = false
            let text = RenderedText(row.text, code: row.kind == "code", mathFont: metrics.mathFontChoice)
            rendered = text
            let trackedMathW = text.hasMathAttachment ? Int(innerWidth.rounded()) : 0
            renderedFor = (row.text, row.kind, row.completed, metrics, trackedMathW)
            let attributes = metrics.textAttributes(kind: row.kind, completed: row.completed)
            let scale = traitCollection.displayScale > 0 ? traitCollection.displayScale : 3
            textView.attributedText = text.attributed(
                base: attributes,
                font: metrics.font(for: row.kind),
                completed: row.completed,
                scale: scale,
                maxWidth: innerWidth,
                inRow: true
            )
            if resize { resizeIfNeeded() }
        }
    }

    /// Stored and rendered text can wrap differently: the row is measured again.
    private func resizeIfNeeded() {
        if needsResize() {
            invalidateIntrinsicContentSize()
        }
    }

    @objc private func tappedText(_ recognizer: UITapGestureRecognizer) {
        guard let rendered, !textView.isFirstResponder else { return }
        let point = recognizer.location(in: textView)
        let start = textView.beginningOfDocument
        let shown = textView.closestPosition(to: point).map { textView.offset(from: start, to: $0) } ?? rendered.string.utf16.count
        for offset in [shown, shown - 1] {
            guard let piece = rendered.piece(at: offset) else { continue }
            let tap: TextTap?
            switch piece.run.kind {
            case .link(let address, let bullet): tap = bullet.map(TextTap.bullet) ?? RenderedText.webURL(address).map(TextTap.url)
            case .tag, .mention: tap = .search(piece.text)
            case .date: tap = .search("date:\(piece.text)")
            case .math(let display) where piece.math != nil:
                let delim = display ? 2 : 1
                let insideEnd = max(piece.stored.lowerBound + delim, piece.stored.upperBound - delim)
                tap = .caret(insideEnd)
            default: tap = nil
            }
            guard let tap, let from = textView.position(from: start, offset: piece.shown.lowerBound),
                  let to = textView.position(from: start, offset: piece.shown.upperBound),
                  let range = textView.textRange(from: from, to: to) else { continue }
            let rects = textView.selectionRects(for: range).map(\.rect).filter { !$0.isEmpty }
            let hit: Bool
            if rects.isEmpty {
                let first = textView.firstRect(for: range)
                hit = !first.isNull && !first.isEmpty && first.insetBy(dx: -2, dy: -2).contains(point)
            } else {
                hit = rects.contains { $0.insetBy(dx: -1, dy: -2).contains(point) }
            }
            if hit {
                onTextTap?(tap)
                return
            }
        }
        // Beside the end of the text: after any formatting it ends with, to type without it.
        let isPast = shown == rendered.string.utf16.count && point.x > textView.caretRect(for: textView.endOfDocument).maxX + 6
        onTextTap?(.caret(isPast ? rendered.storedLength : rendered.storedOffset(shown)))
    }

    @objc private func tappedNote() {
        if isSelectingRow {
            onSelectRow?()
            return
        }
        onNoteTap?()
    }

    @objc private func tappedPicture() {
        if isSelectingRow {
            onSelectRow?()
            return
        }
        if let picturePath { onImageTap?(picturePath) }
    }

    // MARK: Picture

    private func pictureSize(width: CGFloat) -> CGSize? {
        guard let image = row?.image, let metrics else { return nil }
        let textWidth = width - metrics.textX(depth) - metrics.trailing
        return Thumbnail.size(width: image.width, height: image.height, maxWidth: Double(max(16, textWidth)))
    }

    /// The picture's thumbnail, read off the main thread; until it is there (or when the file
    /// isn't on this device) a placeholder of the same size.
    private func configurePicture(_ image: ImageView?) {
        picture.isHidden = image == nil
        guard let image, let path = image.path, let size = pictureSize(width: bounds.width > 0 ? bounds.width : window?.bounds.width ?? 390) else {
            picturePath = nil
            picture.image = nil
            pictureMissing = false
            showPlaceholder()
            return
        }
        if picturePath != path {
            picture.image = nil
            pictureMissing = false
        }
        picturePath = path
        let isSVG = path.lowercased().hasSuffix(".svg")
        if isSVG {
            picture.contentMode = .scaleAspectFit
            picture.layer.cornerRadius = 8
            picture.layer.borderWidth = 1
            picture.layer.borderColor = FlowieTheme.stroke.cgColor
            picture.backgroundColor = SVGRenderer.needsAdaptiveSurface(atPath: path)
                ? FlowieTheme.svgAdaptiveSurface
                : FlowieTheme.surface
        } else {
            picture.contentMode = .scaleAspectFill
            picture.layer.cornerRadius = 6
            picture.layer.borderWidth = 0
            picture.backgroundColor = .secondarySystemFill
        }
        let scale = traitCollection.displayScale > 0 ? traitCollection.displayScale : 2
        let ready = Thumbnails.shared.image(at: path, size: size, scale: scale) { [weak self] loaded in
            guard let self, picturePath == path else { return }
            picture.image = loaded
            pictureMissing = loaded == nil && !FileManager.default.fileExists(atPath: path)
            showPlaceholder()
        }
        if let ready { picture.image = ready }
        showPlaceholder()
    }

    /// The placeholder while there is no picture, and why when the file is missing for iCloud.
    private func showPlaceholder() {
        placeholder.isHidden = picture.image != nil
        let waiting = picture.image == nil && pictureMissing && iCloud
        notSynced.isHidden = !waiting
        picture.accessibilityValue = waiting ? notSynced.text : nil
        setNeedsLayout()
    }

    // MARK: Layout

    private func textLayoutWidth(totalWidth: CGFloat, kind: String) -> CGFloat {
        guard let metrics else { return max(1, totalWidth) }
        let base = totalWidth - metrics.textX(depth) - metrics.trailing
        switch kind {
        case "quote":
            return max(1, base - Self.quoteTextIndent)
        case "code":
            return max(1, base - Self.codeCardPad * 2)
        default:
            return max(1, base - summaryRoom(totalWidth: totalWidth, kind: kind))
        }
    }

    /// The end of the first line taken by the row's summary (none on a card or a picture).
    private func summaryRoom(totalWidth: CGFloat, kind: String) -> CGFloat {
        guard let metrics, kind != "quote", kind != "code", row?.image == nil else { return 0 }
        return summary.room(in: totalWidth - metrics.textX(depth) - metrics.trailing, metrics: metrics)
    }

    private func textHeight(width: CGFloat) -> CGFloat {
        guard let metrics else { return 22 }
        let kind = row?.kind ?? "bullet"
        let fitted = textView.sizeThatFits(CGSize(width: max(1, width), height: .greatestFiniteMagnitude)).height
        return max(metrics.lineHeight(for: kind), ceil(fitted))
    }

    /// The picture's height and the gap below it (none without one).
    private func pictureBlock(width: CGFloat) -> CGFloat {
        pictureSize(width: width).map { $0.height + 4 } ?? 0
    }

    private func height(width: CGFloat) -> CGFloat {
        guard let metrics else { return 28 }
        let kind = row?.kind ?? "bullet"
        let topPad = metrics.topPad(for: kind)
        let innerTextWidth = textLayoutWidth(totalWidth: width, kind: kind)
        let textH = textHeight(width: innerTextWidth)
        let blockExtra: CGFloat = kind == "code" ? Self.codeCardPad * 2 : 0
        let noteExtra: CGFloat = hasNote ? (2 + metrics.noteLineHeight) : 0
        return topPad + pictureBlock(width: width) + textH + blockExtra + noteExtra + metrics.pad
    }

    /// Whether the text no longer fits its height (typing wrapped a line or unwrapped one).
    func needsResize() -> Bool {
        abs(height(width: bounds.width) - bounds.height) > 0.5
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard let metrics else { return }
        if !textView.isFirstResponder, rendered?.hasMathAttachment == true, bounds.width > 0 {
            showRendered(resize: false)
        }
        let kind = row?.kind ?? "bullet"
        let x = metrics.textX(depth)
        let fullWidth = max(0, bounds.width - x - metrics.trailing)
        var y = metrics.topPad(for: kind)
        if let size = pictureSize(width: bounds.width) {
            picture.frame = CGRect(x: x, y: y, width: size.width, height: size.height)
            placeholder.frame = picture.bounds
            if !notSynced.isHidden {
                // The icon a little above the middle, the caption below it.
                let inset = picture.bounds.insetBy(dx: 8, dy: 6)
                let caption = notSynced.sizeThatFits(CGSize(width: inset.width, height: .greatestFiniteMagnitude))
                let captionHeight = min(caption.height, max(0, inset.height / 2))
                placeholder.frame = CGRect(x: 0, y: 0, width: picture.bounds.width, height: picture.bounds.height - captionHeight - 6)
                notSynced.frame = CGRect(x: inset.minX, y: placeholder.frame.maxY, width: inset.width, height: captionHeight)
            }
            y += size.height + 4
        }
        let innerWidth = textLayoutWidth(totalWidth: bounds.width, kind: kind)
        let textH = textHeight(width: innerWidth)
        highlightBg.frame = contentView.bounds.insetBy(dx: 6, dy: 1)
        marker.frame = CGRect(x: 9, y: max(4, 5), width: 3, height: max(6, bounds.height - 10))
        slot.frame = CGRect(x: 0, y: 0, width: x, height: bounds.height)
        let noteGap: CGFloat = hasNote ? 2 : 0
        if kind == "quote" {
            quoteBar.frame = CGRect(x: x, y: y + 2, width: 3, height: max(4, textH - 4))
            textView.frame = CGRect(x: x + Self.quoteTextIndent, y: y, width: innerWidth, height: textH)
            note.frame = CGRect(x: x + Self.quoteTextIndent, y: y + textH + noteGap, width: innerWidth, height: hasNote ? metrics.noteLineHeight : 0)
        } else if kind == "code" {
            let cardHeight = textH + Self.codeCardPad * 2
            codeCard.frame = CGRect(x: x, y: y, width: fullWidth, height: cardHeight)
            textView.frame = CGRect(x: x + Self.codeCardPad, y: y + Self.codeCardPad, width: innerWidth, height: textH)
            let noteY = y + cardHeight + noteGap
            note.frame = CGRect(x: x, y: noteY, width: fullWidth, height: hasNote ? metrics.noteLineHeight : 0)
        } else {
            textView.frame = CGRect(x: x, y: y, width: innerWidth, height: textH)
            note.frame = CGRect(x: x, y: y + textH + noteGap, width: fullWidth, height: hasNote ? metrics.noteLineHeight : 0)
        }

        let room = summaryRoom(totalWidth: bounds.width, kind: kind)
        summary.isHidden = room == 0
        summary.frame = CGRect(x: bounds.width - metrics.trailing - room, y: y, width: room, height: metrics.lineHeight(for: kind))

        let firstLineOffset: CGFloat = kind == "code" ? Self.codeCardPad : 0
        var resolvedBulletY = metrics.topPad(for: kind) + firstLineOffset + metrics.lineHeight(for: kind) / 2
        if row?.text.contains("$") == true, let middle = textView.firstLineMiddle {
            resolvedBulletY = textView.frame.minY + middle
        } else if row?.image != nil {
            resolvedBulletY = y + firstLineOffset + metrics.lineHeight(for: kind) / 2
        }
        slot.setBulletY(resolvedBulletY)
    }

    override func preferredLayoutAttributesFitting(_ attributes: UICollectionViewLayoutAttributes) -> UICollectionViewLayoutAttributes {
        let fitted = super.preferredLayoutAttributesFitting(attributes)
        fitted.frame.size.height = height(width: attributes.size.width)
        return fitted
    }
}

/// A row's left part: the guide lines of its ancestors, and its bullet (a ring around it when
/// it is collapsed with children), or its depth number when the row is deeper than rows move
/// right. Tapping the bullet slot opens the row as a page; double-tapping it folds or unfolds a
/// row with children; holding it opens the row's menu.
final class SlotView: UIView, UIPointerInteractionDelegate {
    var onTap: (() -> Void)?
    /// Tapping while in multi-select mode toggles row selection.
    var onSelectTap: (() -> Void)?
    /// Tapping a `todo` checkbox toggles completion even in Reading Mode.
    var onToggleTodo: (() -> Void)?
    /// ⌘-clicking or ⌥-tapping the bullet opens the row in a new window (iPad).
    var onOpenWindow: (() -> Void)?
    /// Double-tapping the bullet of a row with children folds or unfolds it.
    var onDoubleTap: (() -> Void)?
    private let tap = UITapGestureRecognizer()
    private let doubleTap = UITapGestureRecognizer()
    private var guides: [CGFloat] = []
    private var strong = 0
    private var activeBranchMask: UInt32 = 0
    private var hasLowerGuide = false
    private var lowerGuideHighlighted = false
    private var bulletX: CGFloat = 0
    private var bulletY: CGFloat = 0
    private var metrics: RowMetrics?
    private var kind = "bullet"
    private var ordinal: Int?
    private var ring = false
    private var number: String?
    private var completed = false
    private var isMirror = false
    private var selecting = false
    private var selected = false

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = false
        contentMode = .redraw
        tap.addTarget(self, action: #selector(tapped))
        doubleTap.numberOfTapsRequired = 2
        doubleTap.addTarget(self, action: #selector(doubleTapped))
        // Rows without children have nothing to fold: their single tap doesn't wait.
        doubleTap.isEnabled = false
        tap.require(toFail: doubleTap)
        addGestureRecognizer(doubleTap)
        addGestureRecognizer(tap)
        isAccessibilityElement = true
        accessibilityTraits = .button
        accessibilityLabel = NSLocalizedString("Zoom In", comment: "Opens a bullet as the page, for VoiceOver")
        // iPad pointer: the bullet highlights under it, as a button does. A secondary
        // click opens the row's menu (the list's context menu), as on the desktop; one on
        // the text gets the text's own menu.
        addInteraction(UIPointerInteraction(delegate: self))
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: Self, _) in
            self.setNeedsDisplay()
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    func update(guides: [CGFloat], strong: Int, activeBranchMask: UInt32 = 0, hasLowerGuide: Bool = false, lowerGuideHighlighted: Bool = false, bulletX: CGFloat, bulletY: CGFloat, metrics: RowMetrics, kind: String = "bullet", ordinal: Int? = nil, ring: Bool, number: String?, completed: Bool, isMirror: Bool, foldable: Bool, selecting: Bool = false, selected: Bool = false) {
        doubleTap.isEnabled = foldable && !selecting
        self.guides = guides
        self.strong = strong
        self.activeBranchMask = activeBranchMask
        self.hasLowerGuide = hasLowerGuide
        self.lowerGuideHighlighted = lowerGuideHighlighted
        self.bulletX = bulletX
        self.bulletY = bulletY
        self.metrics = metrics
        self.kind = kind
        self.ordinal = ordinal
        self.ring = ring
        self.number = number
        self.completed = completed
        self.isMirror = isMirror
        self.selecting = selecting
        self.selected = selected
        if selecting {
            accessibilityLabel = selected
                ? NSLocalizedString("Selected", comment: "VoiceOver multi-select status")
                : NSLocalizedString("Not Selected", comment: "VoiceOver multi-select status")
        } else if kind == "todo" {
            accessibilityLabel = completed
                ? NSLocalizedString("Mark Not Completed", comment: "VoiceOver action: mark a completed bullet as not completed")
                : NSLocalizedString("Complete", comment: "Keyboard bar button")
        } else {
            accessibilityLabel = NSLocalizedString("Zoom In", comment: "Opens a bullet as the page, for VoiceOver")
        }
        setNeedsDisplay()
    }

    func setBulletY(_ y: CGFloat) {
        if abs(bulletY - y) > 0.25 {
            bulletY = y
            setNeedsDisplay()
        }
    }

    func setGuidesHighlight(strong: Int, activeBranchMask: UInt32, hasLowerGuide: Bool, lowerGuideHighlighted: Bool) {
        if strong != self.strong || activeBranchMask != self.activeBranchMask
            || hasLowerGuide != self.hasLowerGuide || lowerGuideHighlighted != self.lowerGuideHighlighted {
            self.strong = strong
            self.activeBranchMask = activeBranchMask
            self.hasLowerGuide = hasLowerGuide
            self.lowerGuideHighlighted = lowerGuideHighlighted
            setNeedsDisplay()
        }
    }

    /// The bullet slot, the whole row high (a little wider to the left, for fingers).
    private var tapArea: CGRect {
        guard let metrics else { return .zero }
        return CGRect(x: bulletX - metrics.slot / 2 - 8, y: 0, width: metrics.slot + 8, height: bounds.height)
    }

    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        tapArea.contains(point)
    }

    /// Whether a drag from `point` lifts the row by its bullet.
    func grabs(_ point: CGPoint) -> Bool {
        tapArea.contains(point)
    }

    @objc private func tapped() {
        if selecting {
            onSelectTap?()
        } else if PageActivity.opensWindows, !tap.modifierFlags.isDisjoint(with: [.command, .alternate]), let onOpenWindow {
            onOpenWindow()
        } else if kind == "todo", let onToggleTodo {
            onToggleTodo()
        } else {
            onTap?()
        }
    }

    func pointerInteraction(_ interaction: UIPointerInteraction, regionFor request: UIPointerRegionRequest, defaultRegion: UIPointerRegion) -> UIPointerRegion? {
        tapArea.contains(request.location) ? UIPointerRegion(rect: tapArea) : nil
    }

    func pointerInteraction(_ interaction: UIPointerInteraction, styleFor region: UIPointerRegion) -> UIPointerStyle? {
        guard let metrics else { return nil }
        // Round, around the bullet (wider for a number).
        let height = metrics.ring + 8
        var width = height
        if let number {
            let font = UIFont.monospacedDigitSystemFont(ofSize: metrics.noteFont.pointSize - 2, weight: .medium)
            width = max(height, (number as NSString).size(withAttributes: [.font: font]).width + 14)
        }
        let shape = UIBezierPath(roundedRect: CGRect(x: bulletX - width / 2, y: bulletY - height / 2, width: width, height: height), cornerRadius: height / 2)
        let parameters = UIPreviewParameters()
        parameters.visiblePath = shape
        return UIPointerStyle(effect: .highlight(UITargetedPreview(view: self, parameters: parameters)), shape: .path(shape))
    }

    @objc private func doubleTapped() {
        onDoubleTap?()
    }

    override func draw(_ rect: CGRect) {
        guard let metrics else { return }
        let lineWidth: CGFloat = 1.0
        for (i, x) in guides.enumerated() where abs(x - bulletX) > 0.5 {
            let isActiveBranch = i < 31 && (activeBranchMask & (1 << UInt32(i))) != 0
            let guideColor: UIColor
            if isActiveBranch || i < strong {
                guideColor = FlowieTheme.accent.withAlphaComponent(0.45)
            } else {
                guideColor = FlowieTheme.guide
            }
            guideColor.setFill()
            UIRectFill(CGRect(x: x - lineWidth / 2, y: 0, width: lineWidth, height: bounds.height))
        }
        if hasLowerGuide, !selecting {
            let lowerStart = bulletY + 10
            if bounds.maxY > lowerStart {
                let stemColor = lowerGuideHighlighted ? FlowieTheme.accent.withAlphaComponent(0.45) : FlowieTheme.guide
                stemColor.setFill()
                UIRectFill(CGRect(x: bulletX - lineWidth / 2, y: lowerStart, width: lineWidth, height: bounds.maxY - lowerStart))
            }
        }
        if selecting {
            let d = metrics.checkboxSize + 2
            let circleRect = CGRect(x: bulletX - d / 2, y: bulletY - d / 2, width: d, height: d)
            if selected {
                let circle = UIBezierPath(ovalIn: circleRect)
                FlowieTheme.accent.setFill()
                circle.fill()
                let scale = d / 18
                let check = UIBezierPath()
                check.move(to: CGPoint(x: bulletX - 4.0 * scale, y: bulletY + 0.2 * scale))
                check.addLine(to: CGPoint(x: bulletX - 1.1 * scale, y: bulletY + 3.2 * scale))
                check.addLine(to: CGPoint(x: bulletX + 4.2 * scale, y: bulletY - 2.8 * scale))
                check.lineWidth = max(1.6, 1.8 * scale)
                check.lineCapStyle = .round
                check.lineJoinStyle = .round
                FlowieTheme.onAccent.setStroke()
                check.stroke()
            } else {
                let strokeWidth: CGFloat = 1.5
                let inset = strokeWidth / 2
                let ringPath = UIBezierPath(ovalIn: circleRect.insetBy(dx: inset, dy: inset))
                ringPath.lineWidth = strokeWidth
                FlowieTheme.muted.setStroke()
                ringPath.stroke()
            }
            return
        }
        if kind == "todo" {
            let box = metrics.checkboxSize
            if ring {
                let haloSize = box + 3.5
                let haloRect = CGRect(x: bulletX - haloSize / 2, y: bulletY - haloSize / 2, width: haloSize, height: haloSize)
                let halo = UIBezierPath(roundedRect: haloRect, cornerRadius: metrics.checkboxRadius + 1.5)
                FlowieTheme.accentSoft.setFill()
                halo.fill()
                FlowieTheme.accent.withAlphaComponent(0.22).setStroke()
                halo.lineWidth = 1
                halo.stroke()
            }
            if completed {
                let boxRect = CGRect(x: bulletX - box / 2, y: bulletY - box / 2, width: box, height: box)
                let rounded = UIBezierPath(roundedRect: boxRect, cornerRadius: metrics.checkboxRadius)
                FlowieTheme.accent.setFill()
                rounded.fill()

                let scale = box / 16
                let check = UIBezierPath()
                check.move(to: CGPoint(x: bulletX - 3.8 * scale, y: bulletY + 0.2 * scale))
                check.addLine(to: CGPoint(x: bulletX - 1.0 * scale, y: bulletY + 3.0 * scale))
                check.addLine(to: CGPoint(x: bulletX + 4.0 * scale, y: bulletY - 2.6 * scale))
                check.lineWidth = max(1.6, 1.8 * scale)
                check.lineCapStyle = .round
                check.lineJoinStyle = .round
                FlowieTheme.onAccent.setStroke()
                check.stroke()
            } else {
                let strokeWidth: CGFloat = 1.5
                let inset = strokeWidth / 2
                let boxRect = CGRect(x: bulletX - box / 2 + inset, y: bulletY - box / 2 + inset, width: box - strokeWidth, height: box - strokeWidth)
                let rounded = UIBezierPath(roundedRect: boxRect, cornerRadius: max(2, metrics.checkboxRadius - inset / 2))
                rounded.lineWidth = strokeWidth
                (isMirror ? FlowieTheme.accent : FlowieTheme.muted).setStroke()
                rounded.stroke()
            }
            return
        }
        if let ordinal {
            let font = UIFont.monospacedDigitSystemFont(ofSize: metrics.font.pointSize * 0.86, weight: .medium)
            let fg = completed ? FlowieTheme.faint : FlowieTheme.muted
            let label = "\(ordinal)."
            let text = NSAttributedString(string: label, attributes: [.font: font, .foregroundColor: fg])
            let size = text.size()
            let textXEdge = bulletX + metrics.slot / 2
            let maxX = textXEdge - 5
            let drawX = max(2, maxX - size.width)
            if ring {
                let haloPad: CGFloat = 2.5
                let haloX = max(1, drawX - haloPad)
                let haloMaxX = min(textXEdge - 2, drawX + size.width + haloPad)
                let halo = UIBezierPath(
                    roundedRect: CGRect(x: haloX, y: bulletY - metrics.ring / 2, width: max(metrics.ring, haloMaxX - haloX), height: metrics.ring),
                    cornerRadius: metrics.ring / 2
                )
                FlowieTheme.accentSoft.setFill()
                halo.fill()
                FlowieTheme.accent.withAlphaComponent(0.22).setStroke()
                halo.lineWidth = 1
                halo.stroke()
            }
            text.draw(at: CGPoint(x: drawX, y: bulletY - size.height / 2))
            return
        }
        if let number {
            let font = UIFont.monospacedDigitSystemFont(ofSize: metrics.noteFont.pointSize - 2, weight: .medium)
            let fg = completed ? FlowieTheme.faint : FlowieTheme.muted
            let text = NSAttributedString(string: number, attributes: [.font: font, .foregroundColor: fg])
            let size = text.size()
            if ring {
                let d = max(metrics.ring, size.width + 6)
                let halo = UIBezierPath(ovalIn: CGRect(x: bulletX - d / 2, y: bulletY - metrics.ring / 2, width: d, height: metrics.ring))
                FlowieTheme.accentSoft.setFill()
                halo.fill()
                FlowieTheme.accent.withAlphaComponent(0.22).setStroke()
                halo.lineWidth = 1
                halo.stroke()
            }
            text.draw(at: CGPoint(x: bulletX - size.width / 2, y: bulletY - size.height / 2))
            return
        }
        if kind == "paragraph" || kind == "quote" {
            if ring {
                let r = metrics.ring / 2
                let halo = UIBezierPath(ovalIn: CGRect(x: bulletX - r, y: bulletY - r, width: 2 * r, height: 2 * r))
                FlowieTheme.accentSoft.setFill()
                halo.fill()
                FlowieTheme.accent.withAlphaComponent(0.22).setStroke()
                halo.lineWidth = 1
                halo.stroke()
                if !isMirror {
                    FlowieTheme.muted.setFill()
                    let dotR = max(2, metrics.bullet * 0.35)
                    UIBezierPath(ovalIn: CGRect(x: bulletX - dotR, y: bulletY - dotR, width: 2 * dotR, height: 2 * dotR)).fill()
                }
            }
            if isMirror {
                let strokeWidth: CGFloat = 1.5
                let d = max(2, metrics.completedRing - strokeWidth)
                let mirrorRing = UIBezierPath(ovalIn: CGRect(x: bulletX - d / 2, y: bulletY - d / 2, width: d, height: d))
                FlowieTheme.accentSoft.setFill()
                mirrorRing.fill()
                mirrorRing.lineWidth = strokeWidth
                FlowieTheme.accent.setStroke()
                mirrorRing.stroke()
            }
            return
        }
        let bulletDiameter = metrics.bulletSize(for: kind)
        if ring {
            let r = max(metrics.ring / 2, bulletDiameter / 2 + 4)
            let halo = UIBezierPath(ovalIn: CGRect(x: bulletX - r, y: bulletY - r, width: 2 * r, height: 2 * r))
            FlowieTheme.accentSoft.setFill()
            halo.fill()
            FlowieTheme.accent.withAlphaComponent(0.22).setStroke()
            halo.lineWidth = 1
            halo.stroke()
        }
        if completed {
            let strokeWidth: CGFloat = 1.5
            let d = max(2, metrics.completedRing - strokeWidth)
            let hollow = UIBezierPath(ovalIn: CGRect(x: bulletX - d / 2, y: bulletY - d / 2, width: d, height: d))
            hollow.lineWidth = strokeWidth
            FlowieTheme.faint.setStroke()
            hollow.stroke()
        } else if isMirror {
            let strokeWidth: CGFloat = 1.5
            let d = max(2, metrics.completedRing - strokeWidth)
            let mirrorRing = UIBezierPath(ovalIn: CGRect(x: bulletX - d / 2, y: bulletY - d / 2, width: d, height: d))
            FlowieTheme.accentSoft.setFill()
            mirrorRing.fill()
            mirrorRing.lineWidth = strokeWidth
            FlowieTheme.accent.setStroke()
            mirrorRing.stroke()
        } else {
            FlowieTheme.text.withAlphaComponent(0.76).setFill()
            let r = bulletDiameter / 2
            UIBezierPath(ovalIn: CGRect(x: bulletX - r, y: bulletY - r, width: 2 * r, height: 2 * r)).fill()
        }
    }
}

/// A row's UITextView: it reports Backspace with the caret at the start (UIKit doesn't ask
/// `shouldChangeTextIn` there), and says when it is about to be edited, so its row swaps the
/// rendered text for the stored one first.
final class BulletTextView: UITextView {
    var rowID: String?
    var onBackspaceAtStart: (() -> Void)?
    /// The system's Bold and Italic (⌘B, ⌘I, the iPad's Format menu): the desktop's markup.
    var onFormat: ((TextFormat) -> Void)?
    var willEdit: (() -> Void)?
    /// Reading mode: the text view never takes the caret.
    var isReadOnly: (() -> Bool)?
    /// VoiceOver activated the row while it wasn't edited.
    var onActivate: (() -> Void)?
    /// The page's undo manager: ⌘Z, shake and the shortcuts bar undo outline steps.
    weak var pageUndo: UndoManager?
    /// While edited, VoiceOver reads the text as the value, the row's status as the hint, and
    /// offers the row's actions (`RowCell`).
    var accessibilityStatus: (() -> String?)?
    var accessibilityActions: (() -> [UIAccessibilityCustomAction])?

    override var accessibilityHint: String? {
        get { accessibilityStatus?() }
        set {}
    }

    override var accessibilityCustomActions: [UIAccessibilityCustomAction]? {
        get { accessibilityActions?() }
        set {}
    }

    override var undoManager: UndoManager? { pageUndo ?? super.undoManager }

    override var canBecomeFirstResponder: Bool {
        isReadOnly?() == true && !isFirstResponder ? false : super.canBecomeFirstResponder
    }

    @discardableResult override func becomeFirstResponder() -> Bool {
        if !isFirstResponder {
            guard isReadOnly?() != true else { return false }
            willEdit?()
        }
        return super.becomeFirstResponder()
    }

    override func accessibilityActivate() -> Bool {
        guard !isFirstResponder, let onActivate else { return super.accessibilityActivate() }
        onActivate()
        return true
    }

    override func toggleBoldface(_ sender: Any?) {
        onFormat?(.bold)
    }

    override func toggleItalics(_ sender: Any?) {
        onFormat?(.italic)
    }

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if action == #selector(toggleBoldface(_:)) || action == #selector(toggleItalics(_:)) {
            return isEditable && isFirstResponder && onFormat != nil
        }
        // Underline has no markup.
        if action == #selector(toggleUnderline(_:)) {
            return false
        }
        return super.canPerformAction(action, withSender: sender)
    }

    override func deleteBackward() {
        guard markedTextRange == nil, selectedRange.length == 0 else {
            super.deleteBackward()
            return
        }
        guard let before = syntax.before(selectedRange.location, in: text ?? "") else {
            onBackspaceAtStart?()
            return
        }
        // Hidden syntax before the caret isn't what Backspace is for: the character shown is.
        let isPast = NSMaxRange(before) != selectedRange.location
        if !replaceRich(before, with: "", always: isPast) {
            super.deleteBackward()
        }
    }

    // MARK: Hidden markup

    /// How the text looks before its markup.
    struct Look {
        var base: [NSAttributedString.Key: Any]
        var font: UIFont
        var completed: Bool
        var mathFontChoice: MathFontChoice = .classic
    }

    /// Record the preference without touching text storage; a marked (IME) composition
    /// is restyled only once its next normal text/caret change can safely do so.
    func updateMathFontChoice(_ choice: MathFontChoice) {
        look?.mathFontChoice = choice
    }

    /// Syntax came into sight or left it, which can wrap the text differently.
    var onReveal: (() -> Void)?
    /// The caret came to rest where a finger tapped, while the text was being edited.
    var onTap: ((Int, CGPoint) -> Void)?

    /// The syntax of a text with the caret somewhere. UIKit moves the selection before it says
    /// that the text changed, so it is found again whenever the text is another one.
    private var found = (text: "", markup: EditedMarkup(runs: [], hidden: [], shown: [], formulas: []), syntax: HiddenMarkup())
    private(set) var syntax: HiddenMarkup {
        get {
            if !found.text.utf8.elementsEqual((text ?? "").utf8) { find() }
            return found.syntax
        }
        set { found.syntax = newValue }
    }
    /// Where the caret last rested: the syntax it touches is in sight (`editedMarkup`). A
    /// selection leaves it, so nothing moves while one grows.
    private var restingCaret: Int?
    private var isCode = false
    private var look: Look?
    private var isLeavingHidden = false
    private var isFloatingCursor = false

    private var openAt: UInt32? { restingCaret.map { UInt32(min($0, (text as NSString?)?.length ?? 0)) } }

    private func find() {
        let stored = text ?? ""
        let markup = isCode
            ? EditedMarkup(runs: [], hidden: [], shown: [], formulas: [])
            : editedMarkup(text: stored, caret: openAt)
        found = (stored, markup, HiddenMarkup(markup))
    }

    /// Whether keys do here just what a plain text view does with them.
    private var isPlain: Bool {
        syntax.isEmpty && (isCode || !(text ?? "").contains { $0 == "$" || $0 == "`" })
    }

    /// TextKit 1, whose layout manager can leave glyphs out; at rest too, so a row lays its text
    /// out the same way before and while it is edited.
    static func make() -> BulletTextView {
        let storage = NSTextStorage()
        let layout = RowLayoutManager()
        storage.addLayoutManager(layout)
        let container = NSTextContainer(size: CGSize(width: 0, height: CGFloat.greatestFiniteMagnitude))
        container.widthTracksTextView = true
        layout.addTextContainer(container)
        return BulletTextView(frame: .zero, textContainer: container)
    }

    private func styled(_ look: Look) -> NSAttributedString {
        let width = textContainer.size.width
        return RenderedText.editable(text ?? "", markup: found.markup, base: look.base, font: look.font, completed: look.completed,
                                     scale: traitCollection.displayScale > 0 ? traitCollection.displayScale : 3,
                                     maxWidth: width > 0 && width < 10_000 ? width : nil,
                                     mathFont: look.mathFontChoice)
    }

    /// Take stored text to edit.
    func show(_ stored: String, code: Bool, look: Look) {
        isCode = code
        self.look = look
        restingCaret = nil
        attributedText = NSAttributedString(string: stored, attributes: look.base)
        restyle(code: code, look: look)
        typingAttributes = look.base
    }

    /// The text changed, or the caret: its markup looks as it now is. Not while text is being
    /// composed.
    func restyle(code: Bool, look: Look? = nil) {
        guard markedTextRange == nil, let look = look ?? self.look else { return }
        self.look = look
        isCode = code
        if isFirstResponder, selectedRange.length == 0 { restingCaret = selectedRange.location }
        find()
        let styled = styled(look)
        guard !textStorage.isEqual(to: styled) else { return }
        let selection = selectedRange
        textStorage.beginEditing()
        styled.enumerateAttributes(in: NSRange(location: 0, length: styled.length)) { attributes, range, _ in
            textStorage.setAttributes(attributes, range: range)
        }
        textStorage.endEditing()
        // The caret and the drawn formulas follow a line that got taller.
        setNeedsDisplay()
        if selectedRange != selection { selectedRange = selection }
    }

    /// The caret or the selection moved: keep it out of hidden syntax, and show the syntax it
    /// came to rest at.
    func caretMoved() {
        leaveHidden()
        guard isFirstResponder, markedTextRange == nil, selectedRange.length == 0,
              found.text.utf8.elementsEqual((text ?? "").utf8), restingCaret != selectedRange.location else { return }
        NSObject.cancelPreviousPerformRequests(withTarget: self, selector: #selector(caretRested), object: nil)
        if isCaretHeld {
            // Nothing moves under the finger.
            perform(#selector(caretRested), with: nil, afterDelay: 0.05)
        } else {
            caretRested()
        }
    }

    /// A finger is moving the caret: with the loupe, or on the keyboard as on a trackpad.
    private var isCaretHeld: Bool {
        isFloatingCursor || (gestureRecognizers ?? []).contains { !($0 is UITapGestureRecognizer) && [.began, .changed].contains($0.state) }
    }

    @objc private func caretRested() {
        guard isFirstResponder, markedTextRange == nil, selectedRange.length == 0 else { return }
        guard !isCaretHeld else {
            perform(#selector(caretRested), with: nil, afterDelay: 0.05)
            return
        }
        let before = syntax
        restingCaret = selectedRange.location
        find()
        guard found.syntax != before else { return }
        restyle(code: isCode)
        onReveal?()
    }

    override func beginFloatingCursor(at point: CGPoint) {
        isFloatingCursor = true
        super.beginFloatingCursor(at: point)
    }

    override func endFloatingCursor() {
        super.endFloatingCursor()
        isFloatingCursor = false
    }

    /// An edit UIKit is about to make, made here when syntax is in its way.
    func takesEdit(_ range: NSRange, with new: String) -> Bool {
        guard markedTextRange == nil, !isCode else { return false }
        let caret = selectedRange
        if new == "$", range.length == 0, range == caret, press(.dollar) { return true }
        guard !isPlain else { return false }
        if new.isEmpty, caret.length == 0, range.length > 0 {
            let stored = (text ?? "") as NSString
            // Backspace asks here first, then calls `deleteBackward`, which knows what to take.
            if NSMaxRange(range) == caret.location, range == stored.rangeOfComposedCharacterSequence(at: caret.location - 1) {
                return false
            }
            if range.location == caret.location, syntax.skippingRight(caret.location) != caret.location {
                if let after = syntax.after(caret.location, in: stored as String) {
                    replaceRich(after, with: "", always: true)
                }
                return true
            }
        }
        return replaceRich(range, with: new)
    }

    /// Replace `range` as the desktop does (`replaceText`). False when that is only what the text
    /// view does by itself, which then keeps the keyboard's own state (unless `always`).
    @discardableResult
    func replaceRich(_ range: NSRange, with new: String, always: Bool = false) -> Bool {
        guard markedTextRange == nil, !isPlain else { return false }
        let stored = (text ?? "") as NSString
        guard NSMaxRange(range) <= stored.length else { return false }
        let out = replaceText(text: stored as String, start: UInt32(range.location), end: UInt32(NSMaxRange(range)), new: new, code: isCode, caret: openAt)
        let plain = stored.replacingCharacters(in: range, with: new)
        if !always, out.text == plain { return false }
        write(out.text, selecting: NSRange(location: Int(out.end), length: 0))
        return true
    }

    /// Put `new` in the place of the whole text, as an edit.
    func write(_ new: String, selecting selection: NSRange) {
        inputDelegate?.textWillChange(self)
        textStorage.replaceCharacters(in: NSRange(location: 0, length: textStorage.length), with: NSAttributedString(string: new, attributes: look?.base ?? typingAttributes))
        // Before the selection moves: UIKit tells that at once, and the text has to look right.
        restingCaret = selection.length == 0 ? selection.location : restingCaret
        selectedRange = selection
        restyle(code: isCode)
        inputDelegate?.textDidChange(self)
        delegate?.textViewDidChange?(self)
    }

    /// A key with a meaning of its own inside a formula (`formulaKey`); false when it has none here.
    @discardableResult
    func press(_ key: FormulaKey, oneLine: Bool = false) -> Bool {
        guard markedTextRange == nil, !isCode else { return false }
        let stored = text ?? ""
        let range = selectedRange
        guard let out = formulaKey(text: stored, start: UInt32(range.location), end: UInt32(NSMaxRange(range)), key: key, oneLine: oneLine) else { return false }
        let caret = NSRange(location: Int(out.start), length: 0)
        if out.text == stored {
            selectedRange = caret
        } else {
            write(out.text, selecting: caret)
        }
        return true
    }

    /// Keep the caret and the ends of the selection out of the middle of hidden syntax.
    private func leaveHidden() {
        guard !syntax.isEmpty, !isLeavingHidden, markedTextRange == nil else { return }
        let range = selectedRange
        let isCaret = range.length == 0
        let start = syntax.snapped(range.location, isCaret: isCaret), end = isCaret ? start : syntax.snapped(NSMaxRange(range), isCaret: false)
        guard start != range.location || end != NSMaxRange(range) else { return }
        isLeavingHidden = true
        selectedRange = NSRange(location: start, length: max(0, end - start))
        isLeavingHidden = false
    }

    /// What is typed next to syntax or a formula looks like text.
    private func showTyping() {
        let own: [NSAttributedString.Key] = [.flowieHidden, .flowieFormula, .flowieResult]
        guard own.contains(where: { typingAttributes[$0] != nil }) else { return }
        typingAttributes = look?.base ?? typingAttributes.filter { !own.contains($0.key) }
    }

    override func insertText(_ text: String) {
        showTyping()
        super.insertText(text)
    }

    override func setMarkedText(_ markedText: String?, selectedRange: NSRange) {
        // Composing over a selection replaces it without asking the delegate.
        if markedTextRange == nil, self.selectedRange.length > 0 {
            replaceRich(self.selectedRange, with: "")
        }
        showTyping()
        super.setMarkedText(markedText, selectedRange: selectedRange)
    }

    override func copy(_ sender: Any?) {
        guard !isPlain, selectedRange.length > 0 else { return super.copy(sender) }
        UIPasteboard.general.string = copyText(text: text ?? "", start: UInt32(selectedRange.location), end: UInt32(NSMaxRange(selectedRange)), code: isCode, caret: openAt)
    }

    override func cut(_ sender: Any?) {
        guard !isPlain, selectedRange.length > 0 else { return super.cut(sender) }
        copy(sender)
        replaceRich(selectedRange, with: "", always: true)
    }

    // The arrow keys: the system's would stop at each hidden character.
    override var keyCommands: [UIKeyCommand]? {
        let own = super.keyCommands ?? []
        guard isFirstResponder, markedTextRange == nil, !syntax.isEmpty, selectedRange.length == 0 else { return own }
        return own + [
            (UIKeyCommand.inputLeftArrow, #selector(caretLeft)),
            (UIKeyCommand.inputRightArrow, #selector(caretRight)),
        ].map { input, action in
            let command = UIKeyCommand(input: input, modifierFlags: [], action: action)
            command.wantsPriorityOverSystemBehavior = true
            return command
        }
    }

    @objc private func caretLeft() {
        guard let left = syntax.left(of: selectedRange.location, in: text ?? "") else { return }
        selectedRange = NSRange(location: left, length: 0)
    }

    @objc private func caretRight() {
        selectedRange = NSRange(location: syntax.right(of: selectedRange.location, in: text ?? ""), length: 0)
    }

    // MARK: Lines a formula made taller

    private var rowLayout: RowLayoutManager? { layoutManager as? RowLayoutManager }

    /// The caret is as tall as the text, not as the line.
    override func caretRect(for position: UITextPosition) -> CGRect {
        var rect = super.caretRect(for: position)
        guard let rowLayout, let font = look?.font, textStorage.length > 0, rect.height > font.lineHeight * 1.6 else { return rect }
        let at = offset(from: beginningOfDocument, to: position)
        let glyph = rowLayout.glyphIndexForCharacter(at: min(at, textStorage.length - 1))
        rect.origin.y = textContainerInset.top + rowLayout.baseline(ofGlyph: glyph) - font.ascender
        rect.size.height = font.lineHeight
        return rect
    }

    /// The middle of the first line's text, wherever a tall formula moved it.
    var firstLineMiddle: CGFloat? {
        guard let rowLayout, textStorage.length > 0, let font = textStorage.attribute(.font, at: 0, effectiveRange: nil) as? UIFont else { return nil }
        rowLayout.ensureLayout(for: textContainer)
        return textContainerInset.top + rowLayout.baseline(ofGlyph: 0) - (font.ascender + font.descender) / 2
    }

    /// Where the text at `offset` is, for a card that belongs to it: its left edge, and the whole
    /// text above and below unless that is far from its line.
    func cardAnchor(at offset: Int) -> CGRect? {
        guard let position = position(from: beginningOfDocument, offset: min(offset, textStorage.length)) else { return nil }
        let caret = caretRect(for: position)
        let far = caret.height * 2.5
        let top = caret.minY > far ? caret.minY : 0
        let bottom = bounds.height - caret.maxY > far ? caret.maxY : bounds.height
        return CGRect(x: caret.minX, y: top, width: 0, height: bottom - top)
    }

    /// Whether `point` is on the text in `range`, not beside it.
    func covers(_ range: NSRange, _ point: CGPoint) -> Bool {
        guard let from = position(from: beginningOfDocument, offset: range.location),
              let to = position(from: from, offset: range.length), let range = textRange(from: from, to: to) else { return false }
        return selectionRects(for: range).contains { !$0.rect.isEmpty && $0.rect.insetBy(dx: -2, dy: -2).contains(point) }
    }

    /// Taps while the text is edited, beside UIKit's own that place the caret.
    func watchTaps() {
        let tap = UITapGestureRecognizer(target: self, action: #selector(tapped(_:)))
        tap.cancelsTouchesInView = false
        tap.delegate = tapWatcher
        addGestureRecognizer(tap)
    }

    private let tapWatcher = SimultaneousTap()

    @objc private func tapped(_ tap: UITapGestureRecognizer) {
        let point = tap.location(in: self)
        guard isFirstResponder, let position = closestPosition(to: point) else { return }
        let offset = offset(from: beginningOfDocument, to: position)
        // UIKit places the caret first.
        DispatchQueue.main.async { [weak self] in
            guard let self, isFirstResponder, selectedRange.length == 0 else { return }
            onTap?(offset, point)
        }
    }
}

private final class SimultaneousTap: NSObject, UIGestureRecognizerDelegate {
    func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
}

/// Undo for the rows' text views and the system's undo gestures: steps are the outline's
/// (`PageModel.undo`, coalesced in Rust: typing in a bullet is one step), so the text view's
/// own undo stack is never used. What UIKit registers here stays unused (one group at most).
final class PageUndoManager: UndoManager {
    private weak var page: PageModel?

    init(page: PageModel) {
        self.page = page
        super.init()
        levelsOfUndo = 1
    }

    override var canUndo: Bool { MainActor.assumeIsolated { page.map { !$0.isReadOnly && $0.store.outline.canUndo() } ?? false } }
    override var canRedo: Bool { MainActor.assumeIsolated { page.map { !$0.isReadOnly && $0.store.outline.canRedo() } ?? false } }
    override var undoActionName: String { "" }
    override var redoActionName: String { "" }
    override var undoMenuItemTitle: String { NSLocalizedString("Undo", comment: "Keyboard bar button; hold to redo") }

    override func undo() {
        MainActor.assumeIsolated { page?.undo() }
        NotificationCenter.default.post(name: .NSUndoManagerDidUndoChange, object: self)
    }

    override func redo() {
        MainActor.assumeIsolated { page?.redo() }
        NotificationCenter.default.post(name: .NSUndoManagerDidRedoChange, object: self)
    }

    override func undoNestedGroup() { undo() }
}

// MARK: - Scrolling Outline Page Header

final class PageHeaderView: UIView, UITextViewDelegate {
    struct StripItem: Equatable {
        let page: PageRef
        let title: String
        let isStarred: Bool
        let childCount: Int
        let preview: String
    }

    var onOpenPage: ((PageRef) -> Void)?
    var onCommitTitle: ((String) -> Void)?
    var onReturnFromTitle: (() -> Void)?
    var onTapNote: (() -> Void)?
    var onHeightChange: (() -> Void)?
    var onBeginEditingTitle: (() -> Void)?
    var onEndEditingTitle: (() -> Void)?
    var horizontalInset: CGFloat = 0

    private let journalTitleLabel = UILabel()
    private let journalSubtitleLabel = UILabel()

    private let bulletDot = UIView()
    private let bulletTitleView = BulletTextView.make()
    private let bulletTitleTap = UITapGestureRecognizer()

    private let noteLabel = UILabel()

    private let stripHeaderLabel = UILabel()
    private let stripScroll = UIScrollView()

    private var kind: PageKind = .home
    private var headerMetrics: RowMetrics?
    private var rawBulletTitle = ""
    private var rawNote = ""
    private var readOnly = false
    private var stripItems: [StripItem] = []

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear

        journalTitleLabel.numberOfLines = 0
        journalTitleLabel.textColor = FlowieTheme.text
        journalTitleLabel.accessibilityTraits = .header
        addSubview(journalTitleLabel)

        journalSubtitleLabel.numberOfLines = 1
        journalSubtitleLabel.textColor = FlowieTheme.muted
        addSubview(journalSubtitleLabel)

        bulletDot.backgroundColor = FlowieTheme.accent
        bulletDot.isUserInteractionEnabled = false
        addSubview(bulletDot)

        bulletTitleView.isScrollEnabled = false
        bulletTitleView.scrollsToTop = false
        bulletTitleView.backgroundColor = .clear
        bulletTitleView.textContainerInset = .zero
        bulletTitleView.textContainer.lineFragmentPadding = 0
        bulletTitleView.smartQuotesType = .no
        bulletTitleView.smartDashesType = .no
        bulletTitleView.smartInsertDeleteType = .no
        bulletTitleView.isEditable = false
        bulletTitleView.isSelectable = false
        bulletTitleView.delegate = self
        bulletTitleView.accessibilityTraits = .header
        bulletTitleTap.addTarget(self, action: #selector(tappedBulletTitle))
        bulletTitleView.addGestureRecognizer(bulletTitleTap)
        addSubview(bulletTitleView)

        noteLabel.numberOfLines = 2
        noteLabel.lineBreakMode = .byTruncatingTail
        noteLabel.textColor = FlowieTheme.muted
        noteLabel.isUserInteractionEnabled = true
        noteLabel.accessibilityTraits = .button
        noteLabel.addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(tappedNote)))
        addSubview(noteLabel)

        stripHeaderLabel.textColor = FlowieTheme.muted
        stripHeaderLabel.text = NSLocalizedString("Starred · Recent", comment: "Home page top card strip heading")
        addSubview(stripHeaderLabel)

        stripScroll.showsHorizontalScrollIndicator = false
        stripScroll.showsVerticalScrollIndicator = false
        stripScroll.alwaysBounceHorizontal = true
        stripScroll.alwaysBounceVertical = false
        stripScroll.clipsToBounds = false
        addSubview(stripScroll)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    private func journalFonts(traits: UITraitCollection) -> (title: UIFont, subtitle: UIFont) {
        let largeMetrics = UIFontMetrics(forTextStyle: .largeTitle)
        let titleFont = largeMetrics.scaledFont(for: FlowieTheme.headingFont(ofSize: 31), compatibleWith: traits)
        let subMetrics = UIFontMetrics(forTextStyle: .footnote)
        let subFont = subMetrics.scaledFont(for: .monospacedDigitSystemFont(ofSize: 13, weight: .regular), compatibleWith: traits)
        return (titleFont, subFont)
    }

    private func bulletFonts(traits: UITraitCollection) -> (title: UIFont, lineHeight: CGFloat, dot: CGFloat, note: UIFont) {
        let titleMetrics = UIFontMetrics(forTextStyle: .title1)
        let titleFont = titleMetrics.scaledFont(for: FlowieTheme.headingFont(ofSize: 28), compatibleWith: traits)
        let lineHeight = ceil(titleMetrics.scaledValue(for: 34, compatibleWith: traits))
        let dot = ceil(titleMetrics.scaledValue(for: 11, compatibleWith: traits))
        let noteFont = UIFontMetrics(forTextStyle: .subheadline).scaledFont(for: .italicSystemFont(ofSize: 14), compatibleWith: traits)
        return (titleFont, lineHeight, dot, noteFont)
    }

    private func bulletTitleAttributes(traits: UITraitCollection) -> [NSAttributedString.Key: Any] {
        let (font, lineHeight, _, _) = bulletFonts(traits: traits)
        let paragraph = NSMutableParagraphStyle()
        paragraph.minimumLineHeight = lineHeight
        return [
            .font: font,
            .paragraphStyle: paragraph,
            .foregroundColor: FlowieTheme.text,
            .baselineOffset: max(0, (lineHeight - font.lineHeight) / 2),
        ]
    }

    func configure(page: PageModel, metrics: RowMetrics, traits: UITraitCollection) {
        self.kind = page.kind
        let fontChanged = headerMetrics?.mathFontChoice != metrics.mathFontChoice
        self.headerMetrics = metrics
        self.readOnly = page.isReadOnly
        let store = page.store

        journalTitleLabel.textColor = FlowieTheme.text
        journalSubtitleLabel.textColor = FlowieTheme.muted
        bulletDot.backgroundColor = FlowieTheme.accent
        noteLabel.textColor = FlowieTheme.muted
        stripHeaderLabel.textColor = FlowieTheme.muted

        journalTitleLabel.isHidden = true
        journalSubtitleLabel.isHidden = true
        bulletDot.isHidden = true
        bulletTitleView.isHidden = true
        noteLabel.isHidden = true
        stripHeaderLabel.isHidden = true
        stripScroll.isHidden = true

        switch page.kind {
        case .day(let day):
            isHidden = false
            let (titleFont, subFont) = journalFonts(traits: traits)
            journalTitleLabel.font = titleFont
            journalTitleLabel.text = DayNames.journalHeadline(day)
            journalTitleLabel.isHidden = false

            journalSubtitleLabel.font = subFont
            journalSubtitleLabel.text = DayNames.journalSubtitle(day)
            journalSubtitleLabel.isHidden = false

            rawNote = page.rootRow?.note ?? ""
            configureNotePreview(traits: traits)

        case .bullet:
            isHidden = false
            let (_, _, dotSize, _) = bulletFonts(traits: traits)
            bulletDot.layer.cornerRadius = dotSize / 2
            bulletDot.isHidden = false
            bulletTitleView.isHidden = false

            let nextRaw = page.rootRow?.text ?? page.info?.text ?? ""
            rawBulletTitle = nextRaw
            if !bulletTitleView.isFirstResponder {
                applyRenderedBulletTitle(traits: traits)
            } else if fontChanged {
                bulletTitleView.updateMathFontChoice(metrics.mathFontChoice)
                bulletTitleView.restyle(code: false)
            }
            rawNote = page.rootRow?.note ?? ""
            configureNotePreview(traits: traits)

        case .home:
            let items = Self.buildStripItems(store: store)
            stripItems = items
            if items.isEmpty {
                isHidden = true
            } else {
                isHidden = false
                stripHeaderLabel.font = UIFontMetrics(forTextStyle: .footnote).scaledFont(for: .systemFont(ofSize: 13, weight: .semibold), compatibleWith: traits)
                stripHeaderLabel.isHidden = false
                stripScroll.isHidden = false
                rebuildStripCards()
            }
        }
        setNeedsLayout()
    }

    private func configureNotePreview(traits: UITraitCollection) {
        let trimmed = rawNote.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            noteLabel.isHidden = true
            noteLabel.attributedText = nil
            return
        }
        let (_, _, _, noteFont) = bulletFonts(traits: traits)
        noteLabel.attributedText = RenderedText(trimmed, mathFont: headerMetrics?.mathFontChoice ?? .classic).attributed(
            base: [.font: noteFont, .foregroundColor: FlowieTheme.muted],
            font: noteFont,
            completed: false
        )
        noteLabel.isHidden = false
    }

    private func applyRenderedBulletTitle(traits: UITraitCollection) {
        bulletTitleView.isEditable = false
        bulletTitleView.isSelectable = false
        bulletTitleTap.isEnabled = !readOnly
        let attrs = bulletTitleAttributes(traits: traits)
        if rawBulletTitle.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            var untitledAttrs = attrs
            untitledAttrs[.foregroundColor] = FlowieTheme.faint
            bulletTitleView.attributedText = NSAttributedString(
                string: NSLocalizedString("Untitled", comment: "Title of a page whose bullet has no text"),
                attributes: untitledAttrs
            )
        } else {
            let (font, _, _, _) = bulletFonts(traits: traits)
            let scale = traits.displayScale > 0 ? traits.displayScale : 3
            bulletTitleView.attributedText = RenderedText(rawBulletTitle, mathFont: headerMetrics?.mathFontChoice ?? .classic).attributed(
                base: attrs,
                font: font,
                completed: false,
                scale: scale,
                inRow: true
            )
        }
    }

    @objc private func tappedBulletTitle() {
        guard !readOnly else { return }
        let attrs = bulletTitleAttributes(traits: traitCollection)
        bulletTitleView.isEditable = true
        bulletTitleView.isSelectable = true
        bulletTitleTap.isEnabled = false
        bulletTitleView.show(rawBulletTitle, code: false, look: .init(base: attrs, font: bulletFonts(traits: traitCollection).0, completed: false, mathFontChoice: headerMetrics?.mathFontChoice ?? .classic))
        bulletTitleView.becomeFirstResponder()
        let end = (rawBulletTitle as NSString).length
        bulletTitleView.selectedRange = NSRange(location: end, length: 0)
    }

    @objc private func tappedNote() {
        onTapNote?()
    }

    func commitTitleIfEditing() {
        guard bulletTitleView.isFirstResponder else { return }
        bulletTitleView.unmarkText()
        let text = bulletTitleView.text ?? ""
        rawBulletTitle = text
        onCommitTitle?(text)
        bulletTitleView.resignFirstResponder()
    }

    func textViewDidBeginEditing(_ textView: UITextView) {
        onBeginEditingTitle?()
    }

    func textView(_ textView: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
        guard textView.markedTextRange == nil else { return true }
        if text == "\n" {
            // Out of a formula first: a title is one line.
            if bulletTitleView.press(.enter, oneLine: true) { return false }
            let updated = textView.text ?? ""
            rawBulletTitle = updated
            onCommitTitle?(updated)
            textView.resignFirstResponder()
            onReturnFromTitle?()
            return false
        }
        if text.contains("\n") || text.contains("\r") || text.contains("\t") {
            let clean = text
                .replacingOccurrences(of: "\r\n", with: " ")
                .replacingOccurrences(of: "\r", with: " ")
                .replacingOccurrences(of: "\n", with: " ")
                .replacingOccurrences(of: "\t", with: " ")
            textView.textStorage.replaceCharacters(in: range, with: clean)
            textView.selectedRange = NSRange(location: range.location + (clean as NSString).length, length: 0)
            textViewDidChange(textView)
            return false
        }
        return !bulletTitleView.takesEdit(range, with: text)
    }

    func textViewDidChangeSelection(_ textView: UITextView) {
        if textView.isFirstResponder { bulletTitleView.caretMoved() }
    }

    func textViewDidChange(_ textView: UITextView) {
        guard textView.markedTextRange == nil else { return }
        bulletTitleView.restyle(code: false)
        rawBulletTitle = textView.text ?? ""
        onCommitTitle?(rawBulletTitle)
        setNeedsLayout()
        onHeightChange?()
    }

    func textViewDidEndEditing(_ textView: UITextView) {
        rawBulletTitle = textView.text ?? ""
        onCommitTitle?(rawBulletTitle)
        onEndEditingTitle?()
        applyRenderedBulletTitle(traits: traitCollection)
        setNeedsLayout()
        onHeightChange?()
    }

    private static func topLevelChildren(store: OutlineStore, root: String) -> [RowView] {
        guard let rows = try? store.outline.pageRows(root: root) else { return [] }
        return rows.filter { $0.depth == 0 }
    }

    private static func buildStripItems(store: OutlineStore) -> [StripItem] {
        var out: [StripItem] = []
        for star in store.starred() {
            let pageRef = store.pageRef(bullet: star.id)
            let topKids = topLevelChildren(store: store, root: star.id)
            let firstLine = topKids.first.map { RenderedText($0.text).string } ?? ""
            out.append(StripItem(
                page: pageRef,
                title: star.title,
                isStarred: true,
                childCount: topKids.count,
                preview: firstLine
            ))
        }
        for ref in store.validRecentPages(excludingStarred: true).prefix(8) {
            switch ref {
            case .bullet(let id):
                guard let info = store.bullet(id) else { continue }
                let topKids = topLevelChildren(store: store, root: id)
                let firstLine = topKids.first.map { RenderedText($0.text).string } ?? ""
                out.append(StripItem(
                    page: store.pageRef(bullet: id),
                    title: info.title,
                    isStarred: false,
                    childCount: topKids.count,
                    preview: firstLine
                ))
            case .day(let day):
                let dayID = (try? store.outline.journalDay(date: day)) ?? nil
                let topKids = dayID.map { topLevelChildren(store: store, root: $0) } ?? []
                let firstLine = topKids.first.map { RenderedText($0.text).string } ?? day
                out.append(StripItem(
                    page: .day(day),
                    title: DayNames.title(day),
                    isStarred: false,
                    childCount: topKids.count,
                    preview: firstLine
                ))
            case .home, .stars, .search:
                break
            }
        }
        return out
    }

    private func rebuildStripCards() {
        stripScroll.subviews.forEach { $0.removeFromSuperview() }
        let cardWidth: CGFloat = 156
        let cardHeight: CGFloat = 88
        let gap: CGFloat = 10
        var x: CGFloat = 0
        for item in stripItems {
            let card = HomeStripCardControl(item: item)
            card.frame = CGRect(x: x, y: 2, width: cardWidth, height: cardHeight)
            card.addAction(UIAction { [weak self] _ in
                self?.onOpenPage?(item.page)
            }, for: .touchUpInside)
            stripScroll.addSubview(card)
            x += cardWidth + gap
        }
        stripScroll.contentSize = CGSize(width: max(0, x - gap), height: cardHeight + 4)
    }

    func height(for totalWidth: CGFloat, metrics: RowMetrics, traits: UITraitCollection) -> CGFloat {
        let contentWidth = max(1, totalWidth - horizontalInset * 2 - metrics.leading - metrics.trailing)
        switch kind {
        case .home:
            guard !stripItems.isEmpty else { return 8 }
            let headerSize = stripHeaderLabel.sizeThatFits(CGSize(width: contentWidth, height: .greatestFiniteMagnitude))
            return 8 + ceil(headerSize.height) + 8 + 92 + 14

        case .day:
            let titleSize = journalTitleLabel.sizeThatFits(CGSize(width: contentWidth, height: .greatestFiniteMagnitude))
            let subSize = journalSubtitleLabel.sizeThatFits(CGSize(width: contentWidth, height: .greatestFiniteMagnitude))
            var total = 8 + ceil(titleSize.height) + 3 + ceil(subSize.height) + 14
            if !noteLabel.isHidden {
                let noteSize = noteLabel.sizeThatFits(CGSize(width: contentWidth, height: .greatestFiniteMagnitude))
                total += ceil(noteSize.height) + 6
            }
            return total

        case .bullet:
            let (_, lineHeight, _, _) = bulletFonts(traits: traits)
            let textWidth = max(1, totalWidth - horizontalInset * 2 - metrics.textX(0) - metrics.trailing)
            let fitted = bulletTitleView.sizeThatFits(CGSize(width: textWidth, height: .greatestFiniteMagnitude)).height
            let titleH = max(lineHeight, ceil(fitted))
            var total = 8 + titleH + 12
            if !noteLabel.isHidden {
                let noteSize = noteLabel.sizeThatFits(CGSize(width: textWidth, height: .greatestFiniteMagnitude))
                total += ceil(noteSize.height) + 6
            }
            return total
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let activeMetrics = headerMetrics ?? RowMetrics(width: bounds.width, traits: traitCollection)
        let left = horizontalInset + activeMetrics.leading
        let contentWidth = max(1, bounds.width - horizontalInset * 2 - activeMetrics.leading - activeMetrics.trailing)

        switch kind {
        case .home:
            guard !stripItems.isEmpty else { return }
            let headerSize = stripHeaderLabel.sizeThatFits(CGSize(width: contentWidth, height: .greatestFiniteMagnitude))
            stripHeaderLabel.frame = CGRect(x: left, y: 8, width: contentWidth, height: ceil(headerSize.height))
            let scrollY = stripHeaderLabel.frame.maxY + 8
            stripScroll.frame = CGRect(x: 0, y: scrollY, width: bounds.width, height: 92)
            stripScroll.contentInset = UIEdgeInsets(top: 0, left: left, bottom: 0, right: left)
            if stripScroll.contentOffset.x == 0 {
                stripScroll.contentOffset = CGPoint(x: -left, y: 0)
            }

        case .day:
            let titleSize = journalTitleLabel.sizeThatFits(CGSize(width: contentWidth, height: .greatestFiniteMagnitude))
            journalTitleLabel.frame = CGRect(x: left, y: 8, width: contentWidth, height: ceil(titleSize.height))
            let subSize = journalSubtitleLabel.sizeThatFits(CGSize(width: contentWidth, height: .greatestFiniteMagnitude))
            journalSubtitleLabel.frame = CGRect(x: left, y: journalTitleLabel.frame.maxY + 3, width: contentWidth, height: ceil(subSize.height))
            if !noteLabel.isHidden {
                let noteSize = noteLabel.sizeThatFits(CGSize(width: contentWidth, height: .greatestFiniteMagnitude))
                noteLabel.frame = CGRect(x: left, y: journalSubtitleLabel.frame.maxY + 6, width: contentWidth, height: ceil(noteSize.height))
            }

        case .bullet:
            let (_, lineHeight, dotSize, _) = bulletFonts(traits: traitCollection)
            let dotCenterX = horizontalInset + activeMetrics.bulletX(0)
            let dotY = 8 + (lineHeight - dotSize) / 2
            bulletDot.frame = CGRect(x: dotCenterX - dotSize / 2, y: dotY, width: dotSize, height: dotSize)
            let textX = horizontalInset + activeMetrics.textX(0)
            let textWidth = max(1, bounds.width - horizontalInset * 2 - activeMetrics.textX(0) - activeMetrics.trailing)
            let fitted = bulletTitleView.sizeThatFits(CGSize(width: textWidth, height: .greatestFiniteMagnitude)).height
            let titleH = max(lineHeight, ceil(fitted))
            bulletTitleView.frame = CGRect(x: textX, y: 8, width: textWidth, height: titleH)
            if !noteLabel.isHidden {
                let noteSize = noteLabel.sizeThatFits(CGSize(width: textWidth, height: .greatestFiniteMagnitude))
                noteLabel.frame = CGRect(x: textX, y: bulletTitleView.frame.maxY + 4, width: textWidth, height: ceil(noteSize.height))
            }
        }
    }
}

private final class HomeStripCardControl: UIControl {
    private let dot = UIView()
    private let titleLabel = UILabel()
    private let metaLabel = UILabel()
    private let previewLabel = UILabel()

    init(item: PageHeaderView.StripItem) {
        super.init(frame: .zero)
        backgroundColor = FlowieTheme.surface
        layer.cornerRadius = FlowieTheme.cardCornerRadius
        layer.cornerCurve = .continuous
        layer.borderWidth = 1

        titleLabel.font = .systemFont(ofSize: 15, weight: .semibold)
        titleLabel.textColor = FlowieTheme.text
        titleLabel.lineBreakMode = .byTruncatingTail
        titleLabel.text = item.title
        titleLabel.isUserInteractionEnabled = false
        addSubview(titleLabel)

        dot.backgroundColor = item.isStarred ? FlowieTheme.accent : FlowieTheme.faint
        dot.layer.cornerRadius = 3
        dot.isUserInteractionEnabled = false
        addSubview(dot)

        metaLabel.font = .monospacedDigitSystemFont(ofSize: 11.5, weight: .regular)
        metaLabel.textColor = FlowieTheme.muted
        metaLabel.lineBreakMode = .byTruncatingTail
        let badge = item.isStarred
            ? NSLocalizedString("Starred", comment: "Home strip card badge for starred page")
            : NSLocalizedString("Recent", comment: "Home strip card badge for recent page")
        if item.childCount > 0 {
            let countText = String.localizedStringWithFormat(
                NSLocalizedString("%lld bullets", comment: "Card bullet count"),
                item.childCount
            )
            metaLabel.text = "\(badge) · \(countText)"
        } else {
            metaLabel.text = badge
        }
        metaLabel.isUserInteractionEnabled = false
        addSubview(metaLabel)

        previewLabel.font = .systemFont(ofSize: 12)
        previewLabel.textColor = FlowieTheme.muted
        previewLabel.lineBreakMode = .byTruncatingTail
        previewLabel.text = item.preview
        previewLabel.isUserInteractionEnabled = false
        addSubview(previewLabel)

        isAccessibilityElement = true
        accessibilityTraits = .button
        accessibilityLabel = "\(item.title), \(metaLabel.text ?? "")"
        addInteraction(UIPointerInteraction())
        updateAppearance()

        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: Self, _) in
            self.updateAppearance()
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    private func updateAppearance() {
        layer.borderColor = FlowieTheme.stroke.cgColor
        if traitCollection.userInterfaceStyle == .dark {
            layer.shadowOpacity = 0
        } else {
            layer.shadowColor = UIColor(red: 28 / 255, green: 27 / 255, blue: 34 / 255, alpha: 1).cgColor
            layer.shadowOpacity = 0.06
            layer.shadowRadius = 10
            layer.shadowOffset = CGSize(width: 0, height: 3)
        }
    }

    override var isHighlighted: Bool {
        didSet {
            alpha = isHighlighted ? 0.8 : 1
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let padX: CGFloat = 13
        let w = max(0, bounds.width - padX * 2)
        titleLabel.frame = CGRect(x: padX, y: 12, width: w, height: 19)
        dot.frame = CGRect(x: padX, y: 39, width: 6, height: 6)
        metaLabel.frame = CGRect(x: padX + 11, y: 34, width: max(0, w - 11), height: 16)
        previewLabel.frame = CGRect(x: padX, y: 56, width: w, height: 17)
    }
}
#endif
