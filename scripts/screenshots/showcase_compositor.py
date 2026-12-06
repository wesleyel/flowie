#!/usr/bin/env python3
"""Post-production compositor and GIF/MP4 encoder for Flowie showcase recordings.

Adds:
- Clean studio backdrop (auto-switching between pastel light and slate dark per frame)
- Rounded macOS window mask, hairline rim, and soft drop shadow
- Bottom-right frosted Keycast shortcut pill with Apple SF Symbols keycaps + action label
- Optional smooth cubic-Bezier vector cursor + subtle click ring for hover/click beats
- Browser-safe centisecond-aligned VFR GIF encoding (25fps motion, zero-stipple palette) + 60fps MP4
"""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
import math
import shutil
import subprocess

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont

SF_FONT_CANDIDATES = [
    Path("/System/Library/Fonts/SFNS.ttf"),
    Path("/System/Library/Fonts/SFNSDisplay.ttf"),
    Path("/System/Library/Fonts/Supplemental/Arial Unicode.ttf"),
]
AVENIR_CANDIDATES = [
    Path("/System/Library/Fonts/Avenir Next.ttc"),
    Path("/System/Library/Fonts/Supplemental/Avenir Next.ttc"),
]

STUDIO_LIGHT_PALETTES = [
    (234, 242, 238),  # 00-hero: calm sage mist
    (238, 237, 248),  # 01-writing: soft iris mist
    (246, 240, 230),  # 02-math-media: warm parchment
    (231, 241, 245),  # 03-connected: clear glacier
    (243, 237, 244),  # 04-time-search: soft plum mist
    (235, 241, 234),  # 05-share-safety: botanical mist
    (234, 239, 248),  # 06-ai-themes: studio periwinkle
]
STUDIO_DARK_BG = (20, 23, 32)


def load_sf_font(size: int) -> ImageFont.FreeTypeFont:
    for p in SF_FONT_CANDIDATES:
        if p.is_file():
            return ImageFont.truetype(str(p), size)
    raise FileNotFoundError("Could not find macOS SF system font in /System/Library/Fonts")


def load_label_font(size: int) -> ImageFont.FreeTypeFont:
    for p in AVENIR_CANDIDATES:
        if p.is_file():
            # Index 2 = Demi Bold / Medium in Avenir Next.ttc (wider word spacing than SFNS)
            return ImageFont.truetype(str(p), size, index=2)
    return load_sf_font(size)


def ease_in_out(t: float) -> float:
    t = max(0.0, min(1.0, t))
    return 4.0 * t * t * t if t < 0.5 else 1.0 - ((-2.0 * t + 2.0) ** 3) / 2.0


@dataclass(frozen=True)
class KeycastOverlay:
    keys: tuple[str, ...]
    label: str = ""
    opacity: float = 1.0


@dataclass(frozen=True)
class CursorOverlay:
    x_px: float
    y_px: float
    clicking: float = 0.0  # 0..=1 click ripple progress, 0 = no ripple
    opacity: float = 1.0


@dataclass
class RawFrame:
    image_path: Path
    hold_ms: int
    keycast: KeycastOverlay | None = None
    cursor: CursorOverlay | None = None


def scale_alpha(sprite: Image.Image, opacity: float) -> Image.Image:
    if opacity >= 0.995:
        return sprite
    if opacity <= 0.005:
        return Image.new("RGBA", sprite.size, (0, 0, 0, 0))
    out = sprite.copy()
    alpha = out.getchannel("A").point(lambda a: int(round(a * opacity)))
    out.putalpha(alpha)
    return out


class StudioCompositor:
    """Reusable per-scene compositor that caches window masks, shadows, and HUD sprites."""

    def __init__(self, win_size_px: tuple[int, int], palette_index: int = 0, pad_px: int = 44):
        self.win_w, self.win_h = win_size_px
        self.pad = pad_px
        self.canvas_w = self.win_w + pad_px * 2
        self.canvas_h = self.win_h + pad_px * 2
        self.light_bg = STUDIO_LIGHT_PALETTES[palette_index % len(STUDIO_LIGHT_PALETTES)]
        self.dark_bg = STUDIO_DARK_BG

        self.radius = 24  # 12pt @2x native macOS corner radius
        self.win_mask = Image.new("L", (self.win_w, self.win_h), 0)
        ImageDraw.Draw(self.win_mask).rounded_rectangle(
            (0, 0, self.win_w - 1, self.win_h - 1), radius=self.radius, fill=255
        )

        self.light_rim = self._build_rim(dark=False)
        self.dark_rim = self._build_rim(dark=True)
        self.light_stage = self._build_stage(self.light_bg, shadow_strength=0.19)
        self.dark_stage = self._build_stage(self.dark_bg, shadow_strength=0.46)

        self.font_key = load_sf_font(27)
        self.font_label = load_label_font(25)
        self._pill_cache: dict[tuple[tuple[str, ...], str, bool], Image.Image] = {}
        self._cursor_sprite = self._build_cursor_sprite()

    def _build_rim(self, dark: bool) -> Image.Image:
        rim = Image.new("RGBA", (self.win_w, self.win_h), (0, 0, 0, 0))
        color = (145, 158, 185, 115) if dark else (20, 30, 44, 38)
        ImageDraw.Draw(rim).rounded_rectangle(
            (1, 1, self.win_w - 2, self.win_h - 2), radius=self.radius, outline=color, width=2
        )
        return rim

    def _build_stage(self, bg_rgb: tuple[int, int, int], shadow_strength: float) -> Image.Image:
        stage = Image.new("RGBA", (self.canvas_w, self.canvas_h), bg_rgb + (255,))
        shadow_alpha = Image.new("L", (self.canvas_w, self.canvas_h), 0)
        shadow_alpha.paste(self.win_mask, (self.pad, self.pad + 12))
        shadow_alpha = shadow_alpha.filter(ImageFilter.GaussianBlur(22)).point(
            lambda p: int(round(p * shadow_strength))
        )
        shadow = Image.new("RGBA", (self.canvas_w, self.canvas_h), (10, 16, 28, 0))
        shadow.putalpha(shadow_alpha)
        stage.alpha_composite(shadow)
        return stage

    def _is_dark_window(self, win_img: Image.Image) -> bool:
        # Sample away from traffic lights in the top-right header chrome.
        patch = win_img.crop((self.win_w - 140, 14, self.win_w - 80, 46)).convert("RGB")
        pixels = list(patch.getdata())
        avg_luma = sum(0.299 * r + 0.587 * g + 0.114 * b for r, g, b in pixels) / max(1, len(pixels))
        return avg_luma < 115.0

    def _get_pill_sprite(self, keys: tuple[str, ...], label: str, dark_win: bool) -> Image.Image:
        cache_key = (keys, label, dark_win)
        if cache_key in self._pill_cache:
            return self._pill_cache[cache_key]

        key_pad_x = 16
        key_h = 46
        key_gap = 8
        outer_pad_x = 18
        outer_pad_y = 12
        label_gap = 16 if label else 0

        key_widths = []
        for k in keys:
            w = math.ceil(self.font_key.getlength(k)) + key_pad_x * 2
            key_widths.append(max(key_h, w))

        label_w = math.ceil(self.font_label.getlength(label)) if label else 0
        pill_w = (
            outer_pad_x * 2
            + sum(key_widths)
            + key_gap * max(0, len(keys) - 1)
            + label_gap
            + label_w
        )
        pill_h = key_h + outer_pad_y * 2
        margin = 18
        sprite = Image.new("RGBA", (pill_w + margin * 2, pill_h + margin * 2), (0, 0, 0, 0))

        # Drop shadow under the pill
        sh_mask = Image.new("L", sprite.size, 0)
        ImageDraw.Draw(sh_mask).rounded_rectangle(
            (margin, margin + 5, margin + pill_w, margin + pill_h + 5), radius=22, fill=110
        )
        sh_mask = sh_mask.filter(ImageFilter.GaussianBlur(8))
        sh_layer = Image.new("RGBA", sprite.size, (8, 10, 16, 0))
        sh_layer.putalpha(sh_mask)
        sprite.alpha_composite(sh_layer)

        body = Image.new("RGBA", sprite.size, (0, 0, 0, 0))
        draw = ImageDraw.Draw(body)
        pill_bg = (34, 39, 52, 236) if dark_win else (22, 25, 34, 228)
        pill_border = (255, 255, 255, 48)
        draw.rounded_rectangle(
            (margin, margin, margin + pill_w, margin + pill_h),
            radius=22,
            fill=pill_bg,
            outline=pill_border,
            width=2,
        )

        cx = margin + outer_pad_x
        cy = margin + outer_pad_y
        cap_bg = (62, 70, 88, 250) if dark_win else (48, 54, 68, 250)
        cap_lip = (14, 17, 24, 250)
        cap_border = (255, 255, 255, 58)
        for k, kw in zip(keys, key_widths):
            # Subtle 3D bottom lip on keycap
            draw.rounded_rectangle((cx, cy + 2, cx + kw, cy + key_h + 2), radius=12, fill=cap_lip)
            draw.rounded_rectangle(
                (cx, cy, cx + kw, cy + key_h),
                radius=12,
                fill=cap_bg,
                outline=cap_border,
                width=1,
            )
            draw.text(
                (cx + kw / 2, cy + key_h / 2),
                k,
                font=self.font_key,
                fill=(250, 251, 254, 255),
                anchor="mm",
            )
            cx += kw + key_gap

        if label:
            lx = cx - key_gap + label_gap
            draw.text(
                (lx, margin + pill_h / 2),
                label,
                font=self.font_label,
                fill=(208, 215, 228, 255),
                anchor="lm",
            )

        sprite = Image.alpha_composite(sprite, body)
        self._pill_cache[cache_key] = sprite
        return sprite

    def _build_cursor_sprite(self) -> Image.Image:
        """Crisp 2x Retina macOS arrow pointer with white border and subtle shadow (hotspot at (12, 10))."""
        size = (76, 92)
        ox, oy = 12, 10
        pts = [
            (ox + 0, oy + 0),
            (ox + 0, oy + 38),
            (ox + 10, oy + 29),
            (ox + 17, oy + 45),
            (ox + 23, oy + 42),
            (ox + 16, oy + 26),
            (ox + 28, oy + 26),
        ]
        # Supersample 2x for razor-sharp anti-aliased diagonal edges
        ss = 2
        hi = Image.new("RGBA", (size[0] * ss, size[1] * ss), (0, 0, 0, 0))
        spts = [(x * ss, y * ss) for x, y in pts]

        sh = Image.new("L", hi.size, 0)
        ImageDraw.Draw(sh).polygon([(x + 2 * ss, y + 4 * ss) for x, y in spts], fill=135)
        sh = sh.filter(ImageFilter.GaussianBlur(5))
        sh_rgba = Image.new("RGBA", hi.size, (0, 0, 0, 0))
        sh_rgba.putalpha(sh)
        hi.alpha_composite(sh_rgba)

        arrow = Image.new("RGBA", hi.size, (0, 0, 0, 0))
        adraw = ImageDraw.Draw(arrow)
        adraw.polygon(spts, fill=(20, 22, 26, 255), outline=(255, 255, 255, 255), width=5)
        hi.alpha_composite(arrow)
        return hi.resize(size, Image.Resampling.LANCZOS)

    def render_frame(self, rf: RawFrame, out_path: Path) -> None:
        win_raw = Image.open(rf.image_path).convert("RGBA")
        if win_raw.size != (self.win_w, self.win_h):
            win_raw = win_raw.resize((self.win_w, self.win_h), Image.Resampling.LANCZOS)

        dark_win = self._is_dark_window(win_raw)
        canvas = (self.dark_stage if dark_win else self.light_stage).copy()

        framed = Image.new("RGBA", (self.win_w, self.win_h), (0, 0, 0, 0))
        framed.paste(win_raw, (0, 0), self.win_mask)
        framed.alpha_composite(self.dark_rim if dark_win else self.light_rim)
        canvas.alpha_composite(framed, (self.pad, self.pad))

        if rf.cursor and rf.cursor.opacity > 0.01:
            cx = int(round(self.pad + rf.cursor.x_px))
            cy = int(round(self.pad + rf.cursor.y_px))
            if rf.cursor.clicking > 0.01:
                t = rf.cursor.clicking
                r = int(round(12 + 26 * t))
                ring_alpha = int(round(170 * (1.0 - t) * rf.cursor.opacity))
                if ring_alpha > 4:
                    ring = Image.new("RGBA", (r * 2 + 8, r * 2 + 8), (0, 0, 0, 0))
                    ImageDraw.Draw(ring).ellipse(
                        (3, 3, r * 2 + 5, r * 2 + 5),
                        outline=(88, 118, 232, ring_alpha),
                        width=4,
                    )
                    canvas.alpha_composite(ring, (cx - r - 4, cy - r - 4))
            cur_img = scale_alpha(self._cursor_sprite, rf.cursor.opacity)
            canvas.alpha_composite(cur_img, (cx - 12, cy - 10))

        if rf.keycast and rf.keycast.opacity > 0.01:
            pill = scale_alpha(
                self._get_pill_sprite(rf.keycast.keys, rf.keycast.label, dark_win),
                rf.keycast.opacity,
            )
            px_x = self.pad + self.win_w - pill.width - 22
            px_y = self.pad + self.win_h - pill.height - 16
            canvas.alpha_composite(pill, (px_x, px_y))

        canvas.convert("RGB").save(out_path, format="PNG", compress_level=1)


def coalesce_and_quantize_frames(frames: list[tuple[Path, int]]) -> list[tuple[Path, int]]:
    """Merge pixel-identical consecutive frames and quantize durations to >=30ms 10ms multiples
    so every browser plays GIF delays accurately without clamping <20ms delays to 100ms."""
    if not frames:
        raise RuntimeError("no frames to encode")

    merged: list[tuple[Path, int]] = []
    prev_img: Image.Image | None = None
    for path, hold_ms in frames:
        img = Image.open(path).convert("RGB")
        if prev_img is not None and ImageChops.difference(prev_img, img).getbbox() is None:
            merged[-1] = (merged[-1][0], merged[-1][1] + hold_ms)
        else:
            merged.append((path, hold_ms))
            prev_img = img

    quantized: list[tuple[Path, int]] = []
    carry_ms = 0.0
    for path, hold_ms in merged:
        total = hold_ms + carry_ms
        q = max(30, int(round(total / 10.0)) * 10)
        carry_ms = total - q
        quantized.append((path, q))
    return quantized


def encode_outputs(
    composited_frames: list[tuple[Path, int]],
    gif_path: Path,
    mp4_path: Path | None,
    workdir: Path,
    gif_width: int = 880,
    mp4_width: int = 1480,
) -> tuple[int, float]:
    """Encode browser-accurate VFR GIF and crisp H.264 MP4 from composited PNG frames."""
    clean_frames = coalesce_and_quantize_frames(composited_frames)
    manifest = workdir / "concat.txt"
    lines: list[str] = []
    for path, hold_ms in clean_frames:
        lines.append(f"file '{path}'\n")
        lines.append(f"duration {hold_ms / 1000.0:.2f}\n")
    lines.append(f"file '{clean_frames[-1][0]}'\n")
    manifest.write_text("".join(lines), encoding="utf-8")

    gif_path.parent.mkdir(parents=True, exist_ok=True)
    tmp_gif = workdir / "out.gif"
    vf_gif = (
        f"scale={gif_width}:-2:flags=lanczos,"
        "split[s0][s1];"
        "[s0]palettegen=max_colors=256:stats_mode=full:reserve_transparent=0[p];"
        "[s1][p]paletteuse=dither=sierra2_4a:diff_mode=rectangle"
    )
    subprocess.run(
        [
            "ffmpeg", "-y", "-v", "error",
            "-f", "concat", "-safe", "0", "-i", str(manifest),
            "-vf", vf_gif, "-fps_mode", "passthrough", "-loop", "0", str(tmp_gif),
        ],
        check=True,
    )
    shutil.copyfile(tmp_gif, gif_path)

    if mp4_path is not None:
        mp4_path.parent.mkdir(parents=True, exist_ok=True)
        tmp_mp4 = workdir / "out.mp4"
        vf_mp4 = f"scale={mp4_width}:-2:flags=lanczos,fps=60"
        subprocess.run(
            [
                "ffmpeg", "-y", "-v", "error",
                "-f", "concat", "-safe", "0", "-i", str(manifest),
                "-vf", vf_mp4,
                "-c:v", "libx264", "-preset", "slow", "-crf", "18",
                "-pix_fmt", "yuv420p", "-movflags", "+faststart",
                str(tmp_mp4),
            ],
            check=True,
        )
        shutil.copyfile(tmp_mp4, mp4_path)

    total_s = sum(ms for _, ms in clean_frames) / 1000.0
    return len(clean_frames), total_s
