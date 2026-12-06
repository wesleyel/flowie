#if DEBUG && canImport(UIKit)
import CoreGraphics
import Foundation

/// Debug builds only: the states of the App Store screenshots (scripts/screenshots/ios.py) and
/// Simulator layout tests, set by launch arguments:
///
/// - `-FlowieSearch <query>`: opens Jump pre-filled with `query`.
/// - `-FlowieCapture <text>`: a quick capture in today's journal with `text` already typed, the
///   caret after it (so the keyboard is up).
/// - `-FlowieTestWidth <pts>`: constrains the shell container width (e.g. `375` on iPad Simulator
///   to deterministically test narrow Split View / Stage Manager layout).
enum ScreenshotArguments {
    static var testWidthOverride: CGFloat? {
        let args = ProcessInfo.processInfo.arguments
        if let idx = args.firstIndex(of: "-FlowieTestWidth"), idx + 1 < args.count,
           let val = Double(args[idx + 1]), val > 0 {
            return CGFloat(val)
        }
        let ud = UserDefaults.standard.double(forKey: "FlowieTestWidth")
        return ud > 0 ? CGFloat(ud) : nil
    }

    @MainActor static func apply(to nav: Navigation, store: OutlineStore) {
        let arguments = UserDefaults.standard
        if let query = arguments.string(forKey: "FlowieSearch") {
            nav.presentJump(query: query, autoFocus: false)
        }
        if let text = arguments.string(forKey: "FlowieCapture") {
            try? store.captureToday(typed: text)
        }
    }
}
#endif
