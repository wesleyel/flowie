"""Check the shipped palettes without launching the app or reading user defaults."""

import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DESKTOP = ROOT / "crates/flowie-ui/themes"
IOS = ROOT / "apple/FlowieKit/Sources/FlowieUI/Themes/themes.json"


def luminance(color):
    if not re.fullmatch(r"#[0-9a-fA-F]{6}", color):
        raise ValueError(f"Expected an opaque sRGB color, got {color!r}")
    rgb = [c / 255 for c in bytes.fromhex(color[1:])]
    linear = [c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in rgb]
    return sum(w * c for w, c in zip((0.2126, 0.7152, 0.0722), linear))


def check_palette(theme):
    key = theme["id"]
    apple = theme["colors"]
    desktop = json.loads((DESKTOP / f"{key}.json").read_text(encoding="utf-8"))["colors"]
    # Surface lift, hairlines, highlights and pre-blended selection fills differ on iOS.
    for token in ("bg", "text", "accent", "on_accent"):
        expected = desktop.get(token, "#ffffff") if token == "on_accent" else desktop[token]
        if apple.get(token) != expected:
            raise ValueError(f"{key}: {token} should match desktop {expected}, got {apple.get(token)}")
    low, high = sorted(luminance(apple[token]) for token in ("accent", "on_accent"))
    ratio = (high + 0.05) / (low + 0.05)
    minimum = 7 if key.startswith("high-contrast-") else 4.5
    if ratio < minimum:
        raise ValueError(f"{key}: on_accent contrast {ratio:.2f}:1 is below {minimum}:1")
    return ratio


if __name__ == "__main__":
    themes = json.loads(IOS.read_text(encoding="utf-8"))["themes"]
    keys = [theme["id"] for theme in themes]
    if len(keys) != len(set(keys)) or set(keys) != {p.stem for p in DESKTOP.glob("*.json")}:
        raise ValueError("Apple catalog must list every desktop palette exactly once")
    ratios = [check_palette(theme) for theme in themes]
    print(f"{len(ratios)} Apple palettes matched desktop; minimum on_accent contrast {min(ratios):.2f}:1")
