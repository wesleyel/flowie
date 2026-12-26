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
    /// the desktop draws rows not being edited (`flowie-ui/src/text/rich.rs`).
    func attributed(base: [NSAttributedString.Key: Any], font: UIFont, completed: Bool, scale: CGFloat = 3, maxWidth: CGFloat? = nil) -> NSAttributedString {
        let out = NSMutableAttributedString()
        for piece in pieces {
            let run = piece.run
            let attributes = Self.attributes(of: run, shownAsText: piece.math == nil, base: base, font: font, completed: completed)
            if let math = piece.math {
                let fg = (attributes[.foregroundColor] as? UIColor) ?? (completed ? FlowieTheme.faint : FlowieTheme.text)
                let attachment = MathAttachment.make(math: math, font: (attributes[.font] as? UIFont) ?? font, foreground: fg, scale: scale, maxWidth: maxWidth)
                let attached = NSMutableAttributedString(attachment: attachment)
                var attachmentAttrs: [NSAttributedString.Key: Any] = [:]
                if let para = attributes[.paragraphStyle] {
                    attachmentAttrs[.paragraphStyle] = para
                }
                if let baseline = attributes[.baselineOffset] {
                    attachmentAttrs[.baselineOffset] = baseline
                }
                if let bg = attributes[.backgroundColor] {
                    attachmentAttrs[.backgroundColor] = bg
                }
                if let strike = attributes[.strikethroughStyle] {
                    attachmentAttrs[.strikethroughStyle] = strike
                }
                if !attachmentAttrs.isEmpty {
                    attached.addAttributes(attachmentAttrs, range: NSRange(location: 0, length: attached.length))
                }
                out.append(attached)
                continue
            }
            out.append(NSAttributedString(string: piece.text, attributes: attributes))
        }
        return out
    }

    /// The stored text with its markup's look, for the row being edited: laid out as
    /// `attributed` lays it out, with the syntax there but hidden (`HidingLayoutDelegate`).
    static func editable(_ stored: String, runs: [MarkupRun], base: [NSAttributedString.Key: Any], font: UIFont, completed: Bool) -> NSAttributedString {
        let out = NSMutableAttributedString(string: stored, attributes: base)
        for run in runs where run.end > run.start {
            var attributes = Self.attributes(of: run, shownAsText: true, base: base, font: font, completed: completed)
            if run.kind == .marker { attributes[.flowieHidden] = true }
            out.setAttributes(attributes, range: NSRange(location: Int(run.start), length: Int(run.end - run.start)))
        }
        return out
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
    /// Syntax the row being edited keeps but doesn't show.
    static let flowieHidden = NSAttributedString.Key("flowieHidden")
}

/// Lays hidden syntax out as characters without width that draw nothing. (With no glyphs at all,
/// a link that starts a line loses its underline.)
final class HidingLayoutDelegate: NSObject, NSLayoutManagerDelegate {
    @MainActor static let shared = HidingLayoutDelegate()

    func layoutManager(
        _ layoutManager: NSLayoutManager,
        shouldGenerateGlyphs glyphs: UnsafePointer<CGGlyph>,
        properties: UnsafePointer<NSLayoutManager.GlyphProperty>,
        characterIndexes: UnsafePointer<Int>,
        font: UIFont,
        forGlyphRange range: NSRange
    ) -> Int {
        guard let storage = layoutManager.textStorage, range.length > 0,
              storage.attribute(.flowieHidden, at: characterIndexes[0], effectiveRange: nil) != nil else { return 0 }
        // The glyphs given share their attributes, so all of them are hidden.
        let hidden = [NSLayoutManager.GlyphProperty](repeating: .controlCharacter, count: range.length)
        layoutManager.setGlyphs(glyphs, properties: hidden, characterIndexes: characterIndexes, font: font, forGlyphRange: range)
        return range.length
    }

    func layoutManager(
        _ layoutManager: NSLayoutManager,
        shouldUse action: NSLayoutManager.ControlCharacterAction,
        forControlCharacterAt index: Int
    ) -> NSLayoutManager.ControlCharacterAction {
        layoutManager.textStorage?.attribute(.flowieHidden, at: index, effectiveRange: nil) == nil ? action : .zeroAdvancement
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
