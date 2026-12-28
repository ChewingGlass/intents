import type { Candidate, InterfaceDocument, Recipe } from "@intents/client/service";
import { describe, expect, it } from "vitest";
import { matchPayers, type PlanForm, planHolds } from "@/held";

// biome-ignore lint/security/noSecrets: a public address.
const PAYER = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";

const document: InterfaceDocument = {
  read: false,
  display: "Send {inputs.amount}",
  inputs: [
    {
      name: "to",
      type: "address",
      signer: false,
      optional: false,
      amountMint: null,
      labelKind: null,
    },
    {
      name: "memo",
      type: "string",
      signer: false,
      optional: true,
      amountMint: null,
      labelKind: null,
    },
  ],
  outputs: [],
  postConditions: [],
  suggestions: null,
};

const candidate = (recipe: Recipe): Pick<Candidate, "recipe"> => ({ recipe });

const form = (parts: Partial<PlanForm>): PlanForm => ({
  document,
  values: { to: PAYER },
  chained: new Set(),
  selected: candidate("static"),
  feePayer: PAYER,
  localStack: true,
  ...parts,
});

const kinds = (parts: Partial<PlanForm>) => planHolds(form(parts)).map((hold) => hold.kind);

describe("planHolds", () => {
  it("sends a request whose values are all present", () => {
    expect(planHolds(form({}))).toEqual([]);
  });

  it("holds a request without a fee payer, or with one that is not an address", () => {
    expect(planHolds(form({ feePayer: "" }))).toEqual([
      { kind: "feePayer", text: "Choose who pays the fee." },
    ]);
    expect(kinds({ feePayer: "alice" })).toEqual(["feePayer"]);
  });

  it("needs no fee payer for a read", () => {
    expect(kinds({ document: { ...document, read: true }, feePayer: "" })).toEqual([]);
  });

  it("holds a required input that is empty or malformed, and skips one that a plan chains", () => {
    expect(planHolds(form({ values: {} }))).toEqual([{ kind: "input", text: "Fill in to." }]);
    expect(kinds({ values: { to: "nobody" } })).toEqual(["input"]);
    expect(kinds({ values: {}, chained: new Set(["to"]) })).toEqual([]);
  });

  it("holds until an implementation applies, and a private spend off the local stack", () => {
    expect(kinds({ selected: null })).toEqual(["implementation"]);
    expect(kinds({ selected: candidate("shielded"), localStack: false })).toEqual(["localOnly"]);
  });

  it("waits for the interface", () => {
    expect(kinds({ document: null })).toEqual(["loading"]);
  });
});

describe("matchPayers", () => {
  it("leaves a missing or malformed fee payer out of a matches request", () => {
    expect(matchPayers("")).toEqual({});
    expect(matchPayers("alice")).toEqual({});
    expect(matchPayers(` ${PAYER} `)).toEqual({ payers: { fee: PAYER } });
  });
});
