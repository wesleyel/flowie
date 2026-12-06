import Foundation
import FlowieFFI

/// Block types supported on outline rows, in menu order.
public enum BlockKindOption: String, CaseIterable, Sendable {
    case h1
    case h2
    case h3
    case todo
    case bullet
    case numbered
    case quote
    case code
    case paragraph

    public var title: String {
        switch self {
        case .h1: return NSLocalizedString("Heading 1", comment: "Block type menu item")
        case .h2: return NSLocalizedString("Heading 2", comment: "Block type menu item")
        case .h3: return NSLocalizedString("Heading 3", comment: "Block type menu item")
        case .todo: return NSLocalizedString("To-do", comment: "Block type menu item")
        case .bullet: return NSLocalizedString("Bullet", comment: "Block type menu item")
        case .numbered: return NSLocalizedString("Numbered List", comment: "Block type menu item")
        case .quote: return NSLocalizedString("Quote", comment: "Block type menu item")
        case .code: return NSLocalizedString("Code Block", comment: "Block type menu item")
        case .paragraph: return NSLocalizedString("Paragraph", comment: "Block type menu item")
        }
    }

    public var symbol: String {
        switch self {
        case .h1: return "1.square"
        case .h2: return "2.square"
        case .h3: return "3.square"
        case .todo: return "checkmark.square"
        case .bullet: return "list.bullet"
        case .numbered: return "list.number"
        case .quote: return "text.quote"
        case .code: return "curlybraces"
        case .paragraph: return "paragraphsign"
        }
    }
}

#if canImport(UIKit)
import UIKit

/// Semantic text color options, matching `markup::COLORS` (`0..6`) plus `.clear` (`nil`).
public enum TextColorOption: CaseIterable, Equatable, Sendable {
    case red
    case orange
    case yellow
    case green
    case blue
    case purple
    case gray
    case clear

    public var colorIndex: UInt8? {
        switch self {
        case .red: return 0
        case .orange: return 1
        case .yellow: return 2
        case .green: return 3
        case .blue: return 4
        case .purple: return 5
        case .gray: return 6
        case .clear: return nil
        }
    }

    public var title: String {
        switch self {
        case .red: return NSLocalizedString("Red", comment: "Text color menu item")
        case .orange: return NSLocalizedString("Orange", comment: "Text color menu item")
        case .yellow: return NSLocalizedString("Yellow", comment: "Text color menu item")
        case .green: return NSLocalizedString("Green", comment: "Text color menu item")
        case .blue: return NSLocalizedString("Blue", comment: "Text color menu item")
        case .purple: return NSLocalizedString("Purple", comment: "Text color menu item")
        case .gray: return NSLocalizedString("Gray", comment: "Text color menu item")
        case .clear: return NSLocalizedString("Default", comment: "Text color menu item: remove custom color")
        }
    }

    public var uiColor: UIColor {
        if let idx = colorIndex {
            return MarkupColors.text[Int(idx) % MarkupColors.text.count]
        }
        return FlowieTheme.text
    }

    /// Circular color swatch image for UIKit menus.
    public var swatchImage: UIImage? {
        guard colorIndex != nil else {
            return UIImage(systemName: "circle.slash")
        }
        let size = CGSize(width: 16, height: 16)
        let renderer = UIGraphicsImageRenderer(size: size)
        let img = renderer.image { _ in
            let rect = CGRect(x: 2, y: 2, width: 12, height: 12)
            let path = UIBezierPath(ovalIn: rect)
            uiColor.setFill()
            path.fill()
        }
        return img.withRenderingMode(.alwaysOriginal)
    }

    public static func activeColor(in text: String, range: NSRange) -> UInt8? {
        let start = UInt32(max(0, range.location))
        let end = UInt32(max(range.location, range.location + range.length))
        return activeTextColor(text: text, start: start, end: end)
    }

    /// Toggle or apply `color` across `range` (UTF-16); re-applying the active color clears it.
    public static func apply(color: UInt8?, to text: String, range: NSRange) -> (text: String, selection: NSRange) {
        let start = UInt32(max(0, range.location))
        let end = UInt32(max(range.location, range.location + range.length))
        let current = activeTextColor(text: text, start: start, end: end)
        let target: UInt8? = (color != nil && current == color) ? nil : color
        let out = recolorText(text: text, start: start, end: end, color: target)
        return (out.text, NSRange(location: Int(out.start), length: Int(out.end) - Int(out.start)))
    }
}

/// The "Aa" format menu of the row being typed in: the keyboard
/// bar's Aa button on iPhone, the shortcuts bar's on iPad, and the desktop's keys. Each command
/// writes the desktop's markup (`toggleFormat`, from flowie-ffi: `markup::toggle_wrap` and
/// `markup::insert_link`), so a selection is wrapped or unwrapped, and a caret gets the pair.
extension TextFormat: CaseIterable {
    public static var allCases: [TextFormat] {
        [.bold, .italic, .strikethrough, .highlight, .code, .math, .displayMath, .link]
    }

    var title: String {
        switch self {
        case .bold: NSLocalizedString("Bold", comment: "Format menu item: **bold** text")
        case .italic: NSLocalizedString("Italic", comment: "Format menu item: *italic* text")
        case .strikethrough: NSLocalizedString("Strikethrough", comment: "Format menu item: ~~struck through~~ text")
        case .code: NSLocalizedString("Inline Code", comment: "Format menu item: `code` text")
        case .highlight: NSLocalizedString("Highlight", comment: "Format menu item: ==highlighted== text")
        case .math: NSLocalizedString("Inline Math", comment: "Format menu item: $math$ formula")
        case .displayMath: NSLocalizedString("Display Math", comment: "Format menu item: $$display math$$ formula")
        case .link: NSLocalizedString("Link", comment: "Format menu item: makes the selection a [link](https://)")
        }
    }

    var symbol: String {
        switch self {
        case .bold: "bold"
        case .italic: "italic"
        case .strikethrough: "strikethrough"
        case .code: "chevron.left.forwardslash.chevron.right"
        case .highlight: "highlighter"
        case .math: "function"
        case .displayMath: "sum"
        case .link: "link"
        }
    }

    /// The desktop's key (crates/flowie-app keymap), if it has one. ⌘B and ⌘I are the system's
    /// Bold and Italic, which the row's text view takes (`BulletTextView`).
    var key: (input: String, flags: UIKeyModifierFlags)? {
        switch self {
        case .bold: ("b", .command)
        case .italic: ("i", .command)
        case .strikethrough: nil
        case .code: ("e", .command)
        case .highlight: ("y", [.command, .shift])
        case .math: ("m", [.command, .control])
        case .displayMath: nil
        case .link: ("k", [.command, .shift])
        }
    }

    /// `text` with the command done to the selection `range` (UTF-16), and the new selection.
    func apply(to text: String, range: NSRange) -> (text: String, selection: NSRange) {
        let out = toggleFormat(text: text, start: UInt32(range.location), end: UInt32(range.location + range.length), format: self)
        return (out.text, NSRange(location: Int(out.start), length: Int(out.end) - Int(out.start)))
    }
}
#endif
