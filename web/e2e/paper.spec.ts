import { expect, test, type Page } from "@playwright/test";

declare global {
  interface Window {
    __flowieInspect?: () => string;
    __paperPaste?: { reads: () => number; reply: (text: string) => void };
  }
}

type Outline = {
  macLike: boolean;
  tutorialCount: number;
  nodeCount: number;
  zoomId: string;
  rows: { id: string; text: string; depth: number; completed: boolean; kind: string }[];
};

async function inspect(page: Page): Promise<Outline> {
  return page.evaluate(() => JSON.parse(window.__flowieInspect!()));
}

// The canvas has one input mirror for both the outline and the palette. Prove
// focus by selecting and replacing the original query, not just by seeing a textarea.
async function mirror(page: Page) {
  return page.evaluate(() => {
    const el = document.activeElement;
    return el instanceof HTMLTextAreaElement ? [el.value, el.selectionStart, el.selectionEnd] : null;
  });
}

async function choose(page: Page, mod: string, shortcut: string, correction: boolean, query: string, target: string) {
  const before = await inspect(page);
  await page.keyboard.press(mod + "+" + shortcut);
  await expect.poll(() => mirror(page)).toEqual(["", 0, 0]);

  if (correction) {
    // Only Jump needs the prefix: a plain nonmatch there offers Search / New Page.
    const missing = (shortcut === "k" ? ">" : "") + "no_such_command_4701";
    await page.keyboard.insertText(missing);
    await expect.poll(() => mirror(page)).toEqual([missing, missing.length, missing.length]);
    await page.keyboard.press("Enter");
    await page.keyboard.press(mod + "+a");
    await expect.poll(() => mirror(page)).toEqual([missing, 0, missing.length]);
    const unchanged = await inspect(page);
    expect(unchanged.zoomId).toBe(before.zoomId);
    expect(unchanged.nodeCount).toBe(before.nodeCount);
    expect(unchanged.rows).toEqual(before.rows);
  }

  await page.keyboard.insertText(query);
  await expect.poll(() => mirror(page)).toEqual([query, query.length, query.length]);
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await inspect(page)).zoomId).toBe(target);
  expect((await inspect(page)).nodeCount).toBe(before.nodeCount);
}

for (const [width, height] of [[320, 640], [390, 844]]) {
  test.describe("Paper palette / " + width, () => {
    test.use({ viewport: { width, height }, locale: "en-US" });

    // Independent, fresh profiles: a regression in either entry point should
    // fail its own case, not prevent the second empty Enter from being reached.
    for (const entry of ["Mod+K >", "Mod+Shift+K"]) {
      test(entry + " keeps an unmatched command editable without changing the outline", async ({ page }) => {
        await page.goto("/");
        await expect(page.locator("canvas").first()).toBeVisible({ timeout: 20000 });
        await page.waitForFunction(() => window.__flowieInspect && JSON.parse(window.__flowieInspect()).rows.length > 1);
        const home = await inspect(page);
        expect(home.tutorialCount).toBe(1);
        const quick = home.rows.find((row) => row.text === "Quick start");
        expect(quick).toBeDefined();
        const mod = home.macLike ? "Meta" : "Control";

        await choose(page, mod, "k", entry === "Mod+K >", quick!.text, quick!.id);
        await choose(page, mod, "Shift+k", entry === "Mod+Shift+K", "Go home", home.zoomId);
        await expect.poll(async () => (await inspect(page)).rows).toEqual(home.rows);
      });
    }
  });
}

test("system Select All replaces a command pasted with a custom shortcut", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", "uses the Chromium clipboard and system selection paths");
  await page.addInitScript(() => {
    localStorage.setItem("flowie.config", JSON.stringify({
      language: "en",
      bindings: [{ chord: "alt-v", shortcut_id: "paste", target: { kind: "command", id: "paste" } }],
    }));
    let reads = 0;
    let deliver!: (items: ClipboardItem[]) => void;
    const unexpected = () => Promise.reject(new Error("unexpected clipboard operation"));
    const clipboard = Object.freeze({
      read() {
        ++reads;
        return new Promise<ClipboardItem[]>((resolve) => { deliver = resolve; });
      },
      readText: unexpected,
      write: unexpected,
      writeText: unexpected,
    });
    Object.defineProperty(navigator, "clipboard", { value: clipboard });
    window.__paperPaste = {
      reads: () => Object.is(navigator.clipboard, clipboard) ? reads : -1,
      // Let the original keydown's queued mirror sync finish before the paste arrives.
      reply: (text) => setTimeout(() => deliver([new ClipboardItem({ "text/plain": new Blob([text], { type: "text/plain" }) })]), 0),
    };
  });
  await page.goto("/");
  await page.waitForFunction(() => window.__flowieInspect && JSON.parse(window.__flowieInspect()).rows.length > 1);
  const home = await inspect(page);
  const mod = home.macLike ? "Meta" : "Control";
  const quick = home.rows.find((row) => row.text === "Quick start")!;
  await choose(page, mod, "k", false, quick.text, quick.id);
  await page.keyboard.press(mod + "+Shift+k");
  await expect.poll(() => mirror(page)).toEqual(["", 0, 0]);

  const reads = () => page.evaluate(() => window.__paperPaste?.reads());
  const missing = "no_such_command_4701";
  // First insert the query, then replace it with itself. Even when the text
  // doesn't change, the second paste must collapse the selection to a caret.
  for (const prior of [0, 1]) {
    expect(await reads()).toBe(prior);
    await page.keyboard.press("Alt+v");
    await expect.poll(reads).toBe(prior + 1);
    await page.evaluate((text) => window.__paperPaste!.reply(text), missing);
    await expect.poll(() => mirror(page)).toEqual([missing, missing.length, missing.length]);

    // A keyboard shortcut here would repair a stale mirror before the next edit.
    await page.evaluate(() => {
      const field = document.activeElement;
      if (!(field instanceof HTMLTextAreaElement)) throw new Error("command field is not focused");
      field.select();
    });
    expect(await mirror(page)).toEqual([missing, 0, missing.length]);
  }
  await page.keyboard.insertText("Go home");
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await inspect(page)).zoomId).toBe(home.zoomId);
  expect((await inspect(page)).nodeCount).toBe(home.nodeCount);
  expect(await reads()).toBe(2);
});

test.describe("Paper link editor", () => {
  test.use({ viewport: { width: 390, height: 844 }, locale: "en-US", colorScheme: "dark" });

  test("F2 selects the address and keeps Tab and Shift+Tab from indenting the bullet", async ({ page, browserName }) => {
    await page.addInitScript(() => {
      localStorage.setItem("flowie.config", JSON.stringify({ theme: "dark", language: "en", fonts: { ui_size: 18 } }));
    });
    await page.goto("/");
    const canvas = page.locator("canvas").first();
    await expect(canvas).toBeVisible({ timeout: 20000 });
    await page.waitForFunction(() => window.__flowieInspect && JSON.parse(window.__flowieInspect()).rows.length > 1);
    const home = await inspect(page);
    expect(home.tutorialCount).toBe(1);

    // Start a new sibling below the tutorial, where a leaked Tab can indent it.
    await canvas.click({ position: { x: 16, y: 120 } });
    await page.keyboard.press(home.macLike ? "Meta+Alt+ArrowDown" : "Control+End");
    await page.waitForTimeout(250);
    await canvas.click({ position: { x: 195, y: 804 } });
    await expect.poll(async () => (await inspect(page)).rows.length).toBe(home.rows.length + 1);
    await expect.poll(() => mirror(page)).toEqual(["", 0, 0]);
    const url = "https://example.invalid";
    const link = "[A](" + url + ")";
    await page.keyboard.insertText(link);
    await expect.poll(async () => (await inspect(page)).rows.at(-1)?.text).toBe(link);
    const before = await inspect(page);
    expect(before.rows.at(-1)?.depth).toBe(0);

    await page.keyboard.press("End");
    await page.keyboard.press("F2");
    await expect.poll(() => mirror(page)).toEqual([url, 0, url.length]);
    expect((await inspect(page)).rows).toEqual(before.rows);

    for (const key of ["Tab", "Shift+Tab"]) {
      await page.keyboard.press(key);
      await expect.poll(() => mirror(page)).toEqual([url, 0, url.length]);
      expect((await inspect(page)).rows).toEqual(before.rows);
    }

    // A blank address cannot replace the link.
    await page.keyboard.insertText(" ");
    await expect.poll(() => mirror(page)).toEqual([" ", 1, 1]);
    await page.keyboard.press("Enter");
    await expect.poll(() => mirror(page)).toEqual([" ", 1, 1]);

    expect((await inspect(page)).rows).toEqual(before.rows);

    if (browserName === "chromium") {
      await page.keyboard.press(home.macLike ? "Meta+a" : "Control+a");
      const cdp = await page.context().newCDPSession(page);
      await cdp.send("Input.imeSetComposition", { text: "字", selectionStart: 1, selectionEnd: 1 });
      await page.evaluate(() => {
        document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key: "Tab", isComposing: true, bubbles: true }));
      });
      await cdp.send("Input.insertText", { text: "字" });
      await cdp.detach();
      await expect.poll(() => mirror(page)).toEqual(["字", 1, 1]);
    }
    await page.keyboard.press("Escape");
    await expect.poll(() => mirror(page)).toEqual([link, link.length, link.length]);
    const after = await inspect(page);
    expect(after.nodeCount).toBe(before.nodeCount);
    expect(after.rows).toEqual(before.rows);

    await test.step("Space edits the selected URL, not the underlying bullet", async () => {
      const checkOutline = async () => {
        const state: Outline & { editText: string | null } = await page.evaluate(() => JSON.parse(window.__flowieInspect!()));
        expect(state.editText).toBe(link);
        expect(state.nodeCount).toBe(before.nodeCount);
        expect(state.rows).toEqual(before.rows); // Includes IDs, raw text and depth.
      };
      await page.keyboard.press("F2");
      await expect.poll(() => mirror(page)).toEqual([url, 0, url.length]);
      // Unlike insertText, Space bubbles through the page. Check before Enter
      // can rewrite the bullet from the original address and mask the damage.
      await page.keyboard.press("Space");
      await checkOutline();
      await expect.poll(() => mirror(page)).toEqual([" ", 1, 1]);
      await page.keyboard.press("Escape");
      await expect.poll(() => mirror(page)).toEqual([link, link.length, link.length]);
      await checkOutline();
    });

    await test.step("Shift+Enter cannot insert a line break behind the URL field", async () => {
      const checkSelection = async () => {
        const state: Outline & { editTarget: string | null; editText: string | null } =
          await page.evaluate(() => JSON.parse(window.__flowieInspect!()));
        expect(state.editTarget).toBe("text:" + before.rows.at(-1)!.id);
        expect(state.editText).toBe(link);
        expect(state.nodeCount).toBe(before.nodeCount);
        expect(state.rows).toEqual(before.rows); // IDs, depths and full text, not just the row count.
      };
      await page.keyboard.press("F2");
      await expect.poll(() => mirror(page)).toEqual([url, 0, url.length]);
      await page.keyboard.press("Shift+Enter");
      await checkSelection();
      await expect.poll(() => mirror(page)).toEqual([url, 0, url.length]);
      await page.keyboard.press("Escape");
      await expect.poll(() => mirror(page)).toEqual([link, link.length, link.length]);
      await checkSelection();
    });
  });
});

for (const [os, platform, macLike] of [
  ["macOS", "Macintosh; Intel Mac OS X 10_15_7", true],
  ["Windows", "Windows NT 10.0; Win64; x64", false],
  ["Linux", "X11; Linux x86_64", false],
] as const) {
  test.describe("Web history / " + os, () => {
    test.use({
      userAgent: `Mozilla/5.0 (${platform}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36`,
      locale: "en-US",
    });

    test("leaves browser shortcuts alone without losing page commands or word movement", async ({ page }) => {
      await page.goto("/");
      await page.waitForFunction(() => window.__flowieInspect && JSON.parse(window.__flowieInspect()).rows.length > 1);
      const home = await inspect(page);
      expect(home.macLike).toBe(macLike);
      const quick = home.rows.find((row) => row.text === "Quick start")!;
      const mod = macLike ? "Meta" : "Control";
      const zoom = async () => (await inspect(page)).zoomId;

      // A synthetic DOM event cannot switch Chrome tabs. It can tell us if
      // the actual WASM consumes a key, with app history available to use.
      const checkBrowserKey = async (key: string, current: string) => {
        await expect.poll(() => mirror(page)).not.toBeNull();
        const canceled = await page.evaluate(({ key, macLike }) => {
          const target = document.activeElement;
          if (!(target instanceof HTMLTextAreaElement)) throw new Error("GPUI input mirror not focused");
          const init = { key, code: key, altKey: true, metaKey: macLike, bubbles: true, cancelable: true };
          const down = new KeyboardEvent("keydown", init);
          target.dispatchEvent(down);
          target.dispatchEvent(new KeyboardEvent("keyup", init));
          return down.defaultPrevented;
        }, { key, macLike });
        expect(canceled).toBe(false);
        expect(await zoom()).toBe(current);
      };

      await page.goto("/#" + quick.id);
      await expect.poll(zoom).toBe(quick.id);
      const quickRows = (await inspect(page)).rows;
      await checkBrowserKey("ArrowLeft", quick.id);
      await page.keyboard.press(mod + "+a");
      await page.keyboard.press("ArrowLeft");
      await page.keyboard.press((macLike ? "Alt" : "Control") + "+Shift+ArrowRight");
      await expect.poll(() => page.evaluate(() => {
        const el = document.activeElement;
        return el instanceof HTMLTextAreaElement ? el.value.slice(el.selectionStart, el.selectionEnd).trim() : null;
      })).toBe("Click");

      await choose(page, mod, "Shift+k", false, "Page back", home.zoomId);
      await checkBrowserKey("ArrowRight", home.zoomId);
      await choose(page, mod, "Shift+k", false, "Page forward", quick.id);
      expect((await inspect(page)).rows).toEqual(quickRows);

      // Browser history follows the URL anchors, not the command palette.
      await page.goBack();
      await expect.poll(zoom).toBe(home.zoomId);
      await page.goForward();
      await expect.poll(zoom).toBe(quick.id);
    });
  });
}

test.describe("Paper inline query", () => {
  // Keep the first two projected tasks and the hover tip visible below the
  // first-run capture button and tutorial. Preserve the 1x pixel probes.
  test.use({ viewport: { width: 1280, height: 1080 }, deviceScaleFactor: 1, locale: "en-US", colorScheme: "light" });

  test("Lab 1: the source rail opens the exact hit; its checkbox only changes that task", async ({ page }) => {
    await page.goto("/");
    const canvas = page.locator("canvas").first();
    await expect(canvas).toBeVisible({ timeout: 20000 });
    await page.waitForFunction(() => window.__flowieInspect && JSON.parse(window.__flowieInspect()).rows.length > 1);
    const home = await inspect(page);
    expect(home.tutorialCount).toBe(1);
    const quickIndex = home.rows.findIndex((r) => r.text === "Quick start");
    expect(quickIndex).toBeGreaterThan(0);
    const [parent, first, task] = home.rows.slice(quickIndex, quickIndex + 3);
    for (const row of [first, task]) expect(row).toMatchObject({ kind: "todo", depth: parent.depth + 1, completed: false });
    expect(task.text).toContain("to add a note under a bullet");
    const lab = home.rows.findIndex((r) => r.text.startsWith("Lab 1:"));
    expect(lab).toBeGreaterThan(quickIndex);
    expect(home.rows[lab + 2].text).toBe("{{query is:todo is:open}}");

    // Home shows both the source tasks and their projected copies under Lab 1.
    // The copies are the most indented hollow 16px boxes, however far down the
    // tutorial's text pushes them. Take the first two, then use the first source
    // caption's right edge, not a fixed x/y.
    const sample = async () => {
      const png = await canvas.screenshot({ scale: "css" });
      return page.evaluate(async (data) => {
        const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
        const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
        const { width, height } = bitmap;
        const ctx = new OffscreenCanvas(width, height).getContext("2d")!;
        ctx.drawImage(bitmap, 0, 0);
        bitmap.close();
        const rgba = ctx.getImageData(0, 0, width, height).data;
        const green = (x: number, y: number) => rgba[4 * (y * width + x) + 1];
        const paper = green(0, height - 1);
        const ink = (x: number, y: number) => green(x, y) < paper - 32;
        const found: { x: number; y: number }[] = [];
        for (let y = 8; y < height - 8; y++) {
          for (let x = 8; x < width / 3; x++) {
            if (!ink(x - 8, y) || ink(x, y)) continue;
            if ([-2, 0, 2].every((d) => ink(x - 8, y + d) && ink(x + 7, y + d) && ink(x + d, y - 8) && ink(x + d, y + 7))) {
              found.push({ x, y });
              y += 8;
              break;
            }
          }
        }
        const indent = Math.max(...found.map((b) => b.x));
        const [head, box] = found.filter((b) => b.x === indent);
        if (!box) return null;
        let edge = width - 1;
        while (edge > width * 0.75 && !ink(edge, head.y)) edge--;
        if (edge <= width * 0.75) return null;
        // A continued source is one isolated stroke, not a repeated caption.
        const marks: number[] = [];
        for (let x = edge - 14; x <= edge + 3; x++) {
          if (ink(x, box.y)) marks.push(x);
        }
        if (!marks.length || marks.length > 2) return null;
        let tipInk = 0;
        for (let y = box.y; y < Math.min(height, box.y + 40); y++) {
          for (let x = edge + 12; x < width; x++) if (green(x, y) < paper - 64) tipInk++;
        }
        return { rail: { x: marks[0], y: box.y }, box, tipInk };
      }, png.toString("base64"));
    };

    await expect.poll(sample).not.toBeNull();
    const hit = (await sample())!;
    expect(hit.tipInk).toBe(0);
    await canvas.hover({ position: hit.rail });
    // Wait for real text in the bare margin, not a guessed tooltip delay.
    await expect.poll(async () => (await sample())?.tipInk ?? 0).toBeGreaterThan(12);
    await canvas.click({ position: hit.rail });
    await expect.poll(() => inspect(page)).toMatchObject({
      zoomId: parent.id, editTarget: "text:" + task.id, editText: task.text, nodeCount: home.nodeCount,
    });

    await choose(page, home.macLike ? "Meta" : "Control", "Shift+k", false, "Page back", home.zoomId);
    const unchanged = { zoomId: home.zoomId, nodeCount: home.nodeCount, rows: home.rows };
    await expect.poll(() => inspect(page)).toMatchObject(unchanged);
    await expect.poll(async () => (await sample())?.box).toEqual(hit.box);
    await canvas.click({ position: hit.box });
    const checked = home.rows.map((r) => r.id === task.id ? { ...r, completed: true } : r);
    await expect.poll(() => inspect(page)).toMatchObject({ ...unchanged, rows: checked });
    await page.keyboard.press(home.macLike ? "Meta+z" : "Control+z");
    await expect.poll(() => inspect(page)).toMatchObject(unchanged);
  });
});
