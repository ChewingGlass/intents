// Who a bunker can pay and how much each send can move, read from its entries, and the change that
// limits its sends. An action passes when one allow entry passes and every restriction of it holds,
// so a limit on a send is a restriction. It holds whichever allow entry permits the send.

import type { ReadLimit } from "@/devnet/scope-limits";
import { bookKindOfText, bookLimitText, inputDemands } from "@/model/book-limit";
import { limitsSentence, limitWords } from "@/model/limit-words";
import { payoutOf } from "@/model/payouts";
import type { Catalog, CatalogAction, CatalogProvider } from "@/model/publisher-catalog";
import { RECIPIENT_KIND } from "@/model/recipients";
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
const EQUAL = 0;
const AT_MOST = 2;
const BELOW = 1;
/// The builder's text of each operator, in the order of the registry's `ScopeOp`.
const OPERATOR_TEXTS = ["==", "<", "<=", ">", ">="] as const;

/// Whether the action pays an address that the intent states, as a send does.
export const paysSomeone = (action: CatalogAction): boolean => payoutOf(action.definition) !== null;

/// Whether the action has an amount of a token that it states, which a limit can bound.
export function amountLimitable(action: CatalogAction): boolean {
  const inputs = action.definition?.inputs ?? [];
  const amount = inputs.find((input) => input.name === "amount");
  const unit = amount?.display?.amount;

  return (
    inputs.some((input) => input.name === "mint" && input.type === "mint") &&
    unit !== undefined &&
    "mint" in unit &&
    (unit.mint === "{inputs.mint}" || unit.mint === "mint")
  );
}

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
function reachOfRestriction(restriction: HeldEntry, recipient: string): Reach {
  if (restriction.limits.length === 0) return "none";
  if (restriction.limits.some(toLabeled)) return "labeled";

  return restriction.limits.some((limit) => limit.name === recipient) ? "limited" : "anyone";
}

const RANK: Record<Reach, number> = { none: 0, labeled: 1, limited: 2, anyone: 3 };

export const widest = (reaches: readonly Reach[]): Reach =>
  reaches.reduce<Reach>((best, reach) => (RANK[reach] > RANK[best] ? reach : best), "none");

const narrowest = (reaches: readonly Reach[]): Reach =>
  reaches.reduce<Reach>((worst, reach) => (RANK[reach] < RANK[worst] ? reach : worst), "anyone");

/// Who the bunker can pay with `provider`: the widest allow entry, cut by every restriction of it.
/// The registry checks the limits of the allow entry and of every restriction on the same address,
/// so an allow entry whose label book limits ask for two kinds on one input lets no send pass.
function providerReach(held: HeldScope, provider: CatalogProvider, recipient: string): Reach {
  const restrictions = held.restrictions.filter((entry) => permits(entry, provider));
  const restricted = restrictions.flatMap((entry) => entry.limits);
  const allows = held.allows
    .filter((entry) => permits(entry, provider))
    .filter((entry) => inputDemands([...entry.limits, ...restricted]) !== null);

  return narrowest([
    widest(allows.map(reachOfEntry)),
    ...restrictions.map((entry) => reachOfRestriction(entry, recipient)),
  ]);
}

/// Each action that pays someone, with who this bunker can pay with it.
export function payReach(held: HeldScope, catalog: Catalog): ReachRow[] {
  return catalog.actions.flatMap((action) => {
    const payout = payoutOf(action.definition);
    if (payout === null) return [];

    const reaches = action.providers.map((provider) =>
      providerReach(held, provider, payout.recipient)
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

/// The restrictions that limit every send that this bunker can make.
export interface SendChange {
  add: string[];
  /// The pay actions that the change blocks, because they cannot take the limits.
  blocked: CatalogAction[];
  problem: string | null;
}

/// `limitsFor` answers the builder texts of the limits of an action, or `null` when the action
/// cannot take them. Such an action gets a deny, so no send escapes the limit.
interface Planning {
  held: HeldScope;
  catalog: Catalog;
  limitsFor: (action: CatalogAction) => string[] | null;
}

/// Whether the scope lets some send of `action` through: an allow entry permits a provider, and no
/// deny names it.
const canRun = (held: HeldScope, action: CatalogAction): boolean =>
  action.providers.some(
    (provider) =>
      held.allows.some((entry) => permits(entry, provider)) &&
      !held.restrictions.some((entry) => entry.limits.length === 0 && permits(entry, provider))
  );

/// Adds a restriction of each send that the bunker can make, and keeps every entry. A send whose
/// restriction the scope holds already is left out.
export function limitSends(planning: Planning): SendChange {
  const { held, catalog, limitsFor } = planning;
  const sends = catalog.actions.filter(paysSomeone).filter((action) => canRun(held, action));
  if (sends.length === 0)
    return { add: [], blocked: [], problem: "This bunker cannot send now. Allow sending first." };

  const heldTexts = new Set(held.restrictions.map(heldRestrictionText));
  const planned = sends.map((action) => {
    const limits = limitsFor(action);
    const rule = `interface:${action.id}@^${action.major}`;

    return { action, rule, limits: limits ?? [], text: restrictionText(rule, limits ?? []) };
  });
  const contradicted = planned
    .map(({ action, rule, limits }) => ({ action, held: contradiction(held, rule, limits) }))
    .find(({ held }) => held !== null);
  if (contradicted?.held != null)
    return {
      add: [],
      blocked: [],
      problem: `${contradicted.action.title} already has the limit "${limitWords(contradicted.held)}". No send could pass both, so remove that limit first, then add this one.`,
    };

  const added = planned.filter(({ text }) => !heldTexts.has(text));
  if (added.length === 0)
    return { add: [], blocked: [], problem: "Every send of this bunker has this limit already." };

  return {
    add: added.map(({ text }) => text),
    blocked: added.filter(({ limits }) => limits.length === 0).map(({ action }) => action),
    problem: null,
  };
}

/// A held limit of an entry of `rule` that a limit among `limits` contradicts: an `==` limit of a
/// restriction on the same input that states another value, or a label book limit of an entry on
/// the same input that names another kind. Both cannot hold on one address, so no step passes.
function contradiction(held: HeldScope, rule: string, limits: readonly string[]): ReadLimit | null {
  const fixed = limits.flatMap((text) => {
    const [name = "", operator, ...value] = text.split(" ");

    return operator === "==" ? [{ name, value: value.join(" ") }] : [];
  });
  const kinds = limits.flatMap((text) => {
    const [name = "", ...rest] = text.split(" ");
    const kind = bookKindOfText(rest.join(" "));

    return kind === undefined ? [] : [{ name, kind }];
  });
  const ofRule = (entries: readonly HeldEntry[]) =>
    entries.filter((entry) => entry.rule === rule).flatMap((entry) => entry.limits);
  const otherValue = (limit: ReadLimit) =>
    fixed.some(
      ({ name, value }) => limit.name === name && limit.operator === EQUAL && limit.value !== value
    );
  const otherKind = (limit: ReadLimit) =>
    kinds.some(
      ({ name, kind }) =>
        limit.name === name && limit.operator === IN_LABEL_BOOK && limit.value !== kind
    );

  return (
    ofRule(held.restrictions).find((limit) => otherValue(limit) || otherKind(limit)) ??
    ofRule(held.allows).find(otherKind) ??
    null
  );
}

/// The limits that keep each send to the bunker's labeled addresses.
export function labelsLimit(action: CatalogAction): string[] | null {
  const payout = payoutOf(action.definition);

  return payout === null ? null : [`${payout.recipient} ${bookLimitText(RECIPIENT_KIND)}`];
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

/// The limits that let each send move only `mint`, at most `amount` of it.
export const amountLimit =
  (mint: string, amount: string) =>
  (action: CatalogAction): string[] | null =>
    amountLimitable(action) ? [`amount <= ${amount}`, `mint == ${mint}`] : null;
