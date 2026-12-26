// End-to-end tests of the browser version (e2e/): the built page (web/dist, from
// `cargo xtask web build`) as flowie-server serves it, in Chromium. Each test starts with a
// browser of its own, so a new outline. `npm run e2e`.
import { defineConfig, devices } from "@playwright/test";

// Chromium always; Firefox and WebKit (Safari's engine) with FLOWIE_E2E_ALL=1.
function desktopDevice(descriptor: (typeof devices)[string]) {
  const copy = { ...descriptor };
  // Playwright's "Desktop Chrome" / "Desktop Firefox" descriptors hardcode a Windows NT
  // userAgent even on macOS hosts, causing Flowie (`macLike: false`) to bind `Ctrl+V` while
  // macOS browser binaries only fire trusted native `paste` events on `Meta+V`. Keep the host
  // macOS userAgent on Darwin while preserving non-Mac descriptors and explicit per-context
  // `newContext({ userAgent })` overrides in tests.
  if (process.platform === "darwin" && !descriptor.userAgent.includes("Macintosh")) {
    delete (copy as { userAgent?: string }).userAgent;
  }
  return copy;
}

export default defineConfig({
  testDir: "e2e",
  globalSetup: "./e2e/server.ts",
  timeout: 90_000,
  fullyParallel: false,
  workers: 1,
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? "github" : "list",
  use: {
    baseURL: "http://127.0.0.1:8799",
    trace: "retain-on-failure",
  },
  projects: [
    { name: "chromium", use: desktopDevice(devices["Desktop Chrome"]) },
    ...(process.env.FLOWIE_E2E_ALL
      ? [
          { name: "firefox", use: desktopDevice(devices["Desktop Firefox"]) },
          { name: "webkit", use: desktopDevice(devices["Desktop Safari"]) },
        ]
      : []),
  ],
});
