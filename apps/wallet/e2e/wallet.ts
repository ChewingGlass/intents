import { cpSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  type BrowserContext,
  test as base,
  type ConsoleMessage,
  chromium,
  expect,
  type Locator,
  type Page,
} from "@playwright/test";
import { seedTestKey } from "./seed";

/// The origin whose IndexedDB holds the test key. A wallet served elsewhere is reached through it.
const KEY_ORIGIN = "http://localhost:5180";
const PUBLIC_DEVNET = "https://api.devnet.solana.com";
const PROFILE_LOCKS = ["SingletonLock", "SingletonSocket", "SingletonCookie"];
const BASE58_ADDRESS = /\b[1-9A-HJ-NP-Za-km-z]{32,44}\b/g;

const escapeRegExp = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

function required(name: string): string {
  const value = process.env[name];
  if (!value) throw new Error(`Set ${name}. See apps/wallet/README.md, "Smoke suite"`);
  return value;
}

/// The service that the wallet's `/api` proxy reaches, as `vite.config.ts` reads it.
const serviceUrl = () => process.env.WALLET_SERVICE_URL ?? "http://127.0.0.1:8790";

/// A copy of the saved profile, so that a run never locks or changes the original. Without
/// `WALLET_SMOKE_PROFILE`, an empty profile that `seedTestKey` fills.
function profileCopy(): string {
  const copy = mkdtempSync(join(tmpdir(), "wallet-smoke-"));
  const saved = process.env.WALLET_SMOKE_PROFILE;
  if (!saved) return copy;

  cpSync(saved, copy, {
    recursive: true,
    filter: (source) => !PROFILE_LOCKS.some((lock) => source.endsWith(lock)),
  });
  return copy;
}

/// The browser's environment: the shared libraries and fonts that this machine needs, if any.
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

/// Serves `KEY_ORIGIN` from the wallet at `target`, when the two differ.
async function routeKeyOrigin(context: BrowserContext, target: URL) {
  if (target.origin === KEY_ORIGIN) return;

  await context.route(`${KEY_ORIGIN}/**`, async (route) => {
    const { pathname, search } = new URL(route.request().url());
    const url = new URL(`${pathname}${search}`, target.origin);
    await route.fulfill({ response: await route.fetch({ url: url.href }) });
  });
}

/// Sends the page's public devnet RPC calls to `rpc` instead, such as a private RPC through a local
/// proxy, so that the public rate limit does not fail a case.
async function routeRpc(context: BrowserContext, rpc: string | undefined) {
  if (!rpc) return;

  const cors = {
    "access-control-allow-origin": "*",
    "access-control-allow-headers": "*",
    "access-control-allow-methods": "POST, OPTIONS",
  };
  const hosts = [PUBLIC_DEVNET];
  await context.route(new RegExp(`^(${hosts.map(escapeRegExp).join("|")})`), async (route) => {
    if (route.request().method() === "OPTIONS") {
      await route.fulfill({ status: 204, headers: cors });
      return;
    }

    const response = await route.fetch({ url: rpc });
    await route.fulfill({ response, headers: { ...response.headers(), ...cors } });
  });
}

/// A console error of the page. Two kinds do not count: the dev server's WebSocket, which a routed
/// origin cannot reach, and a resource of another origin that does not load, such as the metadata
/// file that a token names.
function pageError(message: ConsoleMessage): boolean {
  if (message.type() !== "error" || message.location().url.includes("/@vite/client")) return false;

  const resource =
    message.text().match(/^Access to fetch at '([^']+)'/)?.[1] ?? message.location().url;
  const elsewhere = resource !== "" && new URL(resource).origin !== KEY_ORIGIN;
  const unloaded = /^Failed to load resource|^Access to fetch at/.test(message.text());
  return !(unloaded && elsewhere);
}

export interface WalletPage {
  page: Page;
  /// The console errors and uncaught exceptions since the page opened.
  errors: string[];
  /// Opens a page of the wallet with an empty command bar. The bar keeps its text across pages,
  /// so a case would otherwise type after the text of an earlier case.
  open: (hash: string) => Promise<void>;
  /// Opens the Scope page once its scope loads. Its bar asks its own question, not "Command".
  openScope: () => Promise<void>;
  command: Locator;
  type: (text: string) => Promise<void>;
  /// Waits until the preview can be signed, and returns its region.
  ready: () => Promise<Locator>;
  /// The text that the owner signs, once the preview shows it.
  signedText: () => Promise<string>;
  /// Signs the ready preview with Enter, waits until it lands, and returns the landed card.
  land: () => Promise<Locator>;
}

export const addressesIn = (text: string) => text.match(BASE58_ADDRESS) ?? [];

export const test = base.extend<{ wallet: WalletPage }, { walletContext: BrowserContext }>({
  walletContext: [
    // biome-ignore lint/correctness/noEmptyPattern: Playwright reads the fixtures from the pattern.
    async ({}, use) => {
      const profile = profileCopy();
      const context = await chromium.launchPersistentContext(profile, {
        headless: true,
        viewport: { width: 1280, height: 1000 },
        env: browserEnv(),
        ...(process.env.WALLET_SMOKE_CHROMIUM
          ? { executablePath: process.env.WALLET_SMOKE_CHROMIUM }
          : {}),
      });
      await routeKeyOrigin(context, new URL(process.env.WALLET_URL ?? KEY_ORIGIN));
      await routeRpc(context, process.env.WALLET_SMOKE_RPC);
      if (!process.env.WALLET_SMOKE_PROFILE)
        await seedTestKey(context, {
          keyOrigin: KEY_ORIGIN,
          service: serviceUrl(),
          rpc: required("WALLET_SMOKE_RPC"),
        });
      await use(context);
      await context.unrouteAll({ behavior: "ignoreErrors" });
      await context.close();
      rmSync(profile, { recursive: true, force: true });
    },
    // Seeding opens and funds a wallet on devnet, which takes longer than one case.
    { scope: "worker", timeout: 300_000 },
  ],

  wallet: async ({ walletContext }, use, testInfo) => {
    const page = await walletContext.newPage();
    const errors: string[] = [];
    page.on("console", (message) => {
      if (pageError(message)) errors.push(message.text());
    });
    page.on("pageerror", (error) => errors.push(error.message));

    const command = page.getByRole("combobox", { name: "Command" });
    const preview = page.getByRole("region", { name: "Preview" });
    const wallet: WalletPage = {
      page,
      errors,
      command,
      open: async (hash) => {
        await page.goto(`${KEY_ORIGIN}/${hash}`);
        await expect(command).toBeVisible();
        if ((await command.inputValue()) !== "") await command.fill("");
      },
      openScope: async () => {
        await page.goto(`${KEY_ORIGIN}/#scope`);
        await expect(page.getByRole("heading", { name: "Scope", level: 1 })).toBeVisible();
        await expect(
          page.getByRole("region", { name: "Command" }).getByRole("combobox")
        ).toBeVisible();
      },
      type: async (text) => {
        await command.click();
        await command.pressSequentially(text, { delay: 20 });
      },
      ready: async () => {
        const ready = page.getByRole("status").filter({ hasText: "Press Enter to sign" });
        try {
          await expect(ready).toBeVisible({ timeout: 60_000 });
        } catch (error) {
          const problems = await page.locator(".text-danger").allTextContents();
          throw new Error(`The preview is not ready. The page shows: ${problems.join(" | ")}`, {
            cause: error,
          });
        }
        return preview;
      },
      signedText: async () => {
        await preview.getByRole("button", { name: "Show exactly what you sign" }).click();
        const text = preview.locator("pre.signed-text");
        await expect(text).toBeVisible();
        return (await text.textContent()) ?? "";
      },
      land: async () => {
        await page.keyboard.press("Enter");
        const bar = page.getByRole("region", { name: "Command" });
        const landed = bar
          .locator("[aria-live=polite]")
          .filter({ hasText: /guarantees? held onchain/ });
        const failed = bar.getByText(/failed|refused/i);
        await expect(landed.or(failed).first()).toBeVisible({ timeout: 150_000 });
        expect(await failed.allTextContents()).toEqual([]);
        return landed;
      },
    };

    await use(wallet);

    if (testInfo.status !== testInfo.expectedStatus) {
      const path = testInfo.outputPath("failure.png");
      await page.screenshot({ path, fullPage: true });
      await testInfo.attach("failure", { path, contentType: "image/png" });
    }
    await page.close();
  },
});

export { expect } from "@playwright/test";
