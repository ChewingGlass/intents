import type { InterfaceDocument } from "@intents/client/service";
import { expect, it } from "vitest";
import { intentInputs, planRequest } from "@/intent";

const amount = { name: "amount", type: "u64", signer: false, optional: false, labelKind: null };
const document: InterfaceDocument = {
  read: false,
  suggestions: null,
  display: "",
  postConditions: [],
  outputs: [],
  inputs: [{ ...amount, amountMint: "11111111111111111111111111111111" }],
};
const reference = { from: { intent: 0, output: "received" } };

it("states a picked source in place of the typed amount", () => {
  expect(intentInputs(document, { amount: "5" }, {})).toEqual({ amount: { decimal: "5" } });
  expect(intentInputs(document, { amount: "5" }, { amount: reference })).toEqual({
    amount: reference,
  });
});

it("plans every intent in the order that it runs", () => {
  const intent = { spec: "intents@1", kind: "intent", inputs: {} };
  const later = { ...intent, inputs: { amount: reference } };

  expect(planRequest([intent, later], "payer", "transaction", false, null)).toEqual({
    spec: "intents@1",
    kind: "plan",
    payers: { fee: "payer" },
    intents: [{ inputs: {} }, { inputs: { amount: reference } }],
  });
});

it("names the connected wallet as the reviewer, never the typed fee payer", () => {
  const intent = { spec: "intents@1", kind: "intent", inputs: {} };

  expect(planRequest([intent], "payer", "transaction", false, "connected")).toMatchObject({
    payers: { fee: "payer" },
    reviewer: "connected",
  });
});
