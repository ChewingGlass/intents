import type { Locator } from "@playwright/test";
import type { WalletPage } from "./wallet";
import { addressesIn, expect, test } from "./wallet";

const RECIPIENT = process.env.WALLET_SMOKE_RECIPIENT ?? "solflare-main";
const SEND = `send 0.001 sol to ${RECIPIENT}`;
const DEPOSIT = process.env.WALLET_SMOKE_DEPOSIT ?? "deposit 1 usdc into kamino lend usdc";
const WITHDRAW = process.env.WALLET_SMOKE_WITHDRAW ?? "withdraw all shares from kamino lend usdc";
/// The signed text names its document first, and its relay and validity after the intent.
const METADATA = /^(Relay|Network|Nonce|Valid|Commitment)/;
const VOTE_BUTTON = /^(Approve|Reject|Cancel|Execute)\b/;

const escaped = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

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

/// Whether the wallet page lists a lent position with `place`, such as "kamino lend usdc".
async function lendsWith(wallet: WalletPage, place: string): Promise<boolean> {
  const { page } = wallet;
  await expect(
    page.getByRole("list", { name: "Holdings" }).getByRole("listitem").first()
  ).toBeVisible();
  const lent = page
    .getByRole("list", { name: "Positions" })
    .getByRole("listitem")
    .filter({ hasText: new RegExp(`With ${escaped(place)}`, "i") });

  return (await lent.count()) > 0;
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

test("a multisig page shows its book label and builds a proposal", async ({ wallet }) => {
  const { page } = wallet;
  await wallet.open("#wallet");

  // The proposal must fit what the multisig's vault holds, so the case can name the multisig.
  const named = process.env.WALLET_SMOKE_MULTISIG;
  const multisig = page
    .getByRole("navigation", { name: "Main" })
    .locator(named === undefined ? 'a[href^="#ms-"]' : `a[href^="#ms-"][data-label="${named}"]`)
    .first();
  await expect(multisig).toBeVisible();
  // The link's text also holds the count of proposals that wait on the vault.
  const label = (await multisig.getAttribute("data-label")) ?? "";
  expect(label).not.toBe("");
  await multisig.click();
  await expect(page.getByRole("heading", { level: 1, name: label })).toBeVisible();

  await wallet.type(`propose transaction ${SEND}`);
  const preview = await wallet.ready();
  await expect(preview).toContainText(`of ${label}`);
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(page.getByText(/refused/i)).toHaveCount(0);
});

async function previewVote(wallet: WalletPage, button: Locator) {
  const label = ((await button.textContent()) ?? "").trim();
  await button.click();
  await expect(wallet.command).toHaveValue(new RegExp(`^${label.toLowerCase()}\\b.* #\\d+$`));
  await wallet.ready();
  expect(wallet.errors).toEqual([]);
}

test("a proposal's vote button writes its command and previews it (lands nothing)", async ({
  wallet,
}) => {
  const { page } = wallet;
  const proposals = page.getByRole("list", { name: "Proposals" });
  const requiredProposal = process.env.WALLET_SMOKE_PROPOSAL;
  if (requiredProposal !== undefined) {
    const [address, index] = requiredProposal.split("#");
    if (address === undefined || index === undefined || !/^\d+$/.test(index))
      throw new Error("WALLET_SMOKE_PROPOSAL must be a multisig address and proposal index.");

    await wallet.open(`#ms-${encodeURIComponent(address)}`);
    const proposal = proposals.getByRole("listitem").filter({ hasText: new RegExp(`^#${index} `) });
    const button = proposal.getByRole("button", { name: VOTE_BUTTON }).first();
    await expect(button).toBeVisible();
    await previewVote(wallet, button);
    await expect(wallet.command).toHaveValue(new RegExp(` #${index}$`));
    return;
  }

  await wallet.open("#wallet");

  const multisigs = page.getByRole("navigation", { name: "Main" }).locator('a[href^="#ms-"]');
  await expect(multisigs.first()).toBeVisible();
  const hashes = await multisigs.evaluateAll((links) =>
    links.map((link) => link.getAttribute("href"))
  );
  const button = proposals.getByRole("button", { name: VOTE_BUTTON }).first();

  for (const hash of hashes) {
    await wallet.open(hash ?? "#wallet");
    await expect(page.getByRole("region", { name: "Summary" })).toBeVisible();
    const shown = (locator: Locator, timeout: number) =>
      locator.waitFor({ timeout }).then(
        () => true,
        () => false
      );
    if (!(await shown(proposals, 20_000))) continue;
    if (!(await shown(button, 30_000))) continue;

    await previewVote(wallet, button);
    return;
  }

  test.skip(true, "No followed multisig has a proposal that the vault can vote on");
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

test("a quote suggests the deposit's minimum, and a click accepts it (lands nothing)", async ({
  wallet,
}) => {
  const { page, command } = wallet;
  await wallet.open("#wallet");

  await wallet.type(`${DEPOSIT} `);
  const suggested = page.getByRole("option").first();
  const unheld = page.getByText(/you hold no /);
  await expect(suggested.filter({ hasText: "quoted by " }).or(unheld).first()).toBeVisible();
  test.skip(
    await unheld.isVisible(),
    "The vault holds none of the deposit's asset. Set WALLET_SMOKE_DEPOSIT to a deposit that it can fund."
  );

  await expect(suggested).toContainText(/^min shares \d+/);
  await expect(suggested).toContainText("quoted by ");
  const row = ((await suggested.locator("span").first().textContent()) ?? "").trim();
  await suggested.click();
  await expect(command).toHaveValue(`${DEPOSIT} ${row} `);

  await wallet.ready();
  expect(await wallet.signedText()).toMatch(/for at least [\d.]+ (SOL|of \S+)/);
  expect(wallet.errors).toEqual([]);
});

test("a withdrawal of all shares finds its asset and suggests its minimum (lands nothing)", async ({
  wallet,
}) => {
  const { page, command } = wallet;
  await wallet.open("#wallet");
  const place = WITHDRAW.split(" from ").at(-1) ?? "";

  test.skip(
    !(await lendsWith(wallet, place)),
    "The vault holds no shares of the vault. Set WALLET_SMOKE_WITHDRAW to a vault that it holds."
  );

  await wallet.type(`${WITHDRAW} `);
  const suggested = page.getByRole("option").first();
  await expect(suggested).toContainText(/^min amount [\d.]+/);
  const row = ((await suggested.locator("span").first().textContent()) ?? "").trim();
  await suggested.click();
  await expect(command).toHaveValue(`${WITHDRAW} ${row} `);

  await wallet.ready();
  expect(await wallet.signedText()).toMatch(/for at least [\d.]+ (SOL|of \S+)/);
  expect(wallet.errors).toEqual([]);
});
