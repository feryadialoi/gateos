import { defineConfig } from "@playwright/test";

// The GateOS stack (web :4300, server :8180) must already be running.
// There is no webServer hook on purpose: we never boot the app from here.
export default defineConfig({
  testDir: ".",
  testMatch: /.*\.spec\.ts/,
  timeout: 60_000,
  retries: 0,
  projects: [
    // Fake API, nothing shared: run side by side.
    { name: "ui", testMatch: "ui.spec.ts", fullyParallel: true },
    // Shared live stack + e2e-* resources; keep runs serialized.
    { name: "live", testIgnore: "ui.spec.ts", workers: 1 },
  ],
  use: {
    baseURL: "http://127.0.0.1:4300",
    trace: "retain-on-failure",
  },
  reporter: [["list"]],
});
