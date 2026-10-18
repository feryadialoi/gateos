import { defineConfig } from "@playwright/test";

// The Stein-Gate stack (web :3000, server :8080) must already be running.
// There is no webServer hook on purpose: we never boot the app from here.
export default defineConfig({
  testDir: ".",
  testMatch: /.*\.spec\.ts/,
  timeout: 60_000,
  retries: 0,
  workers: 1, // shared live stack + e2e-* resources; keep runs serialized
  use: {
    baseURL: "http://localhost:3000",
    trace: "retain-on-failure",
  },
  reporter: [["list"]],
});
