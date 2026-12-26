"""Extend the existing boot symbol face, without adding a font request.

Python 3.10+, fonttools==4.61.1. Run from the app root. Use the pre-extension
FlowieSymbols.ttf (Sarasa Gothic SC 1.0.37) and the already-subset static
Noto Sans SC 400 (v2.004-H2) in wesleyel/flowie-ui, not a system font.

    rev=$(git log -1 --format=%H --diff-filter=A -- web/scripts/subset-corners.py)
    git show "$rev^:crates/flowie-app/assets/web-fonts/FlowieSymbols.ttf" > /tmp/symbols.ttf
    git -C ../flowie-ui show 8d5cc562cf74665909e142dccdd16da84df84b90:assets/fonts/Sans400.ttf > /tmp/paper.ttf
    python web/scripts/subset-corners.py /tmp/symbols.ttf /tmp/paper.ttf --check

Omit --check to write the pinned, reproducible extension. The donor's
assets/fonts/NotoSansSC.OFL.txt ships unchanged via web/public/.
"""

import argparse
import hashlib
from io import BytesIO
from pathlib import Path

from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "crates/flowie-app/assets/web-fonts/FlowieSymbols.ttf"
BASE = "dd063b768d43fbbad35b2ded514b22d4255866c6269e46cb5af194f6a7e27e53"
PAPER = "a453ecf47bca7949bbecc110e0f0fd53795422b8d3d4c1c5d34f10b082d660fa"
OFL = "babcfe66c8a098b2fa279bc724a3a342f8124f77ce18941fbcc1bbb39823cded"
CORNERS = (0x300C, 0x300D, 0x300E, 0x300F)


def pinned(path, digest):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"unexpected input: {path}")
    return data


def extend(base, donor):
    font = TTFont(BytesIO(base), recalcTimestamp=False)
    source = TTFont(BytesIO(donor), recalcTimestamp=False)
    order = font.getGlyphOrder().copy()
    for cp in CORNERS:
        name = source.getBestCmap()[cp]
        glyph = source["glyf"][name]
        # No rescaling, hint programs or dependent composite components.
        if glyph.isComposite() or glyph.numberOfContours <= 0 or glyph.program.getBytecode():
            raise ValueError(f"not a standalone outline: {name}")
        if source["head"].unitsPerEm != font["head"].unitsPerEm or source["hmtx"][name][0] != font["head"].unitsPerEm:
            raise ValueError(f"unexpected advance or em: {name}")
        if name in order or cp in font.getBestCmap():
            raise ValueError(f"already covered: {name}")
        order.append(name)
        font["glyf"][name] = glyph
        for table in ("hmtx", "vmtx"):
            font[table][name] = source[table][name]
        for table in font["cmap"].tables:
            if table.isUnicode():
                table.cmap[cp] = name
    font.setGlyphOrder(order)
    font["OS/2"].recalcUnicodeRanges(font)
    font["name"].setName("CJK corner quotes: Noto Sans SC 2.004-H2, SIL OFL 1.1; see NotoSansSC.OFL.txt.", 13, 3, 1, 1033)
    output = BytesIO()
    font.save(output)
    data = output.getvalue()
    verify(TTFont(BytesIO(base)), source, TTFont(BytesIO(data)))
    return data


def verify(original, source, result):
    def shape(face, name):
        return face["glyf"][name].compile(face["glyf"]), face["hmtx"][name], face["vmtx"][name]

    def mapping(face, table):
        return {cp: face.getGlyphID(name) for cp, name in table.cmap.items()}

    for gid, name in enumerate(original.getGlyphOrder()):
        if shape(original, name) != shape(result, result.getGlyphName(gid)):
            raise ValueError(f"changed existing glyph or metrics at GID {gid}")
    for old, new in zip(original["cmap"].tables, result["cmap"].tables, strict=True):
        before, after = mapping(original, old), mapping(result, new)
        if not before.items() <= after.items() or after.keys() - before.keys() != set(CORNERS):
            raise ValueError("unexpected cmap change")
    for cp in CORNERS:
        if shape(source, source.getBestCmap()[cp]) != shape(result, result.getBestCmap()[cp]):
            raise ValueError(f"wrong corner outline or metrics at U+{cp:04X}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("symbols", type=Path)
    parser.add_argument("paper", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    pinned(ROOT / "web/public/NotoSansSC.OFL.txt", OFL)
    data = extend(pinned(args.symbols, BASE), pinned(args.paper, PAPER))
    if args.check:
        if data != OUT.read_bytes():
            parser.error("bundled symbol face differs from the pinned extension")
    else:
        OUT.write_bytes(data)
    print(f"{OUT.name}: {len(data)} bytes, sha256={hashlib.sha256(data).hexdigest()}")


if __name__ == "__main__":
    main()
