#if canImport(UIKit)
import FlowieFFI
import UIKit

/// A small card about something in the line being typed in: a formula's result, or what a link,
/// a date or a tag has besides its text. It looks like the completion list, never repeats the
/// text, and lets the caret stay where it is.
final class LineCardView: UIView, UITextFieldDelegate {
    struct Button {
        let symbol: String
        let title: String
        let action: () -> Void
    }

    enum Content {
        /// `picture`: nil when nothing of the formula can be laid out.
        case formula(FormulaPicture?, spoken: String)
        /// One line of text (a tap on it is `onEdit`) and what can be done.
        case row(String, [Button])
        /// The same line as a field, `done` on the button that saves it.
        case field(done: String)
    }

    static let rowHeight: CGFloat = 46
    /// Between the card's left edge and its text, which sits over or under the line's.
    static let inset: CGFloat = 14
    private static let buttonWidth: CGFloat = 44
    private static let formulaPad: CGFloat = 11
    private static let faultHeight: CGFloat = 24

    var onEdit: (() -> Void)?
    /// Return, or the button beside the field.
    var onDone: (() -> Void)?
    /// The field lost the keyboard to something else.
    var onLeave: (() -> Void)?

    private(set) var content: Content = .row("", [])
    var fault: String? {
        didSet {
            guard fault != oldValue else { return }
            faultLabel.text = fault
            faultLabel.isHidden = fault == nil
            faultIcon.isHidden = fault == nil
            if let fault { UIAccessibility.post(notification: .announcement, argument: fault) }
            setNeedsLayout()
        }
    }

    let field = UITextField()
    private let card = UIView()
    private let scroll = UIScrollView()
    private let formula = UIImageView()
    private let label = UIButton(type: .system)
    private let buttons = UIStackView()
    private let faultIcon = UIImageView(image: UIImage(systemName: "exclamationmark.triangle"))
    private let faultLabel = UILabel()

    override init(frame: CGRect) {
        super.init(frame: frame)
        layer.shadowColor = UIColor(red: 28 / 255, green: 27 / 255, blue: 34 / 255, alpha: 1).cgColor
        layer.shadowOffset = CGSize(width: 0, height: 6)
        layer.shadowRadius = 16
        card.layer.cornerRadius = 14
        card.layer.cornerCurve = .continuous
        card.layer.borderWidth = 1
        card.clipsToBounds = true
        addSubview(card)

        scroll.showsHorizontalScrollIndicator = false
        scroll.alwaysBounceHorizontal = false
        scroll.addSubview(formula)
        formula.isAccessibilityElement = true
        card.addSubview(scroll)

        label.contentHorizontalAlignment = .leading
        label.titleLabel?.lineBreakMode = .byTruncatingMiddle
        label.addAction(UIAction { [weak self] _ in self?.onEdit?() }, for: .touchUpInside)
        card.addSubview(label)

        field.borderStyle = .none
        field.autocapitalizationType = .none
        field.autocorrectionType = .no
        field.spellCheckingType = .no
        field.smartDashesType = .no
        field.smartQuotesType = .no
        field.returnKeyType = .done
        field.delegate = self
        card.addSubview(field)

        card.addSubview(buttons)
        faultIcon.contentMode = .scaleAspectFit
        faultIcon.isHidden = true
        card.addSubview(faultIcon)
        faultLabel.isHidden = true
        faultLabel.lineBreakMode = .byTruncatingTail
        card.addSubview(faultLabel)
        updateLook()
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: Self, _) in self.updateLook() }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    private func updateLook() {
        card.backgroundColor = FlowieTheme.surface
        card.layer.borderColor = FlowieTheme.stroke.resolvedColor(with: traitCollection).cgColor
        layer.shadowOpacity = traitCollection.userInterfaceStyle == .dark ? 0 : 0.09
        let font = UIFont.systemFont(ofSize: 15)
        label.titleLabel?.font = font
        label.setTitleColor(FlowieTheme.text, for: .normal)
        field.font = font
        field.textColor = FlowieTheme.text
        field.tintColor = FlowieTheme.accent
        faultLabel.font = .systemFont(ofSize: 13)
        faultLabel.textColor = FlowieTheme.danger
        faultIcon.tintColor = FlowieTheme.danger
    }

    func show(_ content: Content) {
        updateLook()
        self.content = content
        var isFormula = false, isField = false
        buttons.arrangedSubviews.forEach { $0.removeFromSuperview() }
        switch content {
        case .formula(let picture, let spoken):
            isFormula = true
            formula.image = picture?.image
            formula.accessibilityLabel = spoken
        case .row(let text, let actions):
            label.setTitle(text, for: .normal)
            for action in actions {
                let button = UIButton(type: .system, primaryAction: UIAction { _ in action.action() })
                button.setImage(UIImage(systemName: action.symbol, withConfiguration: UIImage.SymbolConfiguration(pointSize: 15, weight: .medium)), for: .normal)
                button.tintColor = FlowieTheme.muted
                button.accessibilityLabel = action.title
                button.showsLargeContentViewer = true
                button.largeContentTitle = action.title
                button.widthAnchor.constraint(equalToConstant: Self.buttonWidth).isActive = true
                buttons.addArrangedSubview(button)
            }
        case .field(let done):
            isField = true
            let button = UIButton(type: .system, primaryAction: UIAction(title: done) { [weak self] _ in self?.onDone?() })
            button.titleLabel?.font = .systemFont(ofSize: 15, weight: .semibold)
            button.tintColor = FlowieTheme.accent
            buttons.addArrangedSubview(button)
        }
        scroll.isHidden = !isFormula
        label.isHidden = isFormula || isField
        field.isHidden = !isField
        buttons.isHidden = isFormula
        setNeedsLayout()
    }

    private var buttonsWidth: CGFloat {
        if case .field = content {
            return ceil(buttons.arrangedSubviews.first?.intrinsicContentSize.width ?? 0) + 24
        }
        return CGFloat(buttons.arrangedSubviews.count) * Self.buttonWidth
    }

    /// The size of what it shows, in a page `room` wide with `beside` of it right of the line's start.
    func size(in room: CGFloat, beside: CGFloat) -> CGSize {
        let faultWidth = fault == nil ? 0 : 20 + ceil(faultLabel.intrinsicContentSize.width) + Self.inset * 2
        let width: CGFloat, height: CGFloat
        switch content {
        case .formula(let picture, _):
            let size = picture?.size ?? .zero
            width = max(size.width + Self.inset * 2, faultWidth)
            height = (size.height > 0 ? size.height + Self.formulaPad * 2 : 8) + (fault == nil ? 0 : Self.faultHeight)
        case .row:
            width = max(200, ceil(label.intrinsicContentSize.width) + Self.inset + 8 + buttonsWidth)
            height = Self.rowHeight
        case .field:
            // It stays where the text it edits was, if there is enough room there.
            width = beside >= 260 ? min(380, beside) : 380
            height = Self.rowHeight + (fault == nil ? 0 : Self.faultHeight)
        }
        return CGSize(width: min(room, width), height: height)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        card.frame = bounds
        layer.shadowPath = UIBezierPath(roundedRect: bounds, cornerRadius: card.layer.cornerRadius).cgPath
        let below = fault == nil ? 0 : Self.faultHeight
        if case .formula(let picture, _) = content, let picture {
            // The picture is the formula's ink: the same room above and below centers what is seen.
            scroll.frame = CGRect(x: 0, y: Self.formulaPad, width: bounds.width, height: picture.size.height)
            scroll.contentSize = CGSize(width: picture.size.width + Self.inset * 2, height: picture.size.height)
            scroll.isScrollEnabled = scroll.contentSize.width > bounds.width + 1
            formula.frame = CGRect(origin: CGPoint(x: Self.inset, y: 0), size: picture.size)
        }
        let trailing = buttonsWidth
        let row = CGRect(x: Self.inset, y: 0, width: max(0, bounds.width - Self.inset - trailing), height: Self.rowHeight)
        label.frame = row
        field.frame = row
        buttons.frame = CGRect(x: row.maxX, y: 0, width: trailing, height: Self.rowHeight)
        let faultTop = bounds.height - below - (scroll.isHidden ? 4 : Self.formulaPad - 4)
        faultIcon.frame = CGRect(x: Self.inset, y: faultTop, width: 14, height: Self.faultHeight)
        faultLabel.frame = CGRect(x: Self.inset + 20, y: faultTop, width: max(0, bounds.width - Self.inset * 2 - 20), height: Self.faultHeight)
    }

    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        onDone?()
        return false
    }

    func textField(_ textField: UITextField, shouldChangeCharactersIn range: NSRange, replacementString string: String) -> Bool {
        fault = nil
        return true
    }

    func textFieldDidEndEditing(_ textField: UITextField) {
        onLeave?()
    }
}

/// Where a card goes: under what it belongs to, or over it when the room under it is too little.
/// All in the page's coordinates.
struct LineCardPlace {
    static let gap: CGFloat = 7
    static let edge: CGFloat = 8

    /// The line, `anchor.minX` where the card's text starts.
    var anchor: CGRect
    /// The page not under its bars or the keyboard.
    var room: CGRect

    var isOutOfSight: Bool { anchor.maxY <= room.minY || anchor.minY >= room.maxY }

    func prefersAbove(height: CGFloat) -> Bool {
        let below = room.maxY - anchor.maxY - Self.gap - Self.edge
        let above = anchor.minY - room.minY - Self.gap
        return below < height && above > below
    }

    func frame(size: CGSize, above: Bool) -> CGRect {
        let left = min(anchor.minX - LineCardView.inset, room.maxX - Self.edge - size.width)
        let top = above ? anchor.minY - Self.gap - size.height : anchor.maxY + Self.gap
        return CGRect(origin: CGPoint(x: max(room.minX + Self.edge, left).rounded(), y: top.rounded()), size: size)
    }
}

/// The card of the row being edited: one at a time, following its line as the page scrolls.
@MainActor
final class LineCards {
    /// What a card edits.
    enum Field: Equatable {
        case address
        case name(tag: String)
    }

    /// The link, tag, mention or date a card is about.
    struct Subject {
        let rowID: String
        let item: InlineItem
        weak var editor: BulletTextView?
    }

    private enum Showing {
        case nothing
        case formula(start: Int)
        case item(Subject)
        case field(Subject, Field)
    }

    /// Passing through a formula with the arrow keys shouldn't flash its result.
    private static let passing: TimeInterval = 0.12
    /// A formula is wrong most of the time it is being typed. Say why only after a pause.
    private static let pause: TimeInterval = 0.8

    let view = LineCardView()
    /// The page not under its bars or the keyboard, in the card's superview.
    var room: () -> CGRect = { .zero }
    /// Writes what was entered; a reason when it can't.
    var save: (Subject, Field, String) -> String? = { _, _, _ in nil }
    /// The field is gone; the caret goes back to the text unless the user took it elsewhere.
    var finished: (Subject, _ isBack: Bool) -> Void = { _, _ in }

    private var showing = Showing.nothing
    private weak var editor: BulletTextView?
    /// Where the text is, for a field: once that has the keyboard, its row shows the text without
    /// the syntax `anchorOffset` counts.
    private var heldAnchor: CGRect?
    private var anchorOffset = 0
    private var isAbove: Bool?
    /// The formula whose result Escape hid until the caret leaves it.
    private var dismissed: Int?
    private var appearing: DispatchWorkItem?
    private var faulting: DispatchWorkItem?
    private var faultedSource: String?

    init() {
        view.isHidden = true
        view.onDone = { [weak self] in self?.commit(leaving: false) }
        view.onLeave = { [weak self] in self?.commit(leaving: true) }
    }

    var isShowing: Bool { !view.isHidden }
    var isEditing: Bool { if case .field = showing { true } else { false } }

    /// The text or the caret changed: the result of the formula at the caret, or nothing. A link's
    /// card stays only while the caret is in the link (`keepsItem`: the text didn't change).
    func refresh(_ editor: BulletTextView, font: UIFont, keepsItem: Bool, mathFont: MathFontChoice) {
        guard !isEditing else { return }
        let caret = editor.selectedRange
        if keepsItem, case .item(let subject) = showing, caret.length == 0,
           subject.item.span.range.lowerBound <= caret.location, caret.location <= subject.item.span.range.upperBound { return }
        guard caret.length == 0, editor.markedTextRange == nil, let formula = editor.syntax.openFormula(at: caret.location) else {
            // Text being composed or selected leaves the result where it is.
            if editor.markedTextRange != nil || caret.length > 0, case .formula = showing { return }
            hide()
            dismissed = nil
            return
        }
        let start = formula.span.range.lowerBound
        if dismissed != start { dismissed = nil }
        // A display formula's result is in the page.
        guard !formula.display, dismissed == nil else {
            hide()
            return
        }
        let source = ((editor.text ?? "") as NSString).substring(with: formula.source.nsRange)
        let scene = layoutMathWithFont(source: source, display: false, font: mathFont)
        let faults = mathFaults(source: source, display: false)
        let picture = scene.map {
            MathAttachment.picture(math: .init(resolved: $0, requestedFont: mathFont, display: false, raw: source), font: font.withSize(font.pointSize * MathAttachment.displayScale),
                                   foreground: FlowieTheme.text, scale: editor.traitCollection.displayScale,
                                   maxWidth: room().width - LineCardPlace.edge * 2 - LineCardView.inset * 2, minFit: 0.7)
        }
        if faultedSource != source {
            view.fault = nil
            faultedSource = nil
            faulting?.cancel()
            if let fault = faults.first {
                let work = DispatchWorkItem { [weak self] in
                    guard let self else { return }
                    faultedSource = source
                    view.fault = fault.kind.words
                    place()
                }
                faulting = work
                DispatchQueue.main.asyncAfter(deadline: .now() + Self.pause, execute: work)
            }
        }
        view.show(.formula(picture, spoken: source))
        let isSame: Bool
        if case .formula(start) = showing, self.editor === editor { isSame = true } else { isSame = false }
        showing = .formula(start: start)
        self.editor = editor
        anchorOffset = formula.source.range.lowerBound
        if isSame { place() } else { appear(after: Self.passing) }
    }

    /// Show what `subject` has besides its text.
    func show(_ subject: Subject, text: String, buttons: [LineCardView.Button], onEdit: @escaping () -> Void) {
        guard let editor = subject.editor else { return }
        reset()
        showing = .item(subject)
        self.editor = editor
        anchorOffset = Self.textStart(of: subject, in: editor)
        view.onEdit = onEdit
        view.show(.row(text, buttons))
        appear(after: 0)
    }

    /// The card becomes a field where it is.
    func edit(_ subject: Subject, _ field: Field, value: String, placeholder: String, done: String) {
        guard let editor = subject.editor else { return }
        let stays: Bool
        if case .item(let shown) = showing, shown.item == subject.item, isShowing { stays = true } else { stays = false }
        if !stays { reset() }
        showing = .field(subject, field)
        self.editor = editor
        anchorOffset = Self.textStart(of: subject, in: editor)
        heldAnchor = editor.cardAnchor(at: anchorOffset)
        view.show(.field(done: done))
        view.field.keyboardType = field == .address ? .URL : .default
        view.field.placeholder = placeholder
        view.field.accessibilityLabel = placeholder
        view.field.text = value
        if stays { place() } else { appear(after: 0) }
        view.field.becomeFirstResponder()
        view.field.selectAll(nil)
    }

    /// A link's words start after its `[`.
    private static func textStart(of subject: Subject, in editor: BulletTextView) -> Int {
        editor.syntax.skippingRight(subject.item.span.range.lowerBound)
    }

    private func commit(leaving: Bool) {
        guard case .field(let subject, let field) = showing else { return }
        let entered = view.field.text ?? ""
        // Renaming changes other bullets too: only when asked to.
        if !leaving || field == .address, let fault = save(subject, field, entered), !leaving {
            view.fault = fault
            place()
            return
        }
        showing = .nothing
        hide()
        finished(subject, !leaving)
    }

    /// Leave the field without writing, or put the card away. False when there was nothing to do.
    func escape() -> Bool {
        switch showing {
        case .field(let subject, _):
            showing = .nothing
            hide()
            finished(subject, true)
            return true
        case .formula(let start) where isShowing:
            dismissed = start
            hide()
            return true
        case .item:
            hide()
            return true
        default:
            return false
        }
    }

    private func reset() {
        appearing?.cancel()
        faulting?.cancel()
        faultedSource = nil
        view.fault = nil
        isAbove = nil
    }

    /// `force`: a field being typed in too, without saving it.
    func hide(force: Bool = false) {
        if isEditing, !force { return }
        reset()
        showing = .nothing
        view.isHidden = true
        view.alpha = 1
    }

    private func appear(after delay: TimeInterval) {
        appearing?.cancel()
        isAbove = nil
        view.isHidden = true
        let work = DispatchWorkItem { [weak self] in
            guard let self, editor != nil else { return }
            view.isHidden = false
            place()
            guard !Motion.isReduced, !view.isHidden else { return }
            view.alpha = 0
            UIView.animate(withDuration: 0.1) { self.view.alpha = 1 }
        }
        appearing = work
        if delay == 0 { work.perform() } else { DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: work) }
    }

    /// Keep the card by its line: after typing, scrolling, or the keyboard coming or going. The
    /// side it took stays while its formula grows.
    func place() {
        guard !view.isHidden || isEditing, let host = view.superview, let editor, editor.window != nil,
              let anchor = isEditing ? heldAnchor : editor.cardAnchor(at: anchorOffset) else {
            if editor?.window == nil, !isEditing { hide() }
            return
        }
        let room = room()
        let place = LineCardPlace(anchor: host.convert(anchor, from: editor), room: room)
        let size = view.size(in: room.width - LineCardPlace.edge * 2, beside: room.maxX - LineCardPlace.edge - place.anchor.minX + LineCardView.inset)
        let above = isAbove ?? place.prefersAbove(height: size.height)
        isAbove = above
        view.isHidden = place.isOutOfSight && !isEditing
        var frame = place.frame(size: size, above: above)
        if isEditing {
            // What is typed stays in sight wherever its line goes.
            frame.origin.y = min(max(frame.minY, room.minY + LineCardPlace.edge), room.maxY - LineCardPlace.edge - frame.height)
        }
        view.frame = frame
        view.layoutIfNeeded()
    }
}

extension MathFaultKind {
    /// In the desktop's words.
    var words: String {
        switch self {
        case .unclosedBrace: NSLocalizedString("Unclosed opening brace", comment: "What is wrong with a formula")
        case .unmatchedCloseBrace: NSLocalizedString("Unmatched closing brace", comment: "What is wrong with a formula")
        case .missingArgument: NSLocalizedString("Missing command argument", comment: "What is wrong with a formula")
        case .unknownCommand: NSLocalizedString("Unknown or incomplete command", comment: "What is wrong with a formula")
        case .wrongMode: NSLocalizedString("Invalid in current math or text mode", comment: "What is wrong with a formula")
        case .invalidScript: NSLocalizedString("Incomplete or duplicate script", comment: "What is wrong with a formula")
        case .unclosedDelimiter: NSLocalizedString("Unclosed \\left delimiter", comment: "What is wrong with a formula")
        case .unmatchedDelimiter: NSLocalizedString("Unmatched \\right or \\middle delimiter", comment: "What is wrong with a formula")
        case .unclosedEnvironment: NSLocalizedString("Unclosed \\begin environment", comment: "What is wrong with a formula")
        case .tableStructure: NSLocalizedString("Table column or environment mismatch", comment: "What is wrong with a formula")
        case .misplacedModifier: NSLocalizedString("Misplaced modifier or operator", comment: "What is wrong with a formula")
        case .unreadable: NSLocalizedString("This part can’t be read", comment: "What is wrong with a formula")
        }
    }
}
#endif
