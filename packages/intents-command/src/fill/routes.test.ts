import type { BatchedRead } from "@intents/client/service";
import { beforeEach, describe, expect, it } from "vitest";
import { VIA } from "#/model/grammar";
import type { Offered } from "#/model/offered";
import { parse } from "#/parse";
import {
  testContext as baseContext,
  SWAP_1X_IMPLEMENTATION_DOCUMENTS as IMPLEMENTATION_DOCUMENTS,
  SWAP_1X_OFFERED as OFFERED,
} from "#/test/definitions";
import {
  resetService,
  serviceState,
  type TestImplementation,
  testCommandService,
} from "#/test/service";
import { VAULT } from "#/test/wallet";
import { wordsOf } from "#/words";
import { fitPlacement, routeBase, routeOptionPlacement } from "./fit";
import { quotesOf } from "./quote-reads";
import { routesOf } from "./routes";

// biome-ignore lint/security/noSecrets: a public devnet address.
const DEV_USDC_POOL = "3KBZiL2g8C7tiJ32hTv5v3KM7aK9htpqTw4cTXz1HvPt";
// biome-ignore lint/security/noSecrets: a public devnet address.
const USDC_POOL = "75cFnbvdn4ZXf5SoY4JMrY2PvWgb1FrxqGLw8NtaHwpE";
const SWAP = "chewing.glass/token.swap";

/// A swap of `token.swap` 1.3.0, whose interface states the pool.
const testContext = () => baseContext({}, { kind: "wallet" }, new Map(), [], OFFERED);

/// An implementation of the swap that needs no pool, with its own quote.
function poolless(
  name: string,
  recipe: TestImplementation["recipe"] = "program"
): TestImplementation {
  return {
    id: `chewing.glass/test.${name}`,
    version: "1.0.0",
    implements: `${SWAP}@^1.3`,
    applies: [{ value: "{inputs.pool}", present: false }],
    reads: { quote: `chewing.glass/test.${name}.quote@^1` },
    recipe,
  };
}

const quoteOf = (read: BatchedRead) => `${read.implementation ?? ""} ${String(read.inputs.pool)}`;

/// The service answers each quote with the `minOut` that `amounts` names for its implementation or pool.
function quoting(amounts: Record<string, string>) {
  serviceState.answers = (read) => Object.keys(amounts).some((key) => quoteOf(read).includes(key));
  serviceState.minOut = (read) =>
    Object.entries(amounts).find(([key]) => quoteOf(read).includes(key))?.[1] ?? "0";
}

/// The offered swap with `minOut` ranked, as `token.swap` 2.0.0 declares it.
function rankedSwap(rank: "higher" | "lower" | null): Offered {
  const swap = OFFERED.definitions.get(SWAP);
  if (swap === undefined) throw new Error("no swap");

  const inputs = swap.inputs.map((input) =>
    input.name === "minOut" && rank !== null ? { ...input, rank } : input
  );
  return {
    ...OFFERED,
    definitions: new Map([...OFFERED.definitions, [SWAP, { ...swap, inputs }]]),
  };
}

const rankedContext = (rank: "higher" | "lower" | null = "higher") =>
  baseContext({}, { kind: "wallet" }, new Map(), [], rankedSwap(rank));

async function route(text: string, rank: "higher" | "lower" | null = "higher") {
  const context = rankedContext(rank);
  return routesOf(parse(wordsOf(text), context), {
    context,
    service: testCommandService,
    feePayer: VAULT,
  });
}

beforeEach(() => resetService(IMPLEMENTATION_DOCUMENTS));

describe("route selection", () => {
  it("writes the pool whose quote gives the most", async () => {
    quoting({ [DEV_USDC_POOL]: "900", [USDC_POOL]: "1000" });
    const fit = await route("swap 1 usdc for sol");
    expect(fit).toMatchObject({
      kind: "route",
      values: { pool: "Orca SOL/USDC" },
      bound: "minOut",
      rule: "Ranked by the highest min out.",
    });
    if (fit.kind !== "route") throw new Error("no route");
    expect(fit.options.map((option) => [option.values, option.quote])).toEqual([
      [{ pool: "Orca SOL/USDC" }, "0.001"],
      [{ pool: "Orca SOL/devUSDC" }, "0.0009"],
    ]);
    expect(fit.options[0]?.quotedBy).toBe(
      "quoted by orca whirlpools, pool Orca SOL/USDC (75cF…HwpE), 1% slippage"
    );

    quoting({ [DEV_USDC_POOL]: "1100", [USDC_POOL]: "1000" });
    expect(await route("swap 1 usdc for sol")).toMatchObject({
      values: { pool: "Orca SOL/devUSDC" },
    });
  });

  it("writes a quote of base units alone as an amount of its mint", async () => {
    quoting({ [USDC_POOL]: "1000" });
    serviceState.outputs = () => ({ minOut: "1066800" });

    const fit = await route("swap 1 usdc for sol");
    expect(fit.kind === "route" && fit.options.map((option) => option.quote)).toEqual([
      "0.0010668",
    ]);
  });

  it("skips a pool whose quote fails", async () => {
    quoting({ [USDC_POOL]: "1000" });

    const fit = await route("swap 1 usdc for sol");
    expect(fit).toMatchObject({ values: { pool: "Orca SOL/USDC" } });
    expect(fit.kind === "route" && fit.options.length).toBe(1);
  });

  it("names the implementation with via when several apply", async () => {
    resetService([...IMPLEMENTATION_DOCUMENTS, poolless("cheap"), poolless("deep")]);
    quoting({ "test.cheap": "900", "test.deep": "1000" });

    expect(await route("swap 1 usdc for sol")).toMatchObject({
      kind: "route",
      values: { [VIA]: "test-deep" },
    });
  });

  it("picks a tier 2 route only past the margin, and never a signed transaction", async () => {
    const aggregator = poolless("aggregator", "remote");
    resetService([...IMPLEMENTATION_DOCUMENTS, poolless("onchain"), aggregator]);

    quoting({ "test.onchain": "100000", "test.aggregator": "100050" });
    expect(await route("swap 1 usdc for sol")).toMatchObject({ values: { [VIA]: "test-onchain" } });

    quoting({ "test.onchain": "100000", "test.aggregator": "100200" });
    expect(await route("swap 1 usdc for sol")).toMatchObject({
      values: { [VIA]: "test-aggregator" },
    });

    resetService([
      ...IMPLEMENTATION_DOCUMENTS,
      poolless("onchain"),
      poolless("signed", "remote transaction"),
    ]);
    quoting({ "test.onchain": "100000", "test.signed": "900000" });
    expect(await route("swap 1 usdc for sol")).toMatchObject({ values: { [VIA]: "test-onchain" } });
  });

  it("finds no route when no quote answers, and names the open pool", async () => {
    const context = testContext();
    const parsed = parse(wordsOf("swap 1 usdc for sol"), context);
    const quotes = await quotesOf(parsed, context, testCommandService, VAULT);

    expect(await route("swap 1 usdc for sol")).toEqual({ kind: "none" });
    expect(quotes.inputs.get("minOut")).toMatchObject({
      kind: "unrouted",
      key: "pool",
      message:
        "No implementation applies without a pool, and no listed pool fits these values. Enter a pool address.",
    });
  });
  it("writes another route of the list with its quote, and keeps the list for the routed command", async () => {
    quoting({ [DEV_USDC_POOL]: "900", [USDC_POOL]: "1000" });
    const context = rankedContext();
    const typed = parse(wordsOf("swap 1 usdc for sol"), context);
    const fit = await routesOf(typed, { context, service: testCommandService, feePayer: VAULT });
    if (fit.kind !== "route") throw new Error("no route");

    const best = fitPlacement(typed, fit, context)?.text ?? "";
    const other = fit.options[1];
    if (other === undefined) throw new Error("one route");
    const routed = parse(wordsOf(best), context);
    const switched = routeOptionPlacement(routed, fit, other, context)?.text ?? "";

    expect(best).toBe("swap 1 usdc for sol pool orca sol/usdc ");
    expect(switched).toBe("swap 1 usdc for sol pool orca sol/devusdc min out 0.0009");
    expect(routeBase(parse(wordsOf(switched), context), fit)).toBe(routeBase(typed, fit));
    expect(routeBase(parse(wordsOf("swap 2 usdc for sol"), context), fit)).not.toBe(
      routeBase(typed, fit)
    );
  });

  it("ranks the least first when the interface ranks the bound lower", async () => {
    quoting({ [DEV_USDC_POOL]: "900", [USDC_POOL]: "1000" });

    expect(await route("swap 1 usdc for sol", "lower")).toMatchObject({
      values: { pool: "Orca SOL/devUSDC" },
      rule: "Ranked by the lowest min out.",
    });
  });

  it("writes no route when the interface ranks no bound, and offers each quote", async () => {
    quoting({ [DEV_USDC_POOL]: "900", [USDC_POOL]: "1000" });
    const context = rankedContext(null);
    const parsed = parse(wordsOf("swap 1 usdc for sol"), context);
    const fit = await route("swap 1 usdc for sol", null);
    if (fit.kind !== "route") throw new Error("no route");

    expect(fit.rule).toBeNull();
    expect(fit.values).toEqual({});
    expect(fit.options.map((option) => option.quote)).toEqual(["0.0009", "0.001"]);
    expect(fitPlacement(parsed, fit, context)?.text).toBe("swap 1 usdc for sol via ");
  });

  it("writes the one route that quotes, with no rank", async () => {
    quoting({ [USDC_POOL]: "1000" });

    expect(await route("swap 1 usdc for sol", null)).toMatchObject({
      values: { pool: "Orca SOL/USDC" },
      rule: "One route quotes.",
    });
  });
});
