// Renders Flowie's app icons across all platforms from an Icon Composer bundle (`Flowie.icon`).
// Requires Xcode's `actool` and `Icon Composer.app` (`ictool`), plus `iconutil`.
//
// Usage:
//   swift scripts/assets/make-icon.swift [--icon <Flowie.icon>] <out.iconset>
//   swift scripts/assets/make-icon.swift [--icon <Flowie.icon>] --icns <AppIcon.icns>
//   swift scripts/assets/make-icon.swift [--icon <Flowie.icon>] --ico <AppIcon.ico>
//   swift scripts/assets/make-icon.swift [--icon <Flowie.icon>] --png <icon.png>
//   swift scripts/assets/make-icon.swift [--icon <Flowie.icon>] --ios <AppIcon.appiconset>
//   swift scripts/assets/make-icon.swift [--icon <Flowie.icon>] --web <web/public/icons>
//   swift scripts/assets/make-icon.swift [--icon <Flowie.icon>] --all
//
// When `--icon` is omitted, reads `FLOWIE_ICON` or falls back to `../flowie-ui/assets/Flowie.icon`.
import AppKit
import CoreImage
import Foundation
import ImageIO
import UniformTypeIdentifiers

// MARK: - Subprocess & Tool Discovery

@discardableResult
func run(_ executable: String, _ args: [String]) -> String {
    let proc = Process()
    proc.executableURL = URL(fileURLWithPath: executable)
    proc.arguments = args
    let stdoutPipe = Pipe()
    let stderrPipe = Pipe()
    proc.standardOutput = stdoutPipe
    proc.standardError = stderrPipe
    try! proc.run()
    proc.waitUntilExit()
    let out = String(data: stdoutPipe.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8) ?? ""
    if proc.terminationStatus != 0 {
        let err = String(data: stderrPipe.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8) ?? ""
        fputs("command failed (\(proc.terminationStatus)): \(executable) \(args.joined(separator: " "))\n\(out)\n\(err)\n", stderr)
        exit(1)
    }
    return out
}

func findIctool() -> String {
    let devDir = run("/usr/bin/xcode-select", ["-p"]).trimmingCharacters(in: .whitespacesAndNewlines)
    let candidates = [
        "\(devDir)/../Applications/Icon Composer.app/Contents/Executables/ictool",
        "/Applications/Xcode.app/Contents/Applications/Icon Composer.app/Contents/Executables/ictool",
        "/Applications/Icon Composer.app/Contents/Executables/ictool",
    ]
    if let found = candidates.first(where: { FileManager.default.isExecutableFile(atPath: $0) }) {
        return found
    }
    fputs("error: could not locate Xcode's Icon Composer `ictool`\n", stderr)
    exit(1)
}

func resolveIconURL(explicit: String?) -> URL {
    let candidate = explicit
        ?? ProcessInfo.processInfo.environment["FLOWIE_ICON"]
        ?? URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
            .appendingPathComponent("../flowie-ui/assets/Flowie.icon").path
    let url = URL(fileURLWithPath: candidate).standardizedFileURL
    guard FileManager.default.fileExists(atPath: url.appendingPathComponent("icon.json").path) else {
        fputs("error: Flowie.icon not found at \(url.path) (pass --icon <path> or set FLOWIE_ICON)\n", stderr)
        exit(2)
    }
    return url
}

// MARK: - Image & Gradient Helpers

struct GradientSpec {
    let startColor: CGColor
    let endColor: CGColor
    let startPoint: CGPoint
    let endPoint: CGPoint
}

func parseExtendedSRGB(_ spec: String) -> CGColor {
    let parts = spec.split(separator: ":").last?.split(separator: ",").compactMap { Double($0) } ?? []
    precondition(parts.count == 4, "invalid color spec: \(spec)")
    return CGColor(srgbRed: parts[0], green: parts[1], blue: parts[2], alpha: parts[3])
}

func loadGradients(from iconURL: URL) -> (light: GradientSpec, dark: GradientSpec) {
    let data = try! Data(contentsOf: iconURL.appendingPathComponent("icon.json"))
    let json = try! JSONSerialization.jsonObject(with: data) as! [String: Any]
    let specs = json["fill-specializations"] as! [[String: Any]]

    func parseSpec(_ entry: [String: Any]) -> GradientSpec {
        let val = entry["value"] as! [String: Any]
        let stops = val["linear-gradient"] as! [String]
        let orient = val["orientation"] as! [String: [String: Double]]
        let start = orient["start"]!
        let stop = orient["stop"]!
        return GradientSpec(
            startColor: parseExtendedSRGB(stops[0]),
            endColor: parseExtendedSRGB(stops[1]),
            startPoint: CGPoint(x: start["x"]!, y: start["y"]!),
            endPoint: CGPoint(x: stop["x"]!, y: stop["y"]!)
        )
    }

    let lightEntry = specs.first { $0["appearance"] == nil }!
    let darkEntry = specs.first { ($0["appearance"] as? String) == "dark" } ?? lightEntry
    return (parseSpec(lightEntry), parseSpec(darkEntry))
}

func drawGradient(_ ctx: CGContext, size: CGFloat, spec: GradientSpec) {
    let cs = CGColorSpace(name: CGColorSpace.sRGB)!
    let grad = CGGradient(colorsSpace: cs, colors: [spec.startColor, spec.endColor] as CFArray, locations: [0, 1])!
    // icon.json coordinates are top-down; CGContext is bottom-up.
    let start = CGPoint(x: spec.startPoint.x * size, y: (1.0 - spec.startPoint.y) * size)
    let end = CGPoint(x: spec.endPoint.x * size, y: (1.0 - spec.endPoint.y) * size)
    ctx.drawLinearGradient(grad, start: start, end: end, options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
}

func loadCGImage(_ path: String) -> CGImage {
    let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil)!
    return CGImageSourceCreateImageAtIndex(src, 0, nil)!
}

func pngData(_ cg: CGImage) -> Data {
    let data = NSMutableData()
    let dest = CGImageDestinationCreateWithData(data, UTType.png.identifier as CFString, 1, nil)!
    CGImageDestinationAddImage(dest, cg, nil)
    CGImageDestinationFinalize(dest)
    return data as Data
}

func writePNG(_ cg: CGImage, to url: URL) {
    try! FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
    try! pngData(cg).write(to: url)
}

func downsample(_ cg: CGImage, to px: Int) -> CGImage {
    let cs = CGColorSpace(name: CGColorSpace.sRGB)!
    let ctx = CGContext(data: nil, width: px, height: px, bitsPerComponent: 8, bytesPerRow: 0,
                        space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.interpolationQuality = .high
    ctx.draw(cg, in: CGRect(x: 0, y: 0, width: px, height: px))
    return ctx.makeImage()!
}

/// Renders the combined SVG silhouette (`spine`, `lower`, `upper`) as solid white on transparent.
func renderSVGSilhouette(iconURL: URL, px: Int, scale: CGFloat = 1.0) -> CGImage {
    let cs = CGColorSpace(name: CGColorSpace.sRGB)!
    let ctx = CGContext(data: nil, width: px, height: px, bitsPerComponent: 8, bytesPerRow: 0,
                        space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    let s = CGFloat(px)
    ctx.saveGState()
    ctx.translateBy(x: s / 2, y: s / 2)
    ctx.scaleBy(x: scale, y: scale)
    ctx.translateBy(x: -s / 2, y: -s / 2)
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: false)
    for name in ["spine", "lower", "upper"] {
        let svgPath = iconURL.appendingPathComponent("Assets/\(name).svg").path
        let img = NSImage(contentsOfFile: svgPath)!
        img.draw(in: CGRect(x: 0, y: 0, width: s, height: s))
    }
    NSGraphicsContext.restoreGraphicsState()
    ctx.restoreGState()
    let colored = ctx.makeImage()!

    let monoCtx = CGContext(data: nil, width: px, height: px, bitsPerComponent: 8, bytesPerRow: 0,
                            space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    monoCtx.clip(to: CGRect(x: 0, y: 0, width: s, height: s), mask: colored)
    monoCtx.setFillColor(CGColor(srgbRed: 1, green: 1, blue: 1, alpha: 1))
    monoCtx.fill(CGRect(x: 0, y: 0, width: s, height: s))
    return monoCtx.makeImage()!
}

/// Extracts strictly the Folded-F glyph from an `ictool` render using the crisp SVG silhouette mask.
func cutGlyph(from renderedPath: String, mask: CGImage) -> CGImage {
    let fgCI = CIImage(contentsOf: URL(fileURLWithPath: renderedPath))!
    let maskCI = CIImage(cgImage: mask)
    let masked = CIFilter(name: "CIBlendWithAlphaMask", parameters: [
        kCIInputImageKey: fgCI,
        kCIInputBackgroundImageKey: CIImage.empty(),
        kCIInputMaskImageKey: maskCI,
    ])!.outputImage!.cropped(to: CGRect(x: 0, y: 0, width: mask.width, height: mask.height))
    return CIContext().createCGImage(masked, from: CGRect(x: 0, y: 0, width: mask.width, height: mask.height))!
}

func makeFullBleedIcon(glyph: CGImage, gradient: GradientSpec, scale: CGFloat, px: Int) -> CGImage {
    let cs = CGColorSpace(name: CGColorSpace.sRGB)!
    let ctx = CGContext(data: nil, width: px, height: px, bitsPerComponent: 8, bytesPerRow: 0,
                        space: cs, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
    ctx.interpolationQuality = .high
    let s = CGFloat(px)
    drawGradient(ctx, size: s, spec: gradient)
    let w = s * scale
    let inset = (s - w) / 2
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -s * 0.012),
                  blur: s * 0.032,
                  color: CGColor(srgbRed: 0, green: 0, blue: 0, alpha: 0.45))
    ctx.draw(glyph, in: CGRect(x: inset, y: inset, width: w, height: w))
    ctx.restoreGState()
    return ctx.makeImage()!
}

// MARK: - Platform Generators

/// Drops legacy `ARGB` PackBits chunks (`ic04` 16x16 and `ic05` 32x32) from a compiled `.icns`.
/// macOS IconServices wraps those legacy chunks in a light-gray outer plate on non-Retina 16px/32px
/// rendering, and `iconutil -c iconset` double-unpremultiplies their edges into white halos;
/// keeping only the PNG slices (`ic11` 32px, `ic12` 64px, `ic07`+, etc.) avoids both bugs.
func stripLegacyARGBChunks(icnsAt url: URL) {
    let data = try! Data(contentsOf: url)
    precondition(data.count >= 8 && String(data: data.prefix(4), encoding: .ascii) == "icns", "invalid icns")
    var kept = Data()
    var offset = 8
    while offset + 8 <= data.count {
        let tag = String(data: data[offset..<(offset + 4)], encoding: .ascii) ?? ""
        let size = data[(offset + 4)..<(offset + 8)].reduce(0) { ($0 << 8) | Int($1) }
        precondition(size >= 8 && offset + size <= data.count, "corrupt icns chunk at \(offset)")
        if tag != "ic04" && tag != "ic05" {
            kept.append(data[offset..<(offset + size)])
        }
        offset += size
    }
    var out = Data("icns".utf8)
    var totalBE = UInt32(8 + kept.count).bigEndian
    out.append(Data(bytes: &totalBE, count: 4))
    out.append(kept)
    try! out.write(to: url)
}

/// Compiles `Flowie.icon` with `actool` for macOS (`--minimum-deployment-target 10.12`) and returns
/// the compiled `.icns` URL and unpacked `.iconset` directory inside `tmpDir`.
func compileMacAssets(iconURL: URL, tmpDir: URL) -> (icns: URL, iconset: URL) {
    let compiledDir = tmpDir.appendingPathComponent("mac-compiled")
    try! FileManager.default.createDirectory(at: compiledDir, withIntermediateDirectories: true)
    let appIconName = iconURL.deletingPathExtension().lastPathComponent
    run("/usr/bin/xcrun", [
        "actool",
        "--compile", compiledDir.path,
        "--app-icon", appIconName,
        "--output-partial-info-plist", tmpDir.appendingPathComponent("partial.plist").path,
        "--platform", "macosx",
        "--minimum-deployment-target", "10.12",
        iconURL.path,
    ])
    let icns = compiledDir.appendingPathComponent("\(appIconName).icns")
    stripLegacyARGBChunks(icnsAt: icns)
    let iconset = tmpDir.appendingPathComponent("\(appIconName).iconset")
    run("/usr/bin/iconutil", ["-c", "iconset", icns.path, "-o", iconset.path])
    return (icns, iconset)
}

func writeICO(iconsetDir: URL, to outURL: URL) {
    let hiRes = loadCGImage(iconsetDir.appendingPathComponent("icon_512x512@2x.png").path)
    let entries: [(size: Int, data: Data)] = [
        (16, pngData(downsample(hiRes, to: 16))),
        (24, pngData(downsample(hiRes, to: 24))),
        (32, try! Data(contentsOf: iconsetDir.appendingPathComponent("icon_16x16@2x.png"))),
        (48, pngData(downsample(hiRes, to: 48))),
        (64, try! Data(contentsOf: iconsetDir.appendingPathComponent("icon_32x32@2x.png"))),
        (128, try! Data(contentsOf: iconsetDir.appendingPathComponent("icon_128x128.png"))),
        (256, try! Data(contentsOf: iconsetDir.appendingPathComponent("icon_256x256.png"))),
    ]

    var ico = Data()
    func appendLE16(_ v: UInt16) {
        var le = v.littleEndian
        ico.append(Data(bytes: &le, count: 2))
    }
    func appendLE32(_ v: UInt32) {
        var le = v.littleEndian
        ico.append(Data(bytes: &le, count: 4))
    }

    appendLE16(0) // reserved
    appendLE16(1) // type: ICO
    appendLE16(UInt16(entries.count))

    var offset = UInt32(6 + entries.count * 16)
    for entry in entries {
        let dim = UInt8(entry.size >= 256 ? 0 : entry.size)
        ico.append(dim)
        ico.append(dim)
        ico.append(0) // color count
        ico.append(0) // reserved
        appendLE16(1) // color planes
        appendLE16(32) // bits per pixel
        appendLE32(UInt32(entry.data.count))
        appendLE32(offset)
        offset += UInt32(entry.data.count)
    }
    for entry in entries {
        ico.append(entry.data)
    }

    try! FileManager.default.createDirectory(at: outURL.deletingLastPathComponent(), withIntermediateDirectories: true)
    try! ico.write(to: outURL)
}

func renderIctoolGlyphs(iconURL: URL, tmpDir: URL) -> (defaultGlyph: CGImage, darkGlyph: CGImage, tintedGlyph: CGImage) {
    let ictool = findIctool()
    let renderDir = tmpDir.appendingPathComponent("ictool")
    try! FileManager.default.createDirectory(at: renderDir, withIntermediateDirectories: true)

    func export(_ rendition: String, _ name: String) -> String {
        let out = renderDir.appendingPathComponent(name).path
        run(ictool, [
            iconURL.path, "--export-image",
            "--output-file", out,
            "--platform", "iOS",
            "--rendition", rendition,
            "--width", "1024",
            "--height", "1024",
            "--scale", "1",
        ])
        return out
    }

    let mask = renderSVGSilhouette(iconURL: iconURL, px: 1024, scale: 1.0)
    return (
        cutGlyph(from: export("Default", "ios-default.png"), mask: mask),
        cutGlyph(from: export("Dark", "ios-dark.png"), mask: mask),
        cutGlyph(from: export("ClearLight", "ios-clear-light.png"), mask: mask)
    )
}

func writeIOSAppIconSet(iconURL: URL, tmpDir: URL, to outDir: URL) {
    try! FileManager.default.createDirectory(at: outDir, withIntermediateDirectories: true)
    let (lightGrad, darkGrad) = loadGradients(from: iconURL)
    let glyphs = renderIctoolGlyphs(iconURL: iconURL, tmpDir: tmpDir)

    writePNG(makeFullBleedIcon(glyph: glyphs.defaultGlyph, gradient: lightGrad, scale: 1.0, px: 1024),
             to: outDir.appendingPathComponent("AppIcon.png"))
    writePNG(makeFullBleedIcon(glyph: glyphs.darkGlyph, gradient: darkGrad, scale: 1.0, px: 1024),
             to: outDir.appendingPathComponent("AppIcon-dark.png"))
    writePNG(glyphs.tintedGlyph,
             to: outDir.appendingPathComponent("AppIcon-tinted.png"))

    let images: [[String: Any]] = [
        ["filename": "AppIcon.png", "idiom": "universal", "platform": "ios", "size": "1024x1024"],
        [
            "appearances": [["appearance": "luminosity", "value": "dark"]],
            "filename": "AppIcon-dark.png", "idiom": "universal", "platform": "ios", "size": "1024x1024",
        ],
        [
            "appearances": [["appearance": "luminosity", "value": "tinted"]],
            "filename": "AppIcon-tinted.png", "idiom": "universal", "platform": "ios", "size": "1024x1024",
        ],
    ]
    let contents: [String: Any] = ["images": images, "info": ["author": "xcode", "version": 1]]
    let json = try! JSONSerialization.data(withJSONObject: contents, options: [.prettyPrinted, .sortedKeys])
    try! json.write(to: outDir.appendingPathComponent("Contents.json"))
}

func writeWebIcons(iconURL: URL, iconsetDir: URL, tmpDir: URL, to outDir: URL) {
    try! FileManager.default.createDirectory(at: outDir, withIntermediateDirectories: true)
    let (lightGrad, _) = loadGradients(from: iconURL)
    let glyphs = renderIctoolGlyphs(iconURL: iconURL, tmpDir: tmpDir)

    let hiRes = loadCGImage(iconsetDir.appendingPathComponent("icon_512x512@2x.png").path)
    let icon512 = try! Data(contentsOf: iconsetDir.appendingPathComponent("icon_512x512.png"))
    try! icon512.write(to: outDir.appendingPathComponent("icon-512.png"))
    writePNG(downsample(hiRes, to: 192), to: outDir.appendingPathComponent("icon-192.png"))

    writePNG(makeFullBleedIcon(glyph: glyphs.defaultGlyph, gradient: lightGrad, scale: 1.0, px: 180),
             to: outDir.appendingPathComponent("apple-touch-icon.png"))
    writePNG(makeFullBleedIcon(glyph: glyphs.defaultGlyph, gradient: lightGrad, scale: 0.80, px: 512),
             to: outDir.appendingPathComponent("maskable-512.png"))
    writePNG(makeFullBleedIcon(glyph: glyphs.defaultGlyph, gradient: lightGrad, scale: 0.80, px: 192),
             to: outDir.appendingPathComponent("maskable-192.png"))
    writePNG(renderSVGSilhouette(iconURL: iconURL, px: 512, scale: 0.80),
             to: outDir.appendingPathComponent("monochrome-512.png"))
}

// MARK: - CLI

func usage() -> Never {
    fputs("""
    usage: make-icon.swift [--icon <Flowie.icon>] <out.iconset>
           make-icon.swift [--icon <Flowie.icon>] --icns <AppIcon.icns>
           make-icon.swift [--icon <Flowie.icon>] --ico <AppIcon.ico>
           make-icon.swift [--icon <Flowie.icon>] --png <icon.png>
           make-icon.swift [--icon <Flowie.icon>] --ios <AppIcon.appiconset>
           make-icon.swift [--icon <Flowie.icon>] --web <web/public/icons>
           make-icon.swift [--icon <Flowie.icon>] --all
    """, stderr)
    exit(2)
}

var args = Array(CommandLine.arguments.dropFirst())
var explicitIcon: String?
if args.count >= 2 && args[0] == "--icon" {
    explicitIcon = args[1]
    args.removeFirst(2)
}

let iconURL = resolveIconURL(explicit: explicitIcon)
let tmpDir = FileManager.default.temporaryDirectory.appendingPathComponent("flowie-make-icon-\(UUID().uuidString)")
try! FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
defer { try? FileManager.default.removeItem(at: tmpDir) }

if args == ["--all"] {
    let root = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
    let mac = compileMacAssets(iconURL: iconURL, tmpDir: tmpDir)
    let icnsData = try! Data(contentsOf: mac.icns)
    try! icnsData.write(to: root.appendingPathComponent("assets/AppIcon.icns"))
    let pngData = try! Data(contentsOf: mac.iconset.appendingPathComponent("icon_256x256.png"))
    try! pngData.write(to: root.appendingPathComponent("assets/icon.png"))
    writeICO(iconsetDir: mac.iconset, to: root.appendingPathComponent("assets/AppIcon.ico"))
    writeIOSAppIconSet(iconURL: iconURL, tmpDir: tmpDir,
                       to: root.appendingPathComponent("apple/FlowieApp/Resources/Assets.xcassets/AppIcon.appiconset"))
    writeWebIcons(iconURL: iconURL, iconsetDir: mac.iconset, tmpDir: tmpDir,
                  to: root.appendingPathComponent("web/public/icons"))
} else if args.count == 2 && args[0] == "--icns" {
    let mac = compileMacAssets(iconURL: iconURL, tmpDir: tmpDir)
    let outURL = URL(fileURLWithPath: args[1])
    try! FileManager.default.createDirectory(at: outURL.deletingLastPathComponent(), withIntermediateDirectories: true)
    try! Data(contentsOf: mac.icns).write(to: outURL)
} else if args.count == 2 && args[0] == "--ico" {
    let mac = compileMacAssets(iconURL: iconURL, tmpDir: tmpDir)
    writeICO(iconsetDir: mac.iconset, to: URL(fileURLWithPath: args[1]))
} else if args.count == 2 && args[0] == "--png" {
    let mac = compileMacAssets(iconURL: iconURL, tmpDir: tmpDir)
    let outURL = URL(fileURLWithPath: args[1])
    try! FileManager.default.createDirectory(at: outURL.deletingLastPathComponent(), withIntermediateDirectories: true)
    try! Data(contentsOf: mac.iconset.appendingPathComponent("icon_256x256.png")).write(to: outURL)
} else if args.count == 2 && args[0] == "--ios" {
    writeIOSAppIconSet(iconURL: iconURL, tmpDir: tmpDir, to: URL(fileURLWithPath: args[1]))
} else if args.count == 2 && args[0] == "--web" {
    let mac = compileMacAssets(iconURL: iconURL, tmpDir: tmpDir)
    writeWebIcons(iconURL: iconURL, iconsetDir: mac.iconset, tmpDir: tmpDir, to: URL(fileURLWithPath: args[1]))
} else if args.count == 1 && !args[0].hasPrefix("-") {
    let mac = compileMacAssets(iconURL: iconURL, tmpDir: tmpDir)
    let outURL = URL(fileURLWithPath: args[0])
    try? FileManager.default.removeItem(at: outURL)
    try! FileManager.default.copyItem(at: mac.iconset, to: outURL)
} else {
    usage()
}
