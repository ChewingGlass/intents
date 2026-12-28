import { beforeEach, describe, expect, it } from "vitest";
import type { PlanMember } from "#/chain";
import type { CommandContext } from "#/context";
import { prepare } from "#/fill/prepare";
import { quotesOf } from "#/fill/quote-reads";
import type { CommandService } from "#/fill/service";
import { parse } from "#/parse";
import { checked } from "#/problems";
import { hintAt } from "#/suggest";
import { definition, IMPLEMENTATION_DOCUMENTS, testContext } from "#/test/definitions";
import { resetService, testCommandService } from "#/test/service";
import { BOB, SOL, testWallet, USDC_MINT, VAULT } from "#/test/wallet";
import { wordsOf } from "#/words";

const KAMINO_DEPOSIT = "chewing.glass/kamino.lend.vault.deposit";
const FROM_SWAP = { from: { intent: 0, output: "received" } };
const EMPTY = { amount: 0, units: "0" };

const swapTo = (buy: string, minOut: string): PlanMember => ({
  definition: definition("chewing.glass/token.swap"),
  inputs: { owner: VAULT, sell: buy === SOL.mint ? USDC_MINT : SOL.mint, buy, minOut },
});
const chainedAfter = (step: PlanMember, wallet = {}): CommandContext => ({
  ...testContext(wallet),
  earlier: [step],
});
const read = (text: string, context: CommandContext) => parse(wordsOf(text), context);
const problemsOf = (text: string, context: CommandContext) =>
  checked(read(text, context), context).problems;

// Kamino Lend's `applies` reads the reserve, which the test service cannot.
beforeEach(() =>
  resetService(
    IMPLEMENTATION_DOCUMENTS.map((document) =>
      document.id === KAMINO_DEPOSIT
        ? { ...document, applies: (document.applies ?? []).filter((check) => "value" in check) }
        : document
    )
  )
);

describe("a command that reads an earlier intent", () => {
  it("offers what the earlier swap buys as the first row of the amount", () => {
    const [row] = hintAt("stake ", 6, chainedAfter(swapTo(SOL.mint, "1000000000"))).items;

    expect(row).toMatchObject({
      label: "all SOL from step 1",
      detail: "what step 1 adds, known only when it runs",
      word: "received",
    });
  });

  it("offers nothing without an earlier intent, or inside a proposal", () => {
    const step = swapTo(SOL.mint, "1000000000");
    const labels = (text: string, context: CommandContext) =>
      hintAt(text, text.length, context).items.map((item) => item.label);

    expect(labels("stake ", testContext())).not.toContain("all SOL from step 1");
    expect(labels("propose transaction stake ", chainedAfter(step))).not.toContain(
      "all SOL from step 1"
    );
  });

  it("refuses the output for an amount of another mint", () => {
    const context = chainedAfter(swapTo(USDC_MINT, "5"));

    expect(problemsOf("send received usdc to bob", context)).toEqual({});
    expect(problemsOf("send received sol to bob", context)).toHaveProperty("amount");
    expect(problemsOf("stake received", context)).toHaveProperty("amount");
    expect(problemsOf("send received sol to bob", context).amount).toBe(
      "step 1 gives USDC, not SOL"
    );
  });

  it("names an output of several words by its words", async () => {
    const context = chainedAfter({
      definition: definition("chewing.glass/vault.deposit"),
      inputs: { owner: VAULT, asset: SOL.mint, amount: "5", minShares: "4" },
      measuredMints: [{ output: "sharesMinted", mint: USDC_MINT }],
    });
    const [row] = hintAt("send ", 5, context).items;
    const text = "send shares minted usdc to bob";

    expect(row).toMatchObject({ label: "all USDC from step 1", word: "shares minted" });
    expect(problemsOf(text, context)).toEqual({});
    expect(problemsOf("send shares minted sol to bob", context).amount).toBe(
      "step 1 gives USDC, not SOL"
    );
    expect(await prepare(read(text, context), context, testCommandService, VAULT)).toMatchObject({
      prepared: { intent: { inputs: { amount: { from: { intent: 0, output: "sharesMinted" } } } } },
    });
  });

  it("states only the mint's own problem while the mint names no token", () => {
    const context = chainedAfter(swapTo(USDC_MINT, "5"));

    expect(Object.keys(problemsOf("send received us to bob", context))).toEqual(["mint"]);
  });

  it("offers the mint that the earlier step gives first", () => {
    const context = chainedAfter(swapTo(USDC_MINT, "5"));
    const text = "send received ";

    expect(hintAt(text, text.length, context).items.map((item) => item.label)).toEqual([
      "USDC",
      "SOL",
      "GLAS",
    ]);
  });

  it("gives the outputs of two earlier steps two rows, and only in the amount", () => {
    const context = {
      ...testContext(),
      earlier: [swapTo(USDC_MINT, "5"), swapTo(SOL.mint, "1000000000")],
    };
    const itemsOf = (text: string) => hintAt(text, text.length, context).items;
    const rows = itemsOf("send ");

    expect(rows.map((row) => row.label)).toEqual(["all USDC from step 1", "all SOL from step 2"]);
    expect(new Set(rows.map((row) => row.id)).size).toBe(2);
    for (const later of ["send received usdc to ", "send received usdc to bob "])
      expect(itemsOf(later).filter((row) => row.label.includes("from step"))).toEqual([]);
  });

  it("offers no `all` of a token that only the earlier intent adds", () => {
    const [sol, usdc] = testWallet().holdings;
    if (sol === undefined || usdc === undefined) throw new Error("the wallet holds both");
    const context = chainedAfter(swapTo(USDC_MINT, "5"), {
      holdings: [sol, { ...usdc, ...EMPTY }],
    });
    const { items } = hintAt("send usdc to bob ", 5, context);

    expect(items.map((item) => item.label)).not.toContain("all");
    expect(problemsOf("send received usdc to bob", context)).toEqual({});
  });

  it("puts the reference in the intent, and asks the service with the minimum", async () => {
    const context = chainedAfter(swapTo(USDC_MINT, "5"));
    const asked: unknown[] = [];
    const service: CommandService = {
      ...testCommandService,
      matches: (...args) => {
        asked.push(args[2].inputs.amount);
        return testCommandService.matches(...args);
      },
    };
    const command = read("send received usdc to bob", context);
    const result = await prepare(command, context, service, VAULT);

    expect(result).toMatchObject({
      kind: "ready",
      prepared: { intent: { inputs: { mint: USDC_MINT, to: BOB, amount: FROM_SWAP } } },
    });
    expect(asked).toEqual(["5"]);
  });

  it("quotes the later minimum from the earlier minimum", async () => {
    const context = chainedAfter(swapTo(USDC_MINT, "4000000"));
    const sent: unknown[] = [];
    const service: CommandService = {
      ...testCommandService,
      read: (body) => {
        sent.push(body.inputs.amount);
        return Promise.reject(new Error("the test reads no chain"));
      },
    };
    const command = read("deposit received usdc into kamino lend usdc", context);

    await quotesOf(command, context, service, VAULT);
    expect(sent).toEqual(["4000000"]);
  });
});
