import FlowieFFI
import Foundation

/// Where the syntax of a bullet's stored text is (`**`, `](https://…)`), which the row hides
/// while it is edited too. The text view keeps the stored text, so offsets, undo and text being
/// composed need no mapping; this says how the caret gets past what isn't shown.
/// Offsets are UTF-16.
public struct HiddenMarkup: Equatable {
    /// In order, those that touch joined.
    public private(set) var ranges: [Range<Int>] = []

    public init() {}

    public init(runs: [MarkupRun]) {
        for run in runs where run.kind == .marker && run.end > run.start {
            let range = Int(run.start)..<Int(run.end)
            if let last = ranges.last, last.upperBound == range.lowerBound {
                ranges[ranges.count - 1] = last.lowerBound..<range.upperBound
            } else {
                ranges.append(range)
            }
        }
    }

    public var isEmpty: Bool { ranges.isEmpty }

    /// Out of the middle of hidden syntax, to its nearer edge.
    public func snapped(_ offset: Int) -> Int {
        guard let hidden = ranges.first(where: { $0.lowerBound < offset && offset < $0.upperBound }) else { return offset }
        return offset - hidden.lowerBound <= hidden.upperBound - offset ? hidden.lowerBound : hidden.upperBound
    }

    /// The same place on screen, before any hidden syntax that ends there.
    public func skippingLeft(_ offset: Int) -> Int {
        ranges.first { $0.lowerBound < offset && offset <= $0.upperBound }?.lowerBound ?? offset
    }

    /// The same place on screen, after any hidden syntax that starts there.
    public func skippingRight(_ offset: Int) -> Int {
        ranges.first { $0.lowerBound <= offset && offset < $0.upperBound }?.upperBound ?? offset
    }

    /// What Backspace takes with the caret at `offset`: the character shown before it (none at
    /// the start of what is shown).
    public func before(_ offset: Int, in text: String) -> NSRange? {
        let end = skippingLeft(offset)
        guard end > 0 else { return nil }
        return (text as NSString).rangeOfComposedCharacterSequence(at: end - 1)
    }

    /// What Delete takes with the caret at `offset`: the character shown after it.
    public func after(_ offset: Int, in text: String) -> NSRange? {
        let start = skippingRight(offset)
        guard start < (text as NSString).length else { return nil }
        return (text as NSString).rangeOfComposedCharacterSequence(at: start)
    }
}
