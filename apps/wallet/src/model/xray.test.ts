import { describe, expect, it } from "vitest";

import { short } from "@/addresses";
import { definition } from "@/test/definitions";
import { VAULT } from "@/test/wallet";
import { SOL_MINT } from "@/tokens";
import { appliesText, compactJson, coveredGuarantees, inputRows, type Naming } from "./xray";

// biome-ignore lint/security/noSecrets: a public devnet address.
const DEV_USDC = "BRjpCHtyQLNCo8gqRUr8jtdAj5AjPYQaoqbvcZiHok1k";
// biome-ignore lint/security/noSecrets: a public devnet address.
const POOL = "3KBZiL2g8C7tiJ32hTv5v3KM7aK9htpqTw4cTXz1HvPt";
// biome-ignore lint/security/noSecrets: a public program id.
const SQUADS = "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf";

const naming: Naming = {
  name: (address) => (address === SOL_MINT ? "SOL" : short(address)),
  decimals: (mint) => (mint === DEV_USDC ? 6 : null),
};

describe("inputRows", () => {
  it("writes each input with its decimals, and marks the signer and a read's output", () => {
    const inputs = {
      owner: VAULT,
      sell: SOL_MINT,
      buy: DEV_USDC,
      amount: { decimal: "0.001" },
      minOut: "22297",
      pool: POOL,
    };

    expect(inputRows(definition("chewing.glass/token.swap"), inputs, naming)).toEqual([
      { name: "owner", value: short(VAULT), source: "signs" },
      { name: "sell", value: "SOL", source: null },
      { name: "buy", value: short(DEV_USDC), source: null },
      { name: "amount", value: "0.001", source: null },
      { name: "minOut", value: "0.022297", source: "from the quote read" },
      { name: "pool", value: short(POOL), source: null },
    ]);
  });

  it("leaves out an input that the intent does not hold, and counts base units without decimals", () => {
    const rows = inputRows(
      definition("chewing.glass/token.swap"),
      { buy: VAULT, minOut: "5" },
      naming
    );
    expect(rows.map((row) => [row.name, row.value])).toEqual([
      ["buy", short(VAULT)],
      ["minOut", "5"],
    ]);
  });
});

describe("appliesText", () => {
  it("words each kind of check with the names of its addresses", () => {
    expect(appliesText({ value: "{inputs.sell}", equals: SOL_MINT }, naming)).toBe("sell is SOL");
    expect(appliesText({ value: "{inputs.pool}", present: true }, naming)).toBe("pool is set");
    expect(appliesText({ value: "{inputs.pool}", present: false }, naming)).toBe("pool is not set");
    expect(appliesText({ value: "{inputs.buy}", notEquals: SOL_MINT }, naming)).toBe(
      "buy is not SOL"
    );
    expect(appliesText({ value: "{inputs.amount}", atLeast: "1000" }, naming)).toBe(
      "amount is at least 1000 base units"
    );
    expect(appliesText({ account: "{inputs.multisig}", owner: SQUADS }, naming)).toBe(
      `multisig is an account that ${short(SQUADS)} owns`
    );
  });
});

describe("coveredGuarantees", () => {
  const conditions = [
    { outflow: { from: "{inputs.owner}", mint: "{inputs.sell}", max: "{inputs.amount}" } },
    { invokesOnly: [SOL_MINT] },
  ];

  it("pairs each sentence with its postcondition and the check that covers it", () => {
    expect(coveredGuarantees(["At most 1 SOL leaves", "Calls only System"], conditions)).toEqual([
      { sentence: "At most 1 SOL leaves", condition: 0, coverage: "afterRun" },
      { sentence: "Calls only System", condition: 1, coverage: "rebuild" },
    ]);
  });

  it("gives null when the sentences do not line up with the postconditions", () => {
    expect(coveredGuarantees(["At most 1 SOL leaves"], conditions)).toBeNull();
  });
});

describe("compactJson", () => {
  it("puts each key, and each entry of an array, on its own line", () => {
    const text = compactJson({
      display: "Send {inputs.amount}",
      postConditions: [{ noOtherOutflows: { from: "{inputs.owner}" } }],
      empty: [],
    });

    expect(text).toBe(
      [
        "{",
        '  "display": "Send {inputs.amount}",',
        '  "postConditions": [',
        '    { "noOtherOutflows": { "from": "{inputs.owner}" } }',
        "  ],",
        '  "empty": []',
        "}",
      ].join("\n")
    );
  });
});
