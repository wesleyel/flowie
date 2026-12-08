import Foundation

/// Concise iOS-specific bilingual onboarding guide (`Tutorials/en.md` and `Tutorials/zh-Hans.md`),
/// seeded once on a brand-new outline and re-openable from Settings.
public enum FlowieTutorial {
    /// Load the tutorial Markdown for `locale` (`"zh-Hans"` when `locale` or the device's
    /// preferred language starts with `"zh"`, otherwise `"en"`).
    public static func source(locale: String? = nil) -> String {
        let code = resolvedLocale(locale)
        if let url = Bundle.module.url(forResource: code, withExtension: "md", subdirectory: "Tutorials")
            ?? Bundle.module.url(forResource: "en", withExtension: "md", subdirectory: "Tutorials"),
           let text = try? String(contentsOf: url, encoding: .utf8) {
            return text
        }
        return "- Welcome to Flowie {{#tutorial}} {{star}}\n"
    }

    public static func resolvedLocale(_ explicit: String? = nil) -> String {
        let candidate = explicit
            ?? Bundle.main.preferredLocalizations.first
            ?? Locale.preferredLanguages.first
            ?? "en"
        return candidate.lowercased().hasPrefix("zh") ? "zh-Hans" : "en"
    }
}
