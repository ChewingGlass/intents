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
    expect(recipientsOf(BOOK, "multisig", OWN)).toEqual(["Multisig"]);
    expect(recipientsOf(BOOK, "scope", OWN)).toEqual(["Other scope"]);
  });

  it("counts every entry that can receive funds under a limit of any kind", () => {
    expect(recipientsOf(BOOK, null, OWN)).toEqual(["USDC", "Bob"]);
    expect(recipientCount(BOOK, [null, "wallet"], OWN)).toBe(2);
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
