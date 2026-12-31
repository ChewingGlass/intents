import { describe, expect, it } from "vitest";

import { CATALOG, TRANSFER } from "@/test/catalog";
import { reachSentence } from "./reach-sentence";
import { recipientCount, recipientsOf } from "./recipients";

const OWN = { scope: "Own", vault: "Vault" };

const BOOK = [
  { address: OWN.vault, kind: "wallet" },
  { address: OWN.scope, kind: "scope" },
  { address: "Other scope", kind: "scope" },
  { address: "Multisig", kind: "multisig" },
  { address: "USDC", kind: "mint" },
  { address: "Bob", kind: "wallet" },
];

describe("recipientsOf", () => {
  it("counts the entries of the kind that the limit names, but never the vault or its scope", () => {
    expect(recipientsOf(BOOK, "wallet", OWN)).toEqual(["Bob"]);
    expect(recipientsOf(BOOK, "mint", OWN)).toEqual(["USDC"]);
  });

  it("counts no entry of a kind of program account, and counts each address once", () => {
    expect(recipientsOf(BOOK, "multisig", OWN)).toEqual([]);
    expect(recipientsOf(BOOK, "scope", OWN)).toEqual([]);
    expect(recipientCount(BOOK, ["mint", "wallet", "wallet"], OWN)).toBe(2);
  });

  it("gives a fresh bunker no labeled recipient", () => {
    const opened = [
      { address: OWN.vault, kind: "wallet" },
      { address: OWN.scope, kind: "scope" },
    ];
    const recipients = recipientsOf(opened, "wallet", OWN).length;
    const action = CATALOG.actions.find((one) => one.id === TRANSFER);
    if (action === undefined) throw new Error("no send");

    expect(recipients).toBe(0);
    expect(reachSentence([{ action, reach: "labeled" }], recipients)).toBe(
      "Only your labeled addresses (0). You have none yet, so this bunker cannot send."
    );
  });
});
