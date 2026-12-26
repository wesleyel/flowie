import { expect, test, type Page } from "@playwright/test";

test.use({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1, colorScheme: "light", reducedMotion: "reduce" });

async function settle(page: Page) {
  await page.evaluate(() => new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))));
}

// The GPUI canvas has no separate DOM text boxes. Compare ink on the same
// canvas, then use the hover wash to measure the actual Home hit target.
async function sample(page: Page, name: string, x: number, y: number) {
  const clip = { x: x - 3, y: y - 12, width: 100, height: 24 };
  await page.mouse.move(1100, 420);
  await settle(page);
  const idle = await page.screenshot({ clip, scale: "css" });
  await test.info().attach(name, { body: idle, contentType: "image/png" });
  await page.mouse.move(x + 16, y);
  await settle(page);
  const hover = await page.screenshot({ clip, scale: "css" });
  return page.evaluate(async ({ images, clip }) => {
    const { width, height } = clip;
    const ctx = new OffscreenCanvas(width, height).getContext("2d")!;
    const [a, b] = await Promise.all(images.map(async (encoded) => {
      const bytes = Uint8Array.from(atob(encoded), c => c.charCodeAt(0));
      const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
      ctx.drawImage(bitmap, 0, 0);
      bitmap.close();
      return ctx.getImageData(0, 0, width, height).data;
    }));
    const ink: number[] = [], wash: number[] = [];
    for (let i = 0; i < width; i++) {
      let dark = 0, changed = 0;
      for (let j = 0; j < height; j++) {
        const green = 4 * (j * width + i) + 1;
        if (a[green] < 190) dark++;
        if (Math.abs(a[green] - b[green]) > 3) changed++;
      }
      if (dark >= 2) ink.push(clip.x + i);
      if (changed >= 5) wash.push(clip.x + i);
    }
    if (!ink.length || !wash.length) throw new Error("Home ink or hover wash not found");
    return { ink: ink[0], left: wash[0], right: wash[wash.length - 1] + 1 };
  }, { images: [idle, hover].map(image => image.toString("base64")), clip });
}

for (const uiSize of [13, 18]) for (const sidebar of [false, true]) {
  test("Home label stays put on Trash / " + uiSize + "px / sidebar " + sidebar, async ({ page, browserName }) => {
    test.skip(browserName !== "chromium", "checks the shipped Chromium canvas");
    const chinese = uiSize === 13;
    const fonts = chinese ? {} : { ui_size: uiSize, ui: "Liberation Mono" };
    await page.addInitScript(config => localStorage.setItem("flowie.config", JSON.stringify(config)),
      { sidebar_open: sidebar, language: chinese ? "zh-CN" : "en", theme: "light", fonts });
    const font = !chinese && page.waitForResponse(/\/assets\/LiberationMono-Regular-[\w-]+\.ttf$/);
    await page.goto("/");
    await page.waitForFunction(() => window.__flowieInspect && JSON.parse(window.__flowieInspect()).rows.length > 1);
    if (font) expect(await (await font).finished()).toBeNull();
    const inspect = () => page.evaluate(() => JSON.parse(window.__flowieInspect!()));
    const home = await inspect();
    const child = home.rows[0].id;
    await page.goto("/#" + child);
    await expect.poll(async () => (await inspect()).zoomId).toBe(child);
    // Sample after the leading nav cluster, or after the open rail and content gutter.
    const px = (n: number) => Math.round(n * uiSize / 13);
    const x = sidebar ? px(240) + px(28) : px(12) + 3 * px(28) + 2 * px(2);
    const y = 28 + Math.floor(px(38) / 2);
    const outline = await sample(page, "outline", x, y);
    await page.keyboard.press((home.macLike ? "Meta" : "Control") + "+Shift+k");
    await page.waitForFunction(() => document.activeElement instanceof HTMLTextAreaElement && document.activeElement.value === "");
    await page.keyboard.insertText(chinese ? "废纸篓" : "Trash");
    await settle(page);
    await page.keyboard.press("Enter");
    const trash = await sample(page, "trash", x, y);
    const left = x + (sidebar ? 0 : px(6));
    const report = JSON.stringify({ outline, trash });
    expect(Math.abs(trash.left - left), report).toBeLessThanOrEqual(1);
    expect(Math.abs((trash.right - trash.left) - (outline.right - outline.left) - 4), report).toBeLessThanOrEqual(1);
    await page.mouse.click(trash.left - 2, y);
    await page.mouse.click(trash.right + 2, y);
    await settle(page);
    expect((await inspect()).zoomId).toBe(child);
    await page.mouse.click(trash.left + 1, y);
    await expect.poll(async () => (await inspect()).zoomId).toBe(home.zoomId);
    expect(Math.abs(outline.ink - trash.ink), report).toBeLessThanOrEqual(1);
  });
}
