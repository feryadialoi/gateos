import { defineConfig } from "@playwright/test";

// The GateOS stack (web :4300, server :8180) must already be running.
// There is no webServer hook on purpose: we never boot the app from here.
export default defineConfig({
  testDir: ".",
  testMatch: /.*\.spec\.ts/,
  timeout: 60_000,
  retries: 0,
  workers: 1, // shared live stack + e2e-* resources; keep runs serialized
  use: {
    baseURL: "http://127.0.0.1:4300",
    trace: "retain-on-failure",
  },
  reporter: [["list"]],
});
