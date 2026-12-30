/// <reference types="node" />

import { expect, type RegistryPage, test } from "./registry";

/// The interface that the cases open. Its implementations move tokens, so it needs a fee payer.
const INTERFACE = process.env.REGISTRY_SMOKE_INTERFACE ?? "solana.org/token.transfer";
/// The devnet address that pays the fee of the plan case. The plan only simulates, and nothing
/// signs. A funded address gives a whole plan; another gives the service's refusal under its lead.
// biome-ignore lint/security/noSecrets: a public address.
const PAYER = process.env.REGISTRY_SMOKE_PAYER ?? "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
const NO_MATCH = "zz-no-such-interface";

const interfaceLink = (id: string) => `#interface=${encodeURIComponent(id)}`;

async function finish(registry: RegistryPage) {
  await registry.expectNoRawError();
  expect(registry.errors).toEqual([]);
}

test("the registry lists its organizations and interfaces", async ({ registry }) => {
  await registry.open();

  expect(await registry.sidebar.locator("[data-sidebar-section-trigger]").count()).toBeGreaterThan(
    0
  );
  await expect(registry.sidebar.locator(`button[title="${INTERFACE}"]`)).toBeVisible();
  await finish(registry);
});

test("the search filters the tree and says when nothing matches", async ({ registry }) => {
  await registry.open();
  const search = registry.page.getByRole("searchbox", {
    name: "Search interfaces and implementations",
  });
  const name = INTERFACE.split("/")[1] ?? INTERFACE;

  await search.fill(name);
  await expect(registry.sidebar.locator(`button[title="${INTERFACE}"]`)).toBeVisible();

  await search.fill(NO_MATCH);
  await expect(registry.sidebar).toContainText(`Nothing matches “${NO_MATCH}”.`);
  await registry.sidebar.getByRole("button", { name: "Clear the search" }).click();
  await expect(search).toHaveValue("");
  await finish(registry);
});

test("an interface shows its inputs, its implementations and its display", async ({ registry }) => {
  await registry.open();
  await registry.sidebar.locator(`button[title="${INTERFACE}"]`).click();

  await expect(registry.main.getByRole("heading", { level: 1 })).not.toBeEmpty();
  await expect(registry.main.getByText("Inputs", { exact: true })).toBeVisible();
  await expect(registry.main.getByText("Implementations", { exact: true })).toBeVisible();
  await expect(registry.main.getByRole("radiogroup", { name: "Implementation" })).toBeVisible();
  await finish(registry);
});

test("an implementation shows its recipe and its versions", async ({ registry }) => {
  await registry.open(interfaceLink(INTERFACE));
  const implementation = registry.sidebar
    .locator(`button[title="${INTERFACE}"] + button[title]`)
    .first();
  await implementation.click();
  await registry.page.getByRole("tab", { name: "Implementation" }).click();

  const panel = registry.page.getByRole("tabpanel", { name: "Implementation" });
  await expect(panel).toContainText(/ recipe · /);
  await expect(panel.getByRole("list", { name: "Implementation index" })).toContainText(
    /Version \d/
  );
  await finish(registry);
});

/// An implementation of devnet. A cluster that was published once holds one version of it.
const VERSIONED = process.env.REGISTRY_SMOKE_VERSIONED ?? "solana.org/intents.scope.widen";

test("a diff compares the previous version with the head, or says that there is one version", async ({
  registry,
}) => {
  await registry.open(`#diff=implementation/${encodeURIComponent(VERSIONED)}`);

  await expect(registry.main.getByRole("heading", { level: 1 })).toContainText(VERSIONED);
  const sections = registry.main.getByRole("heading", { level: 2 });
  const oneVersion = registry.main.getByText("has one published version", { exact: false });
  await expect(sections.first().or(oneVersion)).toBeVisible();

  if (await oneVersion.isVisible()) {
    await finish(registry);
    return;
  }

  await expect(sections).toHaveText([
    "Signed message",
    "Guarantees and measured outputs",
    "Inputs and outputs",
    "Accounts and instructions",
    "Builder program",
    "Everything else",
  ]);
  await expect(
    registry.main.getByText(/^(Changed: .*|The two versions hold the same definition\.)$/)
  ).toBeVisible();
  await finish(registry);
});

test("a plan waits for a fee payer, then plans with one", async ({ registry }) => {
  await registry.open(interfaceLink(INTERFACE));
  const tryIt = registry.page.getByRole("tabpanel", { name: "Try it" });
  const held = tryIt.getByText("To send this request:");

  await expect(held).toBeVisible();
  await expect(tryIt).toContainText("Choose who pays the fee.");
  await expect(tryIt.getByRole("button", { name: "Send request" })).toBeDisabled();

  await registry.page
    .getByRole("textbox", { name: /^Fee payer/ })
    .first()
    .fill(PAYER);
  for (const input of ["from", "to"]) {
    const field = registry.main.getByRole("textbox", { name: new RegExp(`^${input}\\b`) });
    if ((await field.count()) > 0 && (await field.first().inputValue()) === "")
      await field.first().fill(PAYER);
  }

  await expect(tryIt).not.toContainText("Choose who pays the fee.");
  // An implementation applies only when the payer's account fits it. Set REGISTRY_SMOKE_PAYER to
  // a funded devnet address when this one does not.
  await expect(held, "the request is still held").toBeHidden();
  await tryIt.getByRole("button", { name: "Send request" }).click();
  const refused = tryIt.getByText("The service refused this request:");
  await expect(tryIt.getByText(/^200$/).or(refused)).toBeVisible();

  // The browser logs the refused call itself. The page shows that refusal under its lead.
  if (await refused.isVisible()) {
    const shown = registry.errors.filter((error) => !/status of 4\d\d/.test(error));
    registry.errors.splice(0, registry.errors.length, ...shown);
  }
  await finish(registry);
});

test("a link to an interface opens it", async ({ registry }) => {
  await registry.open(interfaceLink(INTERFACE));

  await expect(registry.sidebar.locator(`button[title="${INTERFACE}"]`)).toHaveAttribute(
    "aria-current",
    "page"
  );
  await expect(registry.main).toContainText(INTERFACE);
  await finish(registry);
});

test("a phone shows one column and opens the navigation", async ({ registry }) => {
  const { page } = registry;
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(`/${interfaceLink(INTERFACE)}`);
  await expect(registry.main.getByRole("heading", { level: 1 })).toBeVisible();

  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth
  );
  expect(overflow, "the page scrolls sideways").toBeLessThanOrEqual(0);

  await page.getByRole("button", { name: "Expand sidebar" }).click();
  await expect(
    page.getByRole("searchbox", { name: "Search interfaces and implementations" })
  ).toBeVisible();
  await finish(registry);
});

for (const mode of ["light", "dark"] as const) {
  test(`the page renders in ${mode} mode`, async ({ registry }, testInfo) => {
    await registry.page.emulateMedia({ colorScheme: mode });
    await registry.open(interfaceLink(INTERFACE));

    await expect(registry.page.locator("html")).toHaveAttribute("data-mode", mode);
    const path = testInfo.outputPath(`${mode}.png`);
    await registry.page.screenshot({ path, fullPage: true });
    await testInfo.attach(mode, { path, contentType: "image/png" });
    await finish(registry);
  });
}
