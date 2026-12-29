// What a confirmation says before the owner signs a scope change: when it applies, whether it can
// be undone, what it costs, and what the owner must know. The words come from the edits alone, so
// every control of the page says them the same way.

import { formatAmount } from "@intents/command/model/holdings";

import type { DelayedEdit } from "@/devnet/scope-change";
import {
  type CurrentScope,
  delayedEdit,
  editsProblem,
  editWarning,
  entriesAdded,
  type ScopeEdit,
} from "@/devnet/scope-edit";
import { entryEffectOf, ruleOfEntry } from "@/model/scope-rule";

export interface ChangeTerms {
  /// The edit that waits for the scope's delay, or `null` when everything applies at once.
  delayed: DelayedEdit | null;
  timing: string;
  undo: string;
  cost: string | null;
  warnings: string[];
  problem: string | null;
}

const LAMPORTS_PER_SOL = 1_000_000_000;

const hours = (count: number) => (count === 1 ? "1 hour" : `${count} hours`);

const solText = (lamports: bigint) => `${formatAmount(Number(lamports) / LAMPORTS_PER_SOL, 4)} SOL`;

const FOR_EVER: ReadonlySet<ScopeEdit["kind"]> = new Set(["setLock", "setAuthority"]);

function timingOf(edits: readonly ScopeEdit[], delayed: DelayedEdit | null, delay: number): string {
  if (delayed === null) return "Applies as soon as you sign.";

  const rest = edits.length > 1 ? " The rest applies as soon as you sign." : "";

  return `Signing starts this change. It waits ${hours(delay)}. Then sign again on this page to finish it. You can cancel it until then.${rest}`;
}

/// The rent that the change holds and the rent that it returns, from `entryRent` lamports for each
/// entry. `held` counts the entries of each rule that the scope holds.
function costOf(
  edits: readonly ScopeEdit[],
  entryRent: bigint | undefined,
  held: ReadonlyMap<string, number>
): string | null {
  if (entryRent === undefined) return null;

  const added = entriesAdded(edits);
  const removed = edits
    .flatMap((edit) => (edit.kind === "narrow" ? edit.remove : []))
    .reduce((count, text) => count + removedCount(text, held), 0);
  const parts = [
    ...(added.length === 0
      ? []
      : [
          `Holds ${solText(BigInt(added.length) * entryRent)}, which you get back when you remove it.`,
        ]),
    ...(removed === 0 ? [] : [`You get back ${solText(BigInt(removed) * entryRent)}.`]),
  ];

  return parts.length === 0 ? null : parts.join(" ");
}

/// A rule removes each allow entry of it. A restriction text removes that one restriction.
const removedCount = (text: string, held: ReadonlyMap<string, number>): number =>
  entryEffectOf(text).effect === "allow" ? (held.get(ruleOfEntry(text)) ?? 0) : 1;

export function changeTerms(
  edits: readonly ScopeEdit[],
  scope: CurrentScope,
  entryRent: bigint | undefined
): ChangeTerms {
  const delayed = edits.map((edit) => delayedEdit(edit, scope)).find((edit) => edit !== null);
  const held = new Map<string, number>();
  for (const { rule } of scope.rules) held.set(rule, (held.get(rule) ?? 0) + 1);

  return {
    delayed: delayed ?? null,
    timing: timingOf(edits, delayed ?? null, scope.loosenDelayHours),
    undo: edits.some((edit) => FOR_EVER.has(edit.kind))
      ? "This cannot be undone."
      : "You can change this later.",
    cost: costOf(edits, entryRent, held),
    warnings: edits.map(editWarning).filter((warning) => warning !== null),
    problem: editsProblem(edits, scope),
  };
}
