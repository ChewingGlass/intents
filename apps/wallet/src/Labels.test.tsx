import { VAULT } from "@intents/command/test/wallet";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { MultisigAccountFlag } from "@/Contacts";
import { testWallet } from "@/test/wallet";

// biome-ignore lint/security/noSecrets: a public devnet address.
const OPS = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";

const ops = {
  name: "Ops",
  address: OPS,
  vault: VAULT,
  members: [VAULT],
  voters: [VAULT],
  executors: [VAULT],
  threshold: 1,
  timeLockSeconds: 0,
  holdings: [],
  proposals: [],
  firstListedIndex: "1",
};

const flagged = (kind: string) =>
  renderToStaticMarkup(
    <MultisigAccountFlag
      address={OPS}
      kind={kind}
      wallet={testWallet({ book: [{ name: "Ops", address: OPS, kind }], multisigs: [ops] })}
    />
  );

describe("MultisigAccountFlag", () => {
  it("flags a label of a multisig account as one that cannot receive funds", () => {
    expect(flagged("multisig")).toContain("Multisig account: cannot receive funds.");
  });

  it("flags nothing on a label of a vault", () => {
    expect(flagged("vault")).toBe("");
  });
});
