import { test, expect, webIsUp } from "./helpers";

/**
 * Scenario 1 (sign-in) canary: real sign-in is Google OIDC and cannot be
 * automated. We assert the unauthenticated journey instead: loading the app
 * lands on the sign-in screen with the Google entry point.
 */
test.describe("scenario 1: user signs in (unauthenticated redirect canary)", () => {
  test.beforeAll(async ({}, testInfo) => {
    if (!(await webIsUp())) {
      testInfo.skip(true, "web app not reachable at http://localhost:3000 — is the stack running?");
    }
  });

  test("unauthenticated page load redirects to the Google sign-in screen", async ({ page }) => {
    await page.goto("/", { waitUntil: "domcontentloaded" });
    await expect(page.getByText(/sign in/i).first()).toBeVisible();
    await expect(page.getByRole("link", { name: /continue with google/i })).toBeVisible();
  });
});
