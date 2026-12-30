import { randomBytes } from "node:crypto";
import { base58 } from "@intents/client/encoding";
import { RECIPIENT_LABEL, VAULT_LABEL } from "./seed";
import type { WalletPage } from "./wallet";
import { addressesIn, expect, test } from "./wallet";

const RECIPIENT = RECIPIENT_LABEL;
const KAMINO_DEPOSIT_SOL = "0.001";
const ORCA_SWAP_SOL = "0.001";
/// The most update texts that the case runs. Devnet's Jito pool takes two.
const MAX_UPDATE_TEXTS = 4;
const STAKE = "liquid stake 0.001 sol in jito";
const SEND = `send 0.001 sol to ${RECIPIENT}`;
/// The signed text names its document first, and its relay and validity after the intent.
const METADATA = /^(Relay|Network|Nonce|Valid|Commitment)/;

const skipUnlessSpending = () =>
  test.skip(
    process.env.WALLET_SMOKE_SPEND === "0",
    "WALLET_SMOKE_SPEND=0 leaves out the cases that spend"
  );

/// The vault's own label: the label whose address the wallet page's header shows.
async function vaultLabel(wallet: WalletPage): Promise<string> {
  await wallet.open("#wallet");
  const vault =
    (await wallet.page.locator("main header span[title]").first().getAttribute("title")) ?? "";
  await wallet.open("#labels");
  const entry = wallet.page
    .getByRole("list", { name: "Labels" })
    .getByRole("listitem")
    .filter({ hasText: vault });
  await expect(entry, `the book has no label for the vault ${vault}`).toBeVisible();

  // The title holds the name, then a badge of the label's kind.
  return entry
    .locator("[data-list-title]")
    .evaluate((title) => title.firstChild?.textContent?.trim() ?? "");
}

test("the wallet loads its vault, holdings and book with no console errors", async ({ wallet }) => {
  const { page } = wallet;
  await wallet.open("#wallet");

  await expect(page.getByRole("heading", { level: 1, name: VAULT_LABEL })).toBeVisible();
  await expect(page.locator("main header")).toContainText(
    /[1-9A-HJ-NP-Za-km-z]{4}…[1-9A-HJ-NP-Za-km-z]{4}/
  );
  await expect(
    page.getByRole("list", { name: "Holdings" }).getByRole("listitem").first()
  ).toBeVisible();

  await page
    .getByRole("navigation", { name: "Main" })
    .getByRole("link", { name: "Labels" })
    .click();
  await expect(
    page.getByRole("list", { name: "Labels" }).getByRole("listitem").first()
  ).toBeVisible();
  await expect(page.getByRole("list", { name: "Labels" })).toContainText(RECIPIENT);

  expect(wallet.errors).toEqual([]);
});

test("a new bunker shows the name that its open text gave it", async ({ wallet }) => {
  await wallet.open("#wallet");
  await wallet.page
    .getByRole("navigation", { name: "Main" })
    .getByRole("button", { name: /^Bunker in use: / })
    .click();
  await wallet.page.getByRole("link", { name: "Manage bunkers" }).click();

  await expect(
    wallet.page.getByRole("list", { name: "Bunkers" }).getByRole("listitem").first()
  ).toContainText(VAULT_LABEL);
  expect(wallet.errors).toEqual([]);
});

test("a send previews a signed text that names parties by their labels", async ({ wallet }) => {
  const label = await vaultLabel(wallet);
  await wallet.open("#wallet");
  await wallet.type(SEND);
  await wallet.ready();

  const text = await wallet.signedText();
  const intent = text
    .split("\n")
    .slice(1)
    .filter((line) => line.trim() !== "" && !METADATA.test(line));

  expect(intent.join("\n")).toContain(RECIPIENT);
  expect(intent.join("\n")).toContain(label);
  expect(addressesIn(intent.join("\n"))).toEqual([]);
});

test("a typed then plans two sends as one text", async ({ wallet }) => {
  const second = `send 0.002 sol to ${RECIPIENT}`;
  await wallet.open("#wallet");
  await wallet.type(`${SEND} then ${second}`);

  await expect(wallet.page.getByRole("list", { name: "Earlier steps" })).toContainText(SEND);
  await expect(wallet.command).toHaveValue(second);
  await wallet.ready();

  const text = await wallet.signedText();
  expect(text).toMatch(/0\.001 SOL/);
  expect(text).toMatch(/0\.002 SOL/);
  expect(wallet.errors).toEqual([]);
});

test("a small send signs and lands on devnet (spends 0.001 devnet SOL)", async ({ wallet }) => {
  skipUnlessSpending();
  test.setTimeout(180_000);

  await wallet.open("#wallet");
  await wallet.type(SEND);
  await wallet.ready();

  // After it lands, the command bar clears and shows the landed card in its place.
  const landed = await wallet.land();
  await expect(landed).toContainText(RECIPIENT);
  await expect(landed.getByRole("link")).toHaveAttribute("href", /explorer\.solana\.com\/tx\//);
});

test("the plus button adds a label that the list then shows (spends devnet rent)", async ({
  wallet,
}) => {
  skipUnlessSpending();
  test.setTimeout(180_000);
  const { page } = wallet;
  const name = `pal ${Date.now() % 1_000_000}`;

  await wallet.open("#labels");
  await page.getByRole("button", { name: "Add a label" }).click();
  await page.getByLabel("Label", { exact: true }).fill(name);
  await page.getByLabel("Address or label").fill(base58(randomBytes(32)));
  await page.getByRole("button", { name: "Add label", exact: true }).click();

  const labels = page.getByRole("list", { name: "Labels" });
  const listed = labels.getByText(name);
  const failed = page.locator(".text-danger");
  await expect(listed.or(failed).first()).toBeVisible({ timeout: 150_000 });
  expect(await failed.allTextContents()).toEqual([]);
  await expect(listed).toBeVisible();
  expect(wallet.errors).toEqual([]);
});

test("the command bar keeps the caret in a list slot and completes with Tab", async ({
  wallet,
}) => {
  const { page, command } = wallet;
  const options = page.getByRole("option");
  const caret = () => command.evaluate((box: HTMLTextAreaElement) => box.selectionStart);
  await wallet.open("#wallet");

  await wallet.type("create multisig of ");
  await expect(options.first()).toBeVisible();
  const first = ((await options.first().locator("span").first().textContent()) ?? "").trim();
  await page.keyboard.press("Tab");
  const accepted = `create multisig of ${first}`;
  await expect(command).toHaveValue(accepted);
  expect(await caret()).toBe(accepted.length);

  await page.keyboard.type(",");
  await expect(options.first()).toBeVisible();
  await expect(options.filter({ hasText: first })).toHaveCount(0);

  await command.fill("");
  await page.keyboard.type("sen");
  await expect(options.first()).toBeVisible();
  await page.keyboard.press("Tab");
  await expect(command).toHaveValue(/^send\b/);
});

test("erasing a value that Tab wrote leaves the bar working, and typing it again plans the command", async ({
  wallet,
}) => {
  const { page, command } = wallet;
  const sign = page.getByRole("button", { name: "Sign", exact: true });
  await wallet.open("#wallet");

  await wallet.type("create token Glass GLS https://example.com/glass.json 1000 via ");
  await expect(page.getByRole("option").first()).toBeVisible();
  await page.keyboard.press("Tab");
  await expect(command).toHaveValue(/ via \S+ $/);
  await page.keyboard.press("Tab");
  await expect(command).toHaveValue(/ mint rent $/);
  await expect(page.getByRole("option").first()).toBeVisible();
  await page.keyboard.press("Tab");
  await expect(command).toHaveValue(/mint rent \d[\d.]* $/);
  const rent = /mint rent (\d[\d.]*) $/.exec(await command.inputValue())?.[1] ?? "";
  expect(rent).not.toBe("");

  await page.keyboard.press("Backspace");
  for (let at = 0; at < rent.length; at += 1) {
    await page.keyboard.press("Backspace");
    await expect(command).toBeVisible();
    expect(await command.inputValue()).not.toMatch(/NaN|undefined/);
  }
  await expect(command).toHaveValue(/mint rent $/);
  await expect(command).not.toHaveValue(new RegExp(`${rent.replaceAll(".", "\\.")}`));
  await expect(sign).toBeDisabled();

  await page.keyboard.type(`${rent} `);
  await expect(command).toHaveValue(new RegExp(`mint rent ${rent.replaceAll(".", "\\.")} $`));
  await page.keyboard.press("Tab");
  await expect(command).toHaveValue(/max cost \d[\d.]* $/);
  await wallet.ready();

  expect(await wallet.signedText()).toContain(rent);
  expect(wallet.errors).toEqual([]);
});

test("a send offers every label except those of multisig accounts, which the labels page flags", async ({
  wallet,
}) => {
  const { page } = wallet;
  await wallet.open("#labels");
  const entries = page.getByRole("list", { name: "Labels" }).getByRole("listitem");
  await expect(entries.first()).toBeVisible();

  const names = async (items: ReturnType<typeof entries.filter>) =>
    (await items.locator("[data-list-title]").allTextContents()).map((text) => text.trim());
  const multisigs = entries.filter({ hasText: "Multisig account: cannot receive funds." });
  await expect(entries.filter({ hasText: RECIPIENT })).toHaveCount(1);
  const flagged = await names(multisigs);

  await wallet.open("#wallet");
  await wallet.type("send 0.001 sol to ");
  const options = page.getByRole("option");
  await expect(options.filter({ hasText: RECIPIENT }).first()).toBeVisible();
  for (const name of flagged) {
    await expect(options.filter({ hasText: name.replace(/Multisig$/, "").trim() })).toHaveCount(0);
  }
});

test("the scope page's bar previews a published allow action for a publisher", async ({
  wallet,
}) => {
  const { page } = wallet;
  await wallet.open("#wallet");
  await page.goto(page.url().replace(/#.*/, "#scope"));
  await expect(page.getByText("Publishers").first()).toBeVisible();
  const bar = page.getByRole("combobox", { name: "What do you want this bunker to do or not do?" });

  await bar.click();
  await bar.pressSequentially("allow everything from chewing.glass", { delay: 20 });
  const preview = await wallet.ready();

  await expect(preview.getByRole("button", { name: "Sign", exact: true })).toBeVisible();
  await expect(preview).toContainText("It applies as soon as you sign.");
});

test("the main bar previews a scope action on the bunker's own scope", async ({ wallet }) => {
  await wallet.open("#wallet");
  await wallet.type("wait before allowing more for 1 hour");
  const preview = await wallet.ready();

  await expect(preview.getByRole("button", { name: "Sign", exact: true })).toBeVisible();
  await expect(preview).toContainText("Can still change its scope");
});

// The builders' tests run against the mainnet programs, and devnet runs other builds of Kamino
// Lend, Orca Whirlpools and Squads. These cases are the only check of those builders against the
// devnet programs. A refused plan fails a case at the preview with the program's error. They run
// last, because they widen the scope and add a multisig.

/// Whether this worker's bunker allows chewing.glass yet. The registry refuses a second widen.
let chewingGlassAllowed = false;

async function allowChewingGlass(wallet: WalletPage): Promise<void> {
  if (chewingGlassAllowed) return;

  await wallet.open("#wallet");
  await wallet.type("allow everything from chewing.glass");
  await wallet.ready();
  await expect(await wallet.land()).toContainText("chewing.glass");
  chewingGlassAllowed = true;
}

/// Waits until the first option is a quote, and accepts it with Tab.
async function acceptQuote(wallet: WalletPage, quoted: RegExp): Promise<void> {
  await expect(wallet.page.getByRole("option").first()).toContainText(quoted);
  await wallet.page.keyboard.press("Tab");
}

test("a Kamino Lend SOL deposit lands on devnet and shows its position (spends 0.003 devnet SOL)", async ({
  wallet,
}) => {
  skipUnlessSpending();
  test.setTimeout(360_000);
  const { page, command } = wallet;
  const deposit = `deposit ${KAMINO_DEPOSIT_SOL} sol into kamino lend sol`;
  await allowChewingGlass(wallet);

  await wallet.open("#wallet");
  await wallet.type(deposit);
  const slots = page.getByRole("list", { name: "Slots" });
  await expect(slots.getByRole("button", { name: /^vault Kamino Lend SOL/ })).toBeVisible();
  await page.keyboard.press("Tab");
  await expect(command).toHaveValue(`${deposit} `);
  await acceptQuote(wallet, /^min shares \d/);
  await expect(command).toHaveValue(new RegExp(`^${deposit} min shares \\d[\\d.]* $`));
  await wallet.ready();
  await expect(await wallet.land()).toContainText("Kamino Lend SOL");

  await wallet.open("#wallet");
  await expect(page.getByRole("list", { name: "Positions" })).toContainText(
    `${KAMINO_DEPOSIT_SOL} SOL lent`
  );
  expect(wallet.errors).toEqual([]);
});

// The route reads the liquidity of Orca's devnet devUSDC pools, which Orca keeps and this suite
// does not. An empty pool fails this case at the quote.
test("an Orca swap of SOL for devUSDC lands on devnet (spends 0.002 devnet SOL)", async ({
  wallet,
}) => {
  skipUnlessSpending();
  test.setTimeout(360_000);
  const { page, command } = wallet;
  await allowChewingGlass(wallet);

  await wallet.open("#wallet");
  await wallet.type(`swap ${ORCA_SWAP_SOL} sol for devusdc min out `);
  await acceptQuote(wallet, /^\d[\d.]*quoted by orca/);
  await expect(command).toHaveValue(/ min out \d[\d.]* $/);
  await wallet.ready();
  await expect(await wallet.land()).toContainText("devUSDC");

  await wallet.open("#wallet");
  await expect(page.getByRole("list", { name: "Holdings" })).toContainText("devUSDC");
  expect(wallet.errors).toEqual([]);
});

// Devnet's Jito pool needs its epoch update each epoch until someone runs it. Then the stake is
// refused, and the bar names the update action. The case runs each update text through the relay,
// then the stake. When the pool is current, the stake lands at once.
test("a liquid stake in Jito lands on devnet, after the pool's epoch update when it is due (spends 0.001 devnet SOL and a token account's rent)", async ({
  wallet,
}) => {
  skipUnlessSpending();
  test.setTimeout(480_000);
  const { page, command } = wallet;
  const runFirst = page.getByRole("status", { name: "Run first" });
  const ready = page.getByRole("status").filter({ hasText: "Press Enter to sign" });
  const settled = () => expect(runFirst.or(ready).first()).toBeVisible({ timeout: 60_000 });

  await wallet.open("#wallet");
  await wallet.type(STAKE);
  const slots = page.getByRole("list", { name: "Slots" });
  await expect(slots.getByRole("button", { name: /^pool Jito/ })).toBeVisible();
  await page.keyboard.press("Tab");
  await expect(command).toHaveValue(`${STAKE} `);
  await acceptQuote(wallet, /^min out \d/);
  const stake = (await command.inputValue()).trim();
  await settled();

  for (let part = 0; part < MAX_UPDATE_TEXTS && (await runFirst.isVisible()); part++) {
    await runFirst.getByRole("button").click();
    await expect(command).toHaveValue(/^update stake pool jito/);
    await wallet.ready();
    await wallet.land();
    test.info().annotations.push({ type: "pool update", description: `text ${part + 1}` });
    await page.getByRole("button", { name: stake }).click();
    await settled();
  }

  await wallet.ready();
  await expect(await wallet.land()).toContainText("JitoSOL");

  await wallet.open("#wallet");
  await expect(page.getByRole("list", { name: "Holdings" })).toContainText("JitoSOL");
  expect(wallet.errors).toEqual([]);
});

test("a Squads multisig of the vault lands on devnet (spends 0.001 devnet SOL)", async ({
  wallet,
}) => {
  skipUnlessSpending();
  test.setTimeout(240_000);
  const { page } = wallet;

  await wallet.open("#wallet");
  await wallet.type(`create multisig of ${VAULT_LABEL} needing 1`);
  await wallet.ready();
  await page.keyboard.press("Enter");

  // After it lands, the wallet opens the page that names the new multisig.
  const created = page.getByText(`${VAULT_LABEL} is a member`);
  const failed = page.getByRole("region", { name: "Command" }).getByText(/failed|refused/i);
  await expect(created.or(failed).first()).toBeVisible({ timeout: 150_000 });
  expect(await failed.allTextContents()).toEqual([]);
  await expect(page.getByText("1 of 1 approve each proposal")).toBeVisible();
  expect(wallet.errors).toEqual([]);
});
