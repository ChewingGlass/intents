import { OFFERED } from "@intents/command/test/definitions";
import { describe, expect, it } from "vitest";

import { namedMultisig, namedProposal } from "@/model/named-proposal";
import { batchMultisig, batchProposal, OPS } from "@/test/batch";

const definitionOf = (id: string) => {
  const definition = OFFERED.definitions.get(`chewing.glass/multisig.${id}`);
  if (definition === undefined) throw new Error(`no ${id}`);
  return definition;
};
const multisig = batchMultisig([batchProposal()]);
const inputs = { multisig: OPS, transactionIndex: "7" };

describe("the proposal that a command names", () => {
  it("finds the proposal of a vote", () => {
    const vote = definitionOf("approve");

    expect(namedMultisig(vote, inputs, [multisig])).toBe(multisig);
    expect(namedProposal(vote, inputs, multisig)?.proposal?.index).toBe("7");
  });

  it("keeps the number of a proposal that the wallet does not list", () => {
    const vote = definitionOf("reject");
    const older = { ...inputs, transactionIndex: "8" };

    expect(namedProposal(vote, older, multisig)).toEqual({ index: "8", proposal: null });
    expect(namedProposal(vote, inputs, null)).toEqual({ index: "7", proposal: null });
  });

  it("names no proposal for a command that makes a new one", () => {
    expect(namedProposal(definitionOf("proposeThreshold"), inputs, multisig)).toBeNull();
  });
});
