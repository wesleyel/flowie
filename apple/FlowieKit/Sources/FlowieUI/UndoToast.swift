#if canImport(UIKit)
import UIKit

/// The bar at the bottom of the page after a bullet is deleted: "Deleted · Undo" for a few
/// seconds, above the keyboard bar or the tab bar. Its Undo is Flowie's undo.
/// VoiceOver announces it, and its button stays reachable for longer.
final class UndoToast: UIView {
    var onUndo: (() -> Void)?
    private let surface = UIView()
    private let blur = UIVisualEffectView(effect: UIBlurEffect(style: .systemUltraThinMaterial))
    private let tintView = UIView()
    private let label = UILabel()
    private let dot = UILabel()
    private let button = UIButton(type: .system)
    private var hideWork: DispatchWorkItem?

    /// How long it stays: longer with VoiceOver, to swipe to its button.
    private var duration: TimeInterval { UIAccessibility.isVoiceOverRunning ? 10 : 4 }

    override init(frame: CGRect) {
        super.init(frame: frame)
        layer.cornerCurve = .continuous

        surface.translatesAutoresizingMaskIntoConstraints = false
        surface.clipsToBounds = true
        surface.layer.cornerCurve = .continuous
        addSubview(surface)

        blur.translatesAutoresizingMaskIntoConstraints = false
        blur.isUserInteractionEnabled = false
        surface.addSubview(blur)

        tintView.translatesAutoresizingMaskIntoConstraints = false
        tintView.isUserInteractionEnabled = false
        surface.addSubview(tintView)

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

        let stack = UIStackView(arrangedSubviews: [label, dot, button])
        stack.axis = .horizontal
        stack.alignment = .center
        stack.spacing = 6
        stack.translatesAutoresizingMaskIntoConstraints = false
        surface.addSubview(stack)
        NSLayoutConstraint.activate([
            surface.topAnchor.constraint(equalTo: topAnchor),
            surface.bottomAnchor.constraint(equalTo: bottomAnchor),
            surface.leadingAnchor.constraint(equalTo: leadingAnchor),
            surface.trailingAnchor.constraint(equalTo: trailingAnchor),
            blur.topAnchor.constraint(equalTo: surface.topAnchor),
            blur.bottomAnchor.constraint(equalTo: surface.bottomAnchor),
            blur.leadingAnchor.constraint(equalTo: surface.leadingAnchor),
            blur.trailingAnchor.constraint(equalTo: surface.trailingAnchor),
            tintView.topAnchor.constraint(equalTo: surface.topAnchor),
            tintView.bottomAnchor.constraint(equalTo: surface.bottomAnchor),
            tintView.leadingAnchor.constraint(equalTo: surface.leadingAnchor),
            tintView.trailingAnchor.constraint(equalTo: surface.trailingAnchor),
            stack.topAnchor.constraint(equalTo: surface.topAnchor, constant: 2),
            stack.bottomAnchor.constraint(equalTo: surface.bottomAnchor, constant: -2),
            stack.leadingAnchor.constraint(equalTo: surface.leadingAnchor, constant: 18),
            stack.trailingAnchor.constraint(equalTo: surface.trailingAnchor, constant: -10),
            heightAnchor.constraint(greaterThanOrEqualToConstant: 44),
        ])

        NotificationCenter.default.addObserver(
            self,
            selector: #selector(reduceTransparencyChanged),
            name: UIAccessibility.reduceTransparencyStatusDidChangeNotification,
            object: nil
        )
        registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitDisplayScale.self]) { (self: Self, _) in
            self.applyTheme()
        }
        applyTheme()

        alpha = 0
        isHidden = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let radius = bounds.height / 2
        layer.cornerRadius = radius
        surface.layer.cornerRadius = radius
        layer.shadowPath = UIBezierPath(roundedRect: bounds, cornerRadius: radius).cgPath
    }

    @objc private func reduceTransparencyChanged() {
        applyTheme()
    }

    private func applyTheme() {
        let reduce = UIAccessibility.isReduceTransparencyEnabled
        let dark = traitCollection.userInterfaceStyle == .dark
        let scale = max(traitCollection.displayScale, 1)

        blur.isHidden = reduce
        tintView.isHidden = reduce
        surface.backgroundColor = reduce ? FlowieTheme.surface : .clear
        tintView.backgroundColor = FlowieTheme.surface.withAlphaComponent(dark ? 0.65 : 0.72)

        surface.layer.borderWidth = 1 / scale
        surface.layer.borderColor = FlowieTheme.stroke.resolvedColor(with: traitCollection).cgColor

        layer.shadowColor = FlowieTheme.text.resolvedColor(with: traitCollection).cgColor
        layer.shadowOpacity = dark ? 0 : 0.12
        layer.shadowRadius = dark ? 0 : 12
        layer.shadowOffset = dark ? .zero : CGSize(width: 0, height: 4)
    }

    /// Show it (again, if it is up: the timer starts over).
    func show() {
        hideWork?.cancel()
        isHidden = false
        transform = alpha == 0 ? CGAffineTransform(translationX: 0, y: 12) : .identity
        UIView.animate(withDuration: 0.25, delay: 0, options: [.beginFromCurrentState, .allowUserInteraction]) {
            self.alpha = 1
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
        guard !isHidden else { return }
        UIView.animate(withDuration: 0.2, delay: 0, options: [.beginFromCurrentState]) {
            self.alpha = 0
        } completion: { _ in
            if self.alpha == 0 { self.isHidden = true }
        }
    }

    @objc private func undo() {
        hide()
        onUndo?()
    }
}
#endif
