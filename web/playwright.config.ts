// End-to-end tests of the browser version (e2e/): the built page (web/dist, from
// scripts/release/build-web.sh) as flowie-server serves it, in Chromium. Each test starts with a
// browser of its own, so a new outline. `npm run e2e`.
import { defineConfig, devices } from "@playwright/test";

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
  // Chromium always; Firefox and WebKit (Safari's engine) with FLOWIE_E2E_ALL=1.
  projects: [
    { name: "chromium", use: { ...devices["Desktop Chrome"] } },
    ...(process.env.FLOWIE_E2E_ALL
      ? [
          { name: "firefox", use: { ...devices["Desktop Firefox"] } },
          { name: "webkit", use: { ...devices["Desktop Safari"] } },
        ]
      : []),
  ],
});
