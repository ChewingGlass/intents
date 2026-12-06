import type { BatchedRead, InterfaceDefinition, LabelEntry } from "@sdp/intents-client/service";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { parse } from "@/command/parse";
import { hintAt } from "@/command/suggest";
import { wordsOf } from "@/command/words";
import type { Offered } from "@/model/offered";
import { IMPLEMENTATION_DOCUMENTS, OFFERED, testContext } from "@/test/definitions";
import { resetService, serviceState, type TestImplementation } from "@/test/service";
import { fitOf, fitPlacement, fitsOf, needsFit, problemAfterFit } from "./fit";
import { prepare } from "./prepare";

vi.mock("@/devnet/config", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/devnet/config")>()),
  service: (await import("@/test/service")).testService,
}));

// biome-ignore lint/security/noSecrets: a public devnet address.
const DEV_USDC_POOL = "3KBZiL2g8C7tiJ32hTv5v3KM7aK9htpqTw4cTXz1HvPt";
// biome-ignore lint/security/noSecrets: a public devnet address.
const USDC_POOL = "Czfq3xZZDmsdGdUyrNLtRhGc47cXcZtLG4crryfu44zE";
const FEE_PAYER = "11111111111111111111111111111111";
const SWAP = "chewing.glass/token.swap";
const COMMAND = "swap 0.001 sol for devusdc";

const usdcPool: LabelEntry = { address: USDC_POOL, label: "Orca SOL/USDC", kind: "pool" };

function withPools(offered: Offered, pools: LabelEntry[]): Offered {
  const lists = [...offered.lists].map(([id, entries]) => [id, [...entries, ...pools]] as const);
  return { ...offered, lists: new Map(lists) };
}

const answersPools =
  (...pools: string[]) =>
  (read: BatchedRead) =>
    pools.includes(String(read.inputs.pool));

async function fitIn(offered: Offered, text = COMMAND) {
  const context = testContext({}, { kind: "wallet" }, new Map(), [], offered);
  const parsed = parse(wordsOf(text), context);
  const preparation = await prepare(parsed, context, FEE_PAYER);
  const fit = needsFit(parsed, preparation)
    ? await fitOf(parsed, context, FEE_PAYER)
    : ({ kind: "none" } as const);

  return { context, parsed, preparation, fit, placement: fitPlacement(parsed, fit, context) };
}

beforeEach(() => resetService(IMPLEMENTATION_DOCUMENTS));

describe("fitOf", () => {
  it("fills the one pool whose quote answers", async () => {
    serviceState.answers = answersPools(DEV_USDC_POOL);
    const { preparation, fit, placement } = await fitIn(withPools(OFFERED, [usdcPool]));

    expect(preparation.kind).toBe("problem");
    expect(fit).toEqual({ kind: "one", key: "pool", value: "Orca SOL/devUSDC" });
    expect(placement?.text).toBe(`${COMMAND} pool orca sol/devusdc`);
    expect(serviceState.calls).toEqual({ matches: 3, reads: 1 });
  });

  it("fills nothing when two pools fit, and lists them first as fitting", async () => {
    serviceState.answers = answersPools(DEV_USDC_POOL, USDC_POOL);
    const { context, parsed, preparation, fit, placement } = await fitIn(
      withPools(OFFERED, [usdcPool])
    );

    expect(fit).toEqual({
      kind: "several",
      key: "pool",
      values: ["Orca SOL/devUSDC", "Orca SOL/USDC"],
    });
    expect(placement?.text).toBe(`${COMMAND} pool `);
    expect(serviceState.calls).toEqual({ matches: 3, reads: 1 });
    if (preparation.kind !== "problem") throw new Error("the command applies");
    expect(problemAfterFit(parsed, fit, preparation).message).toBe(
      "2 choices of pool fit. Pick one."
    );

    const marked = { ...context, fits: fitsOf(fit) };
    const text = placement?.text ?? "";
    const rows = hintAt(text, text.length, marked).items;
    expect(rows.slice(0, 2).map((row) => row.label)).toEqual(["Orca SOL/devUSDC", "Orca SOL/USDC"]);
    expect(rows.slice(0, 2).every((row) => row.detail.startsWith("fits"))).toBe(true);
  });

  it("keeps the problem when no pool fits", async () => {
    const { parsed, preparation, fit, placement } = await fitIn(withPools(OFFERED, [usdcPool]));

    expect(fit).toEqual({ kind: "none" });
    expect(placement).toBeNull();
    if (preparation.kind !== "problem") throw new Error("the command applies");
    expect(problemAfterFit(parsed, fit, preparation).message).toMatch(
      /^No implementation applies\./
    );
  });

  it("tries nothing when an implementation applies without the options", async () => {
    const poolless: TestImplementation = {
      id: "chewing.glass/test.swap",
      version: "1.0.0",
      implements: `${SWAP}@^1.3`,
      applies: [],
      reads: { quote: "chewing.glass/test.swap.quote@^1" },
    };
    resetService([...IMPLEMENTATION_DOCUMENTS, poolless]);
    serviceState.answers = () => true;
    const { preparation, fit } = await fitIn(OFFERED);

    expect(preparation.kind).toBe("ready");
    expect(fit).toEqual({ kind: "none" });
    expect(serviceState.calls).toEqual({ matches: 1, reads: 1 });
  });

  it("fills an optional input by its declaration, whatever its name", async () => {
    const rename = (text: string) =>
      text.replaceAll("{inputs.pool}", "{inputs.venue}").replace('"name":"pool"', '"name":"venue"');
    const swap: InterfaceDefinition = JSON.parse(
      rename(JSON.stringify(OFFERED.definitions.get(SWAP)))
    );
    const definitions = new Map([...OFFERED.definitions, [SWAP, swap]]);
    resetService(
      IMPLEMENTATION_DOCUMENTS.map((document) => JSON.parse(rename(JSON.stringify(document))))
    );
    serviceState.answers = answersPools(DEV_USDC_POOL);
    const { fit, placement } = await fitIn({ ...OFFERED, definitions });

    expect(fit).toEqual({ kind: "one", key: "venue", value: "Orca SOL/devUSDC" });
    expect(placement?.text).toBe(`${COMMAND} venue orca`);
  });
});
