import CoreGraphics
import Foundation
import ImageIO
import ScreenCaptureKit
import UniformTypeIdentifiers

@main
struct WindowGrab {
    static func main() async {
        guard CommandLine.arguments.count >= 2,
              let targetID = CGWindowID(CommandLine.arguments[1])
        else {
            fputs("usage: window_grab <window_id>\n", stderr)
            exit(2)
        }

        let content: SCShareableContent
        do {
            content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        } catch {
            fputs("sc_error: \(error)\n", stderr)
            exit(1)
        }

        guard let win = content.windows.first(where: { $0.windowID == targetID }) else {
            fputs("window_not_found: \(targetID)\n", stderr)
            exit(1)
        }

        let filter = SCContentFilter(desktopIndependentWindow: win)
        let cfg = SCStreamConfiguration()
        cfg.width = Int(win.frame.width * 2.0)
        cfg.height = Int(win.frame.height * 2.0)
        cfg.showsCursor = false
        cfg.ignoreShadowsSingleWindow = true
        cfg.scalesToFit = false

        print("ready \(cfg.width)x\(cfg.height)")
        fflush(stdout)

        while let line = readLine() {
            let trimmed = line.trimmingCharacters(in: .whitespacesAndNewlines)
            if trimmed.isEmpty { continue }
            if trimmed == "quit" { break }
            if trimmed.hasPrefix("snap ") {
                let outPath = String(trimmed.dropFirst(5))
                do {
                    let cgImg = try await SCScreenshotManager.captureImage(
                        contentFilter: filter,
                        configuration: cfg
                    )
                    let url = URL(fileURLWithPath: outPath)
                    guard let dest = CGImageDestinationCreateWithURL(
                        url as CFURL,
                        UTType.png.identifier as CFString,
                        1,
                        nil
                    ) else {
                        print("err destination")
                        fflush(stdout)
                        continue
                    }
                    CGImageDestinationAddImage(dest, cgImg, nil)
                    if CGImageDestinationFinalize(dest) {
                        print("ok")
                    } else {
                        print("err finalize")
                    }
                } catch {
                    print("err \(error.localizedDescription)")
                }
                fflush(stdout)
            }
        }
    }
}
