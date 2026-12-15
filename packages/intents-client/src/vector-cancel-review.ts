// The page's review of the transaction that cancels a Vector wallet's unsent texts. The service
// builds it and the owner signs its text, so the page checks that the transaction runs the cancel
// and, when the relay is paid, one System transfer of the relay fee and nothing else.

import type { Verifier } from "@intents/verifier";
import { fromBase58 } from "#/encoding";
import { equal } from "#/transaction-layout";
import { type DecodedInstruction, decodeV1Message } from "#/v1-message";
import type { VectorPrograms } from "#/vector-create-review";

const INSTRUCTIONS_SYSVAR = "Sysvar1nstructions1111111111111111111111111";
const SYSTEM_PROGRAM = "11111111111111111111111111111111";
const UNSIGNED_VERIFY_DATA = new Uint8Array(11);
const ADVANCE_DATA = Uint8Array.from([0, ...Array(8).fill(0xff)]);
/// A `Passthrough` as the wallet signs it: the signing mode, one call, its account count and length.
const PASSTHROUGH_HEAD = [1, 1, 1, 1, 2, 12, 0];
const SYSTEM_TRANSFER = [2, 0, 0, 0];
const LAMPORT_BYTES = 8;

export class VectorCancelRefused extends Error {
  constructor(reason: string) {
    super(`The cancel transaction ${reason}.`);
    this.name = "VectorCancelRefused";
  }
}

/// The relay fee that a cancel pays from the system wallet to the fee payer.
export interface CancelRelayFee {
  lamports: bigint;
  recipient: string;
}

export interface VectorCancelRequest {
  programs: VectorPrograms;
  /// The verifier of the wallet's owner scheme.
  verifier: string;
  wallet: string;
  systemWallet: string;
  lane: string | null;
  message: Uint8Array;
}

/// What the page found in the transaction. The service chose the relay fee.
export interface ReviewedCancel {
  feePayer: string;
  relay: CancelRelayFee | null;
}

/// Refuses a transaction that is not a cancel of this wallet's nonce, with the relay fee as its only
/// payment. Throws `VectorCancelRefused`.
export function reviewVectorCancel(
  deriver: Pick<Verifier, "programAddress">,
  request: VectorCancelRequest
): ReviewedCancel {
  const message = decodeV1Message(request.message);
  const [payer] = message.accounts;
  if (message.signerCount !== 1 || payer === undefined || !payer.signer)
    throw new VectorCancelRefused("has a signer other than its fee payer");

  if (message.config.priorityFee !== null && message.config.priorityFee !== 0n)
    throw new VectorCancelRefused("pays a priority fee");

  const [verify, advance, payment, ...rest] = message.instructions;
  if (verify === undefined || advance === undefined || rest.length > 0)
    throw new VectorCancelRefused("is not a Verify, an Advance and at most one payment");

  const nonceAccount = request.lane ?? request.wallet;
  const writer = payer.address;
  const verifyAccounts = verify.accounts.map((account) => account.address);
  const fixed = [request.wallet, undefined, INSTRUCTIONS_SYSVAR, nonceAccount];
  if (
    verify.program !== request.verifier ||
    !fixed.every((address, index) => address === undefined || verifyAccounts[index] === address) ||
    !equal(verify.data, UNSIGNED_VERIFY_DATA)
  )
    throw new VectorCancelRefused("does not verify this wallet's cancel text");

  const after = verifyAccounts.slice(fixed.length);
  const buffer = deriver.programAddress(request.verifier, [
    new TextEncoder().encode("signature"),
    fromBase58(writer),
  ]);
  checkAdvance(advance, request);

  if (payment === undefined) {
    if (after.length > 1 || (after.length === 1 && after[0] !== buffer))
      throw new VectorCancelRefused("names an account that a cancel does not read");

    return { feePayer: writer, relay: null };
  }

  const scope = deriver.programAddress(request.programs.registry, [
    new TextEncoder().encode("scope"),
    fromBase58(request.systemWallet),
  ]);
  const pause = deriver.programAddress(request.verifier, [new TextEncoder().encode("pause")]);
  if (after.length !== 2 || after[0] !== pause || after[1] !== scope)
    throw new VectorCancelRefused("names accounts other than the pause and the own scope");

  return { feePayer: writer, relay: relayFee(payment, request, writer) };
}

function checkAdvance(advance: DecodedInstruction, request: VectorCancelRequest): void {
  const expected = [
    request.wallet,
    ...(request.lane === null ? [] : [request.lane]),
    INSTRUCTIONS_SYSVAR,
  ];
  const addresses = advance.accounts.map((account) => account.address);
  const writes = advance.accounts
    .slice(0, expected.length - 1)
    .every((account) => account.writable);
  if (
    advance.program !== request.programs.vector ||
    addresses.length !== expected.length ||
    !expected.every((address, index) => addresses[index] === address) ||
    !writes ||
    !equal(advance.data, ADVANCE_DATA)
  )
    throw new VectorCancelRefused("does not advance this wallet's nonce");
}

/// The one System transfer from the system wallet to the fee payer.
function relayFee(
  payment: DecodedInstruction,
  request: VectorCancelRequest,
  feePayer: string
): CancelRelayFee {
  const expected = [
    INSTRUCTIONS_SYSVAR,
    request.wallet,
    SYSTEM_PROGRAM,
    request.systemWallet,
    feePayer,
  ];
  const addresses = payment.accounts.map((account) => account.address);
  const [, , , vault, recipient] = payment.accounts;
  const head = payment.data.slice(0, PASSTHROUGH_HEAD.length);
  const transfer = payment.data.slice(PASSTHROUGH_HEAD.length);
  if (
    payment.program !== request.programs.vector ||
    addresses.length !== expected.length ||
    !expected.every((address, index) => addresses[index] === address) ||
    vault === undefined ||
    vault.signer ||
    !vault.writable ||
    recipient === undefined ||
    !recipient.writable ||
    !equal(head, Uint8Array.from(PASSTHROUGH_HEAD)) ||
    transfer.length !== SYSTEM_TRANSFER.length + LAMPORT_BYTES ||
    !equal(transfer.slice(0, SYSTEM_TRANSFER.length), Uint8Array.from(SYSTEM_TRANSFER))
  )
    throw new VectorCancelRefused("pays something other than one transfer to the fee payer");

  const lamports = new DataView(
    transfer.buffer,
    transfer.byteOffset + SYSTEM_TRANSFER.length,
    LAMPORT_BYTES
  ).getBigUint64(0, true);
  if (lamports === 0n) throw new VectorCancelRefused("pays nothing");

  return { lamports, recipient: feePayer };
}
