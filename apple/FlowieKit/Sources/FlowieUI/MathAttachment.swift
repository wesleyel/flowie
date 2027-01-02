import Foundation
import FlowieFFI

/// Delimiter stripping and CoreGraphics rendering for RaTeX `MathScene` formulas.
public enum MathFormula {
    /// Strip `$` or `$$` delimiters from a `.math` markup slice.
    public static func extractMathSource(_ raw: String, display: Bool) -> String {
        if display {
            if raw.hasPrefix("$$"), raw.hasSuffix("$$"), raw.count >= 4 {
                return String(raw.dropFirst(2).dropLast(2))
            }
        } else {
            if raw.hasPrefix("$"), raw.hasSuffix("$"), raw.count >= 2 {
                return String(raw.dropFirst().dropLast())
            }
        }
        return raw
    }
}

#if canImport(UIKit)
import CoreGraphics
import UIKit

/// A formula laid out for the text around it: its picture, and how far it reaches above the
/// line's baseline.
final class FormulaPicture: NSObject {
    let image: UIImage
    let size: CGSize
    let ascent: CGFloat
    private let key: String

    fileprivate init(image: UIImage, size: CGSize, ascent: CGFloat, key: String) {
        (self.image, self.size, self.ascent, self.key) = (image, size, ascent, key)
    }

    override func isEqual(_ object: Any?) -> Bool { (object as? FormulaPicture)?.key == key }
    override var hash: Int { key.hashValue }
}

enum MathAttachment {
    private static let cache = NSCache<NSString, UIImage>()
    // Change when the paint-only rendering policy changes; never reuse a differently rasterized image.
    private static let rasterRevision = 2
    /// How much bigger than the text a formula on its own shows.
    static let displayScale: CGFloat = 1.12

    static func make(
        math: RenderedText.MathItem,
        font: UIFont,
        foreground: UIColor,
        scale: CGFloat,
        maxWidth: CGFloat? = nil
    ) -> NSTextAttachment {
        let picture = picture(math: math, font: font, foreground: foreground, scale: scale, maxWidth: maxWidth)
        let attachment = NSTextAttachment()
        attachment.image = picture.image
        attachment.bounds = CGRect(x: 0, y: picture.ascent - picture.size.height, width: picture.size.width, height: picture.size.height)
        return attachment
    }

    /// `minFit`: how far a formula wider than `maxWidth` shrinks; past that it stays wider.
    static func picture(
        math: RenderedText.MathItem,
        font: UIFont,
        foreground: UIColor,
        scale: CGFloat,
        maxWidth: CGFloat? = nil,
        minFit: CGFloat = 0.35
    ) -> FormulaPicture {
        let rawPtSize = math.display ? font.pointSize * displayScale : font.pointSize
        let renderScale = max(2, scale)
        let padX: CGFloat = 1
        let naturalWidth = CGFloat(math.scene.width) * rawPtSize
        let ptSize: CGFloat
        if let maxWidth, maxWidth > padX * 2 + 8, naturalWidth + padX * 2 > maxWidth {
            let fitFactor = max(minFit, (maxWidth - padX * 2) / max(1, naturalWidth))
            ptSize = rawPtSize * fitFactor
        } else {
            ptSize = rawPtSize
        }
        let width = max(2, ceil(CGFloat(math.scene.width) * ptSize) + padX * 2)
        let height = max(2, ceil(CGFloat(math.scene.height + math.scene.depth) * ptSize))
        let size = CGSize(width: width, height: height)

        let lightFG = foreground.resolvedColor(with: UITraitCollection(userInterfaceStyle: .light))
        let darkFG = foreground.resolvedColor(with: UITraitCollection(userInterfaceStyle: .dark))
        // Include the requested preference AND the actual backend revision. A whole-formula
        // Classic fallback under STIX must not masquerade as STIX, and switching preferences
        // must also change FormulaPicture equality so TextKit remeasures the attachment.
        // Use the exact target size/scale (rounding to a bucket could move a snapped rule).
        let key = "\(rasterRevision)|\(mathFontChoiceId(choice: math.requestedFont))|\(math.renderRevision)|\(math.display ? 1 : 0)|\(ptSize)|\(renderScale)|\(rgbaHex(lightFG))|\(rgbaHex(darkFG))|\(math.raw)"

        let dynamicImage: UIImage
        if let cached = cache.object(forKey: key as NSString) {
            dynamicImage = cached
        } else {
            let lightImg = renderScene(math.scene, size: size, ptSize: ptSize, padX: padX, scale: renderScale, foreground: lightFG)
            let darkImg = renderScene(math.scene, size: size, ptSize: ptSize, padX: padX, scale: renderScale, foreground: darkFG)
            let asset = UIImageAsset()
            asset.register(lightImg, with: UITraitCollection(userInterfaceStyle: .light))
            asset.register(darkImg, with: UITraitCollection(userInterfaceStyle: .dark))
            let resolved = asset.image(with: UITraitCollection.current)
            cache.setObject(resolved, forKey: key as NSString)
            dynamicImage = resolved
        }
        return FormulaPicture(image: dynamicImage, size: size, ascent: CGFloat(math.scene.height) * ptSize, key: key)
    }

    private static func rgbaHex(_ color: UIColor) -> String {
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        color.getRed(&r, green: &g, blue: &b, alpha: &a)
        return String(format: "%02X%02X%02X%02X", Int(r * 255), Int(g * 255), Int(b * 255), Int(a * 255))
    }

    private static func resolveColor(_ c: MathColor, foreground: UIColor) -> UIColor {
        if c.usesForeground {
            return foreground.withAlphaComponent(CGFloat(c.a))
        }
        return UIColor(red: CGFloat(c.r), green: CGFloat(c.g), blue: CGFloat(c.b), alpha: CGFloat(c.a))
    }

    private static func renderScene(
        _ scene: MathScene,
        size: CGSize,
        ptSize: CGFloat,
        padX: CGFloat,
        scale: CGFloat,
        foreground: UIColor
    ) -> UIImage {
        let format = UIGraphicsImageRendererFormat()
        format.scale = scale
        format.opaque = false
        return UIGraphicsImageRenderer(size: size, format: format).image { ctx in
            let cg = ctx.cgContext
            for item in scene.items {
                switch item {
                case .path(let commands, let fill, let color):
                    let path = CGMutablePath()
                    for cmd in commands {
                        switch cmd {
                        case .moveTo(let x, let y):
                            path.move(to: CGPoint(x: CGFloat(x) * ptSize + padX, y: CGFloat(y) * ptSize))
                        case .lineTo(let x, let y):
                            path.addLine(to: CGPoint(x: CGFloat(x) * ptSize + padX, y: CGFloat(y) * ptSize))
                        case .quadTo(let x1, let y1, let x, let y):
                            path.addQuadCurve(
                                to: CGPoint(x: CGFloat(x) * ptSize + padX, y: CGFloat(y) * ptSize),
                                control: CGPoint(x: CGFloat(x1) * ptSize + padX, y: CGFloat(y1) * ptSize)
                            )
                        case .cubicTo(let x1, let y1, let x2, let y2, let x, let y):
                            path.addCurve(
                                to: CGPoint(x: CGFloat(x) * ptSize + padX, y: CGFloat(y) * ptSize),
                                control1: CGPoint(x: CGFloat(x1) * ptSize + padX, y: CGFloat(y1) * ptSize),
                                control2: CGPoint(x: CGFloat(x2) * ptSize + padX, y: CGFloat(y2) * ptSize)
                            )
                        case .close:
                            path.closeSubpath()
                        }
                    }
                    let resolved = resolveColor(color, foreground: foreground)
                    cg.saveGState()
                    cg.addPath(path)
                    if fill {
                        cg.setFillColor(resolved.cgColor)
                        cg.fillPath()
                    } else {
                        cg.setStrokeColor(resolved.cgColor)
                        cg.setLineWidth(max(0.04 * ptSize, 1.0 / scale))
                        cg.setLineCap(.round)
                        cg.setLineJoin(.round)
                        cg.strokePath()
                    }
                    cg.restoreGState()

                case .rule(let x, let y, let width, let thickness, let dashed, let color):
                    let resolved = resolveColor(color, foreground: foreground)
                    // The render target's scale (not the screen's nominal resolution)
                    // determines its pixel grid. Share the rule policy with GPUI.
                    guard let span = mathRuleRasterSpan(
                        center: Double(CGFloat(y) * ptSize),
                        thickness: Double(CGFloat(thickness) * ptSize),
                        scale: Double(scale)
                    ) else { continue }
                    let top = CGFloat(span.top)
                    let h = CGFloat(span.height)
                    let x0 = CGFloat(x) * ptSize + padX
                    let w = CGFloat(width) * ptSize
                    let cy = top + h / 2
                    cg.saveGState()
                    if dashed {
                        cg.setStrokeColor(resolved.cgColor)
                        cg.setLineWidth(h)
                        cg.setLineDash(phase: 0, lengths: [max(2, 0.18 * ptSize), max(1.5, 0.12 * ptSize)])
                        cg.move(to: CGPoint(x: x0, y: cy))
                        cg.addLine(to: CGPoint(x: x0 + w, y: cy))
                        cg.strokePath()
                    } else {
                        cg.setFillColor(resolved.cgColor)
                        cg.fill(CGRect(x: x0, y: top, width: w, height: h))
                    }
                    cg.restoreGState()

                case .rect(let x, let y, let width, let height, let color):
                    let resolved = resolveColor(color, foreground: foreground)
                    cg.saveGState()
                    cg.setFillColor(resolved.cgColor)
                    cg.fill(CGRect(
                        x: CGFloat(x) * ptSize + padX,
                        y: CGFloat(y) * ptSize,
                        width: CGFloat(width) * ptSize,
                        height: CGFloat(height) * ptSize
                    ))
                    cg.restoreGState()

                case .text(let x, let y, let textScale, let text, let bold, let italic, let color):
                    let resolved = resolveColor(color, foreground: foreground)
                    let fSize = max(6, ptSize * CGFloat(textScale))
                    var textFont = UIFont.systemFont(ofSize: fSize, weight: bold ? .bold : .regular)
                    if italic || bold {
                        var traits: UIFontDescriptor.SymbolicTraits = []
                        if bold { traits.insert(.traitBold) }
                        if italic { traits.insert(.traitItalic) }
                        if let desc = textFont.fontDescriptor.withSymbolicTraits(traits) {
                            textFont = UIFont(descriptor: desc, size: fSize)
                        }
                    }
                    let attrs: [NSAttributedString.Key: Any] = [
                        .font: textFont,
                        .foregroundColor: resolved,
                    ]
                    let drawPoint = CGPoint(
                        x: CGFloat(x) * ptSize + padX,
                        y: CGFloat(y) * ptSize - textFont.ascender
                    )
                    (text as NSString).draw(at: drawPoint, withAttributes: attrs)
                }
            }
        }
    }
}
#endif
