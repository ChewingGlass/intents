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
    expect(namedProposal(vote, inputs, multisig)?.index).toBe("7");
    expect(namedProposal(vote, { ...inputs, transactionIndex: "8" }, multisig)).toBeNull();
  });

  it("names no proposal for a command that makes a new one", () => {
    expect(namedProposal(definitionOf("proposeThreshold"), inputs, multisig)).toBeNull();
  });
});
