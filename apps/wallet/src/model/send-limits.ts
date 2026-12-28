// Who a bunker can pay and how much each send can move, read from its entries, and the change that
// limits its sends. An action passes when one entry passes, so a limit holds only when no wider
// entry permits the same action.

import type { ReadLimit } from "@/devnet/scope-limits";
import { limitsSentence } from "@/model/limit-words";
import type { Catalog, CatalogAction, CatalogProvider } from "@/model/publisher-catalog";
import { entryText, parseRule, rulePermits } from "@/model/scope-rule";

/// An entry of the scope with its limits read from its interface.
export interface HeldEntry {
  rule: string;
  limits: readonly ReadLimit[];
}

export type Reach = "anyone" | "limited" | "contacts" | "none";

export interface ReachRow {
  action: CatalogAction;
  reach: Reach;
}

const RECIPIENT = "to";
const IN_LABEL_BOOK = 5;
const AT_MOST = 2;
const BELOW = 1;
const MAX_LIMITS = 4;
/// The builder's text of each operator, in the order of the registry's `ScopeOp`.
const OPERATOR_TEXTS = ["==", "<", "<=", ">", ">="] as const;
/// The actions that a change keeps when it removes a publisher's rule: the bunker's own list and
/// its contacts. Without them the bunker could not allow anything again or add a contact.
const KEPT_NAMES = [/^scope\./, /^labels\./];

/// Whether the action pays an address that the intent states, as a send does.
export const paysSomeone = (action: CatalogAction): boolean =>
  action.definition?.inputs.some(
    (input) => input.name === RECIPIENT && input.type === "address" && input.signer !== true
  ) ?? false;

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

const toContacts = (limit: ReadLimit) =>
  limit.name === RECIPIENT && limit.operator === IN_LABEL_BOOK;

function reachOfEntry(entry: HeldEntry): Reach {
  if (entry.limits.length === 0) return "anyone";

  return entry.limits.some(toContacts) ? "contacts" : "limited";
}

const RANK: Record<Reach, number> = { none: 0, contacts: 1, limited: 2, anyone: 3 };

const widest = (reaches: readonly Reach[]): Reach =>
  reaches.reduce<Reach>((best, reach) => (RANK[reach] > RANK[best] ? reach : best), "none");

/// Each action that pays someone, with who this bunker can pay with it.
export function payReach(entries: readonly HeldEntry[], catalog: Catalog): ReachRow[] {
  return catalog.actions.filter(paysSomeone).map((action) => ({
    action,
    reach: widest(
      action.providers.flatMap((provider) =>
        entries.filter((entry) => permits(entry, provider)).map(reachOfEntry)
      )
    ),
  }));
}

/// The limits of the entries that bound the amount of a send, as sentences.
export function sendLimits(entries: readonly HeldEntry[], catalog: Catalog): string[] {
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
  if (limit.operator === IN_LABEL_BOOK) return `${limit.name} in label book`;

  const operator = OPERATOR_TEXTS[limit.operator];
  if (operator === undefined || limit.value === null || limit.value.includes(" ")) return null;

  return `${limit.name} ${operator} ${limit.value}`;
}

/// The change that limits every send that this bunker can make. `limitsFor` answers the builder
/// texts of the limits of an action, or `null` when the action cannot take them, which drops it.
export interface SendChange {
  add: string[];
  replace: string[];
  remove: string[];
  /// The pay actions that the change drops, because they cannot take the limits.
  dropped: CatalogAction[];
  problem: string | null;
}

const nameOf = (id: string) => id.split("/")[1] ?? id;

function mergedLimits(held: readonly ReadLimit[], added: readonly string[]): string[] | null {
  const addedNames = new Set(added.map((text) => text.split(" ")[0]));
  const kept = held.filter((limit) => !addedNames.has(limit.name)).map(builderText);
  if (kept.some((text) => text === null)) return null;

  return [...kept.flatMap((text) => (text === null ? [] : [text])), ...added];
}

interface Planning {
  entries: readonly HeldEntry[];
  catalog: Catalog;
  limitsFor: (action: CatalogAction) => string[] | null;
}

const paidBy = (entry: HeldEntry, catalog: Catalog): CatalogAction[] =>
  catalog.actions
    .filter(paysSomeone)
    .filter((action) => action.providers.some((provider) => permits(entry, provider)));

/// Removes or replaces every entry that permits a send. A removed publisher's rule takes its other
/// actions with it, so the change keeps the actions that change the bunker's list and contacts.
export function limitSends(planning: Planning): SendChange {
  const { entries, catalog, limitsFor } = planning;
  const change: SendChange = { add: [], replace: [], remove: [], dropped: [], problem: null };
  const permitted = (action: CatalogAction, without: ReadonlySet<string>) =>
    entries.some(
      (entry) => !without.has(entry.rule) && action.providers.some((one) => permits(entry, one))
    );

  const removedRules = new Set<string>();
  for (const entry of entries) {
    const paid = paidBy(entry, catalog);
    const rule = parseRule(entry.rule);
    if (paid.length === 0 || rule === null) continue;

    if (rule.kind === "org") {
      removedRules.add(entry.rule);
      change.remove.push(entry.rule);
      for (const action of paid) {
        const limits = limitsFor(action);
        if (limits === null) change.dropped.push(action);
        else change.add.push(entryText(`interface:${action.id}@^${action.major}`, limits));
      }

      continue;
    }

    const [action] = paid;
    const limits = action === undefined ? null : limitsFor(action);
    if (action === undefined || limits === null) {
      removedRules.add(entry.rule);
      change.remove.push(entry.rule);
      if (action !== undefined) change.dropped.push(action);

      continue;
    }

    const merged = mergedLimits(entry.limits, limits);
    if (merged === null || merged.length > MAX_LIMITS)
      return {
        ...change,
        problem: `${action.title} already has limits that this page cannot keep. Remove it first, then add the limit again.`,
      };

    change.replace.push(entryText(entry.rule, merged));
  }

  const kept = catalog.actions.filter(
    (action) =>
      KEPT_NAMES.some((pattern) => pattern.test(nameOf(action.id))) &&
      permitted(action, new Set()) &&
      !permitted(action, removedRules)
  );
  change.add.push(...kept.map((action) => `interface:${action.id}@^${action.major}`));
  change.add = withoutHeldRules(change.add, entries, removedRules);

  return change;
}

/// An added entry whose rule the scope keeps would sit beside a wider entry, so it is left out.
/// The entries of removed rules are gone by then, but the narrow runs after the widen and would
/// remove the added entry with them, so the change adds no entry of a removed rule.
function withoutHeldRules(
  added: readonly string[],
  entries: readonly HeldEntry[],
  removed: ReadonlySet<string>
): string[] {
  const held = new Set(entries.map((entry) => entry.rule));

  return [...new Set(added)].filter((text) => {
    const rule = text.split(" where ")[0] ?? text;

    return !held.has(rule) && !removed.has(rule);
  });
}

/// The limits that keep each send to the bunker's contacts.
export const contactsLimit = (action: CatalogAction): string[] | null =>
  paysSomeone(action) ? [`${RECIPIENT} in label book`] : null;

/// The limits that let each send move only `mint`, at most `amount` of it.
export const amountLimit =
  (mint: string, amount: string) =>
  (action: CatalogAction): string[] | null =>
    amountLimitable(action) ? [`amount <= ${amount}`, `mint == ${mint}`] : null;
