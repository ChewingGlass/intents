// Seeds a new Chromium profile with a test key that owns a funded Vector account, so the smoke
// suite needs no saved profile. The devnet funder opens the account and pays its vault, because the
// new test key holds no SOL. A seeded profile holds one new key per run.

import { createPrivateKey, sign } from "node:crypto";
import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { base58, fromBase64, toBase64 } from "@intents/client/encoding";
import { openBunkerPlan } from "@intents/client/open-bunker";
import type { BrowserContext, Page } from "@playwright/test";
import { type Instruction, v1Message } from "@/devnet/message";

const PKCS8_ED25519 = Buffer.from("302e020100300506032b657004220420", "hex");
const VAULT_LAMPORTS = 60_000_000n;
const CONFIRM_ATTEMPTS = 60;

const SYSTEM_PROGRAM = "11111111111111111111111111111111";

/// The System program's `Transfer`, instruction 2, with the amount as a little-endian u64.
function systemTransfer(from: string, to: string, lamports: bigint): Instruction {
  const data = Buffer.alloc(12);
  data.writeUInt32LE(2);
  data.writeBigUInt64LE(lamports, 4);

  return {
    program: SYSTEM_PROGRAM,
    accounts: [
      { address: from, signer: true, writable: true },
      { address: to, signer: false, writable: true },
    ],
    data,
  };
}

interface Funder {
  address: string;
  sign: (message: Uint8Array) => Uint8Array;
}

export interface SeedEnvironment {
  /// The origin that holds the test key's IndexedDB.
  keyOrigin: string;
  /// The intents service that the wallet's `/api` proxy reaches.
  service: string;
  /// The devnet RPC, which may hold a key.
  rpc: string;
}

function funder(): Funder {
  const path = process.env.WALLET_SMOKE_FUNDER ?? join(homedir(), ".config/solana/id-dev.json");
  const bytes = Buffer.from(JSON.parse(readFileSync(path, "utf8")) as number[]);
  const key = createPrivateKey({
    key: Buffer.concat([PKCS8_ED25519, bytes.subarray(0, 32)]),
    format: "der",
    type: "pkcs8",
  });

  return {
    address: base58(bytes.subarray(32, 64)),
    sign: (message) => Uint8Array.from(sign(null, message, key)),
  };
}

async function jsonRpc(rpc: string, method: string, params: unknown[]): Promise<unknown> {
  const response = await fetch(rpc, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
  });
  const body = (await response.json()) as { result?: unknown; error?: unknown };
  if (body.error) throw new Error(`${method} failed: ${JSON.stringify(body.error)}`);

  return body.result;
}

async function confirmed(rpc: string, signature: string): Promise<void> {
  for (let attempt = 0; attempt < CONFIRM_ATTEMPTS; attempt++) {
    const status = (await jsonRpc(rpc, "getSignatureStatuses", [[signature]])) as {
      value: ({ err: unknown; confirmationStatus: string } | null)[];
    };
    const found = status.value[0];
    if (found?.err) throw new Error(`${signature} failed: ${JSON.stringify(found.err)}`);
    if (found?.confirmationStatus === "confirmed" || found?.confirmationStatus === "finalized")
      return;

    await new Promise((resolve) => setTimeout(resolve, 1000));
  }

  throw new Error(`${signature} did not confirm in time`);
}

/// Signs a v1 message that only the funder signs, sends it, and waits for it. A v1 transaction is
/// the message followed by its signatures.
async function land(rpc: string, who: Funder, message: Uint8Array): Promise<void> {
  const signature = who.sign(message);
  const wire = Uint8Array.from([...message, ...signature]);
  const sent = await jsonRpc(rpc, "sendTransaction", [
    toBase64(wire),
    { encoding: "base64", preflightCommitment: "confirmed" },
  ]);
  await confirmed(rpc, String(sent));
}

async function blockhash(rpc: string): Promise<string> {
  const latest = (await jsonRpc(rpc, "getLatestBlockhash", [{ commitment: "confirmed" }])) as {
    value: { blockhash: string };
  };

  return latest.value.blockhash;
}

/// The raw public key of the test key that the page keeps in IndexedDB, once it exists.
async function testKeyAddress(page: Page): Promise<string> {
  const raw = await page.waitForFunction(
    async () => {
      const opening = indexedDB.open("bunker-wallet", 1);
      const db = await new Promise<IDBDatabase>((resolve, reject) => {
        opening.onsuccess = () => resolve(opening.result);
        opening.onerror = () => reject(opening.error);
      });
      if (!db.objectStoreNames.contains("keys")) return null;

      const stored = await new Promise<{ publicKey: CryptoKey } | undefined>((resolve) => {
        const get = db.transaction("keys").objectStore("keys").get("test-key");
        get.onsuccess = () => resolve(get.result);
        get.onerror = () => resolve(undefined);
      });
      db.close();
      if (stored === undefined) return null;

      return Array.from(new Uint8Array(await crypto.subtle.exportKey("raw", stored.publicKey)));
    },
    undefined,
    { timeout: 30_000 }
  );

  return base58(Uint8Array.from((await raw.jsonValue()) as number[]));
}

/// Signs `text` with the test key, which never leaves the page.
async function signWithTestKey(page: Page, text: string): Promise<string> {
  const signature = await page.evaluate(async (signed) => {
    const opening = indexedDB.open("bunker-wallet", 1);
    const db = await new Promise<IDBDatabase>((resolve, reject) => {
      opening.onsuccess = () => resolve(opening.result);
      opening.onerror = () => reject(opening.error);
    });
    const stored = await new Promise<{ privateKey: CryptoKey }>((resolve, reject) => {
      const get = db.transaction("keys").objectStore("keys").get("test-key");
      get.onsuccess = () => resolve(get.result);
      get.onerror = () => reject(get.error);
    });
    db.close();
    const bytes = new TextEncoder().encode(signed);

    return Array.from(
      new Uint8Array(await crypto.subtle.sign("Ed25519", stored.privateKey, bytes))
    );
  }, text);

  return toBase64(Uint8Array.from(signature));
}

async function postJson<T>(url: string, body: unknown): Promise<T> {
  const response = await fetch(url, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!response.ok) throw new Error(`${url} answered ${response.status}: ${await response.text()}`);

  return (await response.json()) as T;
}

/// The book label of the funder, which the send cases name as their recipient.
export const RECIPIENT_LABEL = process.env.WALLET_SMOKE_RECIPIENT ?? "solflare-main";
/// The name that the seed gives the new bunker when it signs the open text.
export const VAULT_LABEL = "smoke-vault";

/// Signs `text` through the command bar, and waits until it lands.
async function signCommand(page: Page, text: string): Promise<void> {
  const command = page.getByRole("combobox", { name: "Command" });
  await command.click();
  await command.fill("");
  await command.pressSequentially(text, { delay: 10 });
  const ready = page.getByRole("status").filter({ hasText: "Press Enter to sign" });
  await ready.waitFor({ timeout: 60_000 }).catch(async (error: unknown) => {
    await page.screenshot({ path: "test-results/seed-failure.png", fullPage: true });
    const problems = await page.locator(".text-danger").allTextContents();
    throw new Error(
      `The preview of the command is not ready. The page shows: ${problems.join(" | ")}`,
      {
        cause: error,
      }
    );
  });
  await page.keyboard.press("Enter");
  await page
    .getByRole("region", { name: "Command" })
    .locator("[aria-live=polite]")
    .filter({ hasText: /promises? held onchain/ })
    .waitFor({ timeout: 150_000 })
    .catch(async (error: unknown) => {
      await page.screenshot({ path: "test-results/seed-landing-failure.png", fullPage: true });
      const problems = await page.locator(".text-danger").allTextContents();
      throw new Error(`The command did not land. The page shows: ${problems.join(" | ")}`, {
        cause: error,
      });
    });
}

interface CreatedWallet {
  wallet: string;
  systemWallet: string;
  messages: string[];
}

/// Lands the text that opens the bunker as `VAULT_LABEL`, through the relay. The wallet writes this
/// text on its own page, because the command bar does not offer it.
async function openBunker(
  page: Page,
  env: SeedEnvironment,
  created: CreatedWallet,
  payer: string
): Promise<void> {
  const { payers: _, ...plan } = openBunkerPlan({
    systemWallet: created.systemWallet,
    index: 0,
    name: VAULT_LABEL,
    payer,
  });
  const prepared = await postJson<{ text: string; preview: unknown }>(
    `${env.service}/v1/vector-wallets/prepare`,
    { wallet: created.wallet, plan, relay: true }
  );
  const submitted = await postJson<{ signature: string }>(
    `${env.service}/v1/vector-wallets/submit`,
    { preview: prepared.preview, signature: await signWithTestKey(page, prepared.text) }
  );
  await confirmed(env.rpc, submitted.signature);
}

/// The vault address that the wallet page shows in its header.
async function shownVault(page: Page): Promise<string> {
  const header = page.locator("main header span[title]").first();

  return (await header.getAttribute("title", { timeout: 60_000 })) ?? "";
}

/// Creates the test key in the profile, creates its Vector account, funds its vault, opens the
/// bunker with the text that names it, and labels the funder in its book.
export async function seedTestKey(context: BrowserContext, env: SeedEnvironment): Promise<void> {
  const payer = funder();
  const page = await context.newPage();
  await page.goto(env.keyOrigin);
  await page.getByRole("button", { name: "Connect wallet" }).click();
  await page.getByRole("menuitem", { name: "Try it without a wallet" }).click();
  const owner = await testKeyAddress(page);

  const created = await postJson<CreatedWallet>(`${env.service}/v1/vector-wallets/create`, {
    owner,
    payer: payer.address,
    index: 0,
  });
  for (const message of created.messages) await land(env.rpc, payer, fromBase64(message));

  const funding = v1Message(
    payer.address,
    [systemTransfer(payer.address, created.systemWallet, VAULT_LAMPORTS)],
    await blockhash(env.rpc)
  );
  await land(env.rpc, payer, funding);
  await openBunker(page, env, created, payer.address);

  await page.goto(`${env.keyOrigin}/#wallet`);
  await page.reload();
  await shownVault(page);
  await page.goto(`${env.keyOrigin}/#contacts`);
  await signCommand(page, `label ${payer.address} as ${RECIPIENT_LABEL}`);
  await page.close();
}
