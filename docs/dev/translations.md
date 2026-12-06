# Translating Flowie

Desktop and browser UI text lives in `crates/flowie-ui/locales/<code>.json`, with `en.json` as the source and fallback. To add a language, add a file with `meta.name` set to the language's own name; it then shows up in Settings → About → Language. In code, use `t!("menu.file.title")` or `t!("toast.moved", count = n, target = name)`.

```bash
cargo test -p flowie-ui -p flowie-app i18n -- --nocapture   # coverage report and key/placeholder checks
```

iOS strings go by hand into `apple/FlowieApp/Resources/Localizable.xcstrings` (English and Simplified Chinese); run `swift scripts/apple/format-xcstrings.swift` after editing it. App Store listing text is in `appstore/fastlane/{macos,ios}/metadata/<locale>/`.

Pull requests with new languages or fixes are welcome; see [CONTRIBUTING.md](../../CONTRIBUTING.md).
