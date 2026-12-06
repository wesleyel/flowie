import SwiftUI
#if canImport(UIKit)
import UIKit
#endif

/// Shared iOS visual palette and surface tokens (warm paper light / deep ink dark).
public enum FlowieTheme {
    public static let cardCornerRadius: CGFloat = 20
    public static let sheetCornerRadius: CGFloat = 36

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

    /// Page canvas background: light `#F7F5F0`, dark `#15151A`.
    public static let bg = dynamic(0xF7F5F0, 0x15151A)
    /// Elevated card and popover surface: light `#FFFFFF`, dark `#22222A`.
    public static let surface = dynamic(0xFFFFFF, 0x22222A)
    /// Primary body text and bullet dot: light `#1C1B22`, dark `#ECEBF2`.
    public static let text = dynamic(0x1C1B22, 0xECEBF2)
    /// Secondary labels, notes, tags, and quotes: light `#6E6B78`, dark `#9A98A6`.
    public static let muted = dynamic(0x6E6B78, 0x9A98A6)
    /// Completed text, hollow rings, and placeholders: light `#B4B1BC`, dark `#5C5A66`.
    public static let faint = dynamic(0xB4B1BC, 0x5C5A66)
    /// Ancestor indentation guide lines: light `#E4E1EA`, dark `#2E2D37`.
    public static let guide = dynamic(0xE4E1EA, 0x2E2D37)
    /// Brand indigo accent: light `#5B5FEF`, dark `#8B8EFF`.
    public static let accent = dynamic(0x5B5FEF, 0x8B8EFF)
    /// Soft brand tint for folded halos and active states: light `#ECECFD`, dark `#2A2B4A`.
    public static let accentSoft = dynamic(0xECECFD, 0x2A2B4A)
    /// ISO date foreground: light `#2F8F7A`, dark `#5CC4A9`.
    public static let date = dynamic(0x2F8F7A, 0x5CC4A9)
    /// `==highlight==` marker background: light `#FBE7A1`, dark `#5A4A1C`.
    public static let highlight = dynamic(0xFBE7A1, 0x5A4A1C)
    /// Destructive actions and errors: light `#E5484D`, dark `#FF6369`.
    public static let danger = dynamic(0xE5484D, 0xFF6369)
    /// Hairline border stroke: light `rgba(28,27,34,0.06)`, dark `rgba(255,255,255,0.08)`.
    public static let stroke = dynamic(rgb(0x1C1B22, alpha: 0.06), rgb(0xFFFFFF, alpha: 0.08))

    /// Inline code chip fill that stays distinct on both warm paper and dark ink.
    public static let codeInlineFill = dynamic(rgb(0x1C1B22, alpha: 0.055), rgb(0xFFFFFF, alpha: 0.09))
    #endif
}
