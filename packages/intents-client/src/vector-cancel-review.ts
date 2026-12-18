// The page's review of the transaction that cancels a Vector wallet's unsent texts. The service
// builds it and the owner signs its text, so the page checks that the transaction runs the cancel
// and, when the relay is paid, one registry `execute` with no step that pays the relay fee.

import type { Verifier } from "@intents/verifier";
import { fromBase58 } from "#/encoding";
import { type FeeOnlyExecute, readFeeOnlyExecute } from "#/fee-only-execute";
import { concat, equal } from "#/transaction-layout";
import { type DecodedAccount, type DecodedInstruction, decodeV1Message } from "#/v1-message";
import type { VectorPrograms } from "#/vector-create-review";

const INSTRUCTIONS_SYSVAR = "Sysvar1nstructions1111111111111111111111111";
const SYSTEM_PROGRAM = "11111111111111111111111111111111";
/// Vector's `Verify` tag and the `Cancel` head of `VerifyRequestV2`, with an empty envelope.
const UNPAID_VERIFY_DATA = Uint8Array.from([0, 3, 0, 0, 0, 0, 0, 0]);
const ADVANCE_DATA = Uint8Array.from([0, ...Array(8).fill(0xff)]);
/// A `Passthrough` that signs as the system wallet and holds one call.
const PASSTHROUGH_HEAD = [1, 1, 1, 1];
/// The call's account count and its `u16` data length.
const CALL_HEAD_LENGTH = 3;
const LAMPORTS_PER_SOL = 1_000_000_000n;
const SOL_DECIMALS = 9;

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

/// The relay line of a cancel text, as the registry renders it: the whole SOL, then the fraction
/// without trailing zeros.
export function relayLine({ lamports, recipient }: CancelRelayFee): string {
  const fraction = (lamports % LAMPORTS_PER_SOL)
    .toString()
    .padStart(SOL_DECIMALS, "0")
    .replace(/0+$/, "");
  const whole = (lamports / LAMPORTS_PER_SOL).toString();

  return `Relay: ${fraction === "" ? whole : `${whole}.${fraction}`} SOL to ${recipient}`;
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

  const feePayer = payer.address;
  const verifyAccounts = verify.accounts.map(addressOf);
  const fixed = [request.wallet, undefined, INSTRUCTIONS_SYSVAR, request.lane ?? request.wallet];
  if (
    verify.program !== request.verifier ||
    !fixed.every((address, index) => address === undefined || verifyAccounts[index] === address)
  )
    throw new VectorCancelRefused("does not verify this wallet's cancel text");

  checkAdvance(advance, request);
  const after = verifyAccounts.slice(fixed.length);

  if (payment === undefined) {
    const buffer = deriver.programAddress(request.verifier, [
      new TextEncoder().encode("signature"),
      fromBase58(feePayer),
    ]);
    if (!equal(verify.data, UNPAID_VERIFY_DATA))
      throw new VectorCancelRefused("does not verify this wallet's cancel text");

    if (after.length > 1 || (after.length === 1 && after[0] !== buffer))
      throw new VectorCancelRefused("names an account that a cancel does not read");

    return { feePayer, relay: null };
  }

  const execute = relayExecute(payment, request);
  const relay = relayFee(execute, request, feePayer);
  checkRelayedVerify(deriver, request, { data: verify.data, after, execute, relay });

  return { feePayer, relay };
}

function checkAdvance(advance: DecodedInstruction, request: VectorCancelRequest): void {
  const expected = [
    request.wallet,
    ...(request.lane === null ? [] : [request.lane]),
    INSTRUCTIONS_SYSVAR,
  ];
  const addresses = advance.accounts.map(addressOf);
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

/// The registry `execute` that a relayed cancel runs, with its accounts and its arguments.
interface RelayExecute {
  accounts: DecodedAccount[];
  args: FeeOnlyExecute;
}

/// The one call of a `Passthrough` that signs as the system wallet. It must be the registry's
/// `execute` with no step, so nothing else runs as the wallet.
function relayExecute(payment: DecodedInstruction, request: VectorCancelRequest): RelayExecute {
  const [sysvar, vector, program, ...accounts] = payment.accounts;
  const executeData = payment.data.slice(PASSTHROUGH_HEAD.length + CALL_HEAD_LENGTH);
  const callHead = [accounts.length, executeData.length & 0xff, executeData.length >> 8];
  if (
    payment.program !== request.programs.vector ||
    sysvar?.address !== INSTRUCTIONS_SYSVAR ||
    vector?.address !== request.wallet ||
    program?.address !== request.programs.registry ||
    !equal(payment.data, concat([Uint8Array.from([...PASSTHROUGH_HEAD, ...callHead]), executeData]))
  )
    throw new VectorCancelRefused("runs something other than one registry execute as the wallet");

  const args = readFeeOnlyExecute(executeData);
  if (args === null) throw new VectorCancelRefused("runs an execute that is not fee only");

  return { accounts, args };
}

/// The relay fee of the `execute`. The relayer pays the network fee and appears nowhere else in the
/// `execute`. The system wallet is the principal, so it pays the fee.
function relayFee(
  { accounts, args }: RelayExecute,
  request: VectorCancelRequest,
  feePayer: string
): CancelRelayFee {
  const [payer, rentPayer, system, ...remaining] = accounts;
  const principal = args.principal === null ? undefined : remaining[args.principal];
  if (
    payer?.address !== feePayer ||
    accounts.slice(1).some((account) => account.address === feePayer) ||
    rentPayer?.address !== request.systemWallet ||
    system?.address !== SYSTEM_PROGRAM ||
    principal?.address !== request.systemWallet
  )
    throw new VectorCancelRefused("pays from another account than the vault or to another payer");

  if (args.relayFee === null || args.relayFee === 0n) throw new VectorCancelRefused("pays nothing");

  return { lamports: args.relayFee, recipient: feePayer };
}

interface RelayedVerify {
  data: Uint8Array;
  /// The accounts of `Verify` after its nonce slot.
  after: readonly string[];
  execute: RelayExecute;
  relay: CancelRelayFee;
}

/// The `Verify` of a relayed cancel. Its text is the relay line. Its accounts after the nonce slot
/// are the pause, the registry, then each account of the `execute` once, then the registry.
function checkRelayedVerify(
  deriver: Pick<Verifier, "programAddress">,
  request: VectorCancelRequest,
  { data, after, execute, relay }: RelayedVerify
): void {
  const text = new TextEncoder().encode(relayLine(relay));
  // Vector's `Verify` tag, then the `RelayedCancel` head: an empty envelope, the text length, zeros.
  const head = [0, 4, 0, 0, text.length & 0xff, text.length >> 8, 0, 0];
  if (!equal(data, concat([Uint8Array.from(head), text])))
    throw new VectorCancelRefused("does not verify the relay line of this cancel");

  const pause = deriver.programAddress(request.verifier, [new TextEncoder().encode("pause")]);
  const tail = new Set([...execute.accounts.map(addressOf), request.programs.registry]);
  const expected = [pause, request.programs.registry, ...tail];
  if (
    after.length !== expected.length ||
    !expected.every((address, index) => after[index] === address)
  )
    throw new VectorCancelRefused("names accounts other than the pause and the execute's accounts");
}

const addressOf = (account: DecodedAccount): string => account.address;
