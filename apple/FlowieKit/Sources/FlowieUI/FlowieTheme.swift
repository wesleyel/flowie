import Foundation
import SwiftUI
#if canImport(UIKit)
import UIKit
#endif

/// Metadata and preview swatches for a built-in Flowie theme loaded from `Themes/themes.json`.
public struct FlowieThemeInfo: Identifiable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let zhName: String
    public let isDark: Bool
    public let eyeCare: Bool
    public let desktopDiff: String
    public let bgHex: String
    public let surfaceHex: String
    public let textHex: String
    public let mutedHex: String
    public let accentHex: String
    public let onAccentHex: String

    /// Display name matching the active app locale.
    public var localizedName: String {
        if let first = Bundle.main.preferredLocalizations.first ?? Locale.preferredLanguages.first,
           first.lowercased().hasPrefix("zh") {
            return zhName
        }
        let localized = NSLocalizedString(name, comment: "Built-in theme display name")
        return localized
    }

    public var bgColor: Color { FlowieTheme.swiftUIColor(hex: bgHex) }
    public var surfaceColor: Color { FlowieTheme.swiftUIColor(hex: surfaceHex) }
    public var textColor: Color { FlowieTheme.swiftUIColor(hex: textHex) }
    public var mutedColor: Color { FlowieTheme.swiftUIColor(hex: mutedHex) }
    public var accentColor: Color { FlowieTheme.swiftUIColor(hex: accentHex) }
    public var onAccentColor: Color { FlowieTheme.swiftUIColor(hex: onAccentHex) }
}

/// JSON-driven multi-theme and eye-care palette registry shared across iOS, iPadOS, and macOS checks.
public enum FlowieTheme {
    public static let cardCornerRadius: CGFloat = 20
    public static let sheetCornerRadius: CGFloat = 36

    public static let didChangeNotification = Notification.Name("FlowieThemeDidChange")
    private static let lightDefaultsKey = "flowie.lightTheme"
    private static let darkDefaultsKey = "flowie.darkTheme"

    fileprivate struct RGBA: Equatable, Sendable {
        let r: CGFloat
        let g: CGFloat
        let b: CGFloat
        let a: CGFloat

        func withAlpha(_ alpha: CGFloat) -> RGBA {
            RGBA(r: r, g: g, b: b, a: alpha)
        }

        func blended(over base: RGBA, weight: CGFloat) -> RGBA {
            let w = max(0, min(1, weight))
            return RGBA(
                r: base.r * (1 - w) + r * w,
                g: base.g * (1 - w) + g * w,
                b: base.b * (1 - w) + b * w,
                a: 1
            )
        }

        var swiftUIColor: Color {
            Color(.sRGB, red: Double(r), green: Double(g), blue: Double(b), opacity: Double(a))
        }

        #if canImport(UIKit)
        var uiColor: UIColor {
            UIColor(red: r, green: g, blue: b, alpha: a)
        }
        #endif
    }

    private struct RawCatalog: Decodable {
        let schema_version: Int
        let default_light: String
        let default_dark: String
        let themes: [RawTheme]
    }

    private struct RawTheme: Decodable {
        let id: String
        let name: String
        let zh_name: String
        let appearance: String
        let eye_care: Bool
        let desktop_diff: String?
        let colors: RawColors
    }

    private struct RawColors: Decodable {
        let bg: String
        let elevated: String?
        let text: String
        let muted: String
        let faint: String
        let guide: String
        let accent: String
        let on_accent: String?
        let accent_soft: String?
        let date: String
        let mark: String
        let danger: String
        let border: String?
        let code_bg: String?
        let red: String?
        let orange: String?
        let yellow: String?
        let green: String?
        let blue: String?
        let purple: String?
        let gray: String?
    }

    fileprivate struct ResolvedPalette: Sendable {
        let info: FlowieThemeInfo
        let bg: RGBA
        let surface: RGBA
        let text: RGBA
        let muted: RGBA
        let faint: RGBA
        let guide: RGBA
        let accent: RGBA
        let onAccent: RGBA
        let accentSoft: RGBA
        let date: RGBA
        let highlight: RGBA
        let danger: RGBA
        let stroke: RGBA
        let codeInlineFill: RGBA
        let red: RGBA
        let orange: RGBA
        let yellow: RGBA
        let green: RGBA
        let blue: RGBA
        let purple: RGBA
        let gray: RGBA
    }

    private final class State: @unchecked Sendable {
        let lock = NSLock()
        let defaultLightID: String
        let defaultDarkID: String
        let lightInfos: [FlowieThemeInfo]
        let darkInfos: [FlowieThemeInfo]
        let lightMap: [String: ResolvedPalette]
        let darkMap: [String: ResolvedPalette]

        var defaults: UserDefaults
        var lightID: String
        var darkID: String
        var activeLight: ResolvedPalette
        var activeDark: ResolvedPalette
        var revision: Int = 0

        init() {
            let catalog = FlowieTheme.loadCatalog()
            let lightsByID = Dictionary(uniqueKeysWithValues: catalog.lights.map { ($0.info.id, $0) })
            let darksByID = Dictionary(uniqueKeysWithValues: catalog.darks.map { ($0.info.id, $0) })
            self.defaultLightID = catalog.defaultLight
            self.defaultDarkID = catalog.defaultDark
            self.lightInfos = catalog.lights.map(\.info)
            self.darkInfos = catalog.darks.map(\.info)
            self.lightMap = lightsByID
            self.darkMap = darksByID

            let suite = UserDefaults(suiteName: "group.flowie.spokey.cn") ?? .standard
            self.defaults = suite

            let storedLight = suite.string(forKey: FlowieTheme.lightDefaultsKey)
                ?? UserDefaults.standard.string(forKey: FlowieTheme.lightDefaultsKey)
            let resolvedLightID = storedLight.flatMap { lightsByID[$0] != nil ? $0 : nil }
                ?? (lightsByID[catalog.defaultLight] != nil ? catalog.defaultLight : catalog.lights[0].info.id)

            let storedDark = suite.string(forKey: FlowieTheme.darkDefaultsKey)
                ?? UserDefaults.standard.string(forKey: FlowieTheme.darkDefaultsKey)
            let resolvedDarkID = storedDark.flatMap { darksByID[$0] != nil ? $0 : nil }
                ?? (darksByID[catalog.defaultDark] != nil ? catalog.defaultDark : catalog.darks[0].info.id)

            self.lightID = resolvedLightID
            self.darkID = resolvedDarkID
            self.activeLight = lightsByID[resolvedLightID] ?? catalog.lights[0]
            self.activeDark = darksByID[resolvedDarkID] ?? catalog.darks[0]
        }
    }

    private static let state = State()

    /// Available built-in light themes in display order.
    public static var lightThemes: [FlowieThemeInfo] { state.lightInfos }

    /// Available built-in dark themes in display order.
    public static var darkThemes: [FlowieThemeInfo] { state.darkInfos }

    /// Monotonic counter incremented whenever the active light or dark theme changes.
    public static var revision: Int {
        state.lock.lock()
        defer { state.lock.unlock() }
        return state.revision
    }

    /// Have every view draw again with what changed outside the palette (a font that arrived).
    static func refresh() {
        state.lock.lock()
        state.revision += 1
        state.lock.unlock()
        NotificationCenter.default.post(name: didChangeNotification, object: nil)
    }

    /// Backing `UserDefaults` store (App Group suite by default; swappable in isolated tests).
    public static var defaults: UserDefaults {
        get {
            state.lock.lock()
            defer { state.lock.unlock() }
            return state.defaults
        }
        set {
            state.lock.lock()
            state.defaults = newValue
            let nextLight = newValue.string(forKey: lightDefaultsKey).flatMap { state.lightMap[$0] != nil ? $0 : nil }
                ?? (state.lightMap[state.defaultLightID] != nil ? state.defaultLightID : state.lightInfos[0].id)
            let nextDark = newValue.string(forKey: darkDefaultsKey).flatMap { state.darkMap[$0] != nil ? $0 : nil }
                ?? (state.darkMap[state.defaultDarkID] != nil ? state.defaultDarkID : state.darkInfos[0].id)
            state.lightID = nextLight
            state.darkID = nextDark
            if let lp = state.lightMap[nextLight] { state.activeLight = lp }
            if let dp = state.darkMap[nextDark] { state.activeDark = dp }
            state.revision += 1
            state.lock.unlock()
        }
    }

    /// Active light theme identifier (`flowie.lightTheme`).
    public static var lightThemeID: String {
        get {
            state.lock.lock()
            defer { state.lock.unlock() }
            return state.lightID
        }
        set {
            state.lock.lock()
            guard let palette = state.lightMap[newValue] else {
                state.lock.unlock()
                return
            }
            let changed = state.lightID != newValue
            state.lightID = newValue
            state.activeLight = palette
            state.defaults.set(newValue, forKey: lightDefaultsKey)
            if changed {
                state.revision += 1
            }
            state.lock.unlock()
            if changed {
                NotificationCenter.default.post(name: didChangeNotification, object: nil)
            }
        }
    }

    /// Active dark theme identifier (`flowie.darkTheme`).
    public static var darkThemeID: String {
        get {
            state.lock.lock()
            defer { state.lock.unlock() }
            return state.darkID
        }
        set {
            state.lock.lock()
            guard let palette = state.darkMap[newValue] else {
                state.lock.unlock()
                return
            }
            let changed = state.darkID != newValue
            state.darkID = newValue
            state.activeDark = palette
            state.defaults.set(newValue, forKey: darkDefaultsKey)
            if changed {
                state.revision += 1
            }
            state.lock.unlock()
            if changed {
                NotificationCenter.default.post(name: didChangeNotification, object: nil)
            }
        }
    }

    // MARK: - JSON Loading & Emergency Fallback

    private static func loadCatalog() -> (defaultLight: String, defaultDark: String, lights: [ResolvedPalette], darks: [ResolvedPalette]) {
        let url = Bundle.module.url(forResource: "themes", withExtension: "json", subdirectory: "Themes")
            ?? Bundle.module.url(forResource: "themes", withExtension: "json")
        if let url,
           let data = try? Data(contentsOf: url),
           let raw = try? JSONDecoder().decode(RawCatalog.self, from: data) {
            let resolved = raw.themes.map(resolveTheme(_:))
            let lights = resolved.filter { !$0.info.isDark }
            let darks = resolved.filter { $0.info.isDark }
            if !lights.isEmpty, !darks.isEmpty {
                return (raw.default_light, raw.default_dark, lights, darks)
            }
        }
        let fallbackLight = resolveTheme(RawTheme(
            id: "flowie-light",
            name: "Flowie Light",
            zh_name: "Flowie 浅色",
            appearance: "light",
            eye_care: false,
            desktop_diff: "Emergency fallback.",
            colors: RawColors(
                bg: "#fcfaf5", elevated: "#fffdf8", text: "#34382f", muted: "#64665c",
                faint: "#8c8f83", guide: "#d8dcd3", accent: "#32634f", on_accent: "#fffdf8", accent_soft: "#e4e8e1",
                date: "#94491e", mark: "#fae8b8", danger: "#ab302a", border: nil, code_bg: "#efece3",
                red: "#ab302a", orange: "#94491e", yellow: "#7d5b08", green: "#2b6b48", blue: "#235a8c", purple: "#70428a", gray: "#64665c"
            )
        ))
        let fallbackDark = resolveTheme(RawTheme(
            id: "flowie-dark",
            name: "Flowie Dark",
            zh_name: "Flowie 深色",
            appearance: "dark",
            eye_care: false,
            desktop_diff: "Emergency fallback.",
            colors: RawColors(
                bg: "#22251f", elevated: "#2e322a", text: "#ede9db", muted: "#b0b2a4",
                faint: "#75786c", guide: "#434c41", accent: "#96ccb0", on_accent: "#1c1f19", accent_soft: "#3e4d42",
                date: "#ebb280", mark: "#5b502a", danger: "#ffaaa1", border: nil, code_bg: "#2a2e26",
                red: "#ffaaa1", orange: "#ebb280", yellow: "#e8c468", green: "#96ccb0", blue: "#8bb8e8", purple: "#c9a6e8", gray: "#b0b2a4"
            )
        ))
        return ("flowie-light", "flowie-dark", [fallbackLight], [fallbackDark])
    }

    private static func resolveTheme(_ raw: RawTheme) -> ResolvedPalette {
        let isDark = raw.appearance.lowercased() == "dark"
        let c = raw.colors
        let bg = parseHex(c.bg) ?? (isDark ? hexRGBA(0x181A1F) : hexRGBA(0xF8F6F1))
        let surfaceHex = c.elevated ?? c.bg
        let surface = parseHex(surfaceHex) ?? bg
        let text = parseHex(c.text) ?? (isDark ? hexRGBA(0xE6E4DF) : hexRGBA(0x1F2328))
        let muted = parseHex(c.muted) ?? text.withAlpha(isDark ? 0.65 : 0.59)
        let faint = parseHex(c.faint) ?? text.withAlpha(0.35)
        let guide = parseHex(c.guide) ?? text.withAlpha(isDark ? 0.095 : 0.08)
        let accent = parseHex(c.accent) ?? (isDark ? hexRGBA(0x0A84FF) : hexRGBA(0x007AFF))
        // Older catalogs have no foreground token. Keep the preview and actual controls in sync.
        let onAccentHex = c.on_accent ?? (isDark ? c.bg : "#ffffff")
        let onAccent = parseHex(onAccentHex) ?? (isDark ? bg : hexRGBA(0xffffff))
        let accentSoft = c.accent_soft.flatMap(parseHex) ?? accent.blended(over: bg, weight: isDark ? 0.24 : 0.12)
        let date = parseHex(c.date) ?? (isDark ? hexRGBA(0x5EEAD4) : hexRGBA(0x0F766E))
        let highlight = parseHex(c.mark) ?? (isDark ? hexRGBA(0x5A4A1C) : hexRGBA(0xF4D36B, alpha: 0.8))
        let danger = parseHex(c.danger) ?? (isDark ? hexRGBA(0xFF6369) : hexRGBA(0xD9383A))

        let white = RGBA(r: 1, g: 1, b: 1, a: 1)
        let stroke = c.border.flatMap(parseHex) ?? (isDark ? white.withAlpha(0.08) : text.withAlpha(0.06))
        let codeInlineFill = c.code_bg.flatMap(parseHex) ?? (isDark ? white.withAlpha(0.09) : text.withAlpha(0.055))

        // Semantic 7-color markup palette matching Desktop `crates/flowie-ui/src/ui/theme/color.rs` defaults.
        let red = c.red.flatMap(parseHex) ?? (isDark ? hexRGBA(0xFF453A) : hexRGBA(0xFF3B30))
        let orange = c.orange.flatMap(parseHex) ?? (isDark ? hexRGBA(0xFF9F0A) : hexRGBA(0xDC6F00))
        let yellow = c.yellow.flatMap(parseHex) ?? (isDark ? hexRGBA(0xFFD60A) : hexRGBA(0xC28F00))
        let green = c.green.flatMap(parseHex) ?? (isDark ? hexRGBA(0x30D158) : hexRGBA(0x248A3D))
        let blue = c.blue.flatMap(parseHex) ?? (isDark ? hexRGBA(0x0A84FF) : hexRGBA(0x007AFF))
        let purple = c.purple.flatMap(parseHex) ?? (isDark ? hexRGBA(0xBF5AF2) : hexRGBA(0xAF52DE))
        let gray = c.gray.flatMap(parseHex) ?? (isDark ? hexRGBA(0x98989D) : hexRGBA(0x8E8E93))

        let info = FlowieThemeInfo(
            id: raw.id,
            name: raw.name,
            zhName: raw.zh_name,
            isDark: isDark,
            eyeCare: raw.eye_care,
            desktopDiff: raw.desktop_diff ?? "Matches Desktop palette.",
            bgHex: c.bg,
            surfaceHex: surfaceHex,
            textHex: c.text,
            mutedHex: c.muted,
            accentHex: c.accent,
            onAccentHex: onAccentHex
        )

        return ResolvedPalette(
            info: info,
            bg: bg,
            surface: surface,
            text: text,
            muted: muted,
            faint: faint,
            guide: guide,
            accent: accent,
            onAccent: onAccent,
            accentSoft: accentSoft,
            date: date,
            highlight: highlight,
            danger: danger,
            stroke: stroke,
            codeInlineFill: codeInlineFill,
            red: red,
            orange: orange,
            yellow: yellow,
            green: green,
            blue: blue,
            purple: purple,
            gray: gray
        )
    }

    fileprivate static func swiftUIColor(hex: String) -> Color {
        (parseHex(hex) ?? RGBA(r: 0.5, g: 0.5, b: 0.5, a: 1)).swiftUIColor
    }

    private static func hexRGBA(_ hex: UInt32, alpha: CGFloat = 1) -> RGBA {
        RGBA(
            r: CGFloat((hex >> 16) & 0xff) / 255,
            g: CGFloat((hex >> 8) & 0xff) / 255,
            b: CGFloat(hex & 0xff) / 255,
            a: alpha
        )
    }

    private static func parseHex(_ raw: String) -> RGBA? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.hasPrefix("#") else { return nil }
        let digits = String(trimmed.dropFirst())
        var value: UInt64 = 0
        guard Scanner(string: digits).scanHexInt64(&value) else { return nil }
        switch digits.count {
        case 6:
            return RGBA(
                r: CGFloat((value >> 16) & 0xff) / 255,
                g: CGFloat((value >> 8) & 0xff) / 255,
                b: CGFloat(value & 0xff) / 255,
                a: 1
            )
        case 8:
            return RGBA(
                r: CGFloat((value >> 24) & 0xff) / 255,
                g: CGFloat((value >> 16) & 0xff) / 255,
                b: CGFloat((value >> 8) & 0xff) / 255,
                a: CGFloat(value & 0xff) / 255
            )
        default:
            return nil
        }
    }

    // MARK: - UIKit Dynamic Tokens

    #if canImport(UIKit)
    public static func rgb(_ hex: UInt32, alpha: CGFloat = 1) -> UIColor {
        UIColor(
            red: CGFloat((hex >> 16) & 0xff) / 255,
            green: CGFloat((hex >> 8) & 0xff) / 255,
            blue: CGFloat(hex & 0xff) / 255,
            alpha: alpha
        )
    }

    public static func dynamic(_ light: UIColor, _ dark: UIColor) -> UIColor {
        UIColor { $0.userInterfaceStyle == .dark ? dark : light }
    }

    public static func dynamic(_ light: UInt32, _ dark: UInt32) -> UIColor {
        dynamic(rgb(light), rgb(dark))
    }

    /// Configured user interface style from Settings (`"system"`, `"light"`, or `"dark"`).
    public static var preferredInterfaceStyle: UIUserInterfaceStyle {
        switch UserDefaults.standard.string(forKey: "appearance") {
        case "light": return .light
        case "dark": return .dark
        default: return .unspecified
        }
    }

    /// Configured SwiftUI color scheme from Settings (`nil` for system).
    public static var preferredColorScheme: ColorScheme? {
        switch UserDefaults.standard.string(forKey: "appearance") {
        case "light": return .light
        case "dark": return .dark
        default: return nil
        }
    }

    private static func dynamicToken(_ keyPath: KeyPath<ResolvedPalette, RGBA>) -> UIColor {
        UIColor { traitCollection in
            state.lock.lock()
            let rgba = traitCollection.userInterfaceStyle == .dark
                ? state.activeDark[keyPath: keyPath]
                : state.activeLight[keyPath: keyPath]
            state.lock.unlock()
            return rgba.uiColor
        }
    }

    /// Page canvas background.
    public static var bg: UIColor { dynamicToken(\.bg) }
    /// Elevated card and grouped row surface.
    public static var surface: UIColor { dynamicToken(\.surface) }
    /// Primary body text and bullet ink.
    public static var text: UIColor { dynamicToken(\.text) }
    /// Secondary labels, notes, tags, and quotes.
    public static var muted: UIColor { dynamicToken(\.muted) }
    /// Completed text, hollow rings, and placeholders.
    public static var faint: UIColor { dynamicToken(\.faint) }
    /// Ancestor indentation guide lines.
    public static var guide: UIColor { dynamicToken(\.guide) }
    /// Brand / theme accent.
    public static var accent: UIColor { dynamicToken(\.accent) }
    /// Ink for icons and labels on a solid accent fill.
    public static var onAccent: UIColor { dynamicToken(\.onAccent) }
    /// Opaque soft accent tint for folded halos, discs, and active rows.
    public static var accentSoft: UIColor { dynamicToken(\.accentSoft) }
    /// ISO date foreground.
    public static var date: UIColor { dynamicToken(\.date) }
    /// `==highlight==` marker background.
    public static var highlight: UIColor { dynamicToken(\.highlight) }
    /// Destructive actions and errors.
    public static var danger: UIColor { dynamicToken(\.danger) }
    /// Hairline border stroke on glass pills and cards.
    public static var stroke: UIColor { dynamicToken(\.stroke) }
    /// Inline code and tag chip fill.
    public static var codeInlineFill: UIColor { dynamicToken(\.codeInlineFill) }

    /// Semantic 7-color markup palette (`{red}…{/}` .. `{gray}…{/}`).
    public static var red: UIColor { dynamicToken(\.red) }
    public static var orange: UIColor { dynamicToken(\.orange) }
    public static var yellow: UIColor { dynamicToken(\.yellow) }
    public static var green: UIColor { dynamicToken(\.green) }
    public static var blue: UIColor { dynamicToken(\.blue) }
    public static var purple: UIColor { dynamicToken(\.purple) }
    public static var gray: UIColor { dynamicToken(\.gray) }

    /// Soft adaptive surface for transparent dark-ink SVGs so black strokes stay legible in dark mode without harsh glare.
    public static var svgAdaptiveSurface: UIColor {
        UIColor { traitCollection in
            if traitCollection.userInterfaceStyle == .dark {
                return UIColor(red: 0.91, green: 0.895, blue: 0.87, alpha: 1)
            }
            state.lock.lock()
            let lightSurface = state.activeLight.surface
            state.lock.unlock()
            return lightSurface.uiColor
        }
    }
    #endif
}
