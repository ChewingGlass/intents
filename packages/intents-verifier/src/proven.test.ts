import assert from "node:assert/strict";
import test from "node:test";

import { VerifyError } from "#/index";
import { provenTransaction } from "#/proven";
import type { VerifiedIntent, VerifiedTransaction } from "#/types";

const INTENT: VerifiedIntent = {
  verify: 1,
  built: { start: 2, end: 3 },
  segment: { start: 1, end: 4 },
  spend: null,
};
const PROVEN: VerifiedTransaction = { message: "transfer", intents: [INTENT], unverified: [] };

function refuses(verified: VerifiedTransaction, expected: string, code: string) {
  assert.throws(
    () => provenTransaction(verified, expected),
    (error: unknown) => error instanceof VerifyError && error.code === code
  );
}

test("a transaction that proves the expected message passes", () => {
  const proven = provenTransaction(PROVEN, "transfer");

  assert.equal(proven.message, "transfer");
  assert.deepEqual(proven.intents, [INTENT]);
});

test("an instruction outside every segment refuses the transaction", () => {
  refuses({ ...PROVEN, unverified: [5] }, "transfer", "unproven");
});

test("a transaction with no begin_intent refuses, even when its message matches", () => {
  refuses({ message: "transfer", intents: [], unverified: [] }, "transfer", "unproven");
});

test("another message refuses the transaction", () => {
  refuses(PROVEN, "transfer 2", "messageDiffers");
});
