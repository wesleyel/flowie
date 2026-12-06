#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.10"
# dependencies = ["Pillow>=11.0.0"]
# ///
"""Record Flowie's 1+6 showcase suite (Hero GIF + 6 focused feature vignettes, in GIF & MP4).

    scripts/screenshots/demo_gif.py                   # build & record all 7 showcase scenes
    scripts/screenshots/demo_gif.py --no-build        # reuse target/screenshots binaries
    scripts/screenshots/demo_gif.py --only hero 03    # record selected scene(s) only
    scripts/screenshots/demo_gif.py --keep            # keep raw frames & workdir in /tmp

Outputs:
    assets/demo.gif                         README Hero showcase (00-hero)
    assets/showcase/01-writing.gif          Folded markup, code paste & multi-bullet structure
    assets/showcase/02-math-media.gif       Live LaTeX preview, crisp vector SVG & lightbox
    assets/showcase/03-connected.gif        Hover link preview, backlinks & live mirrors
    assets/showcase/04-time-search.gif      Journal calendar, structured search & ⌘P jump
    assets/showcase/05-share-safety.gif     .flowie 3-way merge update & 30-day Trash restore
    assets/showcase/06-ai-themes.gif        Live MCP batch + 1-step ⌘Z undo & custom dark themes
    target/showcase/*.mp4                   60fps H.264 MP4 masters for video embeds / social posts
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
from typing import Callable

from macos import BINARY, Flowie, ROOT, TARGET, TITLEBAR, check_display, first_id, image_size
from showcase_compositor import (
    CursorOverlay,
    KeycastOverlay,
    RawFrame,
    StudioCompositor,
    ease_in_out,
    encode_outputs,
)

WINDOW = (1020, 636)  # 16:10 logical points -> 2040x1272 Retina window
GIF_WIDTH = 880
MP4_WIDTH = 1480
HERO_README_GIF = ROOT / "assets" / "demo.gif"
SHOWCASE_DIR = ROOT / "assets" / "showcase"
MP4_DIR = ROOT / "target" / "showcase"
GRAB_BIN = TARGET / "window_grab"
GRAB_SRC = ROOT / "scripts" / "screenshots" / "window_grab.swift"
CURVE_SVG = ROOT / "scripts" / "screenshots" / "fixtures" / "forgetting-curve.svg"

TODAY = dt.date.today()


def day(offset: int) -> str:
    return (TODAY + dt.timedelta(days=offset)).isoformat()


def earlier_month_offsets() -> list[int]:
    candidates = [-1, -3, -6, -9, -13]
    in_month = [d for d in candidates if (TODAY + dt.timedelta(days=d)).month == TODAY.month]
    return in_month or [-1]


# -------------------------------------------------------- capture daemon bridge


class WindowGrabber:
    """Fast cursor-free Retina window capture via ScreenCaptureKit, with screencapture fallback."""

    def __init__(self, window_id: str):
        self.window_id = window_id
        self.proc: subprocess.Popen[str] | None = None
        if GRAB_BIN.is_file():
            proc = subprocess.Popen(
                [str(GRAB_BIN), str(window_id)],
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                bufsize=1,
            )
            ready = proc.stdout.readline().strip() if proc.stdout else ""
            if ready.startswith("ready "):
                self.proc = proc
            else:
                proc.terminate()

    def snap(self, out_path: Path) -> None:
        if self.proc and self.proc.stdin and self.proc.stdout:
            self.proc.stdin.write(f"snap {out_path}\n")
            self.proc.stdin.flush()
            reply = self.proc.stdout.readline().strip()
            if reply == "ok" and out_path.is_file():
                return
        subprocess.run(
            ["screencapture", "-x", "-o", "-l", self.window_id, str(out_path)],
            check=True,
        )

    def close(self) -> None:
        if not self.proc:
            return
        try:
            if self.proc.stdin:
                self.proc.stdin.write("quit\n")
                self.proc.stdin.flush()
            self.proc.wait(timeout=2)
        except Exception:
            self.proc.kill()
        self.proc = None


# -------------------------------------------------------------- stage director


class Director:
    """Drives Flowie with human rhythm, live 25fps transition sampling, cursor glides, and Keycast HUD."""

    def __init__(self, app: Flowie, grabber: WindowGrabber, raw_dir: Path):
        self.app = app
        self.grabber = grabber
        self.raw_dir = raw_dir
        self.frames: list[RawFrame] = []
        self._active_keys: tuple[tuple[str, ...], str] | None = None
        self._key_remaining_ms: int = 0
        self._key_total_ms: int = 0
        self._cursor_pt: tuple[float, float] | None = None  # logical viewport points (vx, vy)
        self._cursor_opacity: float = 0.0

    def _next_raw_path(self) -> Path:
        return self.raw_dir / f"raw_{len(self.frames):04d}.png"

    def _current_keycast(self, step_ms: int) -> KeycastOverlay | None:
        if not self._active_keys or self._key_remaining_ms <= 0:
            self._active_keys = None
            return None
        keys, label = self._active_keys
        self._key_remaining_ms = max(0, self._key_remaining_ms - step_ms)
        if self._key_remaining_ms == 0:
            self._active_keys = None
        return KeycastOverlay(keys=keys, label=label, opacity=1.0)

    def _current_cursor(self, clicking: float = 0.0) -> CursorOverlay | None:
        if self._cursor_pt is None or self._cursor_opacity <= 0.01:
            return None
        vx, vy = self._cursor_pt
        return CursorOverlay(
            x_px=vx * 2.0,
            y_px=(vy + TITLEBAR) * 2.0,
            clicking=clicking,
            opacity=self._cursor_opacity,
        )

    def show_keys(self, keys: list[str] | tuple[str, ...], label: str = "", duration_ms: int = 760) -> None:
        self._active_keys = (tuple(keys), label)
        self._key_total_ms = duration_ms
        self._key_remaining_ms = duration_ms

    def snap_live(self, hold_ms: int, clicking: float = 0.0) -> Path:
        path = self._next_raw_path()
        self.grabber.snap(path)
        # Slice long holds while a keycast pill is fading out so the pill disappears smoothly
        if self._active_keys and hold_ms > 120:
            remaining = hold_ms
            while remaining > 0:
                if not self._active_keys:
                    self.frames.append(
                        RawFrame(path, remaining, None, self._current_cursor(clicking))
                    )
                    break
                chunk = min(remaining, 80)
                kc = self._current_keycast(chunk)
                self.frames.append(
                    RawFrame(path, chunk, kc, self._current_cursor(clicking))
                )
                remaining -= chunk
        else:
            kc = self._current_keycast(hold_ms)
            self.frames.append(RawFrame(path, hold_ms, kc, self._current_cursor(clicking)))
        return path

    def settle_and_hold(self, hold_ms: int) -> Path:
        self.app.call("app.activate")
        self.app.wait_idle()
        return self.snap_live(hold_ms)

    def capture_motion(self, duration_ms: int = 260, step_ms: int = 40, end_hold_ms: int = 0) -> None:
        """Sample live GPUI animations (zoom, fold, smooth scroll, search slide, flash) at 25fps."""
        steps = max(2, round(duration_ms / step_ms))
        for i in range(steps):
            t0 = time.monotonic()
            self.snap_live(step_ms)
            spent = time.monotonic() - t0
            sleep_s = (step_ms / 1000.0) - spent
            if sleep_s > 0.002 and i < steps - 1:
                time.sleep(sleep_s)
        if end_hold_ms > 0:
            self.settle_and_hold(end_hold_ms)

    def press(
        self,
        keys: list[str],
        label: str,
        action: Callable[[], None],
        motion_ms: int = 0,
        hold_ms: int = 650,
        pill_ms: int = 780,
    ) -> None:
        """Show Keycast HUD, invoke `action`, sample motion if animated, then hold comfortably."""
        self.show_keys(keys, label, duration_ms=pill_ms)
        action()
        if motion_ms > 0:
            self.capture_motion(duration_ms=motion_ms, step_ms=40, end_hold_ms=hold_ms)
        else:
            self.settle_and_hold(hold_ms)

    def type_human(self, text: str, end_hold_ms: int = 450, chunk_size: int = 2) -> None:
        """Type text with natural human micro-cadence (faster inside words, slight pause at boundaries)."""
        i = 0
        n = len(text)
        while i < n:
            ch = text[i]
            # Single-step special trigger characters so inline popups open cleanly on cue
            if ch in "/[$#@":
                piece = ch
                i += 1
                delay = 70
            elif ch in " —,:;.)}":
                piece = ch
                i += 1
                delay = 85
            else:
                end = min(n, i + chunk_size)
                while end > i + 1 and text[end - 1] in " /[$#@—,:;":
                    end -= 1
                piece = text[i:end]
                i = end
                delay = 45

            self.app.call("shot.type", text=piece)
            self.app.wait_idle()
            hold = end_hold_ms if i >= n else delay
            self.snap_live(hold)

    def move_cursor(
        self,
        to_vx: float,
        to_vy: float,
        duration_ms: int = 360,
        from_pt: tuple[float, float] | None = None,
    ) -> None:
        """Glide the smooth Bezier cursor to viewport coordinates (to_vx, to_vy)."""
        start = from_pt or self._cursor_pt or (to_vx + 110.0, to_vy + 85.0)
        step_ms = 40
        steps = max(4, round(duration_ms / step_ms))
        base_img = self._next_raw_path()
        self.app.wait_idle()
        self.grabber.snap(base_img)

        # Slight natural arc control point
        ctrl_x = (start[0] + to_vx) / 2.0 - (to_vy - start[1]) * 0.12
        ctrl_y = (start[1] + to_vy) / 2.0 + (to_vx - start[0]) * 0.08

        for idx in range(1, steps + 1):
            u = ease_in_out(idx / steps)
            vx = (1 - u) ** 2 * start[0] + 2 * (1 - u) * u * ctrl_x + u**2 * to_vx
            vy = (1 - u) ** 2 * start[1] + 2 * (1 - u) * u * ctrl_y + u**2 * to_vy
            self._cursor_pt = (vx, vy)
            self._cursor_opacity = min(1.0, self._cursor_opacity + 0.35)
            kc = self._current_keycast(step_ms)
            self.frames.append(RawFrame(base_img, step_ms, kc, self._current_cursor()))

    def click_cursor(self, action: Callable[[], None] | None = None, hold_ms: int = 500, motion_ms: int = 0) -> None:
        """Show a subtle tactile click ripple at the cursor, run `action`, and hold."""
        base_img = self._next_raw_path()
        self.grabber.snap(base_img)
        for p in (0.32, 0.72):
            kc = self._current_keycast(40)
            self.frames.append(RawFrame(base_img, 40, kc, self._current_cursor(clicking=p)))
        if action:
            action()
        if motion_ms > 0:
            self.capture_motion(duration_ms=motion_ms, step_ms=40, end_hold_ms=hold_ms)
        else:
            self.settle_and_hold(hold_ms)

    def hide_cursor(self) -> None:
        if self._cursor_pt is None or self._cursor_opacity <= 0.01:
            self._cursor_pt = None
            self._cursor_opacity = 0.0
            return
        base_img = self._next_raw_path()
        self.grabber.snap(base_img)
        for op in (0.55, 0.2):
            self._cursor_opacity = op
            kc = self._current_keycast(40)
            self.frames.append(RawFrame(base_img, 40, kc, self._current_cursor()))
        self._cursor_pt = None
        self._cursor_opacity = 0.0

    def row_bounds(self, node_id: str) -> dict[str, float]:
        return json.loads(self.app.call("shot.row_bounds", id=node_id))


# ---------------------------------------------------- shared general workspace


WORKSPACE_CONTENT = {
    "language": "en",
    "author": "Maya Chen",
}


def link_md(label: str, node_id: str) -> str:
    return f"[{label}](flowie:{node_id})"


def seed_world(app: Flowie, include_reading: bool = True) -> dict[str, object]:
    """Populate a calm, cohesive, general-audience English workspace shared across all 7 scenes."""
    app.call("app.activate")
    app.call("shot.wipe")
    app.call(
        "shot.theme",
        mode="light",
        light_theme="flowie-light",
        dark_theme="catppuccin-mocha",
        accent="",
        content_width="medium",
        line_spacing="wide",
        agent_follow_edits=True,
    )

    shutil.copyfile(CURVE_SVG, app.dir / "forgetting-curve.svg")

    ids: dict[str, object] = {}

    learning = app.create(
        """
- Learning & Memory
  - Spaced repetition beats cramming — **review right before you forget** #idea
    - Active recall strengthens memory traces far more than re-reading
    - Best for {green}languages, concepts, and core formulas{/}
  - ## Key takeaways
    - > Learning is deeper and more durable when it feels effortful.
    - Interleaving related topics improves transfer across problems #study
  - ## Open tasks
    - [x] Summarize Ebbinghaus (1885) retention findings
    - [ ] Draft study guide with @Alex
"""
    )
    ids["learning"] = next(iter(learning.values()))
    ids["learning/all"] = learning

    launch = app.create(
        f"""
- Spring Product Launch
  - ## Milestones
    - [x] Finalize color tokens and typography #design
    - [ ] Polish onboarding walkthrough with @Alex — due {day(2)}
    - [ ] Publish interactive browser demo #launch
  - ## Design notes
    - Keep the **first five minutes** calm, obvious, and local-first
    - Compare ==progressive disclosure== against a static tour [guide](https://example.com/guide)
  - ## This week's focus
    - [ ] Write release announcement draft @Alex
"""
    )
    ids["launch"] = next(iter(launch.values()))
    ids["launch/all"] = launch

    if include_reading:
        reading = app.create(
            """
- Reading & Ideas
  - [x] *Make It Stick* — Brown, Roediger & McDaniel #book
  - [x] *Thinking, Fast and Slow* — Daniel Kahneman #book
  - [ ] *The Design of Everyday Things* — Don Norman #book
  - [ ] *Atomic Habits* — James Clear #idea
"""
        )
        ids["reading"] = next(iter(reading.values()))
        ids["reading/all"] = reading
    else:
        ids["reading"] = ids["learning"]
        ids["reading/all"] = {}

    kyoto = app.create(
        """
- Kyoto Spring Trip
  - Book a quiet ryokan in Gion — **3 nights in April** #travel
  - Day passes cost $12 and $15 at Kyoto Station
  - [ ] Check early cherry-blossom forecast
  - [ ] Morning walk through Arashiyama bamboo grove
"""
    )
    ids["kyoto"] = next(iter(kyoto.values()))
    ids["kyoto/all"] = kyoto

    # Earlier journal entries so the Calendar naturally displays activity dots across the month.
    earlier_notes = [
        f"Sketched onboarding milestones for {link_md('Spring Product Launch', str(ids['launch']))}",
        f"Book club notes on {link_md('Reading & Ideas', str(ids['reading']))} #book",
        f"Saved Kyoto rail pass tips in {link_md('Kyoto Spring Trip', str(ids['kyoto']))}",
        "Coffee chat with @Alex on calm software defaults #idea",
        f"Reviewed recall intervals in {link_md('Learning & Memory', str(ids['learning']))}",
    ]
    for d_off, text in zip(earlier_month_offsets(), earlier_notes):
        app.call("journal", date=day(d_off), markdown=f"- {text}")

    today_md = (
        f"- Morning notes on {link_md('Learning & Memory', str(ids['learning']))}\n"
        f"- Synced launch checklist for {link_md('Spring Product Launch', str(ids['launch']))}\n"
        "- [ ] Confirm @Alex's copy edits before 17:00 #launch"
    )
    today_res = app.call("journal", date=day(0), markdown=today_md)
    ids["today"] = re.search(r"under id:([0-9a-f]+)", today_res).group(1)
    ids["today/raw"] = today_res

    for key in ("learning", "launch", "reading") if include_reading else ("learning", "launch"):
        app.call("shot.star", id=ids[key])

    app.call("shot.reset")
    app.wait_idle()
    return ids


def prepare_empty_child(app: Flowie, **where) -> str:
    node = next(iter(app.create("- x", **where).values()))
    app.call("update", id=node, text="")
    app.wait_idle()
    app.call("shot.reset")
    app.call("shot.caret", id=node, offset=0)
    app.wait_idle()
    return node


# --------------------------------------------------------- 7 showcase scenes


def scene_00_hero(app: Flowie, d: Director, ids: dict[str, object]) -> None:
    """Hero (~11.5s): Every bullet is a page — indent, inline math, note, zoom in, slash + [[ link, zoom out."""
    learning_id = str(ids["learning"])
    learning_all: dict[str, str] = ids["learning/all"]  # type: ignore[assignment]
    spaced_id = first_id(learning_all, "Spaced repetition beats cramming")

    app.call("shot.zoom", id=learning_id)
    app.call("shot.caret", id=spaced_id)
    d.settle_and_hold(850)

    # 1. Enter + Tab to create an indented child bullet, then type live inline LaTeX math
    d.press(["Enter"], "New bullet", lambda: app.call("shot.cmd", id="edit.newline"), hold_ms=260, pill_ms=520)
    d.press(["Tab"], "Indent", lambda: app.call("shot.cmd", id="edit.indent"), hold_ms=300, pill_ms=620)
    d.type_human("Retention curve: ", end_hold_ms=120, chunk_size=3)
    d.type_human("$R = e^{-t/S}$", end_hold_ms=350, chunk_size=2)
    d.type_human(" over time t", end_hold_ms=900, chunk_size=3)

    # 2. Option+Enter to add a concise note right beneath the bullet, then return
    d.press(["⌥", "Enter"], "Add note", lambda: app.call("shot.cmd", id="edit.note"), hold_ms=320, pill_ms=720)
    d.type_human("Stability S roughly doubles after each recall", end_hold_ms=850, chunk_size=4)
    app.call("shot.cmd", id="edit.note")
    d.settle_and_hold(350)

    # 3. Cmd+] to zoom smoothly into `Spaced repetition` as its own focused page
    app.call("shot.caret", id=spaced_id)
    d.settle_and_hold(260)
    d.press(
        ["⌘", "]"],
        "Zoom in",
        lambda: app.call("shot.cmd", id="nav.zoom_in"),
        motion_ms=280,
        hold_ms=750,
        pill_ms=850,
    )

    # 4. Inside zoomed page: `/` slash command -> To-do + `[[` bidirectional link autocomplete
    app.call("shot.caret", id=first_id(learning_all, "Best for"))
    app.wait_idle()
    app.call("shot.cmd", id="edit.newline")
    app.wait_idle()
    d.type_human("/", end_hold_ms=650, chunk_size=1)
    app.call("shot.inline_move", delta=5)  # To-do item in slash menu
    d.snap_live(420)
    app.call("shot.inline_confirm")
    d.settle_and_hold(260)

    d.type_human("Apply spacing to ", end_hold_ms=100, chunk_size=3)
    d.type_human("[[", end_hold_ms=480, chunk_size=2)
    d.type_human("Spring", end_hold_ms=680, chunk_size=2)
    app.call("shot.inline_confirm")
    d.settle_and_hold(450)

    # Complete the to-do and admire the rich focused page
    d.press(
        ["⌘", "Enter"],
        "Complete",
        lambda: app.call("shot.cmd", id="outline.complete"),
        motion_ms=220,
        hold_ms=1350,
        pill_ms=760,
    )

    # 5. Seamless loop: Cmd+[ zooms smoothly back out, and clean undo restores exact opening frame
    d.press(
        ["⌘", "["],
        "Zoom out",
        lambda: app.call("shot.cmd", id="nav.zoom_out"),
        motion_ms=280,
        hold_ms=520,
        pill_ms=720,
    )
    while True:
        prev = app.call("read", id=learning_id, depth=3)
        app.call("shot.cmd", id="edit.undo")
        app.wait_idle()
        cur = app.call("read", id=learning_id, depth=3)
        if cur == prev or "Retention curve" not in cur:
            break
    app.call("shot.clear_toast")
    app.call("shot.caret", id=spaced_id)
    d.settle_and_hold(420)


def scene_01_writing(app: Flowie, d: Director, ids: dict[str, object]) -> None:
    """01 (~9.5s): Cursor-aware folded markup, format menu, multiline code paste & block multi-select."""
    launch_id = str(ids["launch"])
    launch_all: dict[str, str] = ids["launch/all"]  # type: ignore[assignment]
    disclosure_id = first_id(launch_all, "Compare ==progressive disclosure==")
    calm_id = first_id(launch_all, "Keep the **first five minutes**")
    m1_id = first_id(launch_all, "Finalize color tokens")
    m2_id = first_id(launch_all, "Polish onboarding")
    m3_id = first_id(launch_all, "Publish interactive")

    app.call("shot.zoom", id=launch_id)
    app.call("shot.caret", id=disclosure_id, offset=0)
    d.settle_and_hold(800)

    # 1. Cursor-only markup expansion: step into ==progressive disclosure== and [guide](url)
    app.call("shot.caret", id=disclosure_id, offset=12)  # inside ==progressive disclosure==
    d.settle_and_hold(780)
    app.call("shot.caret", id=disclosure_id, offset=54)  # inside [guide](https://example.com/guide)
    d.settle_and_hold(820)

    # Select "calm, obvious" on the line above and pop open the floating Format Menu
    app.call("shot.caret", id=calm_id, offset=32, end=45)
    d.settle_and_hold(380)
    b_calm = d.row_bounds(calm_id)
    app.call("shot.format_menu", x=b_calm["x"] + 250, y=b_calm["y"] - 6)
    d.settle_and_hold(950)
    app.call("shot.clear_toast")
    app.call("shot.cmd", id="search.escape")
    app.call("shot.cmd", id="format.color", args={"color": "blue"})
    d.settle_and_hold(700)

    # 2. Slash `/code` + paste multiline snippet keeping indentation inside one code bullet
    app.call("shot.caret", id=disclosure_id)
    app.wait_idle()
    app.call("shot.cmd", id="edit.newline")
    app.wait_idle()
    d.type_human("/code", end_hold_ms=520, chunk_size=2)
    app.call("shot.inline_confirm")
    d.settle_and_hold(260)

    snippet = (
        "fn next_interval(days: f32, stability: f32) -> f32 {\n"
        "    (days * 2.5).min(stability * 4.0)\n"
        "}"
    )
    d.press(
        ["⌘", "V"],
        "Paste code block",
        lambda: app.call("shot.paste_text", text=snippet),
        hold_ms=1150,
        pill_ms=780,
    )

    # 3. Esc + Shift+Down multi-bullet selection -> Move group -> Hide completed -> Fold level 1
    app.call("shot.block_select", anchor=m2_id, head=m2_id)
    d.show_keys(["Esc"], "Select bullet", duration_ms=520)
    d.settle_and_hold(420)
    d.press(
        ["⇧", "↓"],
        "Extend selection",
        lambda: app.call("shot.block_select", anchor=m2_id, head=m3_id),
        hold_ms=520,
        pill_ms=620,
    )
    d.press(
        ["⌘", "⇧", "↑"],
        "Move bullets up",
        lambda: app.call("shot.cmd", id="outline.move_up"),
        hold_ms=700,
        pill_ms=720,
    )
    d.press(
        ["⌘", "O"],
        "Hide completed",
        lambda: app.call("shot.cmd", id="outline.toggle_completed"),
        motion_ms=200,
        hold_ms=850,
        pill_ms=760,
    )
    d.press(
        ["⌃", "1"],
        "Fold to level 1",
        lambda: app.call("shot.cmd", id="outline.expand_level", args={"level": 1}),
        motion_ms=220,
        hold_ms=900,
        pill_ms=760,
    )

    # 4. Seamless restore back to exact opening state
    app.call("shot.cmd", id="outline.expand_all")
    app.call("shot.cmd", id="outline.toggle_completed")
    app.wait_idle()
    while True:
        prev = app.call("read", id=launch_id, depth=3)
        app.call("shot.cmd", id="edit.undo")
        app.wait_idle()
        cur = app.call("read", id=launch_id, depth=3)
        if cur == prev:
            break
    app.call("shot.clear_toast")
    app.call("shot.caret", id=disclosure_id, offset=0)
    d.settle_and_hold(420)


def scene_02_math_media(app: Flowie, d: Director, ids: dict[str, object]) -> None:
    """02 (~9.0s): Live LaTeX display preview under line, $ price safety, crisp SVG chart & lightbox."""
    learning_id = str(ids["learning"])
    learning_all: dict[str, str] = ids["learning/all"]  # type: ignore[assignment]
    takeaways_id = first_id(learning_all, "Key takeaways")
    interleaving_id = first_id(learning_all, "Interleaving related")

    # Seed an inline math + plain currency comparison bullet for context
    note_row = next(
        iter(
            app.create(
                "- Optimal review gap $t^* = -S \\ln R$ (flashcard decks cost $5 and $8, plain text)",
                after=interleaving_id,
            ).values()
        )
    )
    app.call("shot.reset")
    app.call("shot.zoom", id=learning_id)
    app.call("shot.caret", id=takeaways_id)
    d.settle_and_hold(850)

    # 1. Type display math `$$...$$` and watch the live KaTeX preview card render right below the line
    eq_node = prepare_empty_child(app, after=note_row)
    d.type_human("Bayes update: ", end_hold_ms=120, chunk_size=3)
    d.type_human("$$P(H \\mid E) = ", end_hold_ms=360, chunk_size=3)
    d.type_human("\\frac{P(E \\mid H)\\,P(H)}{P(E)}$$", end_hold_ms=1250, chunk_size=4)

    # Create empty bullet below -> display math folds into centered block equation!
    img_row = prepare_empty_child(app, after=eq_node)
    d.settle_and_hold(750)

    # 2. Insert crisp vector SVG onto the empty bullet, then type its caption right underneath!
    curve_svg = str(app.dir / "forgetting-curve.svg")
    d.press(
        ["⌘", "⌥", "I"],
        "Insert SVG chart",
        lambda: app.call("shot.insert_image", path=curve_svg),
        hold_ms=850,
        pill_ms=820,
    )
    d.type_human("Spaced reviews keep retention high over weeks", end_hold_ms=950, chunk_size=4)

    # 3. Press Space to open the full-window Image Lightbox preview of the crisp vector SVG, then Esc
    d.press(
        ["Space"],
        "Preview SVG",
        lambda: app.call("shot.image_preview", id=img_row),
        hold_ms=1450,
        pill_ms=780,
    )
    d.press(
        ["Esc"],
        "Close preview",
        lambda: app.call("shot.cmd", id="search.escape"),
        hold_ms=550,
        pill_ms=600,
    )

    # 4. Seamless reset back to opening frame of this scene
    app.call("delete", ids=[eq_node, img_row])
    app.call("shot.reset")
    app.call("shot.zoom", id=learning_id)
    app.call("shot.caret", id=takeaways_id)
    d.settle_and_hold(420)

    # Clean temporary rows after scene finishes so later scenes stay pristine (done in caller via re-seed)


def scene_03_connected(app: Flowie, d: Director, ids: dict[str, object]) -> None:
    """03 (~9.5s): Hover internal link popover, backlinks + smooth scroll tuck, and live mirror sync."""
    today_id = str(ids["today"])
    launch_id = str(ids["launch"])
    launch_all: dict[str, str] = ids["launch/all"]  # type: ignore[assignment]
    polish_id = first_id(launch_all, "Polish onboarding")
    focus_heading_id = first_id(launch_all, "This week's focus")
    focus_task_id = first_id(launch_all, "Write release announcement")

    app.call("shot.zoom", id=today_id)
    d.settle_and_hold(800)

    # Find the row on Today's Journal that links to Spring Product Launch
    today_raw = str(ids["today/raw"])
    m_sync = re.search(r"- Synced launch checklist.*\[id:([0-9a-f]+)", today_raw)
    sync_row_id = m_sync.group(1) if m_sync else first_id({"x": today_id}, "x")
    b_link = d.row_bounds(sync_row_id)
    link_vx = b_link["x"] + 255.0
    link_vy = b_link["y"] + b_link["h"] * 0.52

    # 1. Glide smooth cursor over [[Spring Product Launch]] -> genuine Hover Preview Popover appears!
    d.move_cursor(link_vx, link_vy, duration_ms=380, from_pt=(link_vx + 150.0, link_vy + 110.0))
    app.call("shot.hover_link", target=launch_id, x=link_vx, y=link_vy)
    d.settle_and_hold(1350)

    # 2. Click the link to jump into Spring Product Launch, showing References (Backlinks) & header scroll
    def open_linked_page() -> None:
        app.call("shot.hover_link", close=True)
        app.call("shot.zoom", id=launch_id)

    d.click_cursor(action=open_linked_page, hold_ms=550)
    d.hide_cursor()

    # Smooth inertial scroll down slightly so title tucks into top breadcrumb bar & backlinks show clearly
    app.call("shot.wheel", dy=150.0)
    d.capture_motion(duration_ms=280, step_ms=40, end_hold_ms=950)
    app.call("shot.wheel", dy=-150.0)
    d.capture_motion(duration_ms=240, step_ms=40, end_hold_ms=350)

    # 3. Live Mirror: mirror `Polish onboarding` under `This week's focus` — both visible on screen!
    mirror_id_holder: list[str] = []

    def create_live_mirror() -> None:
        mid = app.call("shot.mirror", source=polish_id, parent=focus_heading_id)
        mirror_id_holder.append(mid)
        app.call("shot.caret", id=polish_id)

    _ = focus_task_id
    d.press(
        ["⌘", "⌥", "⇧", "M"],
        "Mirror bullet",
        create_live_mirror,
        hold_ms=750,
        pill_ms=850,
    )

    # Type on the original bullet -> BOTH the top milestone and bottom mirror update character-by-character!
    d.type_human(" #priority", end_hold_ms=750, chunk_size=2)
    d.press(
        ["⌘", "Enter"],
        "Complete both",
        lambda: app.call("shot.cmd", id="outline.complete"),
        motion_ms=220,
        hold_ms=1350,
        pill_ms=800,
    )

    # 4. Seamless loop: Cmd+Option+Left returns to Today's Journal opening state
    d.press(
        ["⌘", "⌥", "←"],
        "Back",
        lambda: app.call("shot.zoom", id=today_id),
        hold_ms=420,
        pill_ms=650,
    )


def scene_04_time_search(app: Flowie, d: Director, ids: dict[str, object]) -> None:
    """04 (~9.2s): Calendar popover with month dots -> Structured search + Save -> ⌘P Quick Jump."""
    learning_id = str(ids["learning"])
    app.call("shot.zoom", id=learning_id)
    d.settle_and_hold(800)

    # 1. Cmd+Shift+C opens the Calendar overlay showing dots on active journal days this month
    d.press(
        ["⌘", "⇧", "C"],
        "Calendar",
        lambda: app.call("shot.calendar"),
        hold_ms=1350,
        pill_ms=820,
    )

    # Open Today's Journal from Calendar
    d.press(
        ["⌘", "⇧", "D"],
        "Today's journal",
        lambda: app.call("shot.calendar_open_day", date=day(0)),
        hold_ms=900,
        pill_ms=760,
    )

    # 2. Zoom Home -> Cmd+F structured search `is:todo is:open @Alex` + Save search
    app.call("shot.zoom")
    d.settle_and_hold(350)
    d.press(
        ["⌘", "F"],
        "Find & filter",
        lambda: app.call("shot.cmd", id="search.find"),
        motion_ms=220,
        hold_ms=260,
        pill_ms=700,
    )
    for partial, hold in [
        ("is:todo ", 240),
        ("is:todo is:open", 420),
        ("is:todo is:open @Alex", 1150),
    ]:
        app.call("shot.search", query=partial)
        d.settle_and_hold(hold)

    app.call("shot.save_search", query="is:todo is:open @Alex")
    d.show_keys(["⌘", "S"], "Save search", duration_ms=680)
    d.settle_and_hold(700)

    # Clear active search filter before Quick Jump so destination page opens unfiltered
    app.call("shot.search", query="")
    app.wait_idle()

    # 3. Cmd+P Quick Jump: shows Starred pages + newly Saved Search, then fuzzy-jumps to Kyoto
    d.press(
        ["⌘", "P"],
        "Quick Jump",
        lambda: app.call("shot.palette", query=""),
        hold_ms=1050,
        pill_ms=800,
    )
    for q, hold in [("ky", 220), ("kyoto", 820)]:
        app.call("shot.palette_update", query=q)
        d.settle_and_hold(hold)

    d.press(
        ["Enter"],
        "Open page",
        lambda: app.call("shot.palette_update", confirm=True),
        hold_ms=1150,
        pill_ms=650,
    )

    # 4. Seamless loop back to Learning & Memory
    d.press(
        ["⌘", "P"],
        "Return",
        lambda: app.call("shot.zoom", id=learning_id),
        hold_ms=420,
        pill_ms=560,
    )


def scene_05_share_safety(app: Flowie, d: Director, ids: dict[str, object]) -> None:
    """05 (~8.8s): .flowie Share Package 3-way Update Merge + 30-day Trash restore."""
    reading_id = str(ids["reading"])

    # Pre-stage v1 (imported baseline) and v2 (collaborator's updated .flowie package) off-camera
    pkg_v1 = app.dir / "reading-v1.flowie"
    pkg_v2 = app.dir / "reading-v2.flowie"
    app.call("shot.package_export", id=reading_id, description="Book club reading list")
    app.wait_idle()
    app.call("shot.package_write", path=str(pkg_v1))
    app.call("shot.reset")

    app.create(
        "- [ ] *Range* — David Epstein (recommended by @Alex) #book",
        parent=reading_id,
    )
    app.call("shot.package_export", id=reading_id, description="Added Range for next month")
    app.wait_idle()
    app.call("shot.package_write", path=str(pkg_v2))
    app.call("shot.reset")

    # Re-seed clean workspace (with empty Trash!) and import v1 as the baseline
    seed_world(app, include_reading=False)
    app.call("shot.package_open", path=str(pkg_v1))
    app.wait_idle()
    app.call("shot.package_import")
    app.wait_idle()
    home_md = app.call("read", depth=1)
    m_imported = re.search(r"- Reading & Ideas  \[id:([0-9a-f]+)", home_md)
    imported_reading_id = m_imported.group(1) if m_imported else reading_id
    app.call("shot.star", id=imported_reading_id)
    app.call("shot.reset")
    app.call("shot.zoom", id=imported_reading_id)
    d.settle_and_hold(800)

    # 1. Show Export Share Package (.flowie) modal
    d.press(
        ["⌘", "⌥", "E"],
        "Share .flowie package",
        lambda: app.call(
            "shot.package_export",
            id=imported_reading_id,
            description="Shared reading list with notes",
        ),
        hold_ms=1250,
        pill_ms=850,
    )

    # 2. Open collaborator's updated v2 .flowie -> 3-way Update Merge dialog appears!
    app.call("shot.package_open", path=str(pkg_v2))
    d.settle_and_hold(1350)

    # Apply the 3-way Update -> zoom into Reading & Ideas so the newly merged book + unread dot shine!
    app.call("shot.package_update")
    app.wait_idle()
    app.call("shot.zoom", id=imported_reading_id)
    d.settle_and_hold(1350)

    # 3. Delete a bullet -> Open 30-day Trash -> Restore it right back!
    updated_md = app.call("read", id=imported_reading_id, depth=1)
    m_norman = re.search(r"Everyday Things.*\[id:([0-9a-f]+)", updated_md)
    target_del = m_norman.group(1)
    app.call("shot.block_select", anchor=target_del, head=target_del)
    d.settle_and_hold(360)

    d.press(
        ["⌘", "⇧", "⌫"],
        "Move to Trash",
        lambda: app.call("shot.cmd", id="outline.delete"),
        motion_ms=200,
        hold_ms=650,
        pill_ms=760,
    )
    d.press(
        ["⌘", "⌥", "⌫"],
        "Open Trash",
        lambda: app.call("shot.cmd", id="nav.trash"),
        hold_ms=1150,
        pill_ms=800,
    )

    # Restore from Trash (picks the trashed entry automatically!) -> navigates straight back!
    app.call("shot.trash_restore")
    d.settle_and_hold(1200)

    # 4. Seamless reset to opening state
    updated_after = app.call("read", id=imported_reading_id, depth=1)
    m_range = re.search(r"Range.*\[id:([0-9a-f]+)", updated_after)
    if m_range:
        app.call("delete", ids=[m_range.group(1)])
    app.call("shot.reset")
    app.call("shot.zoom", id=imported_reading_id)
    d.settle_and_hold(420)


def scene_06_ai_themes(app: Flowie, d: Director, ids: dict[str, object]) -> None:
    """06 (~9.5s): Live MCP agent batch edit + single-step ⌘Z undo + Appearance themes & dark mode."""
    learning_id = str(ids["learning"])
    learning_all: dict[str, str] = ids["learning/all"]  # type: ignore[assignment]
    spaced_id = first_id(learning_all, "Spaced repetition beats cramming")

    # Attach crisp vector SVG chart under Spaced repetition so Dark Mode finale looks extra sharp
    img_res = app.call(
        "attach_image",
        parent=spaced_id,
        caption="Retention with spaced reviews (purple) vs. single session (dashed)",
        path="forgetting-curve.svg",
    )
    img_id = re.search(r"\[id:([0-9a-f]+)\]", img_res).group(1)
    app.call("shot.reset")
    app.call("shot.zoom", id=learning_id)
    d.settle_and_hold(850)

    # 1. Live MCP `batch` write at index 0 (top of page) so AI section + chart are both in view!
    ai_markdown = (
        "- ## AI Review Schedule #ai\n"
        "  - Day 1 → Day 3 → Day 7 ($R \\ge 0.85$)\n"
        "  - [ ] Quiz 5 recall prompts before Friday @Alex"
    )
    app.call(
        "batch",
        ops=[{"op": "create", "parent": learning_id, "index": 0, "markdown": ai_markdown}],
    )
    app.call("shot.cmd", id="nav.scroll_top")
    # Sample Flowie's native 1.6s Channel::Flash agent highlight fading gently!
    d.show_keys(["MCP"], "Live AI batch edit", duration_ms=1100)
    d.capture_motion(duration_ms=640, step_ms=80, end_hold_ms=850)

    # 2. Single-step `⌘Z` undoes the entire AI batch at once, and `⌘⇧Z` brings it right back!
    d.press(
        ["⌘", "Z"],
        "Undo entire AI batch",
        lambda: app.call("shot.cmd", id="edit.undo"),
        motion_ms=220,
        hold_ms=950,
        pill_ms=860,
    )
    d.press(
        ["⌘", "⇧", "Z"],
        "Redo AI batch",
        lambda: app.call("shot.cmd", id="edit.redo"),
        motion_ms=220,
        hold_ms=850,
        pill_ms=780,
    )

    # 3. Open Settings -> Appearance with split-swatch Dark Theme picker open
    d.press(
        ["⌘", ","],
        "Settings",
        lambda: app.call("shot.settings", tab="appearance", open="dark-theme"),
        hold_ms=1350,
        pill_ms=760,
    )

    # Switch to Catppuccin Mocha dark mode with Purple accent, then jump back to Learning & Memory!
    app.call("shot.theme", mode="dark", dark_theme="catppuccin-mocha", accent="Purple")
    app.call("shot.settings", tab="appearance")
    d.settle_and_hold(650)

    d.press(
        ["⌘", "["],
        "Back to outline",
        lambda: app.call("shot.zoom", id=learning_id),
        hold_ms=1650,
        pill_ms=780,
    )

    # 4. Seamless return to light mode & opening frame
    app.call("shot.theme", mode="light", light_theme="flowie-light", accent="")
    app.call("shot.cmd", id="edit.undo")  # remove AI batch so frame matches opening state
    app.call("shot.reset")
    app.call("shot.zoom", id=learning_id)
    d.settle_and_hold(420)
    _ = img_id


SCENES: list[tuple[str, int, Callable[[Flowie, Director, dict[str, object]], None]]] = [
    ("00-hero", 0, scene_00_hero),
    ("01-writing", 1, scene_01_writing),
    ("02-math-media", 2, scene_02_math_media),
    ("03-connected", 3, scene_03_connected),
    ("04-time-search", 4, scene_04_time_search),
    ("05-share-safety", 5, scene_05_share_safety),
    ("06-ai-themes", 6, scene_06_ai_themes),
]


# --------------------------------------------------------------- runner & CLI


def ensure_binaries(no_build: bool) -> None:
    if not shutil.which("ffmpeg"):
        sys.exit("ffmpeg is required (e.g. brew install ffmpeg)")
    if not no_build or not BINARY.is_file():
        subprocess.run(
            [
                "cargo", "build", "--release", "-p", "flowie-app",
                "--features", "screenshots", "--target-dir", str(TARGET),
            ],
            cwd=ROOT,
            check=True,
        )
    if not no_build or not GRAB_BIN.is_file():
        subprocess.run(
            ["swiftc", "-O", "-parse-as-library", str(GRAB_SRC), "-o", str(GRAB_BIN)],
            cwd=ROOT,
            check=True,
        )


def record_all(selected: list[tuple[str, int, Callable]], keep: bool) -> None:
    work = Path(tempfile.mkdtemp(prefix="flowie-showcase-", dir="/tmp"))
    app = Flowie(work, WORKSPACE_CONTENT, dark=False, window=WINDOW)
    grabber = WindowGrabber(app.window_id)
    try:
        app.call("app.activate")
        app.wait_idle()

        for slug, palette_idx, fn in selected:
            scene_dir = work / slug
            raw_dir = scene_dir / "raw"
            comp_dir = scene_dir / "comp"
            raw_dir.mkdir(parents=True, exist_ok=True)
            comp_dir.mkdir(parents=True, exist_ok=True)

            ids = seed_world(app)
            director = Director(app, grabber, raw_dir)
            fn(app, director, ids)

            if not director.frames:
                raise RuntimeError(f"{slug}: recorded 0 frames")

            win_px = image_size(director.frames[0].image_path)
            expected = (WINDOW[0] * 2, WINDOW[1] * 2)
            if win_px != expected:
                raise RuntimeError(
                    f"{slug}: captured {win_px[0]}x{win_px[1]}, expected {expected[0]}x{expected[1]} Retina window"
                )

            compositor = StudioCompositor(win_size_px=win_px, palette_index=palette_idx)
            comp_frames: list[tuple[Path, int]] = []
            for idx, rf in enumerate(director.frames):
                out_png = comp_dir / f"c_{idx:04d}.png"
                compositor.render_frame(rf, out_png)
                comp_frames.append((out_png, rf.hold_ms))

            gif_out = HERO_README_GIF if slug == "00-hero" else SHOWCASE_DIR / f"{slug}.gif"
            mp4_out = MP4_DIR / f"{slug}.mp4"
            n_frames, total_s = encode_outputs(
                comp_frames,
                gif_path=gif_out,
                mp4_path=mp4_out,
                workdir=scene_dir,
                gif_width=GIF_WIDTH,
                mp4_width=MP4_WIDTH,
            )

            gif_kb = gif_out.stat().st_size / 1024.0
            mp4_kb = mp4_out.stat().st_size / 1024.0
            print(
                f"✓ {slug:<16} {n_frames:>3} unique frames  {total_s:>5.1f}s  "
                f"GIF {gif_kb:>6.0f} KiB  MP4 {mp4_kb:>5.0f} KiB"
            )
    finally:
        grabber.close()
        app.quit()
        if keep:
            print(f"kept workdir: {work}")
        else:
            shutil.rmtree(work, ignore_errors=True)


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--only", nargs="+", metavar="SCENE", help="filter scenes by number or name (e.g. hero 03)")
    ap.add_argument("--no-build", action="store_true", help="reuse existing binaries in target/screenshots")
    ap.add_argument("--keep", action="store_true", help="keep temporary workspace and raw PNG frames")
    args = ap.parse_args()

    selected = [
        s for s in SCENES
        if not args.only or any(q in s[0] for q in args.only)
    ]
    if not selected:
        sys.exit(f"no scene matches --only {args.only}")

    ensure_binaries(args.no_build)
    check_display()
    SHOWCASE_DIR.mkdir(parents=True, exist_ok=True)
    record_all(selected, keep=args.keep)


if __name__ == "__main__":
    main()
