/// <reference types="node" />

import {
  type Browser,
  test as base,
  type ConsoleMessage,
  chromium,
  expect,
  type Locator,
  type Page,
} from "@playwright/test";

const PUBLIC_DEVNET = "https://api.devnet.solana.com";

/// Text that only a raw error shows: the service's own sentences, a code, or a script's failure.
/// The page leads each refusal with a sentence of its own, so none of these stands alone.
const RAW_ERRORS = [
  "a payer is not a base58 address",
  "invalidRequest",
  "localOnly",
  "Failed to fetch",
  "NetworkError",
  "TypeError",
  "[object Object]",
];

const escapeRegExp = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/// The browser's environment: the shared libraries and fonts that this machine needs, if any. The
/// wallet's suite reads the same variables.
function browserEnv(): Record<string, string> {
  const env = Object.fromEntries(
    Object.entries(process.env).filter((entry): entry is [string, string] => entry[1] !== undefined)
  );
  const libs = process.env.WALLET_SMOKE_LIBS;
  const fonts = process.env.WALLET_SMOKE_FONTCONFIG;
  return {
    ...env,
    ...(libs ? { LD_LIBRARY_PATH: libs } : {}),
    ...(fonts ? { FONTCONFIG_FILE: fonts } : {}),
  };
}

/// Sends the page's public devnet RPC calls to `rpc` instead, such as a private RPC through a local
/// proxy, so that the public rate limit does not fail a case.
async function routeRpc(page: Page, rpc: string | undefined) {
  if (!rpc) return;

  const cors = {
    "access-control-allow-origin": "*",
    "access-control-allow-headers": "*",
    "access-control-allow-methods": "POST, OPTIONS",
  };
  await page.route(new RegExp(`^${escapeRegExp(PUBLIC_DEVNET)}`), async (route) => {
    if (route.request().method() === "OPTIONS") {
      await route.fulfill({ status: 204, headers: cors });
      return;
    }

    const response = await route.fetch({ url: rpc });
    await route.fulfill({ response, headers: { ...response.headers(), ...cors } });
  });
}

/// A console error of the page. Two kinds do not count: the dev server's WebSocket, and a resource
/// of another origin that does not load, such as a font.
function pageError(message: ConsoleMessage, origin: string): boolean {
  if (message.type() !== "error" || message.location().url.includes("/@vite/client")) return false;

  const resource =
    message.text().match(/^Access to fetch at '([^']+)'/)?.[1] ?? message.location().url;
  const elsewhere = resource !== "" && new URL(resource).origin !== origin;
  const unloaded = /^Failed to load resource|^Access to fetch at/.test(message.text());
  return !(unloaded && elsewhere);
}

export interface RegistryPage {
  page: Page;
  /// The console errors and uncaught exceptions since the page opened.
  errors: string[];
  /// Opens the page at `hash` and waits until the sidebar lists the registry.
  open: (hash?: string) => Promise<void>;
  sidebar: Locator;
  main: Locator;
  /// Fails when the page shows text that only a raw error shows.
  expectNoRawError: () => Promise<void>;
}

const LISTING_MS = 75_000;

export const test = base.extend<{ registry: RegistryPage }, { smokeBrowser: Browser }>({
  smokeBrowser: [
    // biome-ignore lint/correctness/noEmptyPattern: Playwright reads the fixtures from the pattern.
    async ({}, use) => {
      const browser = await chromium.launch({
        headless: true,
        env: browserEnv(),
        ...(process.env.WALLET_SMOKE_CHROMIUM
          ? { executablePath: process.env.WALLET_SMOKE_CHROMIUM }
          : {}),
      });
      await use(browser);
      await browser.close();
    },
    { scope: "worker" },
  ],

  registry: async ({ smokeBrowser, baseURL }, use, testInfo) => {
    const origin = new URL(baseURL ?? "http://localhost:5182").origin;
    const context = await smokeBrowser.newContext({
      baseURL: origin,
      viewport: { width: 1280, height: 1000 },
    });
    const page = await context.newPage();
    await routeRpc(page, process.env.REGISTRY_SMOKE_RPC);

    const errors: string[] = [];
    page.on("console", (message) => {
      if (pageError(message, origin)) errors.push(message.text());
    });
    page.on("pageerror", (error) => errors.push(error.message));

    const sidebar = page.getByRole("navigation", { name: "Registry" });
    const main = page.locator("main");
    const registry: RegistryPage = {
      page,
      errors,
      sidebar,
      main,
      open: async (hash = "") => {
        await page.goto(`/${hash}`);
        // The first listing after a release reads the whole registry, which can pass 30 seconds.
        await expect(sidebar.locator("[data-sidebar-section-trigger]").first()).toBeVisible({
          timeout: LISTING_MS,
        });
      },
      expectNoRawError: async () => {
        const text = (await page.locator("body").textContent()) ?? "";
        for (const raw of RAW_ERRORS) expect(text, `the page shows "${raw}"`).not.toContain(raw);
      },
    };

    await use(registry);

    if (testInfo.status !== testInfo.expectedStatus) {
      const path = testInfo.outputPath("failure.png");
      await page.screenshot({ path, fullPage: true });
      await testInfo.attach("failure", { path, contentType: "image/png" });
    }
    // A routed request that is still in flight fails when the context closes.
    await page.unrouteAll({ behavior: "ignoreErrors" });
    await context.close();
  },
});

export { expect } from "@playwright/test";
