import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { InterfaceDefinition } from "@intents/client/service";
import { describe, expect, it } from "vitest";

import { payoutOf } from "./payouts";

const DEFINITIONS = join(import.meta.dirname, "../../../../definitions");

/// The published definition of `name` from a theme file of `organization`.
function published(organization: string, theme: string, name: string): InterfaceDefinition {
  const file = JSON.parse(
    readFileSync(join(DEFINITIONS, organization, "interfaces", `${theme}.json`), "utf8")
  );

  return { id: `${organization}/${name}`, ...file.interfaces[name] };
}

describe("a payout read from the published documents", () => {
  it("is a send, a send of a whole balance and a payment, each to the address that it names", () => {
    expect(payoutOf(published("solana.org", "token", "token.transfer"))).toEqual({
      sender: "from",
      recipients: ["to"],
      amount: "amount",
      mint: "mint",
    });
    expect(payoutOf(published("solana.org", "token", "token.transferAll"))).toEqual({
      sender: "from",
      recipients: ["to"],
      amount: null,
      mint: "mint",
    });
    expect(payoutOf(published("solana.org", "token", "token.payment"))?.recipients).toEqual(["to"]);
  });

  it("names the recipient by an inflow of the same mint, or else every candidate input", () => {
    const outflow = {
      outflow: { from: "{inputs.from}", mint: "{inputs.mint}", max: "{inputs.amount}" },
    };
    const inflow = { inflow: { to: "{inputs.to}", mint: "{inputs.mint}", min: "{inputs.amount}" } };
    const pay = (postConditions: InterfaceDefinition["postConditions"]): InterfaceDefinition =>
      ({
        id: "solana.org/test.pay",
        version: "1.0.0",
        inputs: [
          { name: "from", type: "address", signer: true },
          { name: "memoAccount", type: "address" },
          { name: "to", type: "address" },
          { name: "mint", type: "mint" },
          { name: "amount", type: "u64" },
        ],
        postConditions,
      }) as InterfaceDefinition;

    expect(payoutOf(pay([outflow]))?.recipients).toEqual(["memoAccount", "to"]);
    expect(payoutOf(pay([outflow, inflow]))?.recipients).toEqual(["to"]);
  });

  it("is not a swap, a burn, a stake or a change of the scope", () => {
    for (const [theme, name] of [
      ["token", "token.swap"],
      ["token", "token.burn"],
      ["stake", "stake.delegate"],
      ["scope", "scope.widen"],
      ["vector", "vector.close"],
    ] as const)
      expect(payoutOf(published("solana.org", theme, name))).toBeNull();
  });
});
