import { describe, expect, it } from "vitest";
import { base58 } from "#/encoding";
import { reviewFeePayerSetup, SetupRefused } from "#/fee-payer-setup-review";
import { account, PAYER, v1Message } from "#/test-messages";
import type { DecodedInstruction } from "#/v1-message";

// biome-ignore lint/security/noSecrets: a public program id.
const STAKE_POOL = "SPoo1Ku8WFXoNDMHPsrGSTSG1Y47rzgn41SLUNakuHy";
const POOL = base58(new Uint8Array(32).fill(7));
const LIST = base58(new Uint8Array(32).fill(8));

/// A `CleanupRemovedValidatorEntries`, as `intents-stake-pool` builds it.
const cleanup: DecodedInstruction = {
  program: STAKE_POOL,
  accounts: [account(POOL, false, false), account(LIST, false, true)],
  data: Uint8Array.from([8]),
};

const refusal = (messages: string[]) => {
  try {
    reviewFeePayerSetup(messages, PAYER);
  } catch (error) {
    if (error instanceof SetupRefused) return error.message;

    throw error;
  }

  return null;
};

describe("reviewFeePayerSetup", () => {
  it("passes an update that only the fee payer signs and that never names it", () => {
    expect(refusal([v1Message([cleanup]), v1Message([cleanup])])).toBeNull();
  });

  it("refuses a message with another signer", () => {
    expect(refusal([v1Message([cleanup], { extraSigner: true })])).toMatch(
      /setup message 1 has another signer than the fee payer/
    );
  });

  it("refuses a message for another fee payer", () => {
    const other = base58(new Uint8Array(32).fill(4));

    expect(refusal([v1Message([cleanup], { payer: other })])).toMatch(/another signer/);
  });

  it("refuses an instruction that names the fee payer, which could spend its SOL", () => {
    const transfer: DecodedInstruction = {
      program: "11111111111111111111111111111111",
      accounts: [account(PAYER, true, true), account(POOL, false, true)],
      data: Uint8Array.from([2, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]),
    };

    expect(refusal([v1Message([cleanup]), v1Message([transfer])])).toMatch(
      /setup message 2 names the fee payer in an instruction/
    );
  });

  it("refuses a priority fee", () => {
    expect(refusal([v1Message([cleanup], { priorityFee: 1n })])).toMatch(/sets a fee or a budget/);
  });

  it("refuses more messages than a stake pool update needs", () => {
    expect(refusal(Array.from({ length: 33 }, () => v1Message([cleanup])))).toMatch(
      /holds 33 messages/
    );
  });
});
