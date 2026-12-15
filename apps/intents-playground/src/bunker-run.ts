// One run of a Bunker request: prepare the text, sign it, then send the transaction that runs it.
// A run lives only in memory, like the calls of the registry console.

import type { PreparedText, SignedText } from "@/bunker";
import type { Outcome } from "@/run";

export type BunkerCall =
  | { kind: "prepare"; plan: object; outcome: Outcome<PreparedText> }
  | { kind: "sign"; outcome: Outcome<SignedText> }
  | { kind: "send"; outcome: Outcome<{ signature: string }> };

export type BunkerAction = "prepare" | "sign" | "send";

/// The call that the run makes next, or `null` when the run is done or a call failed.
export function nextBunkerAction(calls: readonly BunkerCall[]): BunkerAction | null {
  const last = calls.at(-1);
  if (last === undefined) return "prepare";
  if (!last.outcome.ok) return null;

  switch (last.kind) {
    case "prepare":
      return "sign";
    case "sign":
      return "send";
    case "send":
      return null;
    default:
      return last satisfies never;
  }
}

/// The text of the latest successful prepare call.
export function preparedOf(calls: readonly BunkerCall[]): PreparedText | null {
  const prepare = calls.find((call) => call.kind === "prepare");

  return prepare?.kind === "prepare" && prepare.outcome.ok ? prepare.outcome.value : null;
}

/// The signed text of the latest successful sign call.
export function signedOf(calls: readonly BunkerCall[]): SignedText | null {
  const sign = calls.find((call) => call.kind === "sign");

  return sign?.kind === "sign" && sign.outcome.ok ? sign.outcome.value : null;
}

/// Whether `request` names the system wallet, which only the Vector wallet's owner can move.
export function spendsFrom(request: object, systemWallet: string): boolean {
  return JSON.stringify(request).includes(`"${systemWallet}"`);
}

/// `request` with the owner as the fee payer, because the owner signs the transaction that runs the text.
export function withOwnerPays(request: object, owner: string): object {
  return { ...request, payers: { fee: owner } };
}
