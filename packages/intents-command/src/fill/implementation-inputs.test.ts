import type {
  BatchedRead,
  ImplementationInput,
  InterfaceDefinition,
} from "@sdp/intents-client/service";
import { beforeEach, describe, expect, it } from "vitest";
import type { Offered, OfferedImplementation } from "#/model/offered";
import { parse } from "#/parse";
import { OFFERED, testContext } from "#/test/definitions";
import {
  resetService,
  serviceState,
  type TestImplementation,
  testCommandService,
} from "#/test/service";
import { VAULT } from "#/test/wallet";
import { wordsOf } from "#/words";
import { prepare } from "./prepare";
import { routesOf } from "./routes";

// biome-ignore lint/security/noSecrets: a public devnet address.
const USDC_POOL = "75cFnbvdn4ZXf5SoY4JMrY2PvWgb1FrxqGLw8NtaHwpE";
// biome-ignore lint/security/noSecrets: a public devnet address.
const SHALLOW_POOL = "5GPCnpWwoDayCP5FVCJT1cS7dePufC5FrjPTVvPoUYnm";
// biome-ignore lint/security/noSecrets: a public devnet address.
const RAYDIUM_POOL = "9thagCn6H4nCmrFanPLcxeNvaAUwM3iHn5w93kh7PBUB";
const SWAP = "chewing.glass/token.swap";
const QUOTE = "chewing.glass/token.swap.quote";
const ROUTE = "chewing.glass/token.swap.route";

/// `token.swap` 2.0.0: no pool, and `minOut` ranked higher.
function swapTwo(): InterfaceDefinition {
  const swap = OFFERED.definitions.get(SWAP);
  if (swap === undefined) throw new Error("no swap");

  const inputs = swap.inputs
    .filter((input) => input.name !== "pool")
    .map((input) => (input.name === "minOut" ? { ...input, rank: "higher" as const } : input));
  const reads = (swap.reads ?? []).map((read) => {
    const { pool: _, ...bound } = read.inputs;
    return { ...read, inputs: bound };
  });
  return { ...swap, version: "2.0.0", inputs, reads };
}

/// `token.swap.quote` 2.0.0: no pool.
function quoteTwo(): InterfaceDefinition {
  const quote = OFFERED.definitions.get(QUOTE);
  if (quote === undefined) throw new Error("no quote");

  return {
    ...quote,
    version: "2.0.0",
    inputs: quote.inputs.filter((input) => input.name !== "pool"),
  };
}

const ROUTE_INTERFACE: InterfaceDefinition = {
  id: ROUTE,
  version: "1.0.0",
  read: true,
  inputs: [
    { name: "sell", type: "mint" },
    { name: "buy", type: "mint" },
    { name: "amount", type: "u64", display: { amount: { mint: "{inputs.sell}" } } },
  ],
  outputs: [{ name: "pool", type: "address", labelKind: "pool" }],
  display: "Route a swap of {inputs.amount} {inputs.sell} for {inputs.buy}",
  postConditions: [],
};

const POOL_INPUT: ImplementationInput = {
  name: "pool",
  type: "address",
  optional: true,
  labelKind: "pool",
  from: "{reads.route.outputs.pool}",
};

/// A venue protocol: a swap that needs a pool, its own route read, and a quote over the pool.
function protocol(name: string): TestImplementation {
  return {
    id: `chewing.glass/test.${name}.swap`,
    version: "2.0.0",
    implements: `${SWAP}@^2`,
    applies: [{ value: "{inputs.pool}", present: true }],
    inputs: [POOL_INPUT],
    reads: {
      route: {
        implementation: `chewing.glass/test.${name}.route@^1`,
        inputs: { sell: "{inputs.sell}", buy: "{inputs.buy}", amount: "{inputs.amount}" },
      },
      quote: {
        implementation: `chewing.glass/test.${name}.quote@^1`,
        inputs: { pool: "{inputs.pool}" },
      },
    },
  };
}

const offeredWith = (names: string[]): Offered => {
  const swaps: OfferedImplementation[] = names.map((name) => ({
    id: `chewing.glass/test.${name}.swap`,
    version: "2.0.0",
    inputs: [POOL_INPUT],
  }));
  const routes = names.map((name) => ({
    id: `chewing.glass/test.${name}.route`,
    version: "1.0.0",
  }));
  return {
    ...OFFERED,
    definitions: new Map([
      ...OFFERED.definitions,
      [SWAP, swapTwo()],
      [QUOTE, quoteTwo()],
      [ROUTE, ROUTE_INTERFACE],
    ]),
    implementations: new Map([...OFFERED.implementations, [SWAP, swaps], [ROUTE, routes]]),
  };
};

/// Each protocol's route read discovers `routes[name]`. A quote over a pool gives `quotes[pool]`.
function serving(routes: Record<string, string>, quotes: Record<string, string>) {
  const isRoute = (read: BatchedRead) => read.interface.startsWith(ROUTE);
  const routed = (read: BatchedRead) =>
    Object.entries(routes).find(([name]) => read.implementation?.includes(`test.${name}.`))?.[1];

  serviceState.answers = (read) =>
    isRoute(read) ? routed(read) !== undefined : String(read.inputs.pool) in quotes;
  serviceState.minOut = (read) => quotes[String(read.inputs.pool)] ?? "0";
  serviceState.outputs = (read): Record<string, unknown> =>
    isRoute(read) ? { pool: routed(read) } : {};
}

function contextOf(names: string[]) {
  return testContext({}, { kind: "wallet" }, new Map(), [], offeredWith(names));
}

async function routed(text: string, names: string[]) {
  const context = contextOf(names);
  return routesOf(parse(wordsOf(text), context), {
    context,
    service: testCommandService,
    feePayer: VAULT,
  });
}

beforeEach(() => resetService([protocol("orca"), protocol("raydium")]));

describe("implementation inputs", () => {
  it("fills a pool from the implementation's route read, and passes it to its quote", async () => {
    serving({ orca: USDC_POOL }, { [USDC_POOL]: "1000" });
    const context = contextOf(["orca"]);
    const text = "swap 1 usdc for sol min out 0.0005";

    await expect(
      prepare(parse(wordsOf(text), context), context, testCommandService, VAULT)
    ).resolves.toMatchObject({
      kind: "ready",
      prepared: {
        intent: {
          implementation: "chewing.glass/test.orca.swap@2.0.0",
          inputs: { pool: USDC_POOL, minOut: { decimal: "0.0005" } },
        },
      },
    });
  });

  it("takes a typed pool over the route read", async () => {
    serving({ orca: SHALLOW_POOL }, { [USDC_POOL]: "1000", [SHALLOW_POOL]: "900" });
    const context = contextOf(["orca"]);
    const text = "swap 1 usdc for sol min out 0.0005 pool orca sol/usdc";

    await expect(
      prepare(parse(wordsOf(text), context), context, testCommandService, VAULT)
    ).resolves.toMatchObject({
      prepared: { intent: { inputs: { pool: USDC_POOL } } },
    });
  });

  it("keeps a listed pool over the one that the route read discovers", async () => {
    serving({ orca: SHALLOW_POOL }, { [USDC_POOL]: "1000", [SHALLOW_POOL]: "1100" });

    expect(await routed("swap 1 usdc for sol", ["orca"])).toMatchObject({
      kind: "route",
      values: { pool: "Orca SOL/USDC" },
    });
  });

  it("ranks a second protocol's own route with no wallet change", async () => {
    serving(
      { orca: SHALLOW_POOL, raydium: RAYDIUM_POOL },
      { [SHALLOW_POOL]: "900", [RAYDIUM_POOL]: "1200" }
    );
    const fit = await routed("swap 1 usdc for sol", ["orca", "raydium"]);
    if (fit.kind !== "route") throw new Error("no route");

    expect(fit.values).toEqual({ "@via": "test-raydium" });
    expect(fit.options.map((option) => [option.implementation, option.quote])).toEqual([
      ["test raydium", "0.0012"],
      ["test orca", "0.0009"],
    ]);
    expect(fit.options[0]?.quotedBy).toBe(
      `quoted by test raydium, pool ${RAYDIUM_POOL}, 1% slippage`
    );
  });
});
