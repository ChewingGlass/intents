// Every way a devnet call fails. `DevnetError` carries one failure, and `describe` must name each
// kind, so a new kind with no message breaks the build.

import type { RunFirst } from "@intents/command/run-first";

/// A builder's refusal, such as the Squads builder's `unchecked`, with its code and its message.
export interface BuilderRefusal {
  code: string;
  message: string;
}

export type DevnetFailure =
  | { kind: "rpc"; method: string; reason: string }
  | { kind: "rateLimited"; method: string }
  | { kind: "transaction"; signature: string; reason: string }
  | {
      kind: "service";
      code: string;
      message: string;
      findings: readonly string[];
      /** The failing lines of the program logs. The shown text leaves them out. */
      logs: readonly string[];
      /** The builder's own refusal, when a builder refused the plan. */
      refusal: BuilderRefusal | null;
      /** The action that the person runs first, when the refusal names one. */
      runFirst?: RunFirst;
    }
  | { kind: "wallet"; reason: string }
  /** `address` holds too little SOL. `need` is a sentence that says what it needs the SOL for. */
  | { kind: "underfunded"; need: string; address: string }
  /** An ML-DSA-44 owner whose key the wallet cannot find. */
  | { kind: "unregisteredOwnerKey"; wallet: string }
  | { kind: "staleNonce" }
  | { kind: "bookChanged" }
  /** The preview's validity window ended. `signed` is true when the owner had already signed. */
  | { kind: "previewExpired"; signed: boolean }
  /** The sending node does not know the blockhash of a transaction that the owner signed. */
  | { kind: "blockhashNotFound" }
  | { kind: "notOnDevnet"; reason: string };

/// The codes of the service errors that the wallet branches on. The service sets each one, and a
/// test of the service asserts the same list.
export const BRANCHING_SERVICE_CODES = [
  "previewExpired",
  "relayUnavailable",
  "cancelUnpaid",
  "runFirst",
] as const;

type BranchingServiceCode = (typeof BRANCHING_SERVICE_CODES)[number];

/// Whether `failure` is a service refusal with `code`.
export const hasServiceCode = (failure: DevnetFailure, code: BranchingServiceCode): boolean =>
  failure.kind === "service" && failure.code === code;

export const PREVIEW_EXPIRED_COPY = {
  unsigned: "This preview expired. Refresh to get a new one.",
  signed:
    "This preview expired while you were signing, so Bunker did not use that signature. Refresh to get a new one.",
};

/// An RPC node or Kora refuses a transaction with this message when it does not know the blockhash.
export const UNKNOWN_BLOCKHASH = /blockhash ?not ?found/i;

/// Whether `error` says that the owner must refresh the preview and sign again: the validity window
/// ended, or the node did not know the blockhash of a transaction that the owner signed.
export function isPreviewExpired(error: unknown): boolean {
  if (!(error instanceof DevnetError)) return false;

  const { failure } = error;
  return (
    failure.kind === "previewExpired" ||
    failure.kind === "blockhashNotFound" ||
    hasServiceCode(failure, "previewExpired")
  );
}

/// Whether `error` says that a node or Kora did not know a transaction's blockhash.
export function isBlockhashNotFound(error: unknown): boolean {
  if (!(error instanceof DevnetError)) return false;

  const { failure } = error;
  return (
    failure.kind === "blockhashNotFound" ||
    (failure.kind === "service" && UNKNOWN_BLOCKHASH.test(failure.message))
  );
}

function assertNever(value: never): never {
  throw new Error(`unhandled failure ${JSON.stringify(value)}`);
}

const LAMPORTS_SHORTFALL = /insufficient lamports (\d+), need (\d+)/;
const PROGRAM_LOGS = /: \d+ log messages?:[\s\S]*$/;
const solOf = (lamports: string | undefined) => Number(lamports) / 1e9;

function describeRpc(method: string, reason: string): string {
  const shortfall = LAMPORTS_SHORTFALL.exec(reason);
  if (shortfall !== null)
    return `The account that pays has ${solOf(shortfall[1])} SOL, and this step needs ${solOf(shortfall[2])} SOL. Add SOL to it, then try again.`;

  return `Devnet refused ${method}: ${reason.replace(PROGRAM_LOGS, "")}`;
}

export function describe(failure: DevnetFailure): string {
  switch (failure.kind) {
    case "rpc":
      return describeRpc(failure.method, failure.reason);
    case "rateLimited":
      return `Devnet is limiting requests (${failure.method}). Wait a moment and try again.`;
    case "transaction":
      return `The transaction failed: ${failure.reason}`;
    case "service":
      if (hasServiceCode(failure, "previewExpired")) return PREVIEW_EXPIRED_COPY.signed;

      return [
        failure.message,
        ...failure.findings.filter((finding) => !failure.message.includes(finding)),
      ].join("\n");
    case "previewExpired":
      return failure.signed ? PREVIEW_EXPIRED_COPY.signed : PREVIEW_EXPIRED_COPY.unsigned;
    case "blockhashNotFound":
      return "Devnet could not match the transaction to a recent block, so nothing ran. Refresh the preview and sign again.";
    case "unregisteredOwnerKey":
      return `${failure.wallet} has no key on devnet. Restore the key from its 24 words to open your bunker.`;
    case "staleNonce":
      return "Another transaction ran first, or this one expired. Check the new preview and sign again.";
    case "bookChanged":
      return "Your labels changed after you signed, so this expired. Check the new preview and sign again.";
    case "underfunded":
      return `${failure.need} Send it to ${failure.address}, then try again.`;
    case "wallet":
    case "notOnDevnet":
      return failure.reason;
    default:
      return assertNever(failure);
  }
}

/// A transaction that failed, as Explorer opens it: the base64 message that ran or would run, and
/// the signature once it landed.
export interface FailedTransaction {
  message: string | null;
  signature: string | null;
}

export class DevnetError extends Error {
  constructor(
    readonly failure: DevnetFailure,
    readonly transactionMessage: string | null = null
  ) {
    super(describe(failure));
  }
}

/// `transactionMessage` is the base64 message of the transaction that failed, when the caller has it.
export function fail(failure: DevnetFailure, transactionMessage: string | null = null): never {
  throw new DevnetError(failure, transactionMessage);
}

/// The transaction behind `error`, or `null` when no transaction failed.
export function failedTransaction(error: unknown): FailedTransaction | null {
  if (!(error instanceof DevnetError)) return null;

  const signature = error.failure.kind === "transaction" ? error.failure.signature : null;
  if (error.transactionMessage === null && signature === null) return null;

  return { message: error.transactionMessage, signature };
}

/// Runs `call`, which sends the transaction of the base64 `transactionMessage`. A failure that names
/// a message keeps it, because that is the one that ran, such as in the service's simulation.
export async function sendingMessage<T>(
  transactionMessage: string,
  call: () => Promise<T>
): Promise<T> {
  try {
    return await call();
  } catch (error) {
    if (!(error instanceof DevnetError) || error.transactionMessage !== null) throw error;

    switch (error.failure.kind) {
      case "rpc":
      case "transaction":
      case "service":
      case "staleNonce":
      case "blockhashNotFound":
        throw new DevnetError(error.failure, transactionMessage);
      case "rateLimited":
      case "wallet":
      case "underfunded":
      case "unregisteredOwnerKey":
      case "bookChanged":
      case "previewExpired":
      case "notOnDevnet":
        throw error;
      default:
        return assertNever(error.failure);
    }
  }
}

/// The address that `error` asks the person to send SOL to, or `null` when it asks for none.
export function addressToFund(error: unknown): string | null {
  return error instanceof DevnetError && error.failure.kind === "underfunded"
    ? error.failure.address
    : null;
}

/// Any failure as text.
export function describeUnknown(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/// The action that `error` asks the person to run first, or `null` when it asks for none.
export function runFirstOf(error: unknown): RunFirst | null {
  return error instanceof DevnetError && error.failure.kind === "service"
    ? (error.failure.runFirst ?? null)
    : null;
}
