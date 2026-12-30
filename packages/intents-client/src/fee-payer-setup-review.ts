// The page's review of the setup messages that land before a text, such as a stake pool's epoch
// update (`tooling/service/src/services/vectors/before_text.rs`). The page does not build them, so
// it checks that they cost the payer only their fees: the payer is the only signer, no instruction
// names the payer, and the budget is within the page's bounds.

import { fromBase64 } from "#/encoding";
import { decodeV1Message } from "#/v1-message";
import { reviewBudget, VectorCreateRefused } from "#/vector-create-review";

/// The most setup messages that the page lands before one text. A stake pool of 800 validators
/// updates in 32 transactions.
const MAX_SETUP_MESSAGES = 32;

export class SetupRefused extends Error {
  constructor(reason: string) {
    super(`The service's setup transaction is refused: ${reason}`);
    this.name = "SetupRefused";
  }
}

/// Throws `SetupRefused` unless each base64 v1 message of `messages` costs `payer` only its fee.
export function reviewFeePayerSetup(messages: readonly string[], payer: string): void {
  if (messages.length > MAX_SETUP_MESSAGES)
    throw new SetupRefused(
      `it holds ${messages.length} messages, and the page lands at most ${MAX_SETUP_MESSAGES}`
    );

  messages.forEach((encoded, at) => {
    const label = `setup message ${at + 1}`;
    const message = decodeV1Message(fromBase64(encoded));
    const [feePayer, ...others] = message.accounts.slice(0, message.signerCount);
    if (feePayer?.address !== payer || others.length > 0)
      throw new SetupRefused(`${label} has another signer than the fee payer`);

    const namesPayer = message.instructions.some((instruction) =>
      instruction.accounts.some((account) => account.address === payer)
    );
    if (namesPayer) throw new SetupRefused(`${label} names the fee payer in an instruction`);

    try {
      reviewBudget(message, label);
    } catch (error) {
      if (error instanceof VectorCreateRefused) throw new SetupRefused(error.message);

      throw error;
    }
  });
}
