import type { IntentRequest } from "@intents/command/fill/prepare";
import { describe, expect, it } from "vitest";

import { addsLabels, labelsAfter, MAX_LABELS } from "@/model/book-room";

const VAULT = "Vault1111111111111111111111111111111111111";
const intent = (name: string, owner: string, addresses: string[]): IntentRequest => ({
  interface: `solana.org/${name}@^1`,
  implementation: `solana.org/intents.${name}@^1`,
  inputs: { owner, addresses, labels: addresses.map((_, at) => `L${at}`) },
});

describe("the room of a label book", () => {
  it("counts a new address once and a relabel as no more", () => {
    const add = intent("labels.add", VAULT, ["a", "b", "b"]);

    expect(addsLabels([add], VAULT)).toBe(true);
    expect(labelsAfter(["a"], [add], VAULT)).toBe(2);
  });

  it("counts a removal in the same text", () => {
    const remove = intent("labels.remove", VAULT, ["a"]);
    const add = intent("labels.add", VAULT, ["c"]);

    expect(labelsAfter(["a", "b"], [remove, add], VAULT)).toBe(2);
  });

  it("leaves out the book of another owner", () => {
    const add = intent("labels.add", "Other", ["c"]);

    expect(addsLabels([add], VAULT)).toBe(false);
    expect(labelsAfter(["a"], [add], VAULT)).toBe(1);
  });

  it("finds a full book", () => {
    const held = Array.from({ length: MAX_LABELS }, (_, at) => `address${at}`);

    expect(labelsAfter(held, [intent("labels.add", VAULT, ["new"])], VAULT)).toBeGreaterThan(
      MAX_LABELS
    );
  });
});
