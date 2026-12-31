// Who a bunker can pay and how much each send can move, read from its entries. An action passes
// when one allow entry passes and every restriction of it holds, so a limit on a send is a
// restriction. It holds whichever allow entry permits the send.

import type { ReadLimit } from "@/devnet/scope-limits";
import { bookLimitText, inputDemands } from "@/model/book-limit";
import { limitsSentence } from "@/model/limit-words";
import { payoutOf } from "@/model/payouts";
import type { Catalog, CatalogAction, CatalogProvider } from "@/model/publisher-catalog";
import { parseRule, restrictionText, rulePermits } from "@/model/scope-rule";

/// An entry of the scope with its limits read from its interface. `hash` is the Base58 SHA-256 of
/// a stored restriction, which names it in a removal when its text cannot compile again.
export interface HeldEntry {
  rule: string;
  limits: readonly ReadLimit[];
  hash?: string;
}

/// The entries of a scope with their limits read, apart by their effect. A restriction without
/// limits is a deny.
export interface HeldScope {
  allows: readonly HeldEntry[];
  restrictions: readonly HeldEntry[];
}

export type Reach = "anyone" | "limited" | "labeled" | "none";

export interface ReachRow {
  action: CatalogAction;
  reach: Reach;
}

const IN_LABEL_BOOK = 5;
const AT_MOST = 2;
const BELOW = 1;
/// The builder's text of each operator, in the order of the registry's `ScopeOp`.
const OPERATOR_TEXTS = ["==", "<", "<=", ">", ">="] as const;

/// Whether the action pays an address that the intent states, as a send does.
export const paysSomeone = (action: CatalogAction): boolean => payoutOf(action.definition) !== null;

const permits = (entry: HeldEntry, provider: CatalogProvider): boolean => {
  const rule = parseRule(entry.rule);

  return rule !== null && rulePermits(rule, provider.candidate);
};

const toLabeled = (limit: ReadLimit) => limit.operator === IN_LABEL_BOOK;

function reachOfEntry(entry: HeldEntry): Reach {
  if (entry.limits.length === 0) return "anyone";

  return entry.limits.some(toLabeled) ? "labeled" : "limited";
}

/// Only a limit on the recipient narrows who a restriction lets the bunker pay.
function reachOfRestriction(restriction: HeldEntry, recipients: readonly string[]): Reach {
  if (restriction.limits.length === 0) return "none";
  if (restriction.limits.some(toLabeled)) return "labeled";

  return restriction.limits.some((limit) => recipients.includes(limit.name)) ? "limited" : "anyone";
}

const RANK: Record<Reach, number> = { none: 0, labeled: 1, limited: 2, anyone: 3 };

export const widest = (reaches: readonly Reach[]): Reach =>
  reaches.reduce<Reach>((best, reach) => (RANK[reach] > RANK[best] ? reach : best), "none");

const narrowest = (reaches: readonly Reach[]): Reach =>
  reaches.reduce<Reach>((worst, reach) => (RANK[reach] < RANK[worst] ? reach : worst), "anyone");

/// Who the bunker can pay with `provider`: the widest allow entry, cut by every restriction of it.
/// The registry checks the limits of the allow entry and of every restriction on the same address,
/// so an allow entry whose label book limits ask for two kinds on one input lets no send pass.
function providerReach(
  held: HeldScope,
  provider: CatalogProvider,
  recipients: readonly string[]
): Reach {
  const restrictions = held.restrictions.filter((entry) => permits(entry, provider));
  const restricted = restrictions.flatMap((entry) => entry.limits);
  const allows = held.allows
    .filter((entry) => permits(entry, provider))
    .filter((entry) => inputDemands([...entry.limits, ...restricted]) !== null);

  return narrowest([
    widest(allows.map(reachOfEntry)),
    ...restrictions.map((entry) => reachOfRestriction(entry, recipients)),
  ]);
}

/// Each action that pays someone, with who this bunker can pay with it.
export function payReach(held: HeldScope, catalog: Catalog): ReachRow[] {
  return catalog.actions.flatMap((action) => {
    const payout = payoutOf(action.definition);
    if (payout === null) return [];

    const reaches = action.providers.map((provider) =>
      providerReach(held, provider, payout.recipients)
    );

    return [{ action, reach: widest(reaches) }];
  });
}

/// The limits of the entries that bound the amount of a send, as sentences.
export function sendLimits(held: HeldScope, catalog: Catalog): string[] {
  const entries = [...held.allows, ...held.restrictions];

  return catalog.actions.filter(paysSomeone).flatMap((action) =>
    entries
      .filter((entry) => action.providers.some((provider) => permits(entry, provider)))
      .filter((entry) =>
        entry.limits.some((limit) => limit.operator === AT_MOST || limit.operator === BELOW)
      )
      .map((entry) => `${action.title}: ${limitsSentence(entry.limits)}`)
  );
}

/// A limit as the registry's builder reads it, or `null` for a value that the page cannot write
/// back, such as the hash of a string.
function builderText(limit: ReadLimit): string | null {
  if (limit.operator === IN_LABEL_BOOK)
    return limit.value === null ? null : `${limit.name} ${bookLimitText(limit.value)}`;

  const operator = OPERATOR_TEXTS[limit.operator];
  if (operator === undefined || limit.value === null || limit.value.includes(" ")) return null;

  return `${limit.name} ${operator} ${limit.value}`;
}

/// The text of a held restriction, or `null` when a limit has no text that the page can write.
export function heldRestrictionText(restriction: HeldEntry): string | null {
  const limits = restriction.limits.map(builderText);
  if (limits.some((text) => text === null)) return null;

  return restrictionText(
    restriction.rule,
    limits.flatMap((text) => (text === null ? [] : [text]))
  );
}

/// The kinds that the label book limits of `held` name, once each.
export const bookLimitKinds = (held: HeldScope): string[] => [
  ...new Set(
    [...held.allows, ...held.restrictions]
      .flatMap((entry) => entry.limits)
      .filter(toLabeled)
      .flatMap((limit) => (limit.value === null ? [] : [limit.value]))
  ),
];
