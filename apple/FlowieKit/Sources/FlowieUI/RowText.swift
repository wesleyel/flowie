#if canImport(UIKit)
import CoreText
import UIKit
import FlowieFFI

// Rendering rows that aren't being edited: markup as attributed
// text, image thumbnails, and the sheets a row opens (its note, its picture).

/// The colors markup shows in, resolved dynamically from `FlowieTheme`.
enum MarkupColors {
    /// `{red}…{/}` and the others, in `markup`'s order.
    static var text: [UIColor] {
        [
            FlowieTheme.red,
            FlowieTheme.orange,
            FlowieTheme.yellow,
            FlowieTheme.green,
            FlowieTheme.blue,
            FlowieTheme.purple,
            FlowieTheme.gray,
        ]
    }
    /// `==highlight==`.
    static var mark: UIColor { FlowieTheme.highlight }
    static var codeBackground: UIColor { FlowieTheme.codeInlineFill }
    static var tag: UIColor { FlowieTheme.muted }
    static var date: UIColor { FlowieTheme.date }
    static var link: UIColor { FlowieTheme.accent }
}

extension RenderedText {
    /// The shown text with its markup's look, over `base` (the row's font, lines and color), as
    /// the desktop draws rows not being edited (`flowie-ui/src/text/rich.rs`). `inRow`: for a
    /// `BulletTextView`, which makes room for formulas itself (`RowLayoutManager`), the same at
    /// rest and while edited.
    func attributed(base: [NSAttributedString.Key: Any], font: UIFont, completed: Bool, scale: CGFloat = 3, maxWidth: CGFloat? = nil, inRow: Bool = false) -> NSAttributedString {
        let out = NSMutableAttributedString()
        for piece in pieces {
            var attributes = Self.attributes(of: piece.run, shownAsText: piece.math == nil, base: base, font: font, completed: completed)
            guard let math = piece.math else {
                out.append(NSAttributedString(string: piece.text, attributes: attributes))
                continue
            }
            let mathFont = (attributes[.font] as? UIFont) ?? font
            let color = (attributes[.foregroundColor] as? UIColor) ?? FlowieTheme.text
            if inRow {
                attributes[.flowieFormula] = MathAttachment.picture(math: math, font: mathFont, foreground: color, scale: scale, maxWidth: maxWidth)
                out.append(NSAttributedString(string: piece.text, attributes: attributes))
                continue
            }
            let attached = NSMutableAttributedString(attachment: MathAttachment.make(math: math, font: mathFont, foreground: color, scale: scale, maxWidth: maxWidth))
            let kept: [NSAttributedString.Key] = [.paragraphStyle, .baselineOffset, .backgroundColor, .strikethroughStyle]
            attached.addAttributes(attributes.filter { kept.contains($0.key) }, range: NSRange(location: 0, length: attached.length))
            out.append(attached)
        }
        return out
    }

    /// The stored text with its markup's look, for the row being edited: laid out as `attributed`
    /// lays it out, with hidden syntax there but without width (`RowLayoutManager`), and syntax
    /// in sight faint.
    @MainActor static func editable(_ stored: String, markup: EditedMarkup, base: [NSAttributedString.Key: Any], font: UIFont, completed: Bool, scale: CGFloat = 3, maxWidth: CGFloat? = nil, mathFont: MathFontChoice = .classic) -> NSAttributedString {
        let out = NSMutableAttributedString(string: stored, attributes: base)
        for run in markup.runs where run.end > run.start {
            out.setAttributes(Self.attributes(of: run, shownAsText: true, base: base, font: font, completed: completed),
                              range: NSRange(location: Int(run.start), length: Int(run.end - run.start)))
        }
        for hidden in markup.hidden {
            out.addAttribute(.flowieHidden, value: CGFloat.zero, range: hidden.nsRange)
        }
        let text = stored as NSString
        for formula in markup.formulas {
            let span = formula.span.nsRange
            let source = text.substring(with: formula.source.nsRange)
            guard let run = markup.runs.first(where: { Int($0.start) <= span.location && span.location < Int($0.end) }) else { continue }
            var attributes = Self.attributes(of: run, shownAsText: false, base: base, font: font, completed: completed)
            let picture = layoutMathWithFont(source: source, display: formula.display, font: mathFont).map {
                MathAttachment.picture(
                    math: MathItem(resolved: $0, requestedFont: mathFont, display: formula.display, raw: text.substring(with: span)),
                    font: (attributes[.font] as? UIFont) ?? font,
                    foreground: (attributes[.foregroundColor] as? UIColor) ?? FlowieTheme.text,
                    scale: scale,
                    maxWidth: maxWidth
                )
            }
            if formula.isOpen {
                for fault in mathFaults(source: source, display: formula.display) where fault.end > fault.start {
                    out.addAttributes([
                        .underlineStyle: NSUnderlineStyle.thick.rawValue | NSUnderlineStyle.patternDot.rawValue,
                        .underlineColor: FlowieTheme.danger,
                    ], range: NSRange(location: Int(formula.source.start + fault.start), length: Int(fault.end - fault.start)))
                }
                // A formula with a line to itself keeps its result in the page, under its source.
                if formula.display, let picture {
                    out.addAttribute(.flowieResult, value: picture, range: NSRange(location: NSMaxRange(span) - 1, length: 1))
                }
            } else if let picture {
                out.setAttributes(attributes.merging([.flowieHidden: CGFloat.zero]) { $1 }, range: span)
                attributes[.flowieFormula] = picture
                out.setAttributes(attributes, range: NSRange(location: span.location, length: 1))
            }
        }
        for shown in markup.shown {
            out.addAttribute(.foregroundColor, value: FlowieTheme.faint, range: shown.nsRange)
        }
        closeUp(out, over: HiddenMarkup(markup).ranges)
        return out
    }

    /// Characters are spaced by their neighbors (Chinese by Latin letters, full-width
    /// punctuation), and hidden syntax is a neighbor. Give it the width that puts what follows
    /// where it is at rest, so lines break in the same places.
    @MainActor private static func closeUp(_ out: NSMutableAttributedString, over hidden: [Range<Int>]) {
        let text = out.string as NSString
        /// Up to two characters shown on one side of a hidden range.
        func neighbors(from start: Int, back: Bool) -> NSAttributedString {
            let found = NSMutableAttributedString()
            var at = start, count = 0
            while count < 2, back ? at > 0 : at < text.length {
                let range = text.rangeOfComposedCharacterSequence(at: back ? at - 1 : at)
                at = back ? range.location : NSMaxRange(range)
                guard out.attribute(.flowieHidden, at: range.location, effectiveRange: nil) == nil else { continue }
                found.insert(out.attributedSubstring(from: range), at: back ? 0 : found.length)
                count += 1
            }
            return found
        }
        for range in hidden where range.upperBound < text.length {
            let width = HiddenWidth.of(out.attributedSubstring(from: NSRange(range)),
                                       between: neighbors(from: range.lowerBound, back: true), and: neighbors(from: range.upperBound, back: false))
            guard abs(width) > 0.01 else { continue }
            out.addAttribute(.flowieHidden, value: width, range: NSRange(location: range.upperBound - 1, length: 1))
        }
    }

    /// `shownAsText`: not as a formula laid out.
    private static func attributes(of run: MarkupRun, shownAsText: Bool, base: [NSAttributedString.Key: Any], font: UIFont, completed: Bool) -> [NSAttributedString.Key: Any] {
        var attributes = base
        let palette = MarkupColors.text
        var currentFont = (attributes[.font] as? UIFont) ?? font
        var traits: UIFontDescriptor.SymbolicTraits = []
        if run.bold { traits.insert(.traitBold) }
        if run.italic { traits.insert(.traitItalic) }
        if !traits.isEmpty, let descriptor = currentFont.fontDescriptor.withSymbolicTraits(traits) {
            currentFont = UIFont(descriptor: descriptor, size: 0)
            attributes[.font] = currentFont
        }
        if let color = run.color, !completed {
            attributes[.foregroundColor] = palette[Int(color) % palette.count]
        }
        if run.highlight {
            attributes[.backgroundColor] = MarkupColors.mark
        }
        if run.strike || completed {
            attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
        }
        guard shownAsText else { return attributes }
        let mono = UIFont.monospacedSystemFont(ofSize: font.pointSize * 0.94, weight: run.bold ? .semibold : .regular)
        switch run.kind {
        case .text, .marker:
            break
        case .code:
            attributes[.font] = mono
            attributes[.backgroundColor] = MarkupColors.codeBackground
        case .math:
            // Fallback source styling when math isn't rendered as an attachment.
            attributes[.font] = mono
            attributes[.foregroundColor] = completed ? FlowieTheme.faint : FlowieTheme.accent
            attributes[.backgroundColor] = MarkupColors.codeBackground
        case .link(let url, let bullet):
            let linkColor = completed ? FlowieTheme.faint : MarkupColors.link
            attributes[.foregroundColor] = linkColor
            if bullet == nil, Self.webURL(url) != nil {
                attributes[.underlineStyle] = NSUnderlineStyle.single.rawValue
                attributes[.underlineColor] = linkColor.withAlphaComponent(0.4)
            }
        case .tag, .mention:
            let tagColor = completed ? FlowieTheme.faint : MarkupColors.tag
            attributes[.foregroundColor] = tagColor
            attributes[.backgroundColor] = FlowieTheme.codeInlineFill
        case .date:
            attributes[.foregroundColor] = completed ? FlowieTheme.faint : MarkupColors.date
            let tabular = currentFont.fontDescriptor.addingAttributes([
                .featureSettings: [[
                    UIFontDescriptor.FeatureKey.type: kNumberSpacingType,
                    UIFontDescriptor.FeatureKey.selector: kMonospacedNumbersSelector,
                ]]
            ])
            attributes[.font] = UIFont(descriptor: tabular, size: 0)
        }
        return attributes
    }
}

extension NSAttributedString.Key {
    /// Syntax the row being edited keeps but doesn't show: the width it takes, mostly none.
    static let flowieHidden = NSAttributedString.Key("flowieHidden")
    /// The `FormulaPicture` a character stands for.
    static let flowieFormula = NSAttributedString.Key("flowieFormula")
    /// The `FormulaPicture` under the line that ends with a character.
    static let flowieResult = NSAttributedString.Key("flowieResult")
}

/// How wide hidden syntax has to be for the text around it to sit as if it weren't there.
@MainActor
private enum HiddenWidth {
    private static var known: [NSAttributedString: CGFloat] = [:]

    static func of(_ syntax: NSAttributedString, between before: NSAttributedString, and after: NSAttributedString) -> CGFloat {
        let hidden = NSMutableAttributedString(attributedString: before)
        // Of a long address only the ends matter.
        if syntax.length > 12 {
            hidden.append(syntax.attributedSubstring(from: NSRange(location: 0, length: 4)))
            hidden.append(syntax.attributedSubstring(from: NSRange(location: syntax.length - 4, length: 4)))
        } else {
            hidden.append(syntax)
        }
        let next = hidden.length
        hidden.append(after)
        if let hit = known[hidden] { return hit }
        let rest = NSMutableAttributedString(attributedString: before)
        rest.append(after)
        let width = place(of: before.length, in: rest) - place(of: next, in: hidden)
        if known.count > 1_000 { known.removeAll() }
        known[hidden] = width
        return width
    }

    private static func place(of index: Int, in text: NSAttributedString) -> CGFloat {
        let storage = NSTextStorage(attributedString: text)
        let layout = RowLayoutManager()
        storage.addLayoutManager(layout)
        let container = NSTextContainer(size: CGSize(width: 10_000, height: 10_000))
        container.lineFragmentPadding = 0
        layout.addTextContainer(container)
        layout.ensureLayout(for: container)
        return layout.location(forGlyphAt: layout.glyphIndexForCharacter(at: index)).x
    }
}

/// A row's TextKit 1 layout: hidden syntax takes no room and draws nothing (with no glyphs at all,
/// backgrounds and underlines around it go wrong), and formulas get the room they need. Lines keep the row's height unless a formula in them is taller.
final class RowLayoutManager: NSLayoutManager, NSLayoutManagerDelegate {
    /// Above and below a result under its source.
    private static let resultGap: CGFloat = 6

    override init() {
        super.init()
        delegate = self
    }

    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    private func attribute<T>(_ key: NSAttributedString.Key, at index: Int) -> T? {
        textStorage?.attribute(key, at: index, effectiveRange: nil) as? T
    }

    func layoutManager(
        _ layoutManager: NSLayoutManager,
        shouldGenerateGlyphs glyphs: UnsafePointer<CGGlyph>,
        properties: UnsafePointer<NSLayoutManager.GlyphProperty>,
        characterIndexes: UnsafePointer<Int>,
        font: UIFont,
        forGlyphRange range: NSRange
    ) -> Int {
        // The glyphs given share their attributes.
        guard range.length > 0, let storage = textStorage,
              case let attributes = storage.attributes(at: characterIndexes[0], effectiveRange: nil),
              attributes[.flowieHidden] != nil || attributes[.flowieFormula] != nil else { return 0 }
        layoutManager.setGlyphs(glyphs, properties: [NSLayoutManager.GlyphProperty](repeating: .controlCharacter, count: range.length), characterIndexes: characterIndexes, font: font, forGlyphRange: range)
        return range.length
    }

    func layoutManager(
        _ layoutManager: NSLayoutManager,
        shouldUse action: NSLayoutManager.ControlCharacterAction,
        forControlCharacterAt index: Int
    ) -> NSLayoutManager.ControlCharacterAction {
        guard let attributes = textStorage?.attributes(at: index, effectiveRange: nil) else { return action }
        return attributes[.flowieHidden] != nil || attributes[.flowieFormula] != nil ? .whitespace : action
    }

    func layoutManager(
        _ layoutManager: NSLayoutManager,
        boundingBoxForControlGlyphAt glyph: Int,
        for container: NSTextContainer,
        proposedLineFragment: CGRect,
        glyphPosition: CGPoint,
        characterIndex: Int
    ) -> CGRect {
        let picture: FormulaPicture? = attribute(.flowieFormula, at: characterIndex)
        let width = picture?.size.width ?? attribute(.flowieHidden, at: characterIndex) ?? 0
        return CGRect(x: glyphPosition.x, y: glyphPosition.y, width: width, height: 0)
    }

    func layoutManager(
        _ layoutManager: NSLayoutManager,
        shouldSetLineFragmentRect lineRect: UnsafeMutablePointer<CGRect>,
        lineFragmentUsedRect usedRect: UnsafeMutablePointer<CGRect>,
        baselineOffset: UnsafeMutablePointer<CGFloat>,
        in container: NSTextContainer,
        forGlyphRange glyphs: NSRange
    ) -> Bool {
        guard let storage = textStorage else { return false }
        let line = characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
        var above: CGFloat = 0, below: CGFloat = 0, result: CGFloat = 0
        storage.enumerateAttributes(in: line) { attributes, _, _ in
            if let picture = attributes[.flowieFormula] as? FormulaPicture {
                let raise = attributes[.baselineOffset] as? CGFloat ?? 0
                above = max(above, picture.ascent + raise - baselineOffset.pointee)
                below = max(below, picture.size.height - picture.ascent - raise - (lineRect.pointee.height - baselineOffset.pointee))
            }
            if let picture = attributes[.flowieResult] as? FormulaPicture {
                result = max(result, picture.size.height + Self.resultGap * 2)
            }
        }
        // Formulas over and under each other don't touch.
        let extra = CGSize(width: above > 0 ? ceil(above) + 1 : 0, height: (below > 0 ? ceil(below) + 1 : 0) + result)
        guard extra != .zero else { return false }
        lineRect.pointee.size.height += extra.width + extra.height
        usedRect.pointee.size.height += extra.width + extra.height
        baselineOffset.pointee += extra.width
        return true
    }

    /// The backdrop of a formula's source stops where its result starts.
    override func fillBackgroundRectArray(_ rects: UnsafePointer<CGRect>, count: Int, forCharacterRange characters: NSRange, color: UIColor) {
        var room: CGFloat = 0
        textStorage?.enumerateAttribute(.flowieResult, in: characters) { value, _, _ in
            if let picture = value as? FormulaPicture { room = picture.size.height + Self.resultGap * 2 }
        }
        guard room > 0, count > 0 else { return super.fillBackgroundRectArray(rects, count: count, forCharacterRange: characters, color: color) }
        var trimmed = Array(UnsafeBufferPointer(start: rects, count: count))
        let bottom = trimmed.map(\.maxY).max() ?? 0
        for index in trimmed.indices where abs(trimmed[index].maxY - bottom) < 1 {
            trimmed[index].size.height = max(0, trimmed[index].height - room)
        }
        super.fillBackgroundRectArray(trimmed, count: count, forCharacterRange: characters, color: color)
    }

    override func drawGlyphs(forGlyphRange glyphs: NSRange, at origin: CGPoint) {
        super.drawGlyphs(forGlyphRange: glyphs, at: origin)
        guard let storage = textStorage else { return }
        let characters = characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
        storage.enumerateAttribute(.flowieFormula, in: characters) { value, range, _ in
            guard let picture = value as? FormulaPicture else { return }
            for index in range.location..<NSMaxRange(range) {
                let glyph = glyphIndexForCharacter(at: index)
                let at = CGPoint(x: location(forGlyphAt: glyph).x, y: baseline(ofGlyph: glyph))
                picture.image.draw(in: CGRect(origin: CGPoint(x: origin.x + at.x, y: origin.y + at.y - picture.ascent), size: picture.size))
            }
        }
        storage.enumerateAttribute(.flowieResult, in: characters) { value, range, _ in
            guard let picture = value as? FormulaPicture else { return }
            let line = lineFragmentRect(forGlyphAt: glyphIndexForCharacter(at: range.location), effectiveRange: nil)
            picture.image.draw(in: CGRect(x: origin.x + line.minX, y: origin.y + line.maxY - Self.resultGap - picture.size.height,
                                          width: picture.size.width, height: picture.size.height))
        }
    }

    /// Where the baseline the text of a glyph sits on is (its location counts `baselineOffset`).
    func baseline(ofGlyph glyph: Int) -> CGFloat {
        lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil).minY + location(forGlyphAt: glyph).y
    }
}

/// Image thumbnails, read and scaled off the main thread, kept while memory allows. A file not
/// there (synced without it) gives nothing, and is looked for again next time.
@MainActor
final class Thumbnails {
    static let shared = Thumbnails()
    private let cache = NSCache<NSString, UIImage>()
    private var waiting: [String: [(UIImage?) -> Void]] = [:]

    /// The thumbnail of the file at `path` for `size` points, if it is ready; otherwise nil, and
    /// `done` hears when it is.
    func image(at path: String, size: CGSize, scale: CGFloat, done: @escaping (UIImage?) -> Void) -> UIImage? {
        let pixels = CGSize(width: ceil(size.width * scale), height: ceil(size.height * scale))
        let key = "\(path)@\(Int(pixels.width))x\(Int(pixels.height))"
        if let hit = cache.object(forKey: key as NSString) { return hit }
        if waiting[key] != nil {
            waiting[key]?.append(done)
            return nil
        }
        waiting[key] = [done]
        DispatchQueue.global(qos: .userInitiated).async {
            let loaded: UIImage?
            if let raster = UIImage(contentsOfFile: path) {
                loaded = raster.preparingThumbnail(of: pixels) ?? raster
            } else if path.lowercased().hasSuffix(".svg") {
                loaded = SVGRenderer.render(atPath: path, targetSize: size, scale: scale)
            } else {
                loaded = nil
            }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    let shared = Thumbnails.shared
                    if let loaded { shared.cache.setObject(loaded, forKey: key as NSString) }
                    let callbacks = shared.waiting.removeValue(forKey: key) ?? []
                    for callback in callbacks { callback(loaded) }
                }
            }
        }
        return nil
    }
}

/// An image row's picture, full screen: pinch to zoom, tap to close.
final class ImageViewer: UIViewController, UIScrollViewDelegate {
    private let path: String
    private let scroll = UIScrollView()
    private let imageView = UIImageView()

    init(path: String) {
        self.path = path
        super.init(nibName: nil, bundle: nil)
        modalPresentationStyle = .fullScreen
        modalTransitionStyle = .crossDissolve
        overrideUserInterfaceStyle = FlowieTheme.preferredInterfaceStyle
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        scroll.frame = view.bounds
        scroll.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        scroll.delegate = self
        scroll.minimumZoomScale = 1
        scroll.maximumZoomScale = 4
        scroll.contentInsetAdjustmentBehavior = .never
        view.addSubview(scroll)
        imageView.frame = scroll.bounds
        imageView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        imageView.contentMode = .scaleAspectFit
        imageView.isAccessibilityElement = true
        imageView.accessibilityLabel = NSLocalizedString("Image", comment: "VoiceOver label of an image row's picture")
        scroll.addSubview(imageView)
        let close = UIButton(type: .close)
        close.overrideUserInterfaceStyle = .dark
        close.addAction(UIAction { [weak self] _ in self?.dismiss(animated: true) }, for: .touchUpInside)
        close.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(close)
        NSLayoutConstraint.activate([
            close.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 8),
            close.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor, constant: -16),
        ])
        view.addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(tapped)))
        let path = path
        let isSVG = path.lowercased().hasSuffix(".svg")
        if isSVG {
            view.backgroundColor = FlowieTheme.bg
            close.overrideUserInterfaceStyle = .unspecified
        }
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let image: UIImage?
            if let raster = UIImage(contentsOfFile: path) {
                image = raster.preparingForDisplay() ?? raster
            } else if isSVG {
                image = SVGRenderer.renderViewerImage(atPath: path, targetSize: CGSize(width: 1200, height: 1200), scale: 2)
            } else {
                image = nil
            }
            DispatchQueue.main.async { [weak self] in self?.imageView.image = image }
        }
    }

    @objc private func tapped() {
        dismiss(animated: true)
    }

    func viewForZooming(in scrollView: UIScrollView) -> UIView? {
        imageView
    }
}

/// A bullet's note in a sheet: read it, edit it. What changed is saved when the sheet
/// closes, as one undo step.
final class NoteSheet: UIViewController, UIAdaptivePresentationControllerDelegate {
    private var original: String
    private let save: (String) -> Void
    /// Reading mode: the note is shown, not edited.
    private let readOnly: Bool
    let textView = UITextView()

    private var themeObserver: NSObjectProtocol?

    init(note: String, title: String, readOnly: Bool = false, save: @escaping (String) -> Void) {
        original = note
        self.save = save
        self.readOnly = readOnly
        super.init(nibName: nil, bundle: nil)
        navigationItem.title = NSLocalizedString("Note", comment: "Menu item and title of the sheet with a bullet's note")
        navigationItem.subtitle = title
    }

    deinit {
        if let themeObserver {
            NotificationCenter.default.removeObserver(themeObserver)
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = FlowieTheme.bg
        textView.text = original
        textView.font = .preferredFont(forTextStyle: .body)
        textView.textColor = FlowieTheme.text
        textView.adjustsFontForContentSizeCategory = true
        textView.backgroundColor = .clear
        textView.textContainerInset = UIEdgeInsets(top: 12, left: 12, bottom: 12, right: 12)
        // Notes are stored as markup too: quotes and dashes stay as typed.
        textView.smartQuotesType = .no
        textView.smartDashesType = .no
        textView.smartInsertDeleteType = .no
        textView.alwaysBounceVertical = true
        textView.isEditable = !readOnly
        textView.keyboardDismissMode = .interactive
        textView.frame = view.bounds
        textView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(textView)
        navigationItem.rightBarButtonItem = UIBarButtonItem(systemItem: .done, primaryAction: UIAction { [weak self] _ in
            self?.saveDraft()
            self?.dismiss(animated: true)
        })
        themeObserver = NotificationCenter.default.addObserver(forName: FlowieTheme.didChangeNotification, object: nil, queue: .main) { [weak self] _ in
            guard let self else { return }
            self.view.backgroundColor = FlowieTheme.bg
            self.textView.textColor = FlowieTheme.text
            self.navigationController?.navigationBar.tintColor = FlowieTheme.accent
        }
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        if original.isEmpty && !readOnly {
            textView.becomeFirstResponder()
        }
    }

    func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
        saveDraft()
    }

    func saveDraft() {
        guard isViewLoaded, !readOnly else { return }
        textView.unmarkText()
        textView.resignFirstResponder()
        if !textView.text.utf8.elementsEqual(original.utf8) {
            original = textView.text
            save(original)
        }
    }
}
#endif
