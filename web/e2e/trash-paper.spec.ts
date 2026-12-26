import { expect, test, type Page } from "@playwright/test";

test.use({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1, reducedMotion: "reduce" });

async function settle(page: Page) {
  await page.evaluate(() => new Promise<void>(done => requestAnimationFrame(() => requestAnimationFrame(() => done()))));
}

// GPUI paints a single canvas. Find the opening lines and the two warning
// labels from the image rather than baking in row heights or font advances.
async function measure(page: Page, image: Buffer) {
  return page.evaluate(async encoded => {
    const bytes = Uint8Array.from(atob(encoded), c => c.charCodeAt(0));
    const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
    const { width, height } = bitmap;
    const ctx = new OffscreenCanvas(width, height).getContext("2d")!;
    ctx.drawImage(bitmap, 0, 0);
    bitmap.close();
    const data = ctx.getImageData(0, 0, width, height).data;
    const lines: number[] = [];
    let last = 0, left = width, bottom = 0, top = height;
    for (let y = 80; y < 500; y++) {
      const base = 4 * width * y;
      let ink = 0;
      for (let x = 150; x < 480; x++) {
        if (Math.abs(data[base + 4 * x + 1] - data[base + 1]) > 65) ink++;
      }
      if (ink >= 5) {
        if (y - last > 3) lines.push(0);
        lines[lines.length - 1]++;
        last = y;
      }
      for (let x = 900; x < width; x++) {
        const i = base + 4 * x;
        if (data[i] - data[i + 1] < 38) continue;
        left = Math.min(left, x);
        top = Math.min(top, y);
        bottom = y;
      }
    }
    return { lines, left, top, bottom };
  }, image.toString("base64"));
}

for (const theme of ["light", "dark"]) for (const filled of [false, true]) {
  test("Paper Trash / " + theme + " / " + (filled ? "rows" : "empty"), async ({ page, browserName }) => {
    test.skip(browserName !== "chromium", "checks the shipped Chromium canvas");
    const fonts = theme === "light" ? {} : { ui_size: 18, content_size: 24 };
    await page.addInitScript(config => localStorage.setItem("flowie.config", JSON.stringify(config)),
      { sidebar_open: false, language: "zh-CN", theme, fonts });
    await page.goto("/");
    await page.waitForFunction(() => window.__flowieInspect && JSON.parse(window.__flowieInspect()).rows.length > 1);
    const inspect = () => page.evaluate(() => JSON.parse(window.__flowieInspect!()));
    const home = await inspect();
    expect(home.tutorialCount).toBe(1);
    const mod = home.macLike ? "Meta" : "Control";
    const short = "周末的手稿";
    if (filled) {
      // Only move rows just created in this disposable profile into Trash.
      const canvas = page.locator("canvas").first();
      const box = (await canvas.boundingBox())!;
      await canvas.click({ position: { x: 16, y: 120 } });
      await page.keyboard.press(home.macLike ? "Meta+Alt+ArrowDown" : "Control+End");
      await page.waitForTimeout(250);
      await canvas.click({ position: { x: box.width / 2, y: box.height - 40 } });
      await expect.poll(async () => (await inspect()).rows.length).toBe(home.rows.length + 1);
      const long = "秋日读书札记 · " + "雨落在檐下，远处的灯光映着书页。".repeat(7);
      await page.keyboard.insertText(long);
      await expect.poll(async () => (await inspect()).rows.at(-1).text).toBe(long);
      await page.keyboard.press("Enter");
      await page.keyboard.insertText(short);
      for (const text of [short, long]) {
        await expect.poll(async () => (await inspect()).editText).toBe(text);
        const before = await inspect();
        expect(before.rows.at(-1).text).toBe(text);
        expect(before.editTarget).toBe("text:" + before.rows.at(-1).id);
        await page.keyboard.press(mod + "+Shift+Backspace");
        await expect.poll(async () => (await inspect()).rows.length).toBe(before.rows.length - 1);
      }
      expect((await inspect()).rows).toEqual(home.rows);
    }
    await page.keyboard.press(mod + "+Shift+k");
    await page.waitForFunction(() => document.activeElement instanceof HTMLTextAreaElement && document.activeElement.value === "");
    await page.keyboard.insertText("废纸篓");
    await settle(page);
    await page.keyboard.press("Enter");
    await page.mouse.move(50, 700);
    await settle(page);
    const image = await page.screenshot();
    await test.info().attach("trash", { body: image, contentType: "image/png" });
    const { lines, left, top, bottom } = await measure(page, image);
    expect.soft(lines[0], "a page heading above the retention note").toBeGreaterThan(1.5 * lines[1]);
    if (!filled) {
      expect(lines).toHaveLength(2);
      expect(bottom).toBe(0);
      return;
    }

    // Restore is immediately left of the warning label. Hovering it should
    // wash only its own title, not the adjacent long row or just the button.
    const size = theme === "light" ? 13 : 18;
    expect(bottom - top).toBeGreaterThan(3 * size);
    const x = left - 4 * size, y = bottom - Math.floor(size / 2);
    const strip = (y: number) => page.screenshot({ clip: { x: 170, y, width: 200, height: 8 } });
    const first = await strip(top), second = await strip(y);
    await page.mouse.move(x, y);
    await settle(page);
    expect((await strip(top)).equals(first)).toBe(true);
    expect.soft((await strip(y)).equals(second), "hover connects the Restore button to its title").toBe(false);
    await page.mouse.click(x, y);
    await expect.poll(async () => (await inspect()).rows.at(-1).text).toBe(short);
    expect((await inspect()).rows.length).toBe(home.rows.length + 1);
  });
}
