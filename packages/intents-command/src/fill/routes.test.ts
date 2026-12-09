import type { BatchedRead } from "@sdp/intents-client/service";
import { beforeEach, describe, expect, it } from "vitest";
import { VIA } from "#/model/grammar";
import { parse } from "#/parse";
import { IMPLEMENTATION_DOCUMENTS, testContext } from "#/test/definitions";
import {
  resetService,
  serviceState,
  type TestImplementation,
  testCommandService,
} from "#/test/service";
import { VAULT } from "#/test/wallet";
import { wordsOf } from "#/words";
import { quotesOf } from "./quote-reads";
import { routesOf } from "./routes";

// biome-ignore lint/security/noSecrets: a public devnet address.
const DEV_USDC_POOL = "3KBZiL2g8C7tiJ32hTv5v3KM7aK9htpqTw4cTXz1HvPt";
// biome-ignore lint/security/noSecrets: a public devnet address.
const USDC_POOL = "75cFnbvdn4ZXf5SoY4JMrY2PvWgb1FrxqGLw8NtaHwpE";
const SWAP = "chewing.glass/token.swap";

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

async function route(text: string) {
  const context = testContext();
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
    expect(await route("swap 1 usdc for sol")).toEqual({
      kind: "route",
      values: { pool: "Orca SOL/USDC" },
      routes: 2,
    });

    quoting({ [DEV_USDC_POOL]: "1100", [USDC_POOL]: "1000" });
    expect(await route("swap 1 usdc for sol")).toMatchObject({
      values: { pool: "Orca SOL/devUSDC" },
    });
  });

  it("skips a pool whose quote fails", async () => {
    quoting({ [USDC_POOL]: "1000" });

    expect(await route("swap 1 usdc for sol")).toMatchObject({
      values: { pool: "Orca SOL/USDC" },
      routes: 1,
    });
  });

  it("names the implementation with via when several apply", async () => {
    resetService([...IMPLEMENTATION_DOCUMENTS, poolless("cheap"), poolless("deep")]);
    quoting({ "test.cheap": "900", "test.deep": "1000" });

    expect(await route("swap 1 usdc for sol")).toEqual({
      kind: "route",
      values: { [VIA]: "test-deep" },
      routes: 2,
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
});
