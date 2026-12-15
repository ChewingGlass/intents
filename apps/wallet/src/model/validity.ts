// How long a prepared text stays valid, as the page shows it. The service chooses the window and
// the page's review bounds it.

/// The last seconds, in which the page says that the preview is about to expire.
export const EXPIRING_SECONDS = 60;

export type Validity =
  | { kind: "fresh"; secondsLeft: number }
  | { kind: "expiring"; secondsLeft: number }
  /** `late` is true when the wallet returned a signature after the window ended. */
  | { kind: "expired"; late: boolean }
  | { kind: "refreshing" }
  /** The chain's time is unknown, so the page shows no countdown. The service and verifier decide. */
  | { kind: "untimed" };

export interface ValidityInput {
  /// The end of the window in Unix seconds.
  expiresAt: number;
  /// The chain's time in milliseconds, or `null` when it is unknown.
  nowMs: number | null;
  refreshing: boolean;
  /// The owner signed and the window had ended, so the signature is refused.
  lateSignature: boolean;
}

export function validityAt(input: ValidityInput): Validity {
  if (input.refreshing) return { kind: "refreshing" };

  if (input.lateSignature) return { kind: "expired", late: true };
  if (input.nowMs === null) return { kind: "untimed" };

  const secondsLeft = Math.ceil(input.expiresAt - input.nowMs / 1000);
  if (secondsLeft <= 0) return { kind: "expired", late: false };

  return { kind: secondsLeft <= EXPIRING_SECONDS ? "expiring" : "fresh", secondsLeft };
}

/// Whether the owner can sign the text now.
export const canSign = (validity: Validity): boolean =>
  validity.kind === "fresh" || validity.kind === "expiring" || validity.kind === "untimed";

/// `4:32` for 272 seconds.
export function countdown(secondsLeft: number): string {
  const seconds = String(secondsLeft % 60).padStart(2, "0");
  return `${Math.floor(secondsLeft / 60)}:${seconds}`;
}

const VOLATILE_LINE = /^(Valid|Nonce):/;

/// The lines of `next` that `previous` lacks, without the lines that change on every preview.
export function changedLines(previous: string, next: string): string[] {
  const before = new Set(previous.split("\n"));
  return next.split("\n").filter((line) => !before.has(line) && !VOLATILE_LINE.test(line));
}
