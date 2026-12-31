import { describe, expect, it } from "vitest";

import { CATALOG, TRANSFER } from "@/test/catalog";
import { reachSentence } from "./reach-sentence";
import { labeledRecipients } from "./recipients";

const OWN = { scope: "Own", vault: "Vault" };

describe("labeledRecipients", () => {
  it("leaves out the vault, its own scope and each account that cannot receive funds", () => {
    const book = [
      { address: OWN.vault, kind: "wallet" },
      { address: OWN.scope, kind: "scope" },
      { address: "Other scope", kind: "scope" },
      { address: "Multisig", kind: "multisig" },
      { address: "Bob", kind: "wallet" },
    ];

    expect(labeledRecipients(book, OWN)).toEqual(["Bob"]);
  });

  it("gives a fresh bunker no labeled recipient", () => {
    const opened = [
      { address: OWN.vault, kind: "wallet" },
      { address: OWN.scope, kind: "scope" },
    ];
    const recipients = labeledRecipients(opened, OWN).length;
    const action = CATALOG.actions.find((one) => one.id === TRANSFER);
    if (action === undefined) throw new Error("no send");

    expect(recipients).toBe(0);
    expect(reachSentence([{ action, reach: "labeled" }], recipients)).toBe(
      "Only your labeled addresses (0). You have none yet, so this bunker cannot send."
    );
  });
});
