import { VerifyError } from "#/error";
import type { VerifiedIntent, VerifiedTransaction } from "#/types";

const proven: unique symbol = Symbol("proven");

/// A transaction that proves the message its signer expects, with every instruction other than
/// ComputeBudget ones inside a checked segment. Only `provenTransaction` builds one.
export type ProvenTransaction = {
  readonly message: string;
  readonly intents: readonly VerifiedIntent[];
  readonly [proven]: true;
};

/// Refuses `verified` unless it proves `expected` and every instruction is in a segment. A
/// transaction with no `begin_intent` proves nothing, whatever message it renders.
export function provenTransaction(
  verified: VerifiedTransaction,
  expected: string
): ProvenTransaction {
  if (verified.intents.length === 0) {
    throw new VerifyError("unproven", "no begin_intent proves the transaction");
  }

  if (verified.unverified.length > 0) {
    throw new VerifyError(
      "unproven",
      `instructions ${verified.unverified.join(", ")} are outside every checked segment`
    );
  }

  if (verified.message !== expected) {
    throw new VerifyError("messageDiffers", "the transaction proves another message");
  }

  return Object.freeze({
    message: verified.message,
    intents: verified.intents,
    [proven]: true as const,
  });
}
