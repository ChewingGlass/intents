// What a signed text does to the bunker's own scope, in the sentences that the preview shows: what
// the bunker can still do, when the change applies, and the rent that it holds or returns. The
// one-way confirmation and the stranding refusal come from the same classification
// (`scope-outcome.ts`).

import type { IntentRequest } from "@intents/command/fill/prepare";
import { formatAmount } from "@intents/command/model/holdings";

import type { Catalog } from "@/model/publisher-catalog";
import { classifyScopeText, type ScopeBefore } from "@/model/scope-outcome";
import { unlimitedPayouts } from "@/model/scope-reach";
import { applyText, type ScopeState } from "@/model/scope-state";

export interface ScopeNotes {
  lines: string[];
  /// The allow rules that the text adds once its delay passes, when a part of it waits.
  waiting: { added: string[] } | null;
  /// Whether the text adds a guard to the bunker's own scope, such as a first spending cap does.
  turnsGuardOn: boolean;
}

/// The note of a text that turns the guard on. `rent` is the rent cap that the text states, which
/// holds the rent of the guard's config and of the vault's counter.
export const guardOnLine = (rent: string | null): string =>
  `It turns on the spending guard of this bunker, so each later text runs through it. Its config and counter hold ${rent === null ? "rent" : `up to ${rent} of rent`}.`;

const LAMPORTS_PER_SOL = 1_000_000_000;

const solText = (lamports: bigint) => `${formatAmount(Number(lamports) / LAMPORTS_PER_SOL, 4)} SOL`;

const hours = (count: number) => (count === 1 ? "1 hour" : `${count} hours`);

const entryCount = (state: ScopeState) => state.allows.length + state.restrictions.length;

const allowRules = (state: ScopeState) => state.allows.map(({ rule }) => rule);

function rentLine(before: ScopeState, after: ScopeState, entryRent: bigint | null): string | null {
  const added = entryCount(after) - entryCount(before);
  if (entryRent === null || added === 0) return null;

  const lamports = BigInt(Math.abs(added)) * entryRent;

  return added > 0
    ? `It holds ${solText(lamports)} of rent, which you get back when you remove the rules.`
    : `You get back ${solText(lamports)} of rent.`;
}

/// The state that `intents` leave once any delay passes.
function finishedState(before: ScopeBefore, intents: readonly IntentRequest[]): ScopeState {
  const undelayed = { ...before.state, loosenDelayHours: 0 };

  return applyText(undelayed, before.labeled, intents, before.own).state;
}

const entriesOf = (state: ScopeState) =>
  JSON.stringify([state.allows.map(({ rule }) => rule), state.restrictions, state.guards]);

/// Whether `intents` change the rules, the restrictions or the guards of the bunker's own scope while
/// it still follows another scope, which then decides what the bunker can do.
export function changesFollowerEntries(
  before: ScopeBefore,
  intents: readonly IntentRequest[]
): boolean {
  const after = finishedState(before, intents);

  return after.follows !== null && entriesOf(after) !== entriesOf(before.state);
}

/// The sends that a text which adds a restriction leaves without any limit, so the owner can block
/// them.
function unlimitedLine(finished: ScopeState, catalog: Catalog, restricts: boolean): string | null {
  const open = unlimitedPayouts(finished, catalog);
  if (!restricts || open.length === 0) return null;

  return `These sends have no limit: ${open.map((action) => action.title).join(", ")}. Block each one to stop it.`;
}

/// The notes of `intents` for the bunker of `before`, or `null` when the text does not change its
/// scope. `entryRent` is the rent of one scope entry in lamports, when the wallet read it.
export function scopeNotes(
  before: ScopeBefore,
  intents: readonly IntentRequest[],
  catalog: Catalog,
  entryRent: bigint | null
): ScopeNotes | null {
  const outcome = classifyScopeText(before, intents, catalog);
  if (outcome === null || outcome.kind === "stranding") return null;

  const applied = applyText(before.state, before.labeled, intents, before.own);
  const finished = finishedState(before, intents);
  const restricts = applied.tightenings.some(({ kind }) => kind === "restrictionAdded");
  const held = allowRules(before.state);
  const added = allowRules(finished).filter((rule) => !held.includes(rule));
  const timing = applied.waits
    ? `This change waits ${hours(before.state.loosenDelayHours)}. Then sign it again to finish it. You can cancel it until then.`
    : "It applies as soon as you sign.";
  // The one-way confirmation states what the bunker can still do, so the notes do not repeat it.
  const still =
    outcome.kind === "oneWay"
      ? []
      : outcome.still.map(({ label, answer }) => `${label}: ${answer}.`);

  return {
    lines: [
      ...still,
      timing,
      ...[
        rentLine(before.state, finished, entryRent),
        unlimitedLine(finished, catalog, restricts),
      ].filter((line) => line !== null),
    ],
    waiting: applied.waits ? { added } : null,
    turnsGuardOn: applied.tightenings.some(({ kind }) => kind === "guardAdded"),
  };
}
