import { parse } from "@intents/command/parse";
import { checked } from "@intents/command/problems";
import { rowActions } from "@intents/command/row-actions";
import { testContext } from "@intents/command/test/definitions";
import { BOB, VAULT } from "@intents/command/test/wallet";
import { wordsOf } from "@intents/command/words";
import { describe, expect, it } from "vitest";

import { followedRow, namedMultisigs } from "@/devnet/followed-multisigs";
import type { MultisigReading } from "@/devnet/multisig-reading";

// biome-ignore lint/security/noSecrets: a public devnet address.
const OPS = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";

const read: MultisigReading = {
  address: OPS,
  vault: VAULT,
  members: [VAULT, BOB],
  voters: [VAULT, BOB],
  executors: [VAULT, BOB],
  threshold: 1,
  timeLockSeconds: 0,
  holdings: [],
  proposals: [],
  firstListedIndex: "1",
};

describe("followed multisigs", () => {
  it("follows the addresses that the book labels as multisigs, by their labels", () => {
    const book = [
      { name: "bob", address: BOB, kind: "person" },
      { name: "Ops", address: OPS, kind: "multisig" },
    ];
    expect(namedMultisigs(book, [read])).toEqual([{ ...read, name: "Ops" }]);
    expect(namedMultisigs(book, [undefined])).toEqual([]);
    expect(namedMultisigs([{ name: "Ops", address: OPS, kind: "wallet" }], [read])).toEqual([]);
  });

  it("names a multisig with a label that keeps the multisig kind", () => {
    const context = testContext();
    const naming = rowActions(followedRow({ address: OPS, name: "Ops" }), context).find(
      (offered) => offered.names
    );
    expect(naming?.action.id).toBe("chewing.glass/labels.add");
    expect(naming?.placement.text).toBe(`label ${OPS} as Ops kinds multisig`);

    const parsed = parse(wordsOf(naming?.placement.text ?? ""), context);
    expect(parsed.values).toEqual({ addresses: OPS, labels: "Ops", kinds: "multisig" });
    expect(checked(parsed, context)).toEqual({ problems: {}, missing: [] });
  });
});
