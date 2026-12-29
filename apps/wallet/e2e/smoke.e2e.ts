import { randomBytes } from "node:crypto";
import { base58 } from "@intents/client/encoding";
import { RECIPIENT_LABEL, VAULT_LABEL } from "./seed";
import type { WalletPage } from "./wallet";
import { addressesIn, expect, test } from "./wallet";

const RECIPIENT = RECIPIENT_LABEL;
const SEND = `send 0.001 sol to ${RECIPIENT}`;
/// The signed text names its document first, and its relay and validity after the intent.
const METADATA = /^(Relay|Network|Nonce|Valid|Commitment)/;

/// The vault's own label: the name of the contact whose address the wallet page's header shows.
async function vaultLabel(wallet: WalletPage): Promise<string> {
  await wallet.open("#wallet");
  const vault =
    (await wallet.page.locator("main header span[title]").first().getAttribute("title")) ?? "";
  await wallet.open("#contacts");
  const contact = wallet.page
    .getByRole("list", { name: "Contacts" })
    .getByRole("listitem")
    .filter({ hasText: vault });
  await expect(contact, `the book has no label for the vault ${vault}`).toBeVisible();

  // The title holds the name, then a badge of the label's kind.
  return contact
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
    .getByRole("link", { name: "Contacts" })
    .click();
  await expect(
    page.getByRole("list", { name: "Contacts" }).getByRole("listitem").first()
  ).toBeVisible();
  await expect(page.getByRole("list", { name: "Contacts" })).toContainText(RECIPIENT);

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
  test.skip(
    process.env.WALLET_SMOKE_SPEND === "0",
    "WALLET_SMOKE_SPEND=0 leaves out the case that spends"
  );
  test.setTimeout(180_000);
  const { page } = wallet;

  await wallet.open("#wallet");
  await wallet.type(SEND);
  await wallet.ready();
  await page.keyboard.press("Enter");

  // After it lands, the command bar clears and shows the landed card in its place.
  const bar = page.getByRole("region", { name: "Command" });
  const landed = bar.locator("[aria-live=polite]").filter({ hasText: /guarantees? held onchain/ });
  const failed = bar.getByText(/failed|refused/i);
  await expect(landed.or(failed).first()).toBeVisible({ timeout: 150_000 });
  await expect(failed).toHaveCount(0);
  await expect(landed).toContainText(RECIPIENT);
  await expect(landed.getByRole("link")).toHaveAttribute("href", /explorer\.solana\.com\/tx\//);
});

test("the plus button adds a contact that the list then shows (spends devnet rent)", async ({
  wallet,
}) => {
  test.skip(
    process.env.WALLET_SMOKE_SPEND === "0",
    "WALLET_SMOKE_SPEND=0 leaves out the case that spends"
  );
  test.setTimeout(180_000);
  const { page } = wallet;
  const name = `pal ${Date.now() % 1_000_000}`;

  await wallet.open("#contacts");
  await page.getByRole("button", { name: "Add contact" }).click();
  await page.getByLabel("Name", { exact: true }).fill(name);
  await page.getByLabel("Address or contact").fill(base58(randomBytes(32)));
  await page.getByRole("button", { name: "Add contact" }).last().click();

  const contacts = page.getByRole("list", { name: "Contacts" });
  const listed = contacts.getByText(name);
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

test("a send offers every label except those of multisig accounts, which the contacts flag", async ({
  wallet,
}) => {
  const { page } = wallet;
  await wallet.open("#contacts");
  const contacts = page.getByRole("list", { name: "Contacts" }).getByRole("listitem");
  await expect(contacts.first()).toBeVisible();

  const names = async (items: ReturnType<typeof contacts.filter>) =>
    (await items.locator("[data-list-title]").allTextContents()).map((text) => text.trim());
  const multisigs = contacts.filter({ hasText: "Multisig account: cannot receive funds." });
  await expect(contacts.filter({ hasText: RECIPIENT })).toHaveCount(1);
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
