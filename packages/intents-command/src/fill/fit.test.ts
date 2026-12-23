import type { BatchedRead, InterfaceDefinition } from "@intents/client/service";
import { beforeEach, describe, expect, it } from "vitest";
import type { Offered } from "#/model/offered";
import type { Multisig } from "#/model/wallet";
import { parse } from "#/parse";
import { hintAt } from "#/suggest";
import {
  SWAP_1X_IMPLEMENTATION_DOCUMENTS as IMPLEMENTATION_DOCUMENTS,
  SWAP_1X_OFFERED as OFFERED,
  testContext,
} from "#/test/definitions";
import {
  resetService,
  serviceState,
  type TestImplementation,
  testCommandService,
} from "#/test/service";
import { BOB } from "#/test/wallet";
import { wordsOf } from "#/words";
import { commandFits, fitOf, fitPlacement, fitsOf, needsFit, problemAfterFit } from "./fit";
import { prepare } from "./prepare";

// biome-ignore lint/security/noSecrets: a public devnet address.
const DEV_USDC_POOL = "3KBZiL2g8C7tiJ32hTv5v3KM7aK9htpqTw4cTXz1HvPt";
// biome-ignore lint/security/noSecrets: a public devnet address.
const USDC_POOL = "75cFnbvdn4ZXf5SoY4JMrY2PvWgb1FrxqGLw8NtaHwpE";
const FEE_PAYER = "11111111111111111111111111111111";
const SWAP = "chewing.glass/token.swap";
const SWAP_INPUTS = "swap 0.001 sol for devusdc";
const MINIMUM = "min out 0.5";
const COMMAND = `${SWAP_INPUTS} ${MINIMUM}`;

const answersPools =
  (...pools: string[]) =>
  (read: BatchedRead) =>
    pools.includes(String(read.inputs.pool));

async function fitIn(offered: Offered, text = COMMAND) {
  const context = testContext({}, { kind: "wallet" }, new Map(), [], offered);
  const parsed = parse(wordsOf(text), context);
  const preparation = await prepare(parsed, context, testCommandService, FEE_PAYER);
  const fit = needsFit(parsed, preparation)
    ? await fitOf(parsed, context, testCommandService, FEE_PAYER)
    : ({ kind: "none" } as const);

  return { context, parsed, preparation, fit, placement: fitPlacement(parsed, fit, context) };
}

beforeEach(() => resetService(IMPLEMENTATION_DOCUMENTS));

describe("fitOf", () => {
  it("fills the one pool whose quote answers", async () => {
    serviceState.answers = answersPools(DEV_USDC_POOL);
    const { preparation, fit, placement } = await fitIn(OFFERED);

    expect(preparation.kind).toBe("problem");
    expect(fit).toEqual({ kind: "one", key: "pool", value: "Orca SOL/devUSDC" });
    expect(placement?.text).toBe(`${SWAP_INPUTS} pool orca sol/devusdc ${MINIMUM} `);
    expect(serviceState.calls).toEqual({ matches: 3, reads: 1 });
  });

  it("fills nothing when two pools fit, and lists them first as fitting", async () => {
    serviceState.answers = answersPools(DEV_USDC_POOL, USDC_POOL);
    const { context, parsed, preparation, fit, placement } = await fitIn(OFFERED);

    expect(fit).toEqual({
      kind: "several",
      key: "pool",
      values: ["Orca SOL/devUSDC", "Orca SOL/USDC"],
    });
    expect(placement).toBeNull();
    expect(serviceState.calls).toEqual({ matches: 3, reads: 1 });
    if (preparation.kind !== "problem") throw new Error("the command applies");
    expect(problemAfterFit(parsed, fit, preparation).message).toBe(
      "2 choices of pool fit. Pick one."
    );

    const marked = { ...context, fits: fitsOf(fit) };
    const opened = hintAt(`${COMMAND} `, COMMAND.length + 1, marked).items[0];
    expect(opened?.insert).toBe("pool ");

    const text = `${COMMAND} pool `;
    const rows = hintAt(text, text.length, marked).items;
    expect(rows.slice(0, 2).map((row) => row.label)).toEqual(["Orca SOL/devUSDC", "Orca SOL/USDC"]);
    expect(rows.slice(0, 2).every((row) => row.detail.startsWith("fits"))).toBe(true);
  });

  it("names the open pool when no pool fits", async () => {
    const { parsed, preparation, fit, placement } = await fitIn(OFFERED);

    expect(fit).toEqual({ kind: "none" });
    expect(placement).toBeNull();
    if (preparation.kind !== "problem") throw new Error("the command applies");
    expect(preparation.message).toMatch(/^No implementation applies\./);
    expect(problemAfterFit(parsed, fit, preparation)).toEqual({
      key: "pool",
      message:
        "No implementation applies without a pool, and no listed pool fits these values. Enter a pool address.",
    });
  });

  it("fits a pool before the person states the minimum", async () => {
    serviceState.answers = answersPools(USDC_POOL);
    const context = testContext({}, { kind: "wallet" }, new Map(), [], OFFERED);
    const parsed = parse(wordsOf("swap 1 usdc for sol"), context);

    await expect(fitOf(parsed, context, testCommandService, FEE_PAYER)).resolves.toEqual({
      kind: "one",
      key: "pool",
      value: "Orca SOL/USDC",
    });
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
    expect(serviceState.calls).toEqual({ matches: 1, reads: 0 });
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
    expect(placement?.text).toBe(`${SWAP_INPUTS} venue orca sol/devusdc ${MINIMUM} `);
  });
});

describe("commandFits", () => {
  const team: Multisig = {
    name: "team",
    // biome-ignore lint/security/noSecrets: a public devnet address.
    address: "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU",
    vault: BOB,
    threshold: 1,
    holdings: [],
    proposals: [{ index: "3", description: "token transfer", approvals: [] }],
  };
  const context = testContext({ multisigs: [team] }, { kind: "multisig", name: "team" });
  const fits = (text: string) =>
    commandFits(parse(wordsOf(text), context), context, testCommandService, FEE_PAYER);
  const vote = (name: string, extra: Partial<TestImplementation>): TestImplementation => ({
    id: `chewing.glass/squads.v4.${name}`,
    version: "1.0.0",
    implements: `chewing.glass/multisig.${name}@^1`,
    ...extra,
  });

  it("fits a command whose implementation applies and whose reads answer", async () => {
    const stored = { stored: "chewing.glass/squads.v4.storedIntent@^2" };
    resetService([vote("approve", { reads: stored }), vote("reject", {})]);

    expect(await fits("approve transaction #3")).toBe(false);
    serviceState.answers = () => true;
    expect(await fits("approve transaction #3")).toBe(true);
    expect(await fits("reject transaction #3")).toBe(true);
  });

  it("does not fit a command that no implementation applies to", async () => {
    const config = { account: "{accounts.transaction}", owner: BOB, discriminator: "00" };
    resetService([vote("approveConfig", { applies: [config] })]);

    expect(await fits("approve change #3")).toBe(false);
  });
});
