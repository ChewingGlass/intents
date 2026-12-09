import type { BatchedRead } from "@sdp/intents-client/service";
import { beforeEach, describe, expect, it } from "vitest";
import { acceptedRow } from "#/accept";
import type { CommandContext } from "#/context";
import { FIRST, tabInsert } from "#/highlight";
import { NO_LOOKUPS } from "#/lookups";
import { parse } from "#/parse";
import { checked } from "#/problems";
import { hintAt } from "#/suggest";
import { IMPLEMENTATION_DOCUMENTS, testContext } from "#/test/definitions";
import { resetService, testCommandService } from "#/test/service";
import { testWallet, USDC_MINT, VAULT } from "#/test/wallet";
import { wordsOf } from "#/words";
import { lookupsOf, lookupsWanted } from "./lookup-reads";
import { prepare } from "./prepare";
import { quotesOf, quotesWanted } from "./quote-reads";
import type { CommandService } from "./service";

// biome-ignore lint/security/noSecrets: a public devnet address.
const KAMINO_USDC = "HRwMj8uuoGVWCanKzKvpTWN5ZvXjtjKGxcFbn2qTPKMW";
// biome-ignore lint/security/noSecrets: a public devnet address.
const SHARE_MINT = "6FY2rwh5wWrtSveAG9t9ANc2YsrChNasVSEpMQubJcXd";
const SOL = "11111111111111111111111111111111";
const WITHDRAW = "withdraw all shares from kamino lend usdc";

const shareHolding = {
  mint: SHARE_MINT,
  symbol: "kUSDC",
  name: "Kamino USDC shares",
  decimals: 6,
  amount: 5,
  units: "5000000",
};

const amount = (units: string, mint: string) => ({
  amount: units,
  decimals: 6,
  uiAmountString: (Number(units) / 1e6).toString(),
  mint,
});

/// The service answers the position read with the held shares of `asset`, and the quote with 5.1.
function answering(sent: BatchedRead[], asset = USDC_MINT): CommandService {
  return {
    ...testCommandService,
    read: async (read) => {
      sent.push(read);
      const outputs = read.interface.startsWith("chewing.glass/vault.position")
        ? { shares: amount("5000000", SHARE_MINT), shareMint: SHARE_MINT, asset }
        : { minAmount: amount("5100000", USDC_MINT) };
      return {
        interface: read.interface,
        implementation: read.implementation ?? "",
        recipe: "read",
        outputs,
        rawOutputs: "",
        message: "",
        display: "",
      };
    },
  };
}

const failing: CommandService = {
  ...testCommandService,
  read: () => Promise.reject(new Error("the reserve is stale")),
};

const read = (text: string, context: CommandContext) => parse(wordsOf(text), context);

function holdingShares(): CommandContext {
  return testContext({ holdings: [...testWallet().holdings, shareHolding] });
}

async function lookedUp(text: string, service: CommandService): Promise<CommandContext> {
  const context = holdingShares();
  const lookups = await lookupsOf(read(text, context), context, service, VAULT);
  return { ...context, lookups };
}

async function quoted(text: string, service: CommandService): Promise<CommandContext> {
  const context = await lookedUp(text, service);
  const quotes = await quotesOf(read(text, context), context, service, VAULT);
  return { ...context, quotes };
}

/// The command after Tab with the first row preselected, as the bar writes it.
function tabbed(text: string, context: CommandContext): string {
  const hint = hintAt(text, text.length, context);
  const insert = tabInsert({ hint, highlight: FIRST, listShown: true }) ?? "";
  return acceptedRow(text, hint, insert, context).placement.text;
}

// Kamino Lend's `applies` reads the reserve, which the test service cannot. The checks on inputs stay.
beforeEach(() =>
  resetService(
    IMPLEMENTATION_DOCUMENTS.map((document) =>
      document.id.startsWith("chewing.glass/kamino.lend.vault.")
        ? { ...document, applies: (document.applies ?? []).filter((check) => "value" in check) }
        : document
    )
  )
);

describe("lookups of a withdrawal", () => {
  it("asks for no asset, and counts all shares once the position read answers", async () => {
    const context = holdingShares();
    const parsed = read(WITHDRAW, context);
    const slots = parsed.action?.phrase.steps.flatMap((step) =>
      step.kind === "slot" ? [step.key] : []
    );

    expect(slots).toEqual(["shares", "vault"]);
    expect(checked(parsed, context)).toEqual({
      problems: { shares: "all waits for the position read" },
      missing: ["minAmount"],
    });
    expect(lookupsWanted(parsed, context)).toBe(true);
    expect(quotesWanted(parsed, context)).toBe(false);

    const found = await lookedUp(WITHDRAW, answering([]));
    expect(checked(read(WITHDRAW, found), found)).toEqual({ problems: {}, missing: ["minAmount"] });
    expect(quotesWanted(read(WITHDRAW, found), found)).toBe(true);
  });

  it("reads the quote for the held shares in the asset that the position read found", async () => {
    const sent: BatchedRead[] = [];
    const context = await quoted(WITHDRAW, answering(sent));

    expect(sent.at(-1)).toEqual({
      interface: "chewing.glass/vault.withdraw.quote@^1",
      implementation: "chewing.glass/kamino.lend.vault.withdraw.quote@^1.1.2",
      inputs: { vault: KAMINO_USDC, asset: USDC_MINT, shares: "5000000", slippageBps: 100 },
    });
    expect(context.quotes.inputs.get("minAmount")).toMatchObject({ kind: "quoted", text: "5.1" });
    expect(tabbed(`${WITHDRAW} `, context)).toBe(`${WITHDRAW} min amount 5.1 `);
  });

  it("prepares all held shares with the asset that the position read found", async () => {
    const context = await quoted(WITHDRAW, answering([]));
    const text = `${WITHDRAW} min amount 5.1`;

    await expect(
      prepare(read(text, context), context, answering([]), VAULT)
    ).resolves.toMatchObject({
      kind: "ready",
      prepared: {
        intent: {
          implementation: "chewing.glass/kamino.lend.vault.withdraw@1.3.3",
          inputs: { asset: USDC_MINT, shares: "5000000", minAmount: { decimal: "5.1" } },
        },
      },
    });
  });

  it("picks the SOL implementation when the position read finds SOL", async () => {
    const context = await lookedUp(WITHDRAW, answering([], SOL));
    const text = `${WITHDRAW} min amount 1`;

    await expect(
      prepare(read(text, context), context, answering([], SOL), VAULT)
    ).resolves.toMatchObject({
      kind: "ready",
      prepared: {
        intent: {
          implementation: "chewing.glass/kamino.lend.vault.withdraw.sol@1.4.3",
          inputs: { asset: SOL },
        },
      },
    });
  });

  it("takes all only for an amount that the person sends", async () => {
    const context = await lookedUp(WITHDRAW, answering([]));

    expect(checked(read(`${WITHDRAW} min amount all`, context), context).problems).toEqual({
      minAmount: "all is only for an amount that you send",
    });
  });

  it("shows a failed position read on the asset, which the person may then state", async () => {
    const context = await lookedUp(WITHDRAW, failing);
    const stated = "withdraw 1 shares from kamino lend usdc asset usdc";

    expect(checked(read(WITHDRAW, context), context).problems).toEqual({
      asset: "No lookup: The position read failed: the reserve is stale. Enter asset yourself",
      shares: "The position read failed: the reserve is stale",
    });
    expect(checked(read(stated, context), context).problems).toEqual({});
  });

  it("names the shares that the vault does not hold", async () => {
    const found = await lookedUp(WITHDRAW, answering([]));
    const context = { ...found, wallet: { ...found.wallet, holdings: testWallet().holdings } };

    expect(checked(read(WITHDRAW, context), context).problems.shares).toBe(
      "you hold no Kamino USDC shares"
    );
    const one = "withdraw 1 shares from kamino lend usdc";
    expect(checked(read(one, context), context).problems.shares).toBe(
      "you hold no Kamino USDC shares"
    );
  });

  it("keeps the lookups of other values out of date", async () => {
    const context = await lookedUp(WITHDRAW, answering([]));
    const other = "withdraw all shares from kamino lend sol";

    expect(context.lookups).not.toBe(NO_LOOKUPS);
    expect(checked(read(other, context), context).problems).toEqual({
      shares: "all waits for the position read",
    });
  });
});
