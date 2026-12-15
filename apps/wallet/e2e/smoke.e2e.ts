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

  await expect(page.getByRole("heading", { level: 1, name: "Wallet" })).toBeVisible();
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
    .getByRole("link", { name: "Bunkers" })
    .click();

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
  const landed = bar.locator("[aria-live=polite]").filter({ hasText: /promises? held onchain/ });
  const failed = bar.getByText(/failed|refused/i);
  await expect(landed.or(failed).first()).toBeVisible({ timeout: 150_000 });
  await expect(failed).toHaveCount(0);
  await expect(landed).toContainText(RECIPIENT);
  await expect(landed.getByRole("link")).toHaveAttribute("href", /explorer\.solana\.com\/tx\//);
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
