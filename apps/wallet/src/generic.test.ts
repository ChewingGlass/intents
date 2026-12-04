import type { InterfaceDefinition } from "@sdp/intents-client/service";
import { describe, expect, it } from "vitest";

import { genericAction } from "@/generic";

const definition = (
  id: string,
  inputs: InterfaceDefinition["inputs"],
  display = "Do it"
): InterfaceDefinition => ({
  id: `chewing.glass/${id}`,
  version: "1.2.0",
  inputs,
  outputs: [],
  display,
  postConditions: [],
});

describe("genericAction", () => {
  it("fills the signer with the vault and asks for the other inputs", () => {
    const action = genericAction(
      definition(
        "labels.remove",
        [
          { name: "owner", type: "address", signer: true },
          { name: "addresses", type: { array: "address" } },
        ],
        "Forget the labels of {inputs.addresses}"
      )
    );

    expect(action?.title).toBe("Remove (labels)");
    expect(action?.description).toBe("Forget the labels of …");
    expect(action?.interface).toBe("chewing.glass/labels.remove@^1");
    expect(action?.scope).toBe("wallet");
    expect(action?.auto).toEqual([{ name: "owner", fill: "vault" }]);
    expect(action?.fields.map((field) => [field.name, field.kind])).toEqual([
      ["addresses", "addresses"],
    ]);
  });

  it("fills a proposal's multisig and next index, in the multisig's scope", () => {
    const action = genericAction(
      definition("multisig.proposeThreshold", [
        { name: "member", type: "address", signer: true },
        { name: "multisig", type: "address" },
        { name: "transactionIndex", type: "u64" },
        { name: "threshold", type: "u16" },
      ])
    );

    expect(action?.scope).toBe("multisig");
    expect(action?.auto.map((input) => input.fill)).toEqual(["vault", "multisig", "nextIndex"]);
    expect(action?.fields.map((field) => [field.name, field.kind, field.type])).toEqual([
      ["threshold", "integer", "u16"],
    ]);
  });

  it("refuses a vote, whose index names a stored proposal", () => {
    const vote = definition("multisig.approveConfig", [
      { name: "member", type: "address", signer: true },
      { name: "multisig", type: "address" },
      { name: "transactionIndex", type: "u64" },
    ]);

    expect(genericAction(vote)).toBeNull();
  });

  it("makes a new key for a second signer, and asks for an amount in its mint's decimals", () => {
    const action = genericAction(
      definition("token.burn", [
        { name: "owner", type: "address", signer: true },
        { name: "receipt", type: "address", signer: true },
        { name: "mint", type: "mint" },
        { name: "amount", type: "u64", display: { amount: { mint: "{inputs.mint}" } } },
        { name: "fee", type: "u64", display: { amount: { mint: "{outputs.sol}" } } },
      ])
    );

    expect(action?.auto).toEqual([
      { name: "owner", fill: "vault" },
      { name: "receipt", fill: "newKey" },
    ]);
    expect(action?.fields.map((field) => [field.name, field.kind, field.mintInput])).toEqual([
      ["mint", "address", null],
      ["amount", "amount", "mint"],
      ["fee", "integer", null],
    ]);
  });

  it("refuses an input that a form cannot fill, and an interface that the vault does not sign", () => {
    const bytes = definition("program.write", [
      { name: "authority", type: "address", signer: true },
      { name: "data", type: "bytes" },
    ]);
    const unsigned = definition("token.watch", [{ name: "mint", type: "mint" }]);

    expect(genericAction(bytes)).toBeNull();
    expect(genericAction(unsigned)).toBeNull();
  });
});
