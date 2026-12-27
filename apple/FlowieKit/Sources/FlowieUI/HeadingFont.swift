#if canImport(UIKit)
import UIKit

/// The face of page titles and headings. Each one ships with iOS; Chinese in all of them is
/// the system's own.
enum HeadingFace: String, CaseIterable {
    case system, serif, rounded

    private static let defaultsKey = "flowie.headingFace"

    static var current: HeadingFace {
        get { FlowieTheme.defaults.string(forKey: defaultsKey).flatMap(HeadingFace.init) ?? .system }
        set {
            guard newValue != current else { return }
            FlowieTheme.defaults.set(newValue.rawValue, forKey: defaultsKey)
            FlowieTheme.refresh()
        }
    }

    var name: String {
        switch self {
        case .system: NSLocalizedString("System Font", comment: "Heading font choice")
        case .serif: NSLocalizedString("Serif", comment: "Heading font choice")
        case .rounded: NSLocalizedString("Rounded", comment: "Heading font choice")
        }
    }

    func font(ofSize size: CGFloat) -> UIFont {
        let system = UIFont.systemFont(ofSize: size, weight: .bold)
        let design: UIFontDescriptor.SystemDesign = switch self {
        case .system: .default
        case .serif: .serif
        case .rounded: .rounded
        }
        return system.fontDescriptor.withDesign(design).map { UIFont(descriptor: $0, size: size) } ?? system
    }
}

extension FlowieTheme {
    /// Page titles and headings.
    static func headingFont(ofSize size: CGFloat) -> UIFont {
        HeadingFace.current.font(ofSize: size)
    }
}
#endif
