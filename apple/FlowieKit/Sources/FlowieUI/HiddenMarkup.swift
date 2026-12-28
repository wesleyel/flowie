import FlowieFFI
import Foundation

/// Which syntax of a bullet's stored text (`**`, `](https://…)`) the row being edited shows: what
/// the caret touches is in sight, the rest is hidden, and a formula elsewhere shows its result
/// (`editedMarkup`, from flowie-ffi). The text view keeps the stored text, so offsets, undo and
/// text being composed need no mapping; this says how the caret gets past what isn't shown.
/// Offsets are UTF-16.
public struct HiddenMarkup: Equatable {
    /// Hidden syntax, in order, those that touch joined.
    public private(set) var ranges: [Range<Int>] = []
    /// Syntax in sight, which the arrow keys step over whole.
    public private(set) var shown: [Range<Int>] = []
    public private(set) var formulas: [EditedFormula] = []

    public init() {}

    public init(_ edited: EditedMarkup) {
        for range in edited.hidden.map(\.range) {
            if let last = ranges.last, last.upperBound == range.lowerBound {
                ranges[ranges.count - 1] = last.lowerBound..<range.upperBound
            } else {
                ranges.append(range)
            }
        }
        shown = edited.shown.map(\.range)
        formulas = edited.formulas
    }

    /// Whether the text shows as it is stored, whatever the caret does.
    public var isEmpty: Bool { ranges.isEmpty && shown.isEmpty && formulas.isEmpty }

    /// The formula the caret touches, shown as source; the one it is inside of first.
    public func openFormula(at caret: Int) -> EditedFormula? {
        let open = formulas.filter(\.isOpen)
        return open.first { $0.span.range.lowerBound < caret && caret < $0.span.range.upperBound } ?? open.first
    }

    /// Out of the middle of hidden syntax, to its nearer edge. A formula's result is its first
    /// character's glyph, so past that is its right half: `isCaret` goes into the source there, to
    /// edit it; the end of a selection goes past the formula.
    public func snapped(_ offset: Int, isCaret: Bool = true) -> Int {
        let isInside = { (range: Range<Int>) in range.lowerBound < offset && offset < range.upperBound }
        if let formula = formulas.first(where: { !$0.isOpen && isInside($0.span.range) }) {
            return isCaret ? formula.source.range.upperBound : formula.span.range.upperBound
        }
        guard let hidden = ranges.first(where: isInside) else { return offset }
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

    /// Where Left goes from `offset`: over a character, or over syntax whole.
    public func left(of offset: Int, in text: String) -> Int? {
        let end = skippingLeft(offset)
        return shown.first { $0.lowerBound < end && end <= $0.upperBound }?.lowerBound ?? before(offset, in: text)?.location
    }

    /// Where Right goes from `offset`. At the end of what is shown, out of the formatting the
    /// text ends with.
    public func right(of offset: Int, in text: String) -> Int {
        let start = skippingRight(offset)
        return shown.first { $0.lowerBound <= start && start < $0.upperBound }?.upperBound
            ?? after(offset, in: text).map(NSMaxRange) ?? (text as NSString).length
    }
}

extension TextSpan {
    var range: Range<Int> { Int(start)..<Int(end) }
    var nsRange: NSRange { NSRange(range) }
}
