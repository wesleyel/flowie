#if canImport(UIKit)
import FlowieFFI
import UIKit

/// What a row says about the bullets below it, at the end of its first line: a pill with the
/// children a fold hides, which opens the row, or the to-dos done and a thin bar. The numbers
/// are the core's (`flowie_doc::summary`), and the room it takes follows the desktop's rule.
final class RowSummaryView: UIControl {
    private enum Content: Equatable {
        case children(UInt32)
        case todos(done: UInt32, total: UInt32)
    }

    private let label = UILabel()
    private let pill = UIView()
    private let track = UIView()
    private let bar = UIView()
    private var content: Content?
    private var showsTrack = false
    private static let gap: CGFloat = 12
    private static let trackWidth: CGFloat = 56

    override init(frame: CGRect) {
        super.init(frame: frame)
        for view in [pill, track, label] {
            view.isUserInteractionEnabled = false
            addSubview(view)
        }
        track.addSubview(bar)
        label.textAlignment = .right
        // The row says all of this itself, and offers folding as an action.
        isAccessibilityElement = false
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    func update(row: RowView, metrics: RowMetrics, selecting: Bool) {
        content = row.childCount > 0 ? .children(row.childCount)
            : row.todosTotal > 0 ? .todos(done: row.todosDone, total: row.todosTotal) : nil
        label.font = metrics.summaryFont
        label.textColor = FlowieTheme.muted
        pill.backgroundColor = FlowieTheme.text.withAlphaComponent(0.06)
        track.backgroundColor = FlowieTheme.stroke
        bar.backgroundColor = FlowieTheme.accent
        switch content {
        case .children(let count): label.text = "\(count)"
        case .todos(let done, let total): label.text = "\(done) / \(total)"
        case nil: label.text = nil
        }
        // Everything but the pill lets touches through to the row.
        if case .children = content { isUserInteractionEnabled = !selecting } else { isUserInteractionEnabled = false }
        setNeedsLayout()
    }

    /// The width it takes from a line `width` wide, with the gap before it: none when the text
    /// would be left too narrow. The bar goes first, then the numbers.
    func room(in width: CGFloat, metrics: RowMetrics) -> CGFloat {
        showsTrack = false
        guard let content else { return 0 }
        let widest: String
        switch content {
        case .children(let count): widest = String(repeating: "0", count: max(2, String(count).count))
        case .todos(_, let total):
            // Checking the next one off must not move the words before it.
            let digits = String(repeating: "0", count: max(2, String(total).count))
            widest = "\(digits) / \(digits)"
        }
        let text = ceil((widest as NSString).size(withAttributes: [.font: metrics.summaryFont]).width) + Self.gap
        let em = metrics.font.pointSize
        if case .todos = content, width - text - Self.trackWidth - 8 >= 26 * em {
            showsTrack = true
            return text + Self.trackWidth + 8
        }
        return width - text >= 11 * em ? text : 0
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let text = label.intrinsicContentSize
        let midY = bounds.midY
        if case .children = content {
            let width = max(24, text.width + 14), height = text.height + 3
            pill.isHidden = false
            pill.frame = CGRect(x: bounds.maxX - width, y: midY - height / 2, width: width, height: height)
            pill.layer.cornerRadius = height / 2
            label.textAlignment = .center
            label.frame = pill.frame
        } else {
            pill.isHidden = true
            label.textAlignment = .right
            label.frame = CGRect(x: bounds.maxX - text.width, y: midY - text.height / 2, width: text.width, height: text.height)
        }
        track.isHidden = !showsTrack
        guard showsTrack, case .todos(let done, let total) = content else { return }
        track.frame = CGRect(x: bounds.minX + Self.gap, y: midY - 1.5, width: Self.trackWidth, height: 3)
        track.layer.cornerRadius = 1.5
        bar.frame = CGRect(x: 0, y: 0, width: Self.trackWidth * CGFloat(done) / CGFloat(max(1, total)), height: 3)
        bar.layer.cornerRadius = 1.5
    }

    /// A finger's worth of room around the pill, inside the row's own margin.
    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        let extra = max(0, 44 - bounds.height) / 2
        return bounds.insetBy(dx: min(0, (bounds.width - 44) / 2), dy: -extra).insetBy(dx: -8, dy: 0).contains(point)
    }
}
#endif
