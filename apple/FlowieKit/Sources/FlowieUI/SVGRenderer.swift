#if canImport(UIKit)
import CoreGraphics
import Foundation
import UIKit

/// Lightweight public-SDK SVG renderer (`XMLParser` + `CoreGraphics`) for `.svg` outline images
/// (Lucide icons, Typst/dsviz diagrams, flowcharts). Zero private frameworks.
enum SVGRenderer {
    static func render(atPath path: String, targetSize: CGSize, scale: CGFloat) -> UIImage? {
        guard let data = try? Data(contentsOf: URL(fileURLWithPath: path)), !data.isEmpty else {
            return nil
        }
        return render(data: data, targetSize: targetSize, scale: scale)
    }

    static func render(data: Data, targetSize: CGSize, scale: CGFloat, currentColor: UIColor = UIColor(red: 28 / 255, green: 27 / 255, blue: 34 / 255, alpha: 1)) -> UIImage? {
        let doc = SVGDocumentParser.parse(data: data)
        let logicalWidth = max(1, targetSize.width)
        let logicalHeight = max(1, targetSize.height)
        let outSize = CGSize(width: logicalWidth, height: logicalHeight)

        let format = UIGraphicsImageRendererFormat()
        format.scale = max(1, scale)
        format.opaque = false
        let renderer = UIGraphicsImageRenderer(size: outSize, format: format)

        guard let root = doc, root.viewBox.width > 0, root.viewBox.height > 0 else {
            return fallbackBadge(size: outSize, scale: scale)
        }

        var drawnShapes = 0
        let image = renderer.image { ctx in
            let cg = ctx.cgContext
            let vb = root.viewBox
            let sx = outSize.width / vb.width
            let sy = outSize.height / vb.height
            let s = min(sx, sy)
            let dx = (outSize.width - vb.width * s) / 2 - vb.minX * s
            let dy = (outSize.height - vb.height * s) / 2 - vb.minY * s
            cg.translateBy(x: dx, y: dy)
            cg.scaleBy(x: s, y: s)

            let initialStyle = SVGStyle(
                fill: .solid(UIColor.black),
                stroke: .none,
                strokeWidth: 1,
                lineCap: .butt,
                lineJoin: .miter,
                opacity: 1
            ).merging(attributes: root.attributes, currentColor: currentColor)

            draw(node: root.rootNode, style: initialStyle, currentColor: currentColor, in: cg, count: &drawnShapes)
        }

        if drawnShapes == 0 {
            return fallbackBadge(size: outSize, scale: scale)
        }
        return image
    }

    private static func fallbackBadge(size: CGSize, scale: CGFloat) -> UIImage {
        let format = UIGraphicsImageRendererFormat()
        format.scale = max(1, scale)
        format.opaque = false
        return UIGraphicsImageRenderer(size: size, format: format).image { _ in
            let rect = CGRect(origin: .zero, size: size)
            FlowieTheme.accentSoft.setFill()
            UIBezierPath(roundedRect: rect, cornerRadius: min(10, min(size.width, size.height) * 0.2)).fill()
            let fontSize = min(max(11, min(size.width, size.height) * 0.28), 22)
            let font = UIFont.monospacedSystemFont(ofSize: fontSize, weight: .semibold)
            let label = "SVG" as NSString
            let attrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: FlowieTheme.accent]
            let textSize = label.size(withAttributes: attrs)
            label.draw(at: CGPoint(x: (size.width - textSize.width) / 2, y: (size.height - textSize.height) / 2), withAttributes: attrs)
        }
    }

    private static func draw(node: SVGNode, style parentStyle: SVGStyle, currentColor: UIColor, in cg: CGContext, count: inout Int) {
        let skippedTags: Set<String> = ["defs", "style", "clippath", "mask", "lineargradient", "radialgradient", "symbol", "metadata", "title", "desc", "script", "filter", "marker"]
        let tag = node.name.lowercased()
        if skippedTags.contains(tag) { return }

        let style = parentStyle.merging(attributes: node.attributes, currentColor: currentColor)
        if style.displayNone || style.opacity <= 0 { return }

        cg.saveGState()
        defer { cg.restoreGState() }

        if style.opacity < 1 {
            cg.setAlpha(style.opacity)
        }
        if let transformStr = node.attributes["transform"] {
            cg.concatenate(SVGTransformParser.parse(transformStr))
        }

        switch tag {
        case "svg", "g", "a":
            for child in node.children {
                draw(node: child, style: style, currentColor: currentColor, in: cg, count: &count)
            }
        case "path":
            if let d = node.attributes["d"], let path = SVGPathParser.parse(d), !path.isEmpty {
                paint(path: path, style: style, in: cg)
                count += 1
            }
        case "rect":
            let x = num(node.attributes["x"]) ?? 0
            let y = num(node.attributes["y"]) ?? 0
            let w = num(node.attributes["width"]) ?? 0
            let h = num(node.attributes["height"]) ?? 0
            if w > 0, h > 0 {
                let rx = min(w / 2, max(0, num(node.attributes["rx"]) ?? num(node.attributes["ry"]) ?? 0))
                let ry = min(h / 2, max(0, num(node.attributes["ry"]) ?? rx))
                let path = CGPath(roundedRect: CGRect(x: x, y: y, width: w, height: h), cornerWidth: rx, cornerHeight: ry, transform: nil)
                paint(path: path, style: style, in: cg)
                count += 1
            }
        case "circle":
            let cx = num(node.attributes["cx"]) ?? 0
            let cy = num(node.attributes["cy"]) ?? 0
            let r = num(node.attributes["r"]) ?? 0
            if r > 0 {
                let path = CGPath(ellipseIn: CGRect(x: cx - r, y: cy - r, width: 2 * r, height: 2 * r), transform: nil)
                paint(path: path, style: style, in: cg)
                count += 1
            }
        case "ellipse":
            let cx = num(node.attributes["cx"]) ?? 0
            let cy = num(node.attributes["cy"]) ?? 0
            let rx = num(node.attributes["rx"]) ?? 0
            let ry = num(node.attributes["ry"]) ?? 0
            if rx > 0, ry > 0 {
                let path = CGPath(ellipseIn: CGRect(x: cx - rx, y: cy - ry, width: 2 * rx, height: 2 * ry), transform: nil)
                paint(path: path, style: style, in: cg)
                count += 1
            }
        case "line":
            let x1 = num(node.attributes["x1"]) ?? 0
            let y1 = num(node.attributes["y1"]) ?? 0
            let x2 = num(node.attributes["x2"]) ?? 0
            let y2 = num(node.attributes["y2"]) ?? 0
            let p = CGMutablePath()
            p.move(to: CGPoint(x: x1, y: y1))
            p.addLine(to: CGPoint(x: x2, y: y2))
            paint(path: p, style: style, strokeOnly: true, in: cg)
            count += 1
        case "polyline", "polygon":
            if let pts = node.attributes["points"] {
                let coords = SVGScanner.numbers(in: pts)
                if coords.count >= 4 {
                    let p = CGMutablePath()
                    p.move(to: CGPoint(x: coords[0], y: coords[1]))
                    var i = 2
                    while i + 1 < coords.count {
                        p.addLine(to: CGPoint(x: coords[i], y: coords[i + 1]))
                        i += 2
                    }
                    if tag == "polygon" {
                        p.closeSubpath()
                    }
                    paint(path: p, style: style, in: cg)
                    count += 1
                }
            }
        case "text":
            let content = node.textContent.trimmingCharacters(in: .whitespacesAndNewlines)
            if !content.isEmpty, case .solid(let fillColor) = style.fill {
                let x = num(node.attributes["x"]) ?? 0
                let y = num(node.attributes["y"]) ?? 0
                let fontSize = max(4, num(node.attributes["font-size"]) ?? 12)
                let font = UIFont.systemFont(ofSize: fontSize)
                let attrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: fillColor]
                let ns = content as NSString
                let sz = ns.size(withAttributes: attrs)
                var drawX = x
                if let anchor = node.attributes["text-anchor"] {
                    if anchor == "middle" { drawX -= sz.width / 2 }
                    else if anchor == "end" { drawX -= sz.width }
                }
                UIGraphicsPushContext(cg)
                ns.draw(at: CGPoint(x: drawX, y: y - font.ascender), withAttributes: attrs)
                UIGraphicsPopContext()
                count += 1
            }
        default:
            for child in node.children {
                draw(node: child, style: style, currentColor: currentColor, in: cg, count: &count)
            }
        }
    }

    private static func paint(path: CGPath, style: SVGStyle, strokeOnly: Bool = false, in cg: CGContext) {
        if !strokeOnly, case .solid(let fillColor) = style.fill {
            cg.saveGState()
            cg.addPath(path)
            cg.setFillColor(fillColor.cgColor)
            if style.evenOddFill {
                cg.fillPath(using: .evenOdd)
            } else {
                cg.fillPath()
            }
            cg.restoreGState()
        }
        if style.strokeWidth > 0, case .solid(let strokeColor) = style.stroke {
            cg.saveGState()
            cg.addPath(path)
            cg.setStrokeColor(strokeColor.cgColor)
            cg.setLineWidth(style.strokeWidth)
            cg.setLineCap(style.lineCap)
            cg.setLineJoin(style.lineJoin)
            cg.strokePath()
            cg.restoreGState()
        }
    }

    fileprivate static func num(_ raw: String?) -> CGFloat? {
        guard var s = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !s.isEmpty else { return nil }
        for suffix in ["px", "pt", "em", "%"] where s.hasSuffix(suffix) {
            s.removeLast(suffix.count)
            break
        }
        return Double(s).map { CGFloat($0) }
    }
}

// MARK: - DOM & Style

private final class SVGNode {
    let name: String
    var attributes: [String: String]
    var children: [SVGNode] = []
    var textContent = ""

    init(name: String, attributes: [String: String]) {
        self.name = name
        self.attributes = attributes
    }
}

private struct ParsedSVG {
    let viewBox: CGRect
    let attributes: [String: String]
    let rootNode: SVGNode
}

private final class SVGDocumentParser: NSObject, XMLParserDelegate {
    private var stack: [SVGNode] = []
    private var root: SVGNode?

    static func parse(data: Data) -> ParsedSVG? {
        let delegate = SVGDocumentParser()
        let parser = XMLParser(data: data)
        parser.shouldProcessNamespaces = true
        parser.delegate = delegate
        guard parser.parse() || delegate.root != nil, let root = delegate.root else { return nil }

        let viewBox: CGRect
        if let vb = root.attributes["viewBox"] ?? root.attributes["viewbox"] {
            let nums = SVGScanner.numbers(in: vb)
            if nums.count == 4, nums[2] > 0, nums[3] > 0 {
                viewBox = CGRect(x: nums[0], y: nums[1], width: nums[2], height: nums[3])
            } else {
                let w = SVGRenderer.num(root.attributes["width"]) ?? 24
                let h = SVGRenderer.num(root.attributes["height"]) ?? 24
                viewBox = CGRect(x: 0, y: 0, width: max(1, w), height: max(1, h))
            }
        } else {
            let w = SVGRenderer.num(root.attributes["width"]) ?? 24
            let h = SVGRenderer.num(root.attributes["height"]) ?? 24
            viewBox = CGRect(x: 0, y: 0, width: max(1, w), height: max(1, h))
        }
        return ParsedSVG(viewBox: viewBox, attributes: root.attributes, rootNode: root)
    }

    func parser(_ parser: XMLParser, didStartElement elementName: String, namespaceURI: String?, qualifiedName qName: String?, attributes attributeDict: [String: String] = [:]) {
        let local = elementName.split(separator: ":").last.map(String.init) ?? elementName
        let node = SVGNode(name: local, attributes: attributeDict)
        if let parent = stack.last {
            parent.children.append(node)
        } else if local.lowercased() == "svg" {
            root = node
        }
        stack.append(node)
    }

    func parser(_ parser: XMLParser, foundCharacters string: String) {
        stack.last?.textContent += string
    }

    func parser(_ parser: XMLParser, didEndElement elementName: String, namespaceURI: String?, qualifiedName qName: String?) {
        _ = stack.popLast()
    }
}

private enum SVGPaint {
    case none
    case solid(UIColor)
}

private struct SVGStyle {
    var fill: SVGPaint
    var stroke: SVGPaint
    var strokeWidth: CGFloat
    var lineCap: CGLineCap
    var lineJoin: CGLineJoin
    var opacity: CGFloat
    var evenOddFill = false
    var displayNone = false

    func merging(attributes: [String: String], currentColor: UIColor) -> SVGStyle {
        var next = self
        var merged = attributes
        if let inline = attributes["style"] {
            for pair in inline.split(separator: ";") {
                let kv = pair.split(separator: ":", maxSplits: 1)
                if kv.count == 2 {
                    let k = kv[0].trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
                    let v = kv[1].trimmingCharacters(in: .whitespacesAndNewlines)
                    merged[k] = v
                }
            }
        }
        if merged["display"]?.lowercased() == "none" || merged["visibility"]?.lowercased() == "hidden" {
            next.displayNone = true
        }
        if let op = SVGRenderer.num(merged["opacity"]) {
            next.opacity = max(0, min(1, op))
        }
        if let fillRaw = merged["fill"], let parsed = SVGColorParser.parse(fillRaw, currentColor: currentColor, alphaMultiplier: SVGRenderer.num(merged["fill-opacity"]) ?? 1) {
            next.fill = parsed
        } else if let fillOp = SVGRenderer.num(merged["fill-opacity"]), case .solid(let c) = next.fill {
            next.fill = .solid(c.withAlphaComponent(max(0, min(1, fillOp))))
        }
        if let strokeRaw = merged["stroke"], let parsed = SVGColorParser.parse(strokeRaw, currentColor: currentColor, alphaMultiplier: SVGRenderer.num(merged["stroke-opacity"]) ?? 1) {
            next.stroke = parsed
        } else if let strokeOp = SVGRenderer.num(merged["stroke-opacity"]), case .solid(let c) = next.stroke {
            next.stroke = .solid(c.withAlphaComponent(max(0, min(1, strokeOp))))
        }
        if let sw = SVGRenderer.num(merged["stroke-width"]) {
            next.strokeWidth = max(0, sw)
        }
        if let cap = merged["stroke-linecap"]?.lowercased() {
            switch cap {
            case "round": next.lineCap = .round
            case "square": next.lineCap = .square
            case "butt": next.lineCap = .butt
            default: break
            }
        }
        if let join = merged["stroke-linejoin"]?.lowercased() {
            switch join {
            case "round": next.lineJoin = .round
            case "bevel": next.lineJoin = .bevel
            case "miter": next.lineJoin = .miter
            default: break
            }
        }
        if let rule = merged["fill-rule"]?.lowercased() {
            next.evenOddFill = (rule == "evenodd")
        }
        return next
    }
}

private enum SVGColorParser {
    private static let named: [String: UInt32] = [
        "black": 0x000000, "white": 0xFFFFFF, "red": 0xEF4444, "green": 0x22C55E,
        "blue": 0x3B82F6, "yellow": 0xEAB308, "orange": 0xF97316, "purple": 0xA855F7,
        "gray": 0x6B7280, "grey": 0x6B7280, "silver": 0xC0C0C0, "navy": 0x000080,
        "teal": 0x0D9488, "cyan": 0x06B6D4, "magenta": 0xEC4899, "maroon": 0x800000,
        "olive": 0x808000, "indigo": 0x6366F1, "pink": 0xEC4899, "brown": 0x92400E,
    ]

    static func parse(_ raw: String, currentColor: UIColor, alphaMultiplier: CGFloat) -> SVGPaint? {
        let s = raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if s.isEmpty || s == "inherit" { return nil }
        if s == "none" || s == "transparent" || s.hasPrefix("url(") { return SVGPaint.none }
        if s == "currentcolor" {
            return .solid(currentColor.withAlphaComponent(max(0, min(1, alphaMultiplier))))
        }
        if s.hasPrefix("#") {
            let hex = String(s.dropFirst())
            var val: UInt64 = 0
            guard Scanner(string: hex).scanHexInt64(&val) else { return nil }
            switch hex.count {
            case 3:
                let r = CGFloat((val >> 8) & 0xF) / 15
                let g = CGFloat((val >> 4) & 0xF) / 15
                let b = CGFloat(val & 0xF) / 15
                return .solid(UIColor(red: r, green: g, blue: b, alpha: alphaMultiplier))
            case 4:
                let r = CGFloat((val >> 12) & 0xF) / 15
                let g = CGFloat((val >> 8) & 0xF) / 15
                let b = CGFloat((val >> 4) & 0xF) / 15
                let a = (CGFloat(val & 0xF) / 15) * alphaMultiplier
                return .solid(UIColor(red: r, green: g, blue: b, alpha: a))
            case 6:
                let r = CGFloat((val >> 16) & 0xFF) / 255
                let g = CGFloat((val >> 8) & 0xFF) / 255
                let b = CGFloat(val & 0xFF) / 255
                return .solid(UIColor(red: r, green: g, blue: b, alpha: alphaMultiplier))
            case 8:
                let r = CGFloat((val >> 24) & 0xFF) / 255
                let g = CGFloat((val >> 16) & 0xFF) / 255
                let b = CGFloat((val >> 8) & 0xFF) / 255
                let a = (CGFloat(val & 0xFF) / 255) * alphaMultiplier
                return .solid(UIColor(red: r, green: g, blue: b, alpha: a))
            default:
                return nil
            }
        }
        if s.hasPrefix("rgb(") || s.hasPrefix("rgba(") {
            let nums = SVGScanner.numbers(in: s)
            if nums.count >= 3 {
                let a = (nums.count >= 4 ? nums[3] : 1) * alphaMultiplier
                return .solid(UIColor(red: nums[0] / 255, green: nums[1] / 255, blue: nums[2] / 255, alpha: a))
            }
        }
        if let hex = named[s] {
            return .solid(FlowieTheme.rgb(hex, alpha: alphaMultiplier))
        }
        return nil
    }
}

// MARK: - Transforms & Path Tokenizer

private enum SVGTransformParser {
    static func parse(_ raw: String) -> CGAffineTransform {
        var result = CGAffineTransform.identity
        let bytes = Array(raw.utf8)
        var i = 0
        while i < bytes.count {
            while i < bytes.count && (bytes[i] <= 32 || bytes[i] == 44) { i += 1 }
            let nameStart = i
            while i < bytes.count && ((bytes[i] >= 65 && bytes[i] <= 90) || (bytes[i] >= 97 && bytes[i] <= 122)) { i += 1 }
            guard i > nameStart, let name = String(bytes: bytes[nameStart..<i], encoding: .utf8)?.lowercased() else { break }
            while i < bytes.count && bytes[i] != 40 { i += 1 } // '('
            guard i < bytes.count else { break }
            i += 1
            let argsStart = i
            while i < bytes.count && bytes[i] != 41 { i += 1 } // ')'
            let argsStr = String(bytes: bytes[argsStart..<i], encoding: .utf8) ?? ""
            if i < bytes.count { i += 1 }
            let nums = SVGScanner.numbers(in: argsStr)
            var t = CGAffineTransform.identity
            switch name {
            case "translate":
                if nums.count >= 1 {
                    t = CGAffineTransform(translationX: nums[0], y: nums.count >= 2 ? nums[1] : 0)
                }
            case "scale":
                if nums.count >= 1 {
                    t = CGAffineTransform(scaleX: nums[0], y: nums.count >= 2 ? nums[1] : nums[0])
                }
            case "rotate":
                if nums.count >= 1 {
                    let rad = nums[0] * .pi / 180
                    if nums.count >= 3 {
                        t = CGAffineTransform(translationX: nums[1], y: nums[2])
                            .rotated(by: rad)
                            .translatedBy(x: -nums[1], y: -nums[2])
                    } else {
                        t = CGAffineTransform(rotationAngle: rad)
                    }
                }
            case "matrix":
                if nums.count == 6 {
                    t = CGAffineTransform(a: nums[0], b: nums[1], c: nums[2], d: nums[3], tx: nums[4], ty: nums[5])
                }
            default:
                break
            }
            result = t.concatenating(result)
        }
        return result
    }
}

private enum SVGScanner {
    static func numbers(in text: String) -> [CGFloat] {
        var out: [CGFloat] = []
        let bytes = Array(text.utf8)
        var i = 0
        while i < bytes.count {
            if let (val, next) = scanNumber(bytes, from: i) {
                out.append(val)
                i = next
            } else {
                i += 1
            }
        }
        return out
    }

    static func scanNumber(_ bytes: [UInt8], from start: Int) -> (CGFloat, Int)? {
        var i = start
        while i < bytes.count && (bytes[i] <= 32 || bytes[i] == 44) { i += 1 }
        guard i < bytes.count else { return nil }
        let begin = i
        if bytes[i] == 43 || bytes[i] == 45 { i += 1 } // '+' or '-'
        var hasDigits = false
        while i < bytes.count && bytes[i] >= 48 && bytes[i] <= 57 {
            hasDigits = true
            i += 1
        }
        if i < bytes.count && bytes[i] == 46 { // '.'
            i += 1
            while i < bytes.count && bytes[i] >= 48 && bytes[i] <= 57 {
                hasDigits = true
                i += 1
            }
        }
        guard hasDigits else { return nil }
        if i < bytes.count && (bytes[i] == 101 || bytes[i] == 69) { // 'e' or 'E'
            let expStart = i
            i += 1
            if i < bytes.count && (bytes[i] == 43 || bytes[i] == 45) { i += 1 }
            var expDigits = false
            while i < bytes.count && bytes[i] >= 48 && bytes[i] <= 57 {
                expDigits = true
                i += 1
            }
            if !expDigits { i = expStart }
        }
        guard let str = String(bytes: bytes[begin..<i], encoding: .utf8), let val = Double(str) else {
            return nil
        }
        return (CGFloat(val), i)
    }

    static func scanFlag(_ bytes: [UInt8], from start: Int) -> (Bool, Int)? {
        var i = start
        while i < bytes.count && (bytes[i] <= 32 || bytes[i] == 44) { i += 1 }
        guard i < bytes.count else { return nil }
        if bytes[i] == 48 { return (false, i + 1) }
        if bytes[i] == 49 { return (true, i + 1) }
        return nil
    }
}

private enum SVGPathParser {
    static func parse(_ d: String) -> CGPath? {
        let bytes = Array(d.utf8)
        let path = CGMutablePath()
        var i = 0
        var cmd: UInt8 = 0
        var cur = CGPoint.zero
        var subpathStart = CGPoint.zero
        var lastCubicCtrl: CGPoint?
        var lastQuadCtrl: CGPoint?

        func nextNum() -> CGFloat? {
            guard let (v, n) = SVGScanner.scanNumber(bytes, from: i) else { return nil }
            i = n
            return v
        }

        func nextFlag() -> Bool? {
            guard let (f, n) = SVGScanner.scanFlag(bytes, from: i) else { return nil }
            i = n
            return f
        }

        while i < bytes.count {
            while i < bytes.count && (bytes[i] <= 32 || bytes[i] == 44) { i += 1 }
            guard i < bytes.count else { break }
            let iterStart = i
            let ch = bytes[i]
            if (ch >= 65 && ch <= 90) || (ch >= 97 && ch <= 122) {
                cmd = ch
                i += 1
            } else if cmd == 0 {
                i += 1
                continue
            }

            switch cmd {
            case 77, 109: // M, m
                let rel = (cmd == 109)
                guard let x = nextNum(), let y = nextNum() else { break }
                cur = rel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
                subpathStart = cur
                path.move(to: cur)
                lastCubicCtrl = nil
                lastQuadCtrl = nil
                cmd = rel ? 108 : 76 // Subsequent pairs are L / l
            case 76, 108: // L, l
                let rel = (cmd == 108)
                guard let x = nextNum(), let y = nextNum() else { break }
                cur = rel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
                path.addLine(to: cur)
                lastCubicCtrl = nil
                lastQuadCtrl = nil
            case 72, 104: // H, h
                let rel = (cmd == 104)
                guard let x = nextNum() else { break }
                cur = CGPoint(x: rel ? cur.x + x : x, y: cur.y)
                path.addLine(to: cur)
                lastCubicCtrl = nil
                lastQuadCtrl = nil
            case 86, 118: // V, v
                let rel = (cmd == 118)
                guard let y = nextNum() else { break }
                cur = CGPoint(x: cur.x, y: rel ? cur.y + y : y)
                path.addLine(to: cur)
                lastCubicCtrl = nil
                lastQuadCtrl = nil
            case 67, 99: // C, c
                let rel = (cmd == 99)
                guard let x1 = nextNum(), let y1 = nextNum(),
                      let x2 = nextNum(), let y2 = nextNum(),
                      let x = nextNum(), let y = nextNum() else { break }
                let c1 = rel ? CGPoint(x: cur.x + x1, y: cur.y + y1) : CGPoint(x: x1, y: y1)
                let c2 = rel ? CGPoint(x: cur.x + x2, y: cur.y + y2) : CGPoint(x: x2, y: y2)
                let end = rel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
                path.addCurve(to: end, control1: c1, control2: c2)
                lastCubicCtrl = c2
                lastQuadCtrl = nil
                cur = end
            case 83, 115: // S, s
                let rel = (cmd == 115)
                guard let x2 = nextNum(), let y2 = nextNum(),
                      let x = nextNum(), let y = nextNum() else { break }
                let c1 = lastCubicCtrl.map { CGPoint(x: 2 * cur.x - $0.x, y: 2 * cur.y - $0.y) } ?? cur
                let c2 = rel ? CGPoint(x: cur.x + x2, y: cur.y + y2) : CGPoint(x: x2, y: y2)
                let end = rel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
                path.addCurve(to: end, control1: c1, control2: c2)
                lastCubicCtrl = c2
                lastQuadCtrl = nil
                cur = end
            case 81, 113: // Q, q
                let rel = (cmd == 113)
                guard let x1 = nextNum(), let y1 = nextNum(),
                      let x = nextNum(), let y = nextNum() else { break }
                let c1 = rel ? CGPoint(x: cur.x + x1, y: cur.y + y1) : CGPoint(x: x1, y: y1)
                let end = rel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
                path.addQuadCurve(to: end, control: c1)
                lastQuadCtrl = c1
                lastCubicCtrl = nil
                cur = end
            case 84, 116: // T, t
                let rel = (cmd == 116)
                guard let x = nextNum(), let y = nextNum() else { break }
                let c1 = lastQuadCtrl.map { CGPoint(x: 2 * cur.x - $0.x, y: 2 * cur.y - $0.y) } ?? cur
                let end = rel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
                path.addQuadCurve(to: end, control: c1)
                lastQuadCtrl = c1
                lastCubicCtrl = nil
                cur = end
            case 65, 97: // A, a (elliptical arc)
                let rel = (cmd == 97)
                guard let rx = nextNum(), let ry = nextNum(),
                      let rot = nextNum(),
                      let largeArc = nextFlag(),
                      let sweep = nextFlag(),
                      let x = nextNum(), let y = nextNum() else { break }
                let end = rel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
                addArc(to: path, from: cur, end: end, rx: abs(rx), ry: abs(ry), xAxisRotationDegrees: rot, largeArc: largeArc, sweep: sweep)
                cur = end
                lastCubicCtrl = nil
                lastQuadCtrl = nil
            case 90, 122: // Z, z
                path.closeSubpath()
                cur = subpathStart
                lastCubicCtrl = nil
                lastQuadCtrl = nil
                cmd = 0
            default:
                cmd = 0
                i += 1
            }
            if i == iterStart {
                cmd = 0
                i += 1
            }
        }
        return path
    }

    private static func addArc(to path: CGMutablePath, from p0: CGPoint, end p1: CGPoint, rx rawRx: CGFloat, ry rawRy: CGFloat, xAxisRotationDegrees: CGFloat, largeArc: Bool, sweep: Bool) {
        if (p0.x == p1.x && p0.y == p1.y) || rawRx == 0 || rawRy == 0 {
            path.addLine(to: p1)
            return
        }
        var rx = rawRx
        var ry = rawRy
        let phi = xAxisRotationDegrees * .pi / 180
        let cosPhi = cos(phi)
        let sinPhi = sin(phi)

        let dx2 = (p0.x - p1.x) / 2
        let dy2 = (p0.y - p1.y) / 2
        let x1p = cosPhi * dx2 + sinPhi * dy2
        let y1p = -sinPhi * dx2 + cosPhi * dy2

        let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry)
        if lambda > 1 {
            let root = sqrt(lambda)
            rx *= root
            ry *= root
        }

        let rxSq = rx * rx
        let rySq = ry * ry
        let x1pSq = x1p * x1p
        let y1pSq = y1p * y1p

        let num = max(0, rxSq * rySq - rxSq * y1pSq - rySq * x1pSq)
        let den = rxSq * y1pSq + rySq * x1pSq
        let factor = (den > 0 ? sqrt(num / den) : 0) * (largeArc == sweep ? -1 : 1)

        let cxp = factor * (rx * y1p / ry)
        let cyp = factor * (-ry * x1p / rx)

        let cx = cosPhi * cxp - sinPhi * cyp + (p0.x + p1.x) / 2
        let cy = sinPhi * cxp + cosPhi * cyp + (p0.y + p1.y) / 2

        func angle(_ ux: CGFloat, _ uy: CGFloat, _ vx: CGFloat, _ vy: CGFloat) -> CGFloat {
            let dot = ux * vx + uy * vy
            let len = sqrt((ux * ux + uy * uy) * (vx * vx + vy * vy))
            guard len > 0 else { return 0 }
            let clamped = max(-1, min(1, dot / len))
            let a = acos(clamped)
            return (ux * vy - uy * vx) < 0 ? -a : a
        }

        let theta1 = angle(1, 0, (x1p - cxp) / rx, (y1p - cyp) / ry)
        var dTheta = angle((x1p - cxp) / rx, (y1p - cyp) / ry, (-x1p - cxp) / rx, (-y1p - cyp) / ry)
        if !sweep && dTheta > 0 { dTheta -= 2 * .pi }
        if sweep && dTheta < 0 { dTheta += 2 * .pi }

        let segments = max(1, Int(ceil(abs(dTheta) / (.pi / 2))))
        let step = dTheta / CGFloat(segments)
        let alpha = (4.0 / 3.0) * tan(step / 4)

        func mapPoint(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
            CGPoint(x: cosPhi * rx * x - sinPhi * ry * y + cx, y: sinPhi * rx * x + cosPhi * ry * y + cy)
        }
        func mapDeriv(_ dx: CGFloat, _ dy: CGFloat) -> CGPoint {
            CGPoint(x: cosPhi * rx * dx - sinPhi * ry * dy, y: sinPhi * rx * dx + cosPhi * ry * dy)
        }

        for s in 0..<segments {
            let a1 = theta1 + CGFloat(s) * step
            let a2 = a1 + step
            let cos1 = cos(a1), sin1 = sin(a1)
            let cos2 = cos(a2), sin2 = sin(a2)
            let pt1 = mapPoint(cos1, sin1)
            let pt2 = mapPoint(cos2, sin2)
            let d1 = mapDeriv(-sin1, cos1)
            let d2 = mapDeriv(-sin2, cos2)
            let c1 = CGPoint(x: pt1.x + alpha * d1.x, y: pt1.y + alpha * d1.y)
            let c2 = CGPoint(x: pt2.x - alpha * d2.x, y: pt2.y - alpha * d2.y)
            path.addCurve(to: pt2, control1: c1, control2: c2)
        }
    }
}
#endif
