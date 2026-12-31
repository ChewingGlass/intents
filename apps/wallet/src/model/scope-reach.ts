// What a governing scope still lets the bunker do: pay out from its vault, add a label, and change
// its own list. A limit that no intent can pass counts as a block, and so does an operator that the
// registry does not know.

import type { ReadLimit } from "@/devnet/scope-limits";
import { type Payout, payoutOf } from "@/model/payouts";
import type { Catalog, CatalogAction, CatalogProvider } from "@/model/publisher-catalog";
import { parseRule, rulePermits } from "@/model/scope-rule";
import { type ScopeState, SEND_TO_LABELED } from "@/model/scope-state";
import { type HeldEntry, type HeldScope, type Reach, widest } from "@/model/send-limits";

const EQUAL = 0;
const AT_MOST = 2;
const IN_LABEL_BOOK = 5;
const ZERO = /^0+(\.0*)?$/;

/// A book that holds a recipient of every kind.
export const ANY_LABEL: LabelsUsable = () => true;

const permits = (entry: HeldEntry, provider: CatalogProvider): boolean => {
  const rule = parseRule(entry.rule);

  return rule !== null && rulePermits(rule, provider.candidate);
};

/// Whether a send under an `in label book` limit of `kind` can reach anyone: the book holds such a
/// recipient, or the bunker can add one. `kind` is `null` for any kind.
export type LabelsUsable = (kind: string | null) => boolean;

/// Whether some intent of `payout` passes `limit`. A zero bound on the amount moves nothing.
function passes(limit: ReadLimit, payout: Payout, labelsUsable: LabelsUsable): boolean {
  if (limit.operator === IN_LABEL_BOOK) return labelsUsable(limit.value);
  if (limit.operator < EQUAL || limit.operator > IN_LABEL_BOOK) return false;

  const boundsToZero = limit.operator <= AT_MOST && ZERO.test(limit.value ?? "");

  return !(limit.name === payout.amount && boundsToZero);
}

const RANK: Record<Reach, number> = { none: 0, labeled: 1, limited: 2, anyone: 3 };

const narrowest = (reaches: readonly Reach[]): Reach =>
  reaches.reduce<Reach>((worst, reach) => (RANK[reach] < RANK[worst] ? reach : worst), "anyone");

/// Who an entry with limits lets the bunker pay, or `none` when no intent passes its limits.
function entryReach(entry: HeldEntry, payout: Payout, labelsUsable: LabelsUsable): Reach {
  if (!entry.limits.every((limit) => passes(limit, payout, labelsUsable))) return "none";

  return entry.limits.some((limit) => limit.operator === IN_LABEL_BOOK) ? "labeled" : "limited";
}

function providerReach(
  held: HeldScope,
  provider: CatalogProvider,
  payout: Payout,
  labelsUsable: LabelsUsable
): Reach {
  const allowed = held.allows
    .filter((entry) => permits(entry, provider))
    .map((entry) =>
      entry.limits.length === 0 ? "anyone" : entryReach(entry, payout, labelsUsable)
    );
  const restricted = held.restrictions
    .filter((entry) => permits(entry, provider))
    .map((entry) => (entry.limits.length === 0 ? "none" : entryReach(entry, payout, labelsUsable)));

  return narrowest([widest(allowed), ...restricted]);
}

/// Who the bunker can pay out of its vault under `held`, by the widest action that pays out.
export function payoutReach(held: HeldScope, catalog: Catalog, labelsUsable: LabelsUsable): Reach {
  return widest(
    catalog.actions.flatMap((action) => {
      const payout = payoutOf(action.definition);

      return payout === null
        ? []
        : action.providers.map((provider) => providerReach(held, provider, payout, labelsUsable));
    })
  );
}

/// The actions that pay out and that `held` lets some provider run with no limit and no restriction.
export function unlimitedPayouts(held: HeldScope, catalog: Catalog): CatalogAction[] {
  return catalog.actions.filter((action) => {
    const payout = payoutOf(action.definition);

    return (
      payout !== null &&
      action.providers.some(
        (provider) => providerReach(held, provider, payout, ANY_LABEL) === "anyone"
      )
    );
  });
}

/// Whether `held` runs some intent of the action `id` without a limit: an allow entry without limits
/// permits a provider, and no restriction names that provider. A limit can refuse the intent that a
/// later change needs, so a limited action does not count.
export function runsFreely(held: HeldScope, catalog: Catalog, id: string): boolean {
  return catalog.actions
    .filter((action) => action.id === id)
    .flatMap((action) => action.providers)
    .some(
      (provider) =>
        held.allows.some((entry) => entry.limits.length === 0 && permits(entry, provider)) &&
        !held.restrictions.some((entry) => permits(entry, provider))
    );
}

/// The actions that let the bunker allow more again: an added entry, a removed restriction, a
/// followed scope, and a handover to a key that changes the list without the bunker's scope.
const LOOSENING_ACTIONS = [
  "solana.org/scope.widen",
  "solana.org/scope.narrow",
  "solana.org/scope.story.allowPublisher",
  "solana.org/scope.story.allowAction",
  "solana.org/scope.story.allowProvider",
  "solana.org/scope.story.onlyPublisher",
  "solana.org/scope.story.onlyActions",
  "solana.org/scope.follow",
  "solana.org/scope.setAuthority",
];

const TIGHTENING_ACTIONS = [
  "solana.org/scope.narrow",
  "solana.org/scope.widen",
  "solana.org/scope.setLock",
  "solana.org/scope.story.blockAction",
  "solana.org/scope.story.blockProvider",
  ...SEND_TO_LABELED.map((id) => `solana.org/${id}`),
  "solana.org/scope.story.limitSend",
  "solana.org/scope.story.onlyPublisher",
  "solana.org/scope.story.onlyActions",
  "solana.org/scope.story.freeze",
  "solana.org/scope.story.allowLessOnly",
];

/// What the bunker can do to its own list: `any` change, `lessOnly`, or `none`.
export type ListChange = "any" | "lessOnly" | "none";

/// What the bunker can do to its own list under `governing`, which checks the change. A key other
/// than the vault controls a list that the bunker cannot change.
export function listChange(
  state: ScopeState,
  governing: HeldScope,
  catalog: Catalog,
  vault: string
): ListChange {
  const runs = (ids: readonly string[]) => ids.some((id) => runsFreely(governing, catalog, id));
  if (state.authority !== vault || state.lock === "frozen") return "none";
  if (state.lock === "editable" && runs(LOOSENING_ACTIONS)) return "any";

  return runs(TIGHTENING_ACTIONS) ? "lessOnly" : "none";
}

/// Whether the bunker can add a label to its book under `governing`.
export const addsLabels = (governing: HeldScope, catalog: Catalog): boolean =>
  runsFreely(governing, catalog, "solana.org/labels.add");
