import type { Candidate } from "@intents/client/service";
import { describe, expect, it } from "vitest";

import { actionsIn } from "#/model/actions";
import { OFFERED } from "#/test/definitions";
import { refusalOf } from "./refusal";

const deposit = actionsIn(OFFERED, "wallet").find(
  (action) => action.id === "chewing.glass/vault.deposit"
);

function refused(id: string, input: string, message: string): Candidate {
  return {
    id,
    version: "1.0.0",
    recipe: "program",
    approved: true,
    deprecation: null,
    restrictions: "notStated",
    newestRestrictions: null,
    status: "doesNotApply",
    reason: "applies check 0 does not hold",
    failed: { input, message },
    inputs: null,
  };
}

describe("refusals", () => {
  const candidates = [
    refused("chewing.glass/hastra.vault.deposit", "vault", "the vault is not Hastra PRIME"),
    refused("chewing.glass/kamino.lend.vault.deposit", "vault", "the vault takes USDC"),
    refused("chewing.glass/jupiter.lend.vault.deposit", "asset", "Jupiter Lend takes USDC"),
  ];

  it("speaks about the input that the person typed last, with each implementation", () => {
    if (deposit === undefined) throw new Error("no deposit");

    expect(refusalOf(deposit, candidates, "asset")).toEqual({
      input: "asset",
      message: "Jupiter Lend takes USDC",
    });
    expect(refusalOf(deposit, candidates, "vault")).toEqual({
      input: "vault",
      message: [
        "No implementation takes this value.",
        "hastra: the vault is not Hastra PRIME",
        "kamino lend: the vault takes USDC",
      ].join("\n"),
    });
  });

  it("speaks about the input that the most refusals name otherwise", () => {
    if (deposit === undefined) throw new Error("no deposit");

    expect(refusalOf(deposit, candidates, null)?.input).toBe("vault");
    expect(refusalOf(deposit, [], null)).toBeNull();
  });

  it("leaves out an implementation that is not the closest", () => {
    if (deposit === undefined) throw new Error("no deposit");

    const [hastra, kamino] = candidates.map((one, at) => ({ ...one, closest: at === 1 }));
    if (hastra === undefined || kamino === undefined) throw new Error("no candidates");

    expect(refusalOf(deposit, [hastra, kamino], null)).toEqual({
      input: "vault",
      message: "the vault takes USDC",
    });
  });
});
