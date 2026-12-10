import type { BatchedRead } from "@sdp/intents-client/service";
import { beforeEach, describe, expect, it } from "vitest";
import { acceptedRow } from "#/accept";
import type { CommandContext } from "#/context";
import { FIRST, tabInsert } from "#/highlight";
import { parse } from "#/parse";
import { checked } from "#/problems";
import { quoteLines } from "#/quote-lines";
import { NO_QUOTES, type Quotes } from "#/quotes";
import { hintAt } from "#/suggest";
import {
  testContext as baseContext,
  SWAP_1X_IMPLEMENTATION_DOCUMENTS as IMPLEMENTATION_DOCUMENTS,
  SWAP_1X_OFFERED,
} from "#/test/definitions";
import { resetService, serviceState, testCommandService } from "#/test/service";
import { USDC_MINT, VAULT } from "#/test/wallet";
import { wordsOf } from "#/words";
import { prepare } from "./prepare";
import { quotedFit, quotesOf, quotesWanted } from "./quote-reads";
import type { CommandService } from "./service";

// biome-ignore lint/security/noSecrets: a public devnet address.
const KAMINO_USDC = "HRwMj8uuoGVWCanKzKvpTWN5ZvXjtjKGxcFbn2qTPKMW";
// biome-ignore lint/security/noSecrets: a public devnet address.
const KAMINO_USDC_SHARES = "7D8C5pDFxug58L9zkwK7bCiDg4kD4AygzbcZUmf5usHS";
const DEPOSIT = "deposit 1 usdc into kamino lend usdc";
const SWAP = "swap 0.001 sol for devusdc pool orca sol/devusdc";
const POOLLESS_SWAP = "swap 1 usdc for sol";
// biome-ignore lint/security/noSecrets: a public devnet address.
const USDC_POOL = "75cFnbvdn4ZXf5SoY4JMrY2PvWgb1FrxqGLw8NtaHwpE";

/// The service answers the Kamino Lend quote with `minShares` and its share mint, and the swap quote
/// with `minOut`.
function quoting(minShares: string, sent: BatchedRead[] = []): CommandService {
  return {
    ...testCommandService,
    read: async (read) => {
      sent.push(read);
      const outputs = read.interface.startsWith("chewing.glass/vault.deposit.quote")
        ? { minShares, shareMint: KAMINO_USDC_SHARES }
        : { minOut: { amount: "1000", decimals: 6, uiAmountString: "0.001", mint: "x" } };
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

/// A swap of `token.swap` 1.3.0, whose interface states the pool.
const testContext = () => baseContext({}, { kind: "wallet" }, new Map(), [], SWAP_1X_OFFERED);

const read = (text: string, context: CommandContext) => parse(wordsOf(text), context);

async function quoted(text: string, service: CommandService) {
  const context = testContext();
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
      document.id === "chewing.glass/kamino.lend.vault.deposit"
        ? { ...document, applies: (document.applies ?? []).filter((check) => "value" in check) }
        : document
    )
  )
);

describe("quotes of stated bounds", () => {
  it("reads the quote that the implementation binds, with the amount in base units", async () => {
    const sent: BatchedRead[] = [];
    const context = await quoted(DEPOSIT, quoting("990000", sent));

    expect(sent).toEqual([
      {
        interface: "chewing.glass/vault.deposit.quote@^1",
        implementation: "chewing.glass/kamino.lend.vault.deposit.quote@^1.1.2",
        inputs: { vault: KAMINO_USDC, asset: USDC_MINT, amount: "1000000", slippageBps: 100 },
      },
    ]);
    expect(context.quotes.inputs.get("minShares")).toEqual({
      kind: "quoted",
      text: "0.99",
      decimals: 6,
      bound: "minimum",
      source: "quoted by kamino lend, vault Kamino Lend USDC (HRwM…PKMW), 1% slippage",
    });
  });

  it("offers the quote as the first row, and Tab writes it into the command", async () => {
    const context = await quoted(DEPOSIT, quoting("990000"));
    const hint = hintAt(`${DEPOSIT} `, DEPOSIT.length + 1, context);

    expect(hint.items[0]).toMatchObject({
      label: "min shares 0.99",
      detail: "quoted by kamino lend, vault Kamino Lend USDC (HRwM…PKMW), 1% slippage",
    });
    expect(tabbed(`${DEPOSIT} `, context)).toBe(`${DEPOSIT} min shares 0.99 `);
  });

  it("prepares the accepted minimum as the person's value, and reads no quote", async () => {
    const context = await quoted(DEPOSIT, quoting("990000"));
    const text = tabbed(`${DEPOSIT} `, context);
    const service: CommandService = {
      ...testCommandService,
      read: () => Promise.reject(new Error("the write must not read a quote")),
    };

    await expect(prepare(read(text, context), context, service, VAULT)).resolves.toMatchObject({
      kind: "ready",
      prepared: {
        intent: { inputs: { minShares: { decimal: "0.99" }, amount: { decimal: "1" } } },
      },
    });
  });

  it("offers the quote first whenever the caret is in the option's value", async () => {
    const context = await quoted(DEPOSIT, quoting("990000"));
    const open = `${DEPOSIT} min shares `;
    const typed = `${DEPOSIT} min shares 5`;
    const source = "quoted by kamino lend, vault Kamino Lend USDC (HRwM…PKMW), 1% slippage";

    expect(hintAt(open, open.length, context).items[0]).toMatchObject({ word: "0.99" });
    expect(hintAt(typed, typed.length, context).items[0]).toMatchObject({ word: "0.99" });
    expect(hintAt(typed, open.length, context).items[0]).toMatchObject({ detail: source });
    expect(tabbed(typed, context)).toBe(`${typed} `);
    expect(tabbed(`${DEPOSIT} min shares 0.9`, context)).toBe(`${DEPOSIT} min shares 0.99 `);
  });

  it("writes an amount's quote as a decimal of its mint", async () => {
    const context = await quoted(SWAP, quoting("0"));

    expect(context.quotes.inputs.get("minOut")).toEqual({
      kind: "quoted",
      text: "0.001",
      decimals: 6,
      bound: "minimum",
      source: "quoted by orca whirlpools, pool Orca SOL/devUSDC (3KBZ…HvPt), 1% slippage",
    });
    expect(tabbed(`${SWAP} `, context)).toBe(`${SWAP} min out 0.001 `);
  });

  it("names who quoted an accepted bound, and the quote beside a typed one", async () => {
    const context = await quoted(SWAP, quoting("0"));
    const source = "quoted by orca whirlpools, pool Orca SOL/devUSDC (3KBZ…HvPt), 1% slippage";

    expect(quoteLines(read(`${SWAP} min out 0.001`, context), context)).toEqual([
      `min out 0.001: ${source}`,
    ]);
    expect(quoteLines(read(`${SWAP} min out 0.0005`, context), context)).toEqual([
      `min out 0.0005: typed. The quote is 0.001, ${source}`,
    ]);
    expect(quoteLines(read(SWAP, context), context)).toEqual([]);
  });

  it("shows a failed quote as the input's problem", async () => {
    const context = await quoted(DEPOSIT, failing);

    expect(checked(read(DEPOSIT, context), context).problems).toEqual({
      minShares: "No quote: the quote read failed: the reserve is stale. Enter min shares yourself",
    });
    expect(checked(read(`${DEPOSIT} min shares 5`, context), context).problems).toEqual({});
  });

  it("keeps a stated minimum when the amount changes, and flags one above the new quote", async () => {
    const context = await quoted(DEPOSIT, quoting("990000"));
    const typed = "deposit 2 usdc into kamino lend usdc min shares 1.5";

    expect(checked(read(typed, context), context).problems).toEqual({});
    expect(
      checked(read("deposit 2 usdc into kamino lend usdc", context), context).problems
    ).toEqual({ minShares: "the quote is out of date. A new quote is loading" });
    expect(hintAt(`${typed} `, typed.length + 1, context).items[0]?.id).not.toBe("quote-minShares");

    const requoted = await quoted("deposit 2 usdc into kamino lend usdc", quoting("1400000"));
    expect(read(typed, requoted).values.minShares).toBe("1.5");
    expect(checked(read(typed, requoted), requoted).problems).toEqual({
      minShares: "above the quote of 1.4",
    });
  });

  it("reads quotes only once every other value is whole", () => {
    const context = { ...testContext(), quotes: NO_QUOTES };

    expect(quotesWanted(read(DEPOSIT, context), context)).toBe(true);
    expect(quotesWanted(read(`${DEPOSIT} min shares 5`, context), context)).toBe(true);
    expect(quotesWanted(read("deposit 1 usdc into", context), context)).toBe(false);
    expect(quotesWanted(read("send 1 sol to bob", context), context)).toBe(false);
  });

  it("states a failed match as the problem of each quoted input", async () => {
    resetService([]);
    const context = await quoted(DEPOSIT, quoting("990000"));
    const quotes: Quotes = context.quotes;

    expect(quotes.inputs.get("minShares")).toMatchObject({ kind: "failed" });
  });

  it("fits the pool when no implementation applies without one, and names it", async () => {
    serviceState.answers = (sent) => sent.inputs.pool === USDC_POOL;
    const context = await quoted(POOLLESS_SWAP, testCommandService);
    const parsed = read(POOLLESS_SWAP, context);

    expect(quotedFit(parsed, context.quotes)).toMatchObject({
      kind: "route",
      values: { pool: "Orca SOL/USDC" },
    });
    expect(checked(parsed, context).problems).toEqual({
      pool: "The route pool Orca SOL/USDC fits these values. Pick it.",
    });
  });

  it("says that no listed pool fits, in place of each refusal", async () => {
    const context = await quoted(POOLLESS_SWAP, testCommandService);
    const parsed = read(POOLLESS_SWAP, context);

    expect(quotedFit(parsed, context.quotes)).toEqual({ kind: "none" });
    expect(checked(parsed, context).problems).toEqual({
      pool: "No implementation applies without a pool, and no listed pool fits these values. Enter a pool address.",
    });
    expect(quotedFit(read(`${POOLLESS_SWAP} pool orca sol/usdc`, context), context.quotes)).toBe(
      undefined
    );
  });
});

describe("quotes of a bound whose mint the quote reports", () => {
  // biome-ignore lint/security/noSecrets: the public JitoSOL mint.
  const JITO_SOL = "J1toso1uCk3RLmjorhTtrVwY9HJ7X8V9yYac6Y7kGCPn";
  const STAKE = "liquid stake 0.00001 in jito";
  const reporting: CommandService = {
    ...testCommandService,
    read: async (read) => ({
      interface: read.interface,
      implementation: read.implementation ?? "",
      recipe: "read",
      outputs: { minOut: "9653", liquidMint: JITO_SOL },
      rawOutputs: "",
      message: "",
      display: "",
    }),
  };

  it("takes the bound as a decimal of the pool's mint", async () => {
    resetService(
      IMPLEMENTATION_DOCUMENTS.map((document) =>
        document.id.startsWith("chewing.glass/splStakePool.liquid")
          ? { ...document, applies: [] }
          : document
      )
    );
    const context = testContext();
    const parsed = read(STAKE, context);
    const option = parsed.action?.phrase.options.find((one) => one.slot.key === "minOut");
    expect(option?.slot.type.kind).toBe("amount");

    const quotes = await quotesOf(parsed, context, reporting, VAULT);
    expect(quotes.inputs.get("minOut")).toMatchObject({ kind: "quoted", text: "0.009653" });
  });
});
