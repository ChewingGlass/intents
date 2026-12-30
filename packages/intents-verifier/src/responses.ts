import { VerifyError } from "#/error";
import type {
  GuardStep,
  LandedIntentOutputs,
  ShieldedStatement,
  SignedForm,
  SignedVectorText,
  SigningReviewStep,
  VectorRelayStep,
  VectorServiceChoices,
  VectorTextReviewStep,
  VectorWalletIdentity,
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
  return record(value) && position(value.verify) && (value.spend === null || shielded(value.spend));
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
    Object.values(value.outputs).every((entry) => typeof entry === "string") &&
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
    (result.book === undefined || result.book === null || typeof result.book === "string")
  ) {
    return {
      reviewed: {
        signers: result.signers,
        verified: result.verified ?? null,
        known: result.known ?? [],
        book: result.book ?? null,
      },
    };
  }

  throw new VerifyError("badOutput", "the verifier returned an invalid signing review");
}

function serviceChoices(value: unknown): value is VectorServiceChoices {
  return (
    record(value) &&
    position(value.issuedAt) &&
    position(value.expiresAt) &&
    (value.relayLamports === null || typeof value.relayLamports === "string")
  );
}

const guardStep = (value: unknown): value is GuardStep =>
  record(value) && typeof value.digest === "string" && typeof value.interfaceKey === "string";

export function parseVectorTextReview(value: unknown): VectorTextReviewStep {
  const response = answer(value);
  if (strings(response.fetch)) return { fetch: response.fetch };

  const result = response.reviewed;
  if (
    record(result) &&
    typeof result.text === "string" &&
    typeof result.display === "string" &&
    Array.isArray(result.guarantees) &&
    result.guarantees.every(strings) &&
    typeof result.systemWallet === "string" &&
    typeof result.feePayer === "string" &&
    typeof result.commitment === "string" &&
    serviceChoices(result.serviceChosen) &&
    Array.isArray(result.guardSteps) &&
    result.guardSteps.every(guardStep)
  ) {
    return {
      reviewed: {
        text: result.text,
        display: result.display,
        guarantees: result.guarantees,
        systemWallet: result.systemWallet,
        feePayer: result.feePayer,
        commitment: result.commitment,
        serviceChosen: result.serviceChosen,
        guardSteps: result.guardSteps,
      },
    };
  }

  throw new VerifyError("badOutput", "the verifier returned an invalid Vector text review");
}

export function parseVectorRelay(value: unknown): VectorRelayStep {
  const response = answer(value);
  if (strings(response.fetch)) return { fetch: response.fetch };

  const relay = response.relay;
  if (
    record(relay) &&
    typeof relay.feePayer === "string" &&
    strings(relay.coSigners) &&
    typeof relay.signature === "string" &&
    (relay.signatureBuffer === null || typeof relay.signatureBuffer === "string") &&
    typeof relay.commitment === "string"
  ) {
    return {
      relay: {
        feePayer: relay.feePayer,
        coSigners: relay.coSigners,
        signature: relay.signature,
        signatureBuffer: relay.signatureBuffer,
        commitment: relay.commitment,
      },
    };
  }

  throw new VerifyError("badOutput", "the verifier returned an invalid Vector relay");
}

export function parseLanded(value: unknown): LandedIntentOutputs[] {
  const response = answer(value);

  if (Array.isArray(response.intents) && response.intents.every(landedIntent))
    return response.intents;

  throw new VerifyError("badOutput", "the verifier returned invalid measured outputs");
}

export function parseIntentAmounts(
  value: unknown
): { fetch: string[] } | { inputs: Record<string, unknown> } {
  const response = answer(value);
  if (strings(response.fetch)) return { fetch: response.fetch };
  if (record(response.inputs)) return { inputs: response.inputs };
  throw new VerifyError("badOutput", "the verifier returned invalid intent inputs");
}

export function parseGuardSteps(value: unknown): { fetch: string[] } | { guardSteps: GuardStep[] } {
  const response = answer(value);
  if (strings(response.fetch)) return { fetch: response.fetch };
  if (Array.isArray(response.guardSteps) && response.guardSteps.every(guardStep))
    return { guardSteps: response.guardSteps };
  throw new VerifyError("badOutput", "the verifier returned invalid guard steps");
}

/// A schedule's stated action read back: its intent at exact versions and its digest.
export interface StatedAction {
  intent: { interface: string; implementation: string; inputs: Record<string, unknown> };
  digest: string;
}

export function parseStatedAction(value: unknown): { fetch: string[] } | { stated: StatedAction } {
  const response = answer(value);
  if (strings(response.fetch)) return { fetch: response.fetch };

  const { intent, digest } = response;
  if (
    record(intent) &&
    typeof intent.interface === "string" &&
    typeof intent.implementation === "string" &&
    record(intent.inputs) &&
    typeof digest === "string"
  )
    return {
      stated: {
        intent: {
          interface: intent.interface,
          implementation: intent.implementation,
          inputs: intent.inputs,
        },
        digest,
      },
    };

  throw new VerifyError("badOutput", "the verifier returned no stated action");
}

export function parseInterfaceKey(value: unknown): string {
  const response = answer(value);

  if (typeof response.key === "string") return response.key;

  throw new VerifyError("badOutput", "the verifier returned no interface key");
}

export function parseProgramAddress(value: unknown): string {
  const response = answer(value);

  if (typeof response.address === "string") return response.address;

  throw new VerifyError("badOutput", "the verifier returned no program address");
}

export function parseVectorWallet(value: unknown): VectorWalletIdentity {
  const { wallet } = answer(value);
  if (
    record(wallet) &&
    typeof wallet.systemWallet === "string" &&
    typeof wallet.verifier === "string" &&
    typeof wallet.key === "string" &&
    typeof wallet.index === "number"
  ) {
    const { systemWallet, verifier, key, index } = wallet;

    return { systemWallet, verifier, key, index };
  }

  throw new VerifyError("badOutput", "the verifier returned no Vector wallet");
}

export function parseRegistryInterface(value: unknown): Record<string, unknown> {
  const response = answer(value);
  if (record(response.interface)) return response.interface;

  throw new VerifyError("badOutput", "the verifier returned no interface document");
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

/// The form of a wallet's signed bytes, and whether a hardware wallet shows its text.
export function parseSignedVectorText(value: unknown): SignedVectorText {
  const response = answer(value);
  const form = response.signedForm;

  if (signedForm(form) && typeof response.hardwareReadable === "boolean")
    return { signedForm: form, hardwareReadable: response.hardwareReadable };

  throw new VerifyError("badOutput", "the verifier returned an invalid signed form");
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
