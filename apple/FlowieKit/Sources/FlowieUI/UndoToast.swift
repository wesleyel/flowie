#if canImport(UIKit)
import UIKit

/// The bar at the bottom of the page after a bullet is deleted: "Deleted · Undo" for a few
/// seconds, above the keyboard bar or the tab bar. Its Undo is Flowie's undo.
/// VoiceOver announces it, and its button stays reachable for longer.
final class UndoToast: UIView {
    var onUndo: (() -> Void)?
    /// Glass can't be faded: it comes and goes with its effect, and only what's on it fades.
    private let glass = UIVisualEffectView(effect: nil)
    private let stack = UIStackView()
    private var isShown = false
    private let label = UILabel()
    private let dot = UILabel()
    private let button = UIButton(type: .system)
    private var hideWork: DispatchWorkItem?

    /// How long it stays: longer with VoiceOver, to swipe to its button.
    private var duration: TimeInterval { UIAccessibility.isVoiceOverRunning ? 10 : 4 }

    override init(frame: CGRect) {
        super.init(frame: frame)
        glass.translatesAutoresizingMaskIntoConstraints = false
        glass.cornerConfiguration = .capsule()
        addSubview(glass)

        label.text = NSLocalizedString("Deleted", comment: "The bar shown after a bullet is deleted, before its Undo button")
        label.font = .preferredFont(forTextStyle: .subheadline)
        label.adjustsFontForContentSizeCategory = true
        label.textColor = FlowieTheme.text

        dot.text = "·"
        dot.font = label.font
        dot.adjustsFontForContentSizeCategory = true
        dot.textColor = FlowieTheme.muted
        dot.isAccessibilityElement = false

        var config = UIButton.Configuration.plain()
        config.baseForegroundColor = FlowieTheme.accent
        config.title = NSLocalizedString("Undo", comment: "Keyboard bar button; hold to redo")
        config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { attributes in
            var attributes = attributes
            attributes.font = UIFontMetrics(forTextStyle: .subheadline).scaledFont(for: .systemFont(ofSize: 15, weight: .semibold))
            return attributes
        }
        config.contentInsets = NSDirectionalEdgeInsets(top: 8, leading: 6, bottom: 8, trailing: 6)
        button.configuration = config
        button.tintColor = FlowieTheme.accent
        button.addTarget(self, action: #selector(undo), for: .touchUpInside)
        button.accessibilityHint = NSLocalizedString("Brings back the deleted bullet", comment: "VoiceOver hint of the Undo button after a delete")

        [label, dot, button].forEach(stack.addArrangedSubview)
        stack.axis = .horizontal
        stack.alignment = .center
        stack.spacing = 6
        stack.translatesAutoresizingMaskIntoConstraints = false
        glass.contentView.addSubview(stack)
        NSLayoutConstraint.activate([
            glass.topAnchor.constraint(equalTo: topAnchor),
            glass.bottomAnchor.constraint(equalTo: bottomAnchor),
            glass.leadingAnchor.constraint(equalTo: leadingAnchor),
            glass.trailingAnchor.constraint(equalTo: trailingAnchor),
            stack.topAnchor.constraint(equalTo: glass.topAnchor, constant: 2),
            stack.bottomAnchor.constraint(equalTo: glass.bottomAnchor, constant: -2),
            stack.leadingAnchor.constraint(equalTo: glass.leadingAnchor, constant: 18),
            stack.trailingAnchor.constraint(equalTo: glass.trailingAnchor, constant: -10),
            heightAnchor.constraint(greaterThanOrEqualToConstant: 44),
        ])

        stack.alpha = 0
        isHidden = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    /// Show it (again, if it is up: the timer starts over).
    func show() {
        hideWork?.cancel()
        isHidden = false
        transform = isShown ? .identity : CGAffineTransform(translationX: 0, y: 12)
        isShown = true
        Motion.animate {
            self.glass.effect = UIGlassEffect(style: .regular)
            self.stack.alpha = 1
            self.transform = .identity
        }
        UIAccessibility.post(notification: .announcement, argument: NSLocalizedString("Deleted", comment: "The bar shown after a bullet is deleted, before its Undo button"))
        let work = DispatchWorkItem { [weak self] in self?.hide() }
        hideWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + duration, execute: work)
    }

    func hide() {
        hideWork?.cancel()
        hideWork = nil
        guard isShown else { return }
        isShown = false
        Motion.animate {
            self.glass.effect = nil
            self.stack.alpha = 0
        } completion: {
            if !self.isShown { self.isHidden = true }
        }
    }

    @objc private func undo() {
        hide()
        onUndo?()
    }
}
#endif
