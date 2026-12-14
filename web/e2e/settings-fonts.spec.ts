import { expect, test, type Page } from "@playwright/test";

test.use({ viewport: { width: 1200, height: 640 }, locale: "en-US", serviceWorkers: "block", reducedMotion: "reduce" });

const bundledMono = /\/assets\/LiberationMono-Regular-[\w-]+\.ttf$/;

function mirror(page: Page): Promise<string | null> {
  return page.evaluate(() => {
    const input = document.activeElement;
    return input instanceof HTMLTextAreaElement ? input.value : null;
  });
}

function codeFont(page: Page): Promise<string> {
  return page.evaluate(() => JSON.parse(localStorage.getItem("flowie.config") ?? "{}").fonts?.mono ?? "");
}

test("the open settings picker refreshes after a bundled font arrives", async ({ page }) => {
  let unblock = () => {};
  const gate = new Promise<void>((resolve) => { unblock = resolve; });
  let requested = () => {};
  const requestStarted = new Promise<void>((resolve) => { requested = resolve; });
  await page.route(bundledMono, async (route) => {
    requested();
    await gate;
    await route.continue();
  });

  // Use the sandbox's in-memory settings and blank browser profile. The delayed
  // response is Flowie's own font file; this never reads the machine's fonts.
  const canvas = page.locator("canvas").first();
  try {
    await page.goto("/?sandbox=1&lang=en", { waitUntil: "domcontentloaded" });
    await expect(canvas).toBeVisible({ timeout: 20_000 });
    await page.waitForFunction(() => window.__flowieInspect?.());
    await requestStarted;
    const mod = await page.evaluate(() => JSON.parse(window.__flowieInspect!()).macLike ? "Meta" : "Control");
    await page.keyboard.press(mod + "+,");
    await page.keyboard.press(mod + "+f");
    await expect.poll(() => mirror(page)).toBe("");
    await page.keyboard.insertText("Code font");
    await expect.poll(() => mirror(page)).toBe("Code font");
    await page.keyboard.press("Enter");

    // Code font is the last row of the Appearance form at this viewport.
    // A blank GPUI textarea can exist with no open menu: always click the
    // trigger, then prove that typing reaches the font search below.
    const codeFontTrigger = { x: 1030, y: 574 };
    const box = (await canvas.boundingBox())!;
    await page.mouse.move(box.x + 660, box.y + 460);
    await page.mouse.wheel(0, 2000);
    await page.evaluate(() => new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))));
    await canvas.click({ position: codeFontTrigger });
    await expect.poll(() => mirror(page), { message: "open the Code font dropdown" }).toBe("");
    await page.keyboard.insertText("plex");
    await expect.poll(() => mirror(page)).toBe("plex");
    await page.keyboard.press("ArrowDown");
    expect(await codeFont(page)).toBe("");

    const responsePromise = page.waitForResponse((r) => bundledMono.test(new URL(r.url()).pathname));
    unblock();
    const response = await responsePromise;
    expect(response.ok()).toBe(true);
    expect(await response.finished()).toBeNull();
    await page.evaluate(() => new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))));

    // A refresh must keep the existing query and keyboard selection.
    expect(await mirror(page)).toBe("plex");
    await page.keyboard.press("Enter");
    await expect.poll(() => codeFont(page), { message: "the highlighted IBM Plex Sans row survives the refresh" }).toBe("IBM Plex Sans");

    // Reopening the control keeps the same SettingsPage and its family cache;
    // keyboard selection must see the newly registered face in that cache.
    await canvas.click({ position: codeFontTrigger });
    await expect.poll(() => mirror(page)).toBe("");
    await page.keyboard.insertText("liberation mono");
    await expect.poll(() => mirror(page)).toBe("liberation mono");
    await expect.poll(async () => {
      if (await codeFont(page) === "Liberation Mono") return "Liberation Mono";
      await page.keyboard.press("ArrowDown");
      await page.keyboard.press("Enter");
      return codeFont(page);
    }, { message: "the delayed Liberation Mono is selectable without leaving Settings" }).toBe("Liberation Mono");
  } catch (error) {
    await test.info().attach("settings canvas", { body: await canvas.screenshot({ timeout: 1_000 }).catch(() => Buffer.alloc(0)), contentType: "image/png" });
    throw error;
  } finally {
    unblock();
  }
});
