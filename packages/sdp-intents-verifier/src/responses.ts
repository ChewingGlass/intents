import { VerifyError } from "#/error";
import type {
  BunkerAddresses,
  BunkerRelayStep,
  LandedIntentOutputs,
  OwnedBunker,
  OwnedBunkersStep,
  OwnerMessages,
  OwnerReviewStep,
  OwnerSignature,
  OwnerSignatureStep,
  Range,
  ReviewedFlowStep,
  ReviewedMovement,
  ShieldedStatement,
  SignedForm,
  SigningReviewStep,
  VerifiedIntent,
  VerifiedTransaction,
  VerifyStep,
} from "#/types";

interface RpcAccount {
  owner: string;
  lamports: number | bigint;
  data: [string, "base64"];
}

type RpcResponse =
  | { kind: "accounts"; accounts: (RpcAccount | null)[] }
  | { kind: "error"; message: string };

function record(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function strings(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((entry) => typeof entry === "string");
}

function position(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

function range(value: unknown): value is Range {
  return record(value) && position(value.start) && position(value.end);
}

function note(value: unknown): boolean {
  return (
    record(value) &&
    typeof value.owner === "string" &&
    typeof value.asset === "string" &&
    typeof value.amount === "string" &&
    typeof value.data === "string"
  );
}

function leg(value: unknown): boolean {
  return (
    record(value) &&
    typeof value.account === "string" &&
    typeof value.asset === "string" &&
    typeof value.amount === "string"
  );
}

function shielded(value: unknown): value is ShieldedStatement {
  return (
    record(value) &&
    typeof value.protocol === "string" &&
    typeof value.spender === "string" &&
    record(value.circuit) &&
    typeof value.circuit.publisher === "string" &&
    typeof value.circuit.name === "string" &&
    typeof value.circuit.version === "string" &&
    typeof value.circuit.provingKeys === "string" &&
    Array.isArray(value.notes) &&
    value.notes.every(note) &&
    Array.isArray(value.deposits) &&
    value.deposits.every(leg) &&
    Array.isArray(value.withdrawals) &&
    value.withdrawals.every(leg)
  );
}

function intent(value: unknown): value is VerifiedIntent {
  return (
    record(value) &&
    position(value.verify) &&
    range(value.built) &&
    range(value.segment) &&
    (value.spend === null || shielded(value.spend))
  );
}

function verified(value: unknown): value is VerifiedTransaction {
  return (
    record(value) &&
    typeof value.message === "string" &&
    Array.isArray(value.intents) &&
    value.intents.every(intent) &&
    Array.isArray(value.unverified) &&
    value.unverified.every(position)
  );
}

function landedIntent(value: unknown): value is LandedIntentOutputs {
  return (
    record(value) &&
    record(value.outputs) &&
    record(value.absent) &&
    Object.values(value.outputs).every(
      (entry) => typeof entry === "string" || typeof entry === "boolean"
    ) &&
    Object.values(value.absent).every((entry) => typeof entry === "string")
  );
}

function answer(value: unknown): Record<string, unknown> {
  if (!record(value)) {
    throw new VerifyError("badOutput", "the verifier returned an invalid response");
  }

  if (
    record(value.error) &&
    typeof value.error.code === "string" &&
    typeof value.error.message === "string"
  ) {
    throw new VerifyError(value.error.code, value.error.message);
  }

  return value;
}

export function parseStep(value: unknown): VerifyStep {
  const response = answer(value);

  if (strings(response.fetch)) return { fetch: response.fetch };
  if (verified(response.verified)) return { verified: response.verified };

  throw new VerifyError("badOutput", "the verifier returned an invalid verification step");
}

function flowStep(value: unknown): value is ReviewedFlowStep {
  return (
    record(value) &&
    position(value.start) &&
    position(value.count) &&
    value.count > 0 &&
    typeof value.recovery === "boolean" &&
    typeof value.key === "string"
  );
}

export function parseSigningReview(value: unknown): SigningReviewStep {
  const response = answer(value);
  if (strings(response.fetch)) return { fetch: response.fetch };

  const result = response.reviewed;
  if (
    record(result) &&
    strings(result.signers) &&
    result.signers.length > 0 &&
    (result.verified === undefined || verified(result.verified)) &&
    (result.known === undefined || strings(result.known)) &&
    (result.book === undefined || result.book === null || typeof result.book === "string") &&
    (result.flow === undefined || result.flow === null || flowStep(result.flow))
  ) {
    return {
      reviewed: {
        signers: result.signers,
        verified: result.verified ?? null,
        known: result.known ?? [],
        book: result.book ?? null,
        flow: result.flow ?? null,
      },
    };
  }

  throw new VerifyError("badOutput", "the verifier returned an invalid signing review");
}

export function parseLanded(value: unknown): LandedIntentOutputs[] {
  const response = answer(value);

  if (Array.isArray(response.intents) && response.intents.every(landedIntent))
    return response.intents;

  throw new VerifyError("badOutput", "the verifier returned invalid landed outputs");
}

function vaultIndex(value: unknown): value is number {
  return position(value) && value <= 255;
}

function bunkerAddresses(value: unknown): value is BunkerAddresses {
  return (
    record(value) &&
    typeof value.bunker === "string" &&
    vaultIndex(value.vaultIndex) &&
    typeof value.vault === "string"
  );
}

export function parseBunker(value: unknown): BunkerAddresses {
  const response = answer(value);

  if (bunkerAddresses(response)) {
    return { bunker: response.bunker, vaultIndex: response.vaultIndex, vault: response.vault };
  }

  throw new VerifyError("badOutput", "the verifier returned invalid bunker addresses");
}

export function parseOwnedBunkers(value: unknown): OwnedBunkersStep {
  const response = answer(value);
  if (strings(response.fetch)) return { fetch: response.fetch };

  const owned = (entry: unknown): entry is OwnedBunker =>
    bunkerAddresses(entry) && typeof Reflect.get(entry, "createKey") === "string";
  if (Array.isArray(response.bunkers) && response.bunkers.every(owned)) {
    return {
      bunkers: response.bunkers.map((entry) => ({
        bunker: entry.bunker,
        vaultIndex: entry.vaultIndex,
        vault: entry.vault,
        createKey: entry.createKey,
      })),
    };
  }

  throw new VerifyError("badOutput", "the verifier returned an invalid list of bunkers");
}

export function parseBunkerRelay(value: unknown): BunkerRelayStep {
  const response = answer(value);
  if (strings(response.fetch)) return { fetch: response.fetch };

  const relay = response.relay;
  if (relay === null) return { relay };
  if (!record(relay) || !bunkerAddresses(relay) || typeof relay.feePayer !== "string") {
    throw new VerifyError("badOutput", "the verifier returned an invalid bunker relay");
  }

  const base = {
    bunker: relay.bunker,
    vaultIndex: relay.vaultIndex,
    vault: relay.vault,
    feePayer: relay.feePayer,
  };
  if (
    relay.kind === "open" &&
    typeof relay.openOwner === "string" &&
    typeof relay.openCreateKey === "string" &&
    typeof relay.signature === "string" &&
    strings(relay.coSigners)
  ) {
    return {
      relay: {
        ...base,
        kind: "open",
        openOwner: relay.openOwner,
        openCreateKey: relay.openCreateKey,
        coSigners: relay.coSigners,
        signature: relay.signature,
      },
    };
  }

  if (
    relay.kind === "execute" &&
    (relay.openOwner === null || typeof relay.openOwner === "string") &&
    (relay.openCreateKey === null || typeof relay.openCreateKey === "string") &&
    (relay.openOwner === null) === (relay.openCreateKey === null) &&
    (relay.signature === null || typeof relay.signature === "string") &&
    (relay.signatureBuffer === null || typeof relay.signatureBuffer === "string") &&
    (relay.signature === null) !== (relay.signatureBuffer === null) &&
    typeof relay.commitment === "string" &&
    strings(relay.coSigners)
  ) {
    return {
      relay: {
        ...base,
        kind: "execute",
        openOwner: relay.openOwner,
        openCreateKey: relay.openCreateKey,
        coSigners: relay.coSigners,
        signature: relay.signature,
        signatureBuffer: relay.signatureBuffer,
        commitment: relay.commitment,
      },
    };
  }

  throw new VerifyError("badOutput", "the verifier returned an invalid bunker relay");
}

export function parseIntentAmounts(
  value: unknown
): { fetch: string[] } | { inputs: Record<string, unknown> } {
  const response = answer(value);
  if (strings(response.fetch)) return { fetch: response.fetch };
  if (record(response.inputs)) return { inputs: response.inputs };
  throw new VerifyError("badOutput", "the verifier returned invalid intent inputs");
}

export function parseOwnerReview(value: unknown): OwnerReviewStep {
  const response = answer(value);
  if (strings(response.fetch)) return { fetch: response.fetch };

  const result = response.reviewed;
  if (
    !record(result) ||
    typeof result.text !== "string" ||
    typeof result.nonce !== "string" ||
    typeof result.hardwareReadable !== "boolean"
  )
    throw new VerifyError("badOutput", "the verifier returned invalid owner text");

  const reviewed = {
    text: result.text,
    nonce: result.nonce,
    hardwareReadable: result.hardwareReadable,
  };
  if (result.commitment === undefined) return { reviewed, execution: null };
  if (
    typeof result.display === "string" &&
    typeof result.commitment === "string" &&
    strings(result.guarantees) &&
    strings(result.coSigners) &&
    Array.isArray(result.keptOutputs) &&
    result.keptOutputs.every(keptOutput) &&
    Array.isArray(result.movements) &&
    result.movements.every(movement)
  ) {
    return {
      reviewed,
      execution: {
        display: result.display,
        guarantees: result.guarantees,
        keptOutputs: result.keptOutputs,
        commitment: result.commitment,
        coSigners: result.coSigners,
        movements: result.movements,
      },
    };
  }

  throw new VerifyError("badOutput", "the verifier returned invalid execution details");
}

function movement(value: unknown): value is ReviewedMovement {
  return (
    record(value) &&
    (value.direction === "gives" || value.direction === "gets") &&
    position(value.condition) &&
    typeof value.mint === "string" &&
    typeof value.mintReference === "string" &&
    typeof value.amount === "string" &&
    /^\d+$/.test(value.amount) &&
    (value.decimals === null || (position(value.decimals) && value.decimals <= 255))
  );
}

function keptOutput(value: unknown): value is { name: string; kind: string; value: string } {
  return (
    record(value) &&
    typeof value.name === "string" &&
    typeof value.kind === "string" &&
    typeof value.value === "string"
  );
}

export function parseProgramAddress(value: unknown): string {
  const response = answer(value);

  if (typeof response.address === "string") return response.address;

  throw new VerifyError("badOutput", "the verifier returned no program address");
}

export function parseRegistryInterface(value: unknown): Record<string, unknown> {
  const response = answer(value);
  if (record(response.interface)) return response.interface;

  throw new VerifyError("badOutput", "the verifier returned no interface document");
}

/// The form of a wallet's signed message, and whether a hardware wallet shows its text.
export function parseSignedMessage(
  value: unknown
): Omit<OwnerSignature, "signature" | "ownerKind"> {
  const response = answer(value);
  const form = response.signedForm;

  if (signedForm(form) && typeof response.hardwareReadable === "boolean")
    return { signedForm: form, hardwareReadable: response.hardwareReadable };

  throw new VerifyError("badOutput", "the verifier returned an invalid signed form");
}

export function parseOwnerSignatureStep(value: unknown): OwnerSignatureStep {
  const refusal = record(value) && record(value.error) ? value.error : null;
  if (
    refusal !== null &&
    (refusal.code === "unknownOwnerKind" || refusal.code === "wrongOwnerSignature") &&
    typeof refusal.message === "string"
  )
    return { check: { kind: refusal.code, message: refusal.message } };

  const response = answer(value);
  if (strings(response.fetch)) return { fetch: response.fetch };

  const verified = response.verified;
  if (record(verified) && byte(verified.ownerKind))
    return { check: { kind: "verified", ownerKind: verified.ownerKind } };

  throw new VerifyError("badOutput", "the verifier returned an invalid owner signature check");
}

function byte(value: unknown): value is number {
  return typeof value === "number" && Number.isInteger(value) && value >= 0 && value <= 255;
}

function signedForm(value: unknown): value is SignedForm {
  if (!record(value)) return false;

  switch (value.kind) {
    case "text":
      return true;
    case "offchainV0":
      return (
        typeof value.applicationDomain === "string" &&
        (value.format === 0 || value.format === 1 || value.format === 2) &&
        strings(value.signers)
      );
    case "offchainV1":
      return strings(value.signers);
    default:
      return false;
  }
}

export function parseOwnerMessages(value: unknown): OwnerMessages {
  const response = answer(value);

  if (typeof response.derivation === "string") {
    if (response.spend === undefined) return { derivation: response.derivation };
    if (typeof response.spend === "string")
      return { derivation: response.derivation, spend: response.spend };
  }

  throw new VerifyError("badOutput", "the verifier returned invalid owner messages");
}

function validLamports(value: unknown): value is number | bigint {
  return typeof value === "bigint"
    ? value >= 0n && value <= 18_446_744_073_709_551_615n
    : typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

function rpcAccount(value: unknown): value is RpcAccount | null {
  return (
    value === null ||
    (record(value) &&
      typeof value.owner === "string" &&
      validLamports(value.lamports) &&
      Array.isArray(value.data) &&
      value.data.length === 2 &&
      typeof value.data[0] === "string" &&
      value.data[1] === "base64")
  );
}

export function parseRpcResponse(value: unknown, status: number): RpcResponse {
  if (record(value)) {
    if ("error" in value) {
      if (record(value.error) && typeof value.error.message === "string") {
        return { kind: "error", message: value.error.message };
      }

      throw new VerifyError("rpc", `getMultipleAccounts returned an invalid RPC error (${status})`);
    }

    if (
      record(value.result) &&
      Array.isArray(value.result.value) &&
      value.result.value.every(rpcAccount)
    ) {
      return { kind: "accounts", accounts: value.result.value };
    }
  }

  throw new VerifyError("rpc", `getMultipleAccounts returned an invalid response (${status})`);
}
