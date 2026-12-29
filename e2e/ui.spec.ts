import { readFileSync, existsSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { test, expect, webIsUp } from "./helpers";

/**
 * What the web pages do (specs/ui-redesign.md). Only the web app must run: the
 * API is answered here, so a failing server can be tested too and nothing is
 * written. `next dev` only hydrates on localhost, not on 127.0.0.1.
 */
const WEB = "http://localhost:4300";
const WEB_DIR = join(__dirname, "../apps/web");
const NOW = Date.now();
const at = (msAgo: number) => new Date(NOW - msAgo).toISOString();
const HOUR = 3_600_000;

const connection = {
  id: "11111111-2222-4333-8444-555555555555",
  slug: "notion",
  display_name: "Notion",
  description: null,
  server_url: "https://mcp.notion.com/mcp",
  transport_type: "streamable_http",
  auth_type: "none",
  has_credential: false,
  enabled: true,
  status: "enabled",
  last_test_ok: true,
  last_test_at: at(HOUR),
  last_connected_at: at(HOUR),
  created_at: at(HOUR),
  updated_at: at(HOUR),
};
const schema = { type: "object", properties: { query: { type: "string" } }, required: ["query"] };
const tool = (name: string) => ({
  gateway_tool_name: `notion__${name}`,
  tool_name: name,
  title: null,
  description: `Runs ${name}`,
  connection_id: connection.id,
  connection_name: "Notion",
  connection_slug: "notion",
  input_schema: schema,
});
const event = (i: number, msAgo: number) => ({
  id: `00000000-0000-4000-8000-${String(i).padStart(12, "0")}`,
  action: "gateway.tool_executed",
  resource_type: null,
  resource_id: null,
  detail: { public_name: "notion__search", ok: true },
  created_at: at(msAgo),
});

type Answer = { status?: number; json: unknown };

/** Answers every API call the pages make; `overrides` is keyed by "METHOD path". */
async function fakeApi(page: Page, overrides: Record<string, Answer> = {}) {
  const answers: Record<string, Answer> = {
    "GET /me": { json: { id: connection.id, email: "a@example.com", display_name: "Ada Test", avatar_url: null, created_at: at(HOUR), standalone: false } },
    "GET /connections": { json: { items: [connection] } },
    [`GET /connections/${connection.id}`]: { json: connection },
    [`GET /connections/${connection.id}/capabilities`]: {
      json: { connection_id: connection.id, server_info: null, captured_at: at(HOUR), tools: [{ name: "search", title: null, description: "Runs search", input_schema: schema }] },
    },
    "GET /tools": { json: { items: [tool("search"), tool("fetch")] } },
    "GET /gateway/credentials": { json: { items: [] } },
    "GET /me/gateway-settings": { json: { tool_exposure: "full" } },
    "GET /client-apps": { json: { items: [] } },
    "GET /activity": { json: { items: [event(0, HOUR)], next_cursor: null } },
    ...overrides,
  };
  await page.route("**/api/v1/**", (route) => {
    const key = `${route.request().method()} ${new URL(route.request().url()).pathname.replace("/api/v1", "")}`;
    const answer = answers[key] ?? { status: 404, json: { error: { code: "not_found", message: `no answer for ${key}` } } };
    return route.fulfill({ status: answer.status ?? 200, json: answer.json });
  });
}

const PAGES = ["/", "/login", "/docs/mol", "/dashboard", "/connections", `/connections/${connection.id}`, "/connections/new", "/gateway", "/explorer", "/activity", "/settings"];

test.describe("web pages", () => {
  test.use({ baseURL: WEB });
  test.beforeAll(async ({}, testInfo) => {
    if (!(await webIsUp())) testInfo.skip(true, "web app not reachable on port 4300");
  });

  // spec: ui-redesign.AC-001
  test("designos installs from the vendor folder, also in the image", () => {
    const pkg = JSON.parse(readFileSync(join(WEB_DIR, "package.json"), "utf8"));
    const spec: string = pkg.dependencies.designos;
    expect(spec).toMatch(/^file:vendor\//);
    expect(existsSync(join(WEB_DIR, spec.replace("file:", "")))).toBe(true);
    const dockerfile = readFileSync(join(WEB_DIR, "Dockerfile"), "utf8");
    expect(dockerfile.indexOf("vendor/")).toBeGreaterThan(-1);
    expect(dockerfile.indexOf("COPY apps/web/vendor/")).toBeLessThan(dockerfile.indexOf("RUN npm ci"));
  });

  // spec: standalone-mode.AC-012
  test("a standalone server shows nothing about accounts or tokens", async ({ page }) => {
    const me = { id: connection.id, email: "local@gateos.local", display_name: "Local user", avatar_url: null, created_at: at(HOUR), standalone: true };
    await fakeApi(page, { "GET /me": { json: me } });
    await page.goto("/gateway");
    const config = page.getByText('"mcpServers"');
    await expect(config).toContainText("/mcp");
    await expect(config).not.toContainText("Authorization");
    await expect(page.getByText("No token is needed.")).toBeVisible();
    await expect(page.getByText(/credential|connected apps/i)).toHaveCount(0);
    await page.getByRole("button", { name: "Account menu" }).click();
    await expect(page.getByRole("menuitem", { name: "Settings" })).toBeVisible();
    await expect(page.getByText("Sign out")).toHaveCount(0);
    await page.goto("/settings");
    await expect(page.getByRole("heading", { name: "Runs on this computer" })).toBeVisible();
    await expect(page.getByText(/Sessions|Sign out|Email/)).toHaveCount(0);
    await page.goto("/dashboard");
    await expect(page.getByText("On this computer")).toBeVisible();
    await expect(page.getByText("Active keys")).toHaveCount(0);
  });

  // spec: ui-redesign.AC-002
  test("a picked theme wins over the system, also after a reload", async ({ page }) => {
    await fakeApi(page);
    const background = () => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
    const seen: string[] = [];
    for (const [system, pick] of [["dark", "Light"], ["light", "Dark"]] as const) {
      await page.emulateMedia({ colorScheme: system });
      await page.goto("/settings");
      await page.getByText(pick, { exact: true }).click();
      const picked = await background();
      await page.reload();
      await expect(page.getByRole("heading", { name: "Settings" })).toBeVisible();
      expect(await background()).toBe(picked);
      await page.goto("/login");
      expect(await background()).toBe(picked);
      seen.push(picked);
    }
    expect(seen[0]).not.toBe(seen[1]);
  });

  // spec: ui-redesign.R-003
  test("text colors have a contrast of 4.5:1 or more", async ({ page }) => {
    for (const theme of ["dark", "light"] as const) {
      await page.emulateMedia({ colorScheme: theme });
      await page.goto("/docs/mol");
      const low = await page.evaluate(() => {
        const probe = document.body.appendChild(document.createElement("i"));
        const luminance = (token: string) => {
          probe.style.color = `var(--ds-${token})`;
          const [r, g, b] = getComputedStyle(probe).color.match(/[\d.]+/g)!.slice(0, 3).map((v) => {
            const c = Number(v) / 255;
            return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
          });
          return 0.2126 * r + 0.7152 * g + 0.0722 * b;
        };
        const pairs = ["fg", "muted", "subtle", "accent-text", "ok", "warn", "bad", "info"].flatMap((text) =>
          ["bg", "panel", "card", "raised"].map((surface) => [text, surface]),
        );
        pairs.push(["accent-fg", "accent"], ["solid-fg", "solid"]);
        return pairs.flatMap(([text, surface]) => {
          const [hi, lo] = [luminance(text), luminance(surface)].sort((a, b) => b - a);
          const ratio = (hi + 0.05) / (lo + 0.05);
          return ratio < 4.5 ? [`${text} on ${surface}: ${ratio.toFixed(2)}`] : [];
        });
      });
      expect(low, theme).toEqual([]);
    }
  });

  // spec: ui-redesign.AC-003
  test("no page is wider than a 390px window", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    for (const path of PAGES) {
      // Signed out, so the landing and sign-in pages do not lead on to the app.
      const open = ["/", "/login", "/docs/mol"].includes(path);
      await page.unrouteAll();
      await fakeApi(page, open ? { "GET /me": { status: 401, json: { error: { code: "unauthorized", message: "Sign in" } } } } : {});
      await page.goto(path);
      await expect(page.getByRole("heading").first()).toBeVisible();
      expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth), path).toBeLessThanOrEqual(0);
    }
  });

  // spec: ui-redesign.AC-004
  test("a failed connection test is an error with its reason", async ({ page }) => {
    await fakeApi(page, {
      [`POST /connections/${connection.id}/test`]: {
        json: { ok: false, latency_ms: null, server_info: null, error: { code: "timeout", message: "The server did not answer" }, checked_at: at(0) },
      },
    });
    const error = page.locator('[data-sonner-toast][data-type="error"]', { hasText: "The server did not answer" });
    await page.goto("/connections");
    await page.getByRole("button", { name: "Actions for Notion" }).click();
    await page.getByRole("menuitem", { name: "Test connection" }).click();
    await expect(error).toBeVisible();
    await page.goto(`/connections/${connection.id}`);
    await page.getByRole("button", { name: "Test", exact: true }).click();
    await expect(error).toBeVisible();
    await expect(page.locator('[data-sonner-toast][data-type="success"]')).toHaveCount(0);
  });

  test("a provider that refuses the saved sign-in offers a new one", async ({ page }) => {
    await fakeApi(page, {
      [`GET /connections/${connection.id}`]: { json: { ...connection, auth_type: "oauth", has_credential: true, last_test_ok: false } },
      [`POST /connections/${connection.id}/authorize`]: { json: { authorization_url: "/docs/mol#provider", provider: "Notion", scope: "mcp" } },
    });
    await page.goto(`/connections/${connection.id}`);
    await page.getByRole("button", { name: "Sign in again" }).click();
    await expect(page).toHaveURL(/#provider$/);
  });

  test("a failed provider sign-in says why", async ({ page }) => {
    await fakeApi(page);
    const failed = (reason: string) => page.goto(`/connections?provider_auth_error=${encodeURIComponent(reason)}`);
    const notice = page.getByRole("alert").filter({ hasText: "The provider sign-in did not finish" });
    await failed("unknown, expired, or reused authorization flow");
    await expect(notice).toContainText("took longer than 10 minutes");
    await failed("provider returned an error: access_denied");
    await expect(notice).toContainText("You did not approve");
    await failed("upstream error: token exchange failed (400): invalid_grant");
    await expect(notice).toContainText("invalid_grant");
    await expect(page.getByRole("link", { name: "Notion" })).toBeVisible();
    await notice.getByRole("link", { name: "Close" }).click();
    await expect(notice).toHaveCount(0);
    await expect(page).toHaveURL(/\/connections$/);
  });

  test("revoked credentials and apps are hidden until asked for", async ({ page }) => {
    const cred = (name: string, revoked: boolean) => ({ id: name, name, token_prefix: "go_abc", revoked, created_at: "2020-10-22T12:00:00Z", last_used_at: null, expires_at: null });
    const app = (client_name: string, revoked_at: string | null) => ({ id: client_name, client_name, scopes: "tools", created_at: at(HOUR), last_used_at: null, expires_at: at(-HOUR), revoked_at });
    await fakeApi(page, {
      "GET /gateway/credentials": { json: { items: [cred("Laptop key", false), cred("Old key", true)] } },
      "GET /client-apps": { json: { items: [app("Old app", at(HOUR))] } },
    });
    await page.goto("/gateway");
    const credentials = page.locator("section").filter({ has: page.getByRole("heading", { name: "Credentials" }) });
    const apps = page.locator("section").filter({ has: page.getByRole("heading", { name: "Connected apps" }) });
    await expect(credentials.getByText("Laptop key")).toBeVisible();
    // An old date stands on its own, without "ago".
    await expect(credentials.getByText(/Created [^.]*2020\./)).toBeVisible();
    await expect(credentials.getByText("Old key")).toHaveCount(0);
    await expect(apps.getByText("No active apps.")).toBeVisible();
    await credentials.getByRole("button", { name: "Show 1 revoked" }).click();
    await expect(credentials.getByText("Old key")).toBeVisible();
    await expect(apps.getByText("Old app")).toHaveCount(0);
    await page.reload();
    await expect(credentials.getByText("Old key")).toBeVisible();
    await credentials.getByRole("button", { name: "Hide revoked" }).click();
    await expect(credentials.getByText("Old key")).toHaveCount(0);
  });

  // spec: ui-redesign.AC-005
  test("a refused credential shows the reason and keeps the name", async ({ page }) => {
    await fakeApi(page, {
      "POST /gateway/credentials": { status: 500, json: { error: { code: "internal", message: "Database is busy" } } },
    });
    for (const submit of ["click", "Enter"]) {
      await page.goto("/gateway?create=1");
      const dialog = page.getByRole("dialog");
      await dialog.getByLabel("Name").fill("My laptop");
      if (submit === "click") await dialog.getByRole("button", { name: "Create credential" }).click();
      else await page.keyboard.press("Enter");
      await expect(dialog.getByRole("alert")).toContainText("Database is busy");
      await expect(dialog.getByLabel("Name")).toHaveValue("My laptop");
    }
  });

  // spec: ui-redesign.AC-006
  test("search opens the chosen tool in the Explorer", async ({ page }) => {
    await fakeApi(page);
    await page.goto("/dashboard");
    await expect(page.getByRole("heading", { name: "Your gateway serves 2 tools." })).toBeVisible();
    await page.keyboard.press("Control+k");
    await page.getByRole("combobox").fill("notion__search");
    await page.getByRole("option", { name: /search/ }).waitFor();
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(/\/explorer\?q=notion__search/);
    await expect(page.getByText("Runs search")).toBeVisible();
    await expect(page.getByText("Runs fetch")).toHaveCount(0);
  });

  // spec: ui-redesign.AC-007
  test("the activity graph covers only a period it has all events of", async ({ page }) => {
    // One page of 100 events that reaches back 48 hours, and older ones exist.
    const items = Array.from({ length: 100 }, (_, i) => event(i, (i * 48 * HOUR) / 99));
    await fakeApi(page, { "GET /activity": { json: { items, next_cursor: "older" } } });
    await page.goto("/dashboard");
    await expect(page.getByText(/^tool calls in the last 24 hours/)).toBeVisible();

    await page.unrouteAll();
    await fakeApi(page);
    await page.reload();
    await expect(page.getByText("tool call in the last 14 days")).toBeVisible();
  });

  // spec: ui-redesign.R-009
  test("a half-typed server token is gone after leaving the wizard", async ({ page }) => {
    await fakeApi(page);
    await page.goto("/connections");
    await page.getByRole("link", { name: "Add connection" }).click();
    await page.getByRole("button", { name: /Custom/ }).click();
    await page.getByLabel("Display name").fill("Half");
    await page.getByLabel("Server URL").fill("https://example.com/mcp");
    await page.keyboard.press("Enter");
    await page.getByRole("radio", { name: /Bearer/ }).click();
    await page.getByLabel("Bearer token").fill("half-typed-token");
    await page.getByRole("link", { name: "Connections", exact: true }).click();
    await page.getByRole("link", { name: "Add connection" }).click();
    await expect(page.getByText("Pick a starting point")).toBeVisible();
    expect(await page.evaluate(() => [...document.querySelectorAll("input")].some((input) => input.value === "half-typed-token"))).toBe(false);
  });

  const failing = { status: 500, json: { error: { code: "internal", message: "Database is busy" } } };
  const READS = ["/me", "/connections", `/connections/${connection.id}`, `/connections/${connection.id}/capabilities`, "/tools", "/gateway/credentials", "/me/gateway-settings", "/client-apps", "/activity"];
  const allFail = (except: string[] = []) =>
    Object.fromEntries(READS.filter((path) => !except.includes(path)).map((path) => [`GET ${path}`, failing]));
  /** Data counts as fresh for 5 minutes; after that, a network that comes back loads it again. */
  async function reconnectLater(page: Page) {
    await page.clock.runFor(6 * 60_000);
    await page.context().setOffline(true);
    await page.context().setOffline(false);
  }

  // spec: ui-redesign.AC-008
  test("a failed refresh keeps a half-filled form and the loaded lists", async ({ page }) => {
    await page.clock.install();
    await fakeApi(page);
    await page.goto("/connections/new");
    await page.getByRole("button", { name: /Custom/ }).click();
    await page.getByLabel("Display name").fill("Typed name");
    await page.unrouteAll();
    await fakeApi(page, allFail());
    await reconnectLater(page);
    const notice = page.getByText("Could not refresh.");
    await expect(async () => {
      await page.clock.runFor(1000);
      await expect(notice).toBeVisible({ timeout: 100 });
    }).toPass({ timeout: 20_000, intervals: [20] });
    await expect(page.getByLabel("Display name")).toHaveValue("Typed name");
    await page.getByRole("link", { name: "Connections", exact: true }).click();
    await expect(page.getByRole("link", { name: "Notion" })).toBeVisible();
  });

  // spec: ui-redesign.AC-009
  for (const [path, title] of [["/dashboard", "Overview"], ["/connections", "Connections"], [`/connections/${connection.id}`, null], ["/gateway", "Gateway"], ["/explorer", "Explorer"], ["/activity", "Activity"]] as const) {
    test(`${path.replace(connection.id, "one")} shows a failed load in place and can try again`, async ({ page }) => {
      await page.clock.install();
      await fakeApi(page, allFail(["/me"]));
      await page.goto(path);
      const retry = page.getByRole("button", { name: "Try again" });
      // Each read is tried four times before it counts as failed.
      await expect(async () => {
        await page.clock.runFor(1000);
        expect(await page.locator("main [aria-busy], main .ds-skeleton").count()).toBe(0);
        await expect(retry.first()).toBeVisible({ timeout: 100 });
      }).toPass({ timeout: 20_000, intervals: [20] });
      if (title) await expect(page.getByRole("heading", { name: title, exact: true, level: 1 })).toBeVisible();
      await page.unrouteAll();
      await fakeApi(page);
      while (await retry.count()) {
        const before = await retry.count();
        await retry.first().click();
        await expect.poll(() => retry.count(), { message: path }).toBeLessThan(before);
      }
    });
  }

  // spec: ui-redesign.R-012
  test("an ended session leads to the sign-in page", async ({ page }) => {
    await fakeApi(page);
    await page.goto("/explorer");
    await expect(page.getByText("Runs search")).toBeVisible();
    await page.unrouteAll();
    await page.route("**/api/v1/**", (route) => route.fulfill({ status: 401, json: { error: { code: "unauthorized", message: "Sign in" } } }));
    // The account itself still counts as fresh, so only the activity request finds out.
    await page.getByRole("link", { name: "Activity", exact: true }).click();
    await expect(page).toHaveURL(/\/login\?next=%2Factivity/);
  });

  // spec: ui-redesign.R-013
  test("search says that it is loading or could not load", async ({ page }) => {
    await page.clock.install();
    await fakeApi(page, { "GET /tools": failing });
    await page.goto("/settings");
    await expect(page.getByRole("heading", { name: "Settings" })).toBeVisible();
    await page.keyboard.press("Control+k");
    const search = page.getByRole("dialog");
    await expect(search.getByText("Loading tools…")).toBeVisible();
    await expect(search.getByRole("option", { name: /Notion/ })).toBeVisible();
    await expect(async () => {
      await page.clock.runFor(1000);
      await expect(search.getByText("Could not load tools.")).toBeVisible({ timeout: 100 });
    }).toPass({ timeout: 20_000, intervals: [20] });
  });
});
