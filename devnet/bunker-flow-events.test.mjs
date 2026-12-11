import assert from "node:assert/strict";
import { test } from "node:test";

// biome-ignore lint/style/noRestrictedImports: The standalone devnet checks share the base58 codec.
import { base58 } from "../e2e/surfnet.mjs";
import { BUNKER_PROGRAM, discriminator } from "./bunker-accounts.mjs";
import { bunkerEvents } from "./bunker-flow-events.mjs";

const SIGNATURE = "signature";
const SLOT = 101;
const BUNKER = "bunker";
const VAULT = "vault";
const MINT = "mint";

const call = (name, accounts) => ({
  programId: BUNKER_PROGRAM,
  accounts,
  data: base58(discriminator(`global:${name}`)),
});

const tokenBalance = (amount) => ({ owner: VAULT, mint: MINT, uiTokenAmount: { amount } });

function landed() {
  return {
    slot: SLOT,
    transaction: {
      signatures: [SIGNATURE],
      message: {
        accountKeys: [{ pubkey: BUNKER }, { pubkey: VAULT }],
        instructions: [call("execute", [BUNKER, VAULT]), call("accept_owner", [BUNKER])],
      },
    },
    meta: {
      err: null,
      innerInstructions: [{ instructions: [call("propose_owner", [BUNKER])] }],
      preBalances: [1, 1500],
      postBalances: [1, 1300],
      preTokenBalances: [tokenBalance("9007199254740993"), tokenBalance("1")],
      postTokenBalances: [tokenBalance("9007199254740992")],
    },
  };
}

test("reports finalized top-level and inner owner changes and net debits", () => {
  const events = bunkerEvents(landed(), SIGNATURE);
  const source = { bunker: BUNKER, signature: SIGNATURE, slot: SLOT };

  assert.deepEqual(events, [
    { ...source, kind: "bunker-owner-change", instruction: "accept_owner" },
    { ...source, kind: "bunker-owner-change", instruction: "propose_owner" },
    { ...source, kind: "bunker-outflow", vault: VAULT, asset: "SOL", amount: "200" },
    { ...source, kind: "bunker-outflow", vault: VAULT, asset: MINT, amount: "2" },
  ]);
});

test("skips rolled back transactions and rejects missing evidence", () => {
  const transaction = landed();
  transaction.meta.err = { InstructionError: [0, "failure"] };
  assert.deepEqual(bunkerEvents(transaction, SIGNATURE), []);
  assert.throws(() => bunkerEvents(null, SIGNATURE), /Missing finalized transaction evidence/);
  assert.throws(
    () => bunkerEvents(landed(), "other signature"),
    /Missing finalized transaction evidence/
  );
});
