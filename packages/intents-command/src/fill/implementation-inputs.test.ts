import type { BatchedRead } from "@sdp/intents-client/service";
import { beforeEach, describe, expect, it } from "vitest";
import type { Offered } from "#/model/offered";
import { parse } from "#/parse";
import { IMPLEMENTATION_DOCUMENTS, OFFERED, testContext } from "#/test/definitions";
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
const SECOND_POOL = "9thagCn6H4nCmrFanPLcxeNvaAUwM3iHn5w93kh7PBUB";
const SWAP = "chewing.glass/token.swap";
const ROUTE = "chewing.glass/token.swap.route";
const ORCA_ROUTE = "chewing.glass/orca.whirlpools.swap.route";
const SECOND_ROUTE = "chewing.glass/test.second.route";
const TO_SOL = "swap 1 usdc for sol";

/// The second protocol's pool has no label kind, so only its route read fills it.
const UNLISTED_POOL = {
  name: "pool",
  type: "address",
  optional: true,
  from: "{reads.route.outputs.pool}",
} as const;

/// A second venue protocol, in the shape of Orca's 2.0.0 swap: an own pool, its own route read,
/// and a quote over the pool. The wallet holds no code for it.
const SECOND: TestImplementation = {
  id: "chewing.glass/test.second.swap",
  version: "1.0.0",
  implements: `${SWAP}@^2`,
  applies: [{ value: "{inputs.pool}", present: true }],
  inputs: [UNLISTED_POOL],
  reads: {
    route: {
      implementation: `${SECOND_ROUTE}@^1`,
      inputs: { sell: "{inputs.sell}", buy: "{inputs.buy}", amount: "{inputs.amount}" },
    },
    quote: {
      implementation: "chewing.glass/test.second.quote@^1",
      inputs: { pool: "{inputs.pool}" },
    },
  },
};

/// The registry's offer, with the second protocol and its route read beside Orca's.
const WITH_SECOND: Offered = {
  ...OFFERED,
  implementations: new Map([
    ...OFFERED.implementations,
    [SWAP, [...(OFFERED.implementations.get(SWAP) ?? []), { ...SECOND, inputs: [UNLISTED_POOL] }]],
    [
      ROUTE,
      [...(OFFERED.implementations.get(ROUTE) ?? []), { id: SECOND_ROUTE, version: "1.0.0" }],
    ],
  ]),
};

/// Each route read discovers the pool of `routes` for its implementation. A quote over a pool gives
/// the `minOut` of `quotes`.
function serving(routes: Record<string, string>, quotes: Record<string, string>) {
  const isRoute = (read: BatchedRead) => read.interface.startsWith(ROUTE);
  const routed = (read: BatchedRead) =>
    Object.entries(routes).find(([id]) => read.implementation?.startsWith(id))?.[1];

  serviceState.answers = (read) =>
    isRoute(read) ? routed(read) !== undefined : String(read.inputs.pool) in quotes;
  serviceState.minOut = (read) => quotes[String(read.inputs.pool)] ?? "0";
  serviceState.outputs = (read): Record<string, unknown> =>
    isRoute(read) ? { pool: routed(read) } : {};
}

const contextOf = (offered: Offered = OFFERED) =>
  testContext({}, { kind: "wallet" }, new Map(), [], offered);

async function prepared(text: string) {
  const context = contextOf();
  return prepare(parse(wordsOf(text), context), context, testCommandService, VAULT);
}

async function routed(text: string, offered: Offered = OFFERED) {
  const context = contextOf(offered);
  return routesOf(parse(wordsOf(text), context), {
    context,
    service: testCommandService,
    feePayer: VAULT,
  });
}

beforeEach(() => resetService([...IMPLEMENTATION_DOCUMENTS, SECOND]));

describe("implementation inputs of token.swap 2.0.0", () => {
  it("fills Orca's pool from its route read, and passes the pool to its quote", async () => {
    serving({ [ORCA_ROUTE]: USDC_POOL }, { [USDC_POOL]: "1000" });

    await expect(prepared(`${TO_SOL} min out 0.0005`)).resolves.toMatchObject({
      kind: "ready",
      prepared: {
        intent: {
          interface: "chewing.glass/token.swap@2.0.0",
          implementation: "chewing.glass/orca.whirlpools.swap.toSol@2.0.0",
          inputs: { pool: USDC_POOL, minOut: { decimal: "0.0005" } },
        },
      },
    });
  });

  it("takes a typed pool over the route read", async () => {
    serving({ [ORCA_ROUTE]: SHALLOW_POOL }, { [USDC_POOL]: "1000", [SHALLOW_POOL]: "900" });

    await expect(prepared(`${TO_SOL} min out 0.0005 pool orca sol/usdc`)).resolves.toMatchObject({
      prepared: { intent: { inputs: { pool: USDC_POOL } } },
    });
  });

  it("ranks by the declared rank of minOut, and suggests the quote of the route's pool", async () => {
    serving({ [ORCA_ROUTE]: USDC_POOL }, { [USDC_POOL]: "1000" });
    const fit = await routed(TO_SOL);
    if (fit.kind !== "route") throw new Error("no route");

    expect(fit.rule).toBe("Ranked by the highest min out.");
    expect(fit.options[0]).toMatchObject({
      quote: "0.001",
      quotedBy: "quoted by orca whirlpools, pool Orca SOL/USDC (75cF…HwpE), 1% slippage",
    });
  });

  it("keeps a listed pool over the one that the route read discovers", async () => {
    serving({ [ORCA_ROUTE]: SHALLOW_POOL }, { [USDC_POOL]: "1000", [SHALLOW_POOL]: "1100" });

    expect(await routed(TO_SOL)).toMatchObject({
      kind: "route",
      values: { pool: "Orca SOL/USDC" },
    });
  });

  it("ranks a second protocol's own route against Orca's, with no wallet change", async () => {
    serving(
      { [ORCA_ROUTE]: SHALLOW_POOL, [SECOND_ROUTE]: SECOND_POOL },
      { [SHALLOW_POOL]: "900", [SECOND_POOL]: "1200" }
    );
    const fit = await routed(TO_SOL, WITH_SECOND);
    if (fit.kind !== "route") throw new Error("no route");

    expect(fit.values).toEqual({ "@via": "test-second" });
    expect(fit.rule).toBe("Ranked by the highest min out.");
    expect(fit.options.map((option) => [option.implementation, option.quote])).toEqual([
      ["test second", "0.0012"],
      ["orca whirlpools to sol", "0.0009"],
    ]);
  });

  it("takes the tier of the swap's build, so an Orca program build with a remote quote ranks with no margin", async () => {
    serving(
      { [ORCA_ROUTE]: USDC_POOL, [SECOND_ROUTE]: SECOND_POOL },
      { [USDC_POOL]: "100001", [SECOND_POOL]: "100000" }
    );
    const fit = await routed(TO_SOL, WITH_SECOND);
    if (fit.kind !== "route") throw new Error("no route");

    expect(fit.values).toEqual({ "@via": "orca-whirlpools-to-sol", pool: "Orca SOL/USDC" });
    expect(fit.options[0]?.tier).toBe(1);
  });
});
