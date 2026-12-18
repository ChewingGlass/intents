// The page's review of the transaction that `submit` answers for a send without the relay. The page
// builds it from the reviewed prepared message, the owner's signature and the envelope. It takes only
// the message account of `Verify` from the service: that account hashes the wallet's nonce, which the
// page does not read, and `Verify` fails when it is wrong.

import { base58, fromBase58, fromBase64 } from "#/encoding";
import { concat } from "#/transaction-layout";
import {
  type DecodedAccount,
  type DecodedInstruction,
  type DecodedV1Message,
  decodeV1Message,
} from "#/v1-message";
import {
  type AddressDeriver,
  type CreateScope,
  createOwnScope,
  type ExpectedInstruction,
  guardRegistration,
  reviewBudget,
  sameInstruction,
  utf8,
  VectorCreateRefused,
  type VectorPrograms,
} from "#/vector-create-review";

/// The message account of `Verify` before `submit` binds it (`MESSAGE_PLACEHOLDER` in `check-call`).
const MESSAGE_PLACEHOLDER = base58(new Uint8Array(32).fill(255));
const MESSAGE_ACCOUNT = 1;
/// The `VerifyRequestV2` head: the envelope length at bytes 2..4, and the envelope at byte 8.
const ENVELOPE_LENGTH_START = 2;
const ENVELOPE_LENGTH_END = 4;
const ENVELOPE_START = 8;
const MAX_ENVELOPE_BYTES = 0xffff;

export class VectorSubmitRefused extends Error {
  constructor(reason: string) {
    super(`The service's transaction is refused: ${reason}`);
    this.name = "VectorSubmitRefused";
  }
}

export interface VectorSubmitRequest {
  /// The base64 unsigned message of prepare, which the page reviewed against the text.
  prepared: string;
  /// The base64 message of the service's submit answer.
  submitted: string;
  /// The owner's signature of the text, and the envelope that the owner's wallet signed around it.
  signature: Uint8Array;
  envelope: Uint8Array;
  /// The page payer's signature buffer, or `null` for an Ed25519 owner. `Verify` reads the signature
  /// from it when the prepared `Verify` names it.
  signatureBuffer: string | null;
  /// The instructions that the service can run before `Verify`, each list one choice. The page
  /// builds each list itself. A request without such instructions passes `[[]]`.
  setups: readonly (readonly ExpectedInstruction[])[];
}

/// Refuses a submitted message that is not the prepared message with the owner's signature, after
/// one of the setups. Throws `VectorSubmitRefused`.
export function reviewVectorSubmit(request: VectorSubmitRequest): void {
  const prepared = decode(request.prepared, "the prepared message");
  const submitted = decode(request.submitted, "the submitted message");
  const [verify, ...afterVerify] = prepared.instructions;
  if (verify === undefined) throw new VectorSubmitRefused("the prepared message has no Verify");

  const setup = request.setups.find(
    (choice) => choice.length + prepared.instructions.length === submitted.instructions.length
  );
  if (setup === undefined)
    throw new VectorSubmitRefused("it holds other instructions than the reviewed transaction");

  const boundMessage = submitted.instructions[setup.length]?.accounts[MESSAGE_ACCOUNT]?.address;
  if (boundMessage === undefined)
    throw new VectorSubmitRefused("its Verify has no message account");

  const expected = [
    ...setup,
    {
      ...verify,
      accounts: verify.accounts.map(bindingTo(boundMessage)),
      data: signedData(verify, request),
    },
    ...afterVerify,
  ];
  expected.forEach((instruction, at) => {
    const found = submitted.instructions[at];
    if (found === undefined || !sameInstruction(found, instruction))
      throw new VectorSubmitRefused(`instruction ${at + 1} is not the reviewed one`);
  });

  if (submitted.accounts[0]?.address !== prepared.accounts[0]?.address)
    throw new VectorSubmitRefused("it has another fee payer than the reviewed transaction");

  const roles = expectedRoles(prepared.accounts.map(bindingTo(boundMessage)), setup);
  if (!sameRoles(submitted.accounts, roles))
    throw new VectorSubmitRefused("it holds other accounts or roles than the reviewed transaction");

  try {
    reviewBudget(submitted, "the submitted message");
  } catch (error) {
    if (error instanceof VectorCreateRefused) throw new VectorSubmitRefused(error.reason);

    throw error;
  }
}

function decode(encoded: string, label: string): DecodedV1Message {
  try {
    return decodeV1Message(fromBase64(encoded));
  } catch (cause) {
    throw new VectorSubmitRefused(
      `${label} does not decode: ${cause instanceof Error ? cause.message : String(cause)}`
    );
  }
}

const bindingTo =
  (boundMessage: string) =>
  (account: DecodedAccount): DecodedAccount =>
    account.address === MESSAGE_PLACEHOLDER ? { ...account, address: boundMessage } : account;

/// The prepared `Verify` data with the envelope after its head, and the owner's signature at its
/// end unless the signature buffer holds it. `signed_text.rs` in `check-call` writes it so.
function signedData(verify: DecodedInstruction, request: VectorSubmitRequest): Uint8Array {
  const { data } = verify;
  const emptyEnvelope = data.slice(ENVELOPE_LENGTH_START, ENVELOPE_LENGTH_END);
  if (data.length < ENVELOPE_START || emptyEnvelope.some((byte) => byte !== 0))
    throw new VectorSubmitRefused("the prepared Verify has no empty envelope");

  if (request.envelope.length > MAX_ENVELOPE_BYTES)
    throw new VectorSubmitRefused("the envelope is too long");

  const buffered =
    request.signatureBuffer !== null &&
    verify.accounts.some((account) => account.address === request.signatureBuffer);
  const length = new Uint8Array(2);
  new DataView(length.buffer).setUint16(0, request.envelope.length, true);

  return concat([
    data.slice(0, ENVELOPE_LENGTH_START),
    length,
    data.slice(ENVELOPE_LENGTH_END, ENVELOPE_START),
    request.envelope,
    data.slice(ENVELOPE_START),
    buffered ? new Uint8Array() : request.signature,
  ]);
}

type Role = Pick<DecodedAccount, "signer" | "writable">;

/// A role holds for a whole message. So each account takes the roles of the prepared message and
/// of the setup together.
function expectedRoles(
  prepared: readonly DecodedAccount[],
  setup: readonly ExpectedInstruction[]
): Map<string, Role> {
  const fromSetup = setup.flatMap((instruction) => [
    { address: instruction.program, signer: false, writable: false },
    ...instruction.accounts,
  ]);

  return [...prepared, ...fromSetup].reduce((roles, account) => {
    const known = roles.get(account.address);

    return roles.set(account.address, {
      signer: (known?.signer ?? false) || account.signer,
      writable: (known?.writable ?? false) || account.writable,
    });
  }, new Map<string, Role>());
}

const sameRoles = (found: readonly DecodedAccount[], expected: Map<string, Role>): boolean =>
  found.length === expected.size &&
  found.every((account) => {
    const wanted = expected.get(account.address);

    return wanted?.signer === account.signer && wanted.writable === account.writable;
  });

/// The setups that a `Migrate` to `target` can run before `Verify`. The service adds the scope or
/// the guard counter only when it does not exist yet, so each list is one choice.
export async function migrationSetups(
  deriver: AddressDeriver,
  programs: VectorPrograms,
  target: CreateScope,
  payer: string,
  systemWallet: string
): Promise<ExpectedInstruction[][]> {
  if (target.kind === "shared") {
    const registration = guardRegistration(deriver, target, payer, systemWallet);

    return registration.length === 0 ? [[]] : [[], registration];
  }

  const ownScope = deriver.programAddress(programs.registry, [
    utf8("scope"),
    fromBase58(systemWallet),
  ]);
  const defaults = deriver.programAddress(programs.registry, [utf8("scope defaults")]);

  return [[], [await createOwnScope(programs.registry, payer, systemWallet, ownScope, defaults)]];
}
