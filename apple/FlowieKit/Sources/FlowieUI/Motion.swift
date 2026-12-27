import SwiftUI
#if canImport(UIKit)
import UIKit
#endif

/// The app's motion, in the durations and curves of the desktop's (`flowie-ui`'s `anim`).
/// Every animation goes through here, so Reduce Motion turns all of them off: things then go
/// straight to where they were going.
public enum Motion {
    public static var isReduced: Bool {
        #if canImport(UIKit)
        UIAccessibility.isReduceMotionEnabled
        #else
        false
        #endif
    }

    /// Bars changing shape, months turning: what stays in place.
    static let standard: TimeInterval = 0.24
    /// The sidebar drawer and pages sliding.
    static let slide: TimeInterval = 0.235
    /// A control answering a finger.
    static let press: TimeInterval = 0.12

    public static var standardAnimation: Animation? {
        isReduced ? nil : .easeInOut(duration: standard)
    }

    public static var slideAnimation: Animation? {
        isReduced ? nil : .timingCurve(0.29, 0.21, 0.24, 1, duration: slide)
    }

    public static var pressAnimation: Animation? {
        isReduced ? nil : .easeOut(duration: press)
    }

    #if canImport(UIKit)
    /// `UIView.animate` from wherever the views are now, or at once with Reduce Motion.
    @MainActor
    static func animate(_ changes: @escaping () -> Void, completion: @escaping () -> Void = {}) {
        guard !isReduced else {
            changes()
            completion()
            return
        }
        UIView.animate(withDuration: standard, delay: 0, options: [.beginFromCurrentState, .allowUserInteraction, .curveEaseInOut]) {
            changes()
        } completion: { _ in
            completion()
        }
    }
    #endif
}

extension View {
    /// A finger's worth of room (44 pt) around a control drawn smaller.
    func tapTarget() -> some View {
        frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
    }
}
