import type { BatchedRead } from "@intents/client/service";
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
  definition,
  SWAP_1X_IMPLEMENTATION_DOCUMENTS as IMPLEMENTATION_DOCUMENTS,
  OFFERED,
  SWAP_1X_OFFERED,
} from "#/test/definitions";
import { resetService, serviceState, testCommandService } from "#/test/service";
import { BOB, SOL, testWallet, USDC_MINT, VAULT, VOTE } from "#/test/wallet";
import { wordsOf } from "#/words";
import { pendingInputs } from "./pending-inputs";
import { prepare } from "./prepare";
import { quotedFit, quotesOf, quotesWanted } from "./quote-reads";
import type { CommandService } from "./service";

// biome-ignore lint/security/noSecrets: a public devnet address.
const KAMINO_USDC = "HRwMj8uuoGVWCanKzKvpTWN5ZvXjtjKGxcFbn2qTPKMW";
// biome-ignore lint/security/noSecrets: a public devnet address.
const KAMINO_USDC_SHARES = "7D8C5pDFxug58L9zkwK7bCiDg4kD4AygzbcZUmf5usHS";
const DEPOSIT = "deposit 1 usdc into kamino lend usdc";
const PROPOSE_DEPOSIT = `propose transaction ${DEPOSIT}`;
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

function multisigContext(vault: string): CommandContext {
  return baseContext(
    {
      multisigs: [
        {
          name: "team",
          address: VOTE,
          vault,
          threshold: 1,
          proposals: [],
          holdings: testWallet().holdings,
        },
      ],
    },
    { kind: "multisig", name: "team" },
    new Map(),
    [],
    SWAP_1X_OFFERED
  );
}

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
        : document.id === "chewing.glass/squads.v4.propose"
          ? { ...document, applies: [] }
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

  it("quotes the multisig vault and inserts minimum shares into the proposed transaction", async () => {
    const scoped = multisigContext(BOB);
    const parsed = read(PROPOSE_DEPOSIT, scoped);
    const calls: unknown[] = [];
    const service = quoting("990000");
    const quotes = await quotesOf(
      parsed,
      scoped,
      {
        ...service,
        matches: (...args) => {
          calls.push(args[2]);
          return service.matches(...args);
        },
      },
      VAULT
    );
    const context = { ...scoped, quotes };
    const text = tabbed(`${PROPOSE_DEPOSIT} `, context);

    expect(quotesWanted(parsed, scoped)).toBe(true);
    expect(calls).toContainEqual(
      expect.objectContaining({
        inputs: expect.objectContaining({ owner: BOB }),
        payers: { fee: BOB },
      })
    );
    expect(text).toBe(`${PROPOSE_DEPOSIT} min shares 0.99 `);
    expect(quoteLines(read(text, context), context)).toEqual([
      "min shares 0.99: quoted by kamino lend, vault Kamino Lend USDC (HRwM…PKMW), 1% slippage",
    ]);
    expect(tabbed(`${PROPOSE_DEPOSIT.replace("deposit 1", "deposit 2")} `, context)).not.toContain(
      "0.99"
    );
    expect(tabbed(`${PROPOSE_DEPOSIT} `, { ...multisigContext(VAULT), quotes })).not.toContain(
      "0.99"
    );
  });

  it("resolves the typed minimum with the recipe and sends exact units to proposal planning", async () => {
    const context = multisigContext(BOB);
    const resolver: CommandService["resolveIntentAmounts"] = async (intent, payer) => {
      expect(payer).toBe(BOB);
      expect(intent).toMatchObject({
        implementation: "chewing.glass/kamino.lend.vault.deposit@1.3.3",
        inputs: { owner: BOB, amount: "1000000", minShares: { decimal: "0.95" } },
      });
      return { ...intent.inputs, minShares: "950000" };
    };
    const service: CommandService = {
      ...testCommandService,
      resolveIntentAmounts: resolver,
      read: async (body) => {
        expect(body.interface).toContain("multisig");
        return {
          interface: body.interface,
          implementation: body.implementation ?? "",
          recipe: "read",
          outputs: { transactionIndex: "42" },
          rawOutputs: "",
          message: "",
          display: "",
        };
      },
      proposalRent: async (_, intent) => {
        expect(intent.inputs.minShares).toBe("950000");
        return "0";
      },
    };
    const parsed = read(`${PROPOSE_DEPOSIT} min shares 0.95`, context);

    await expect(prepare(parsed, context, service, VAULT)).resolves.toMatchObject({
      kind: "ready",
      prepared: { intent: { inputs: { transaction: { inputs: { minShares: "950000" } } } } },
    });
    await expect(
      prepare(
        parsed,
        context,
        {
          ...service,
          resolveIntentAmounts: () => Promise.reject(new Error("mint unavailable")),
        },
        VAULT
      )
    ).resolves.toMatchObject({ kind: "problem", key: "transaction/minShares" });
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
    expect(tabbed(`${DEPOSIT} min shares 0.9`, context)).toBe(`${DEPOSIT} min shares 0.9 `);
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

  it("marks a quoted input as pending until its read answers", async () => {
    const waiting = { ...testContext(), quotes: NO_QUOTES };
    const pending = pendingInputs(read(SWAP, waiting), waiting);

    expect(pending).toEqual([{ key: "minOut", label: "min out", note: "getting a quote…" }]);
    expect(pendingInputs(read(`${SWAP} min out 5`, waiting), waiting)).toEqual([]);
    expect(pendingInputs(read("swap 0.001 sol for", waiting), waiting)).toEqual([]);

    const answered = await quoted(SWAP, quoting("990000"));
    expect(pendingInputs(read(SWAP, answered), answered)).toEqual([]);

    const failed = await quoted(SWAP, failing);
    expect(pendingInputs(read(SWAP, failed), failed)).toEqual([]);

    const outdated = { ...answered, quotes: { ...answered.quotes, command: "another command" } };
    expect(pendingInputs(read(SWAP, outdated), outdated)).toEqual(pending);
  });

  describe("the pending row of the suggestion list", () => {
    const options = `${SWAP} `;
    const hintOf = (context: CommandContext) => hintAt(options, options.length, context);

    it("shows a quoted input that waits, apart from the rows that a key picks", () => {
      const waiting = { ...testContext(), quotes: NO_QUOTES };
      const hint = hintOf(waiting);

      expect(hint.pending).toEqual([{ key: "minOut", label: "min out", note: "getting a quote…" }]);
      expect(hint.items.map((item) => item.id)).not.toContain("pending-minOut");
      expect(hint.items[0]?.id).toBe("option-minOut");
      expect(hint.tab).toBeNull();
    });

    it("shows it in the value of the option as well", () => {
      const waiting = { ...testContext(), quotes: NO_QUOTES };
      const text = `${SWAP} min out `;

      expect(hintAt(text, text.length, waiting).pending.map((input) => input.label)).toEqual([
        "min out",
      ]);
    });

    it("shows only the inputs that the typed words start", () => {
      const waiting = { ...testContext(), quotes: NO_QUOTES };

      expect(hintAt(`${options}sl`, options.length + 2, waiting).pending).toEqual([]);
      expect(hintAt(`${options}mi`, options.length + 2, waiting).pending).toHaveLength(1);
    });

    it("gives way to the quoted row once the read answers", async () => {
      const answered = await quoted(SWAP, quoting("990000"));
      const hint = hintOf(answered);

      expect(hint.pending).toEqual([]);
      expect(hint.items[0]?.id).toBe("quote-minOut");
    });

    it("goes when the read fails", async () => {
      const failed = await quoted(SWAP, failing);

      expect(hintOf(failed).pending).toEqual([]);
    });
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

describe("quotes of a coin that the command creates", () => {
  const LAUNCH = "launch token Rocket RKT with metadata https://a.co/r.json and buy for 0.01 sol";

  const minimum: CommandService = {
    ...testCommandService,
    read: async (read) => ({
      interface: read.interface,
      implementation: read.implementation ?? "",
      recipe: "read",
      outputs: { minTokens: "32563939980639" },
      rawOutputs: "",
      message: "",
      display: "",
    }),
    mintDecimals: async (mint) => {
      if (mint !== SOL.mint) throw new Error("the mint does not exist");
      return 9;
    },
    newKey: async () => ({ address: BOB, sign: async () => new Uint8Array(64) }),
  };

  it("takes the bound as a decimal of the decimals that the command states", async () => {
    resetService(
      IMPLEMENTATION_DOCUMENTS.filter((document) =>
        document.id.startsWith("chewing.glass/pumpFun.curve")
      ).map((document) => ({ ...document, applies: [] }))
    );
    const context = await quoted(LAUNCH, minimum);

    expect(context.quotes.inputs.get("minTokens")).toMatchObject({
      kind: "quoted",
      text: "32563939.980639",
      decimals: 6,
    });
  });
});

describe("quotes of a collect, whose quote reports the mints of its bounds", () => {
  // biome-ignore lint/security/noSecrets: a public devnet address.
  const POSITION = "G7atc7TrEqZ68zH9nka8WWmr3A8rVt6oXNYH86W42N7r";
  const COLLECT = `collect fees and rewards of ${POSITION}`;
  const SOL_MINT = "11111111111111111111111111111111";
  const collecting = (tokenB: string): CommandService => ({
    ...testCommandService,
    read: async (read) => ({
      interface: read.interface,
      implementation: read.implementation ?? "",
      recipe: "read",
      outputs: { tokenA: SOL_MINT, tokenB, minA: "1000000", minB: "20000", transactionIndex: "42" },
      rawOutputs: "",
      message: "",
      display: "",
    }),
  });
  const context = () => baseContext();

  it("states only the bounds, and reads each bound's mint from the quote", async () => {
    const parsed = read(COLLECT, context());
    const options = parsed.action?.phrase.options.map((option) => option.slot.key);
    expect(options).toEqual(expect.arrayContaining(["minA", "minB"]));
    expect(options).not.toEqual(expect.arrayContaining(["tokenA"]));
    expect(options).not.toEqual(expect.arrayContaining(["tokenB"]));

    const quotes = await quotesOf(parsed, context(), collecting(USDC_MINT), VAULT);
    expect(quotes.inputs.get("minA")).toMatchObject({ kind: "quoted", text: "0.001" });
    expect(quotes.inputs.get("minB")).toMatchObject({ kind: "quoted", text: "0.02" });
  });

  it("fills the mints from the quote, and leaves the stated bounds to the service", async () => {
    const text = `${COLLECT} min a 0.001 min b 0.02`;

    await expect(
      prepare(read(text, context()), context(), collecting(USDC_MINT), VAULT)
    ).resolves.toMatchObject({
      kind: "ready",
      prepared: {
        intent: {
          inputs: {
            tokenA: SOL_MINT,
            tokenB: USDC_MINT,
            minA: { decimal: "0.001" },
            minB: { decimal: "0.02" },
          },
        },
      },
    });
  });

  it("converts the bounds of a proposed collect with the mints that the quote reports", async () => {
    const team = {
      name: "team",
      address: BOB,
      vault: VAULT,
      threshold: 1,
      holdings: [],
      proposals: [],
    };
    const proposing = baseContext({ multisigs: [team] }, { kind: "multisig", name: "team" });
    const text = `propose transaction ${COLLECT} min a 0.001 min b 0.02`;

    // The Squads proposal's `applies` reads the multisig, which the test service cannot.
    resetService(
      IMPLEMENTATION_DOCUMENTS.map((document) =>
        document.id === "chewing.glass/squads.v4.propose" ? { ...document, applies: [] } : document
      )
    );
    await expect(
      prepare(read(text, proposing), proposing, collecting(USDC_MINT), VAULT)
    ).resolves.toMatchObject({
      kind: "ready",
      prepared: {
        intent: { inputs: { transaction: { inputs: { minA: "1000000", minB: "20000" } } } },
      },
    });
  });

  it("names a position that no list labels by its short address", async () => {
    const quotes = await quotesOf(
      read(COLLECT, context()),
      context(),
      collecting(USDC_MINT),
      VAULT
    );

    expect(quotes.inputs.get("minA")).toMatchObject({
      source: "quoted by orca whirlpools, position G7at…2N7r",
    });
  });
});

describe("quotes of a mint that the person states", () => {
  // biome-ignore lint/security/noSecrets: a public devnet address.
  const POSITION = "G7atc7TrEqZ68zH9nka8WWmr3A8rVt6oXNYH86W42N7r";
  // biome-ignore lint/security/noSecrets: a public devnet address.
  const UNLISTED_MINT = "Fq9Rx2bP4hTJw6Q8fb4ixtRYp4MMNBNbWFkTQLvhWd2u";
  const COLLECT = `collect fees and rewards of ${POSITION}`;
  const collect = definition("chewing.glass/liquidity.collect");
  /// The collect without the units of its bounds, so the person states each mint that the quote reports.
  const unitless = {
    ...collect,
    inputs: collect.inputs.map(({ display: _display, ...input }) => input),
  };
  const offered = {
    ...OFFERED,
    definitions: new Map([...OFFERED.definitions, [collect.id, unitless]]),
  };
  const context = () => baseContext({}, { kind: "wallet" }, new Map(), [], offered);
  const quoting = (tokenB: string): CommandService => ({
    ...testCommandService,
    read: async (read) => ({
      interface: read.interface,
      implementation: read.implementation ?? "",
      recipe: "read",
      outputs: { tokenA: USDC_MINT, tokenB, minA: "1000000", minB: "20000" },
      rawOutputs: "",
      message: "",
      display: "",
    }),
  });

  it("writes a quoted mint by the symbol that the slot reads", async () => {
    const quotes = await quotesOf(read(COLLECT, context()), context(), quoting(USDC_MINT), VAULT);

    expect(quotes.inputs.get("tokenA")).toMatchObject({ kind: "quoted", text: "USDC" });
  });

  it("shows a quoted mint that no choice names by its short address", async () => {
    const quotes = await quotesOf(
      read(COLLECT, context()),
      context(),
      quoting(UNLISTED_MINT),
      VAULT
    );
    const quoted = { ...context(), quotes };
    const hint = hintAt(`${COLLECT} token b `, `${COLLECT} token b `.length, quoted);

    expect(quotes.inputs.get("tokenB")).toMatchObject({ kind: "quoted", text: UNLISTED_MINT });
    expect(hint.items[0]).toMatchObject({ word: UNLISTED_MINT, label: "Fq9R…Wd2u" });
  });
});
