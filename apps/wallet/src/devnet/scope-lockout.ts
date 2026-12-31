// The check of every planned text that changes the bunker's own scope. It refuses a text after which
// the bunker could never move its funds again, and a guard that would refuse every text. It answers
// a one-way change, which the owner confirms before the wallet signs it (`one-way-confirmation.ts`).

import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import type { IntentRequest } from "@intents/command/fill/prepare";

import { readCatalog } from "@/devnet/catalog";
import { fail } from "@/devnet/errors";
import {
  ownGuardProblem,
  readOwnGuardState,
  setsGuardRule,
  touchesOwnGuard,
} from "@/devnet/guard-lockout";
import { namedDelays, readGuardSchedule } from "@/devnet/guard-schedule";
import { guardRuleWarnings } from "@/devnet/guard-wallet";
import { readHeldScope } from "@/devnet/held-scope";
import { readBook } from "@/devnet/registry-labels";
import { rentExemption } from "@/devnet/rpc";
import {
  ENTRY_LENGTH,
  MAX_ADDED_SCOPE_ENTRIES,
  MAX_SCOPE_ENTRIES,
  readScope,
  type ScopeView,
} from "@/devnet/scope";
import type { Session } from "@/devnet/session";
import { NO_LABEL_KIND } from "@/model/book-limit";
import { type DelayFindings, delayFindings } from "@/model/delay-check";
import type { Catalog } from "@/model/publisher-catalog";
import { changesFollowerEntries, type ScopeNotes, scopeNotes } from "@/model/scope-notes";
import { classifyScopeText, type OneWayOutcome, type ScopeBefore } from "@/model/scope-outcome";
import { entryEffectOf, limitsOfEntry, ruleOfEntry } from "@/model/scope-rule";
import {
  applyText,
  changesScope,
  editsBook,
  ITEM_WORDS,
  itemWords,
  scopeStateOf,
} from "@/model/scope-state";
import type { HeldScope } from "@/model/send-limits";
import { walletLabel } from "@/model/wallet-label";

export interface Narrowing {
  remove: readonly string[];
  /// Entries that take the place of the held entries of their rules.
  replace: readonly string[];
}

/// Why the registry would refuse `narrowing` on `scope`, or `null`. `added` holds the allow entries
/// that the same text adds before it. They count only without a delay, because a delay leaves them
/// pending while the narrowing applies at once.
export function narrowProblem(
  scope: Pick<ScopeView, "rules" | "loosenDelayHours">,
  added: readonly string[],
  { remove, replace }: Narrowing
): string | null {
  if (remove.length === 0 && replace.length === 0) return "Name the rules to remove.";

  const allowsAdded = added.filter((entry) => entryEffectOf(entry).effect === "allow");
  const held = [
    ...scope.rules.map(({ rule }) => rule),
    ...(scope.loosenDelayHours === 0 ? allowsAdded.map(ruleOfEntry) : []),
  ];
  const removedAllows = remove.filter((entry) => entryEffectOf(entry).effect === "allow");
  const dropped = [...removedAllows.map((rule) => rule.trim()), ...replace.map(ruleOfEntry)];
  const missing = dropped.find((rule) => !held.includes(rule));

  return missing === undefined ? null : `The scope has no rule ${missing}.`;
}

/// The first action of a list story whose item does not name every input that its restriction
/// limits, or `null`.
function unnamedInput(intents: readonly IntentRequest[]): string | null {
  const short = intents.flatMap((intent) => {
    const name = intent.interface.split("/")[1]?.split("@")[0] ?? "";
    const needed = ITEM_WORDS[name];

    return needed === undefined
      ? []
      : itemWords(intent.inputs).filter((words) => words.length < needed);
  });

  return short[0]?.[0] ?? null;
}

/// The rent of one more scope entry. The scope account exists, so only its growth costs rent.
async function oneEntryRent(): Promise<bigint> {
  const [grown, base] = await Promise.all([rentExemption(ENTRY_LENGTH), rentExemption(0)]);

  return grown - base;
}

/// A one-way change that the owner must confirm, and the name of the bunker that the owner types.
export interface OneWayConfirmation {
  outcome: OneWayOutcome;
  bunker: string;
}

const runs = (name: string) => (intent: IntentRequest) =>
  intent.interface.startsWith(`solana.org/${name}@`);

const texts = (value: unknown): string[] =>
  Array.isArray(value) ? value.filter((entry) => typeof entry === "string") : [];

/// The entries of the scopes that the bunker follows now or that `intents` make it follow. A scope
/// that the wallet cannot read is left out, and the classification then treats it as unknown.
async function followedScopes(
  scope: ScopeView,
  intents: readonly IntentRequest[]
): Promise<Map<string, HeldScope>> {
  const targets = intents
    .filter(runs("scope.follow"))
    .flatMap(({ inputs }) => (typeof inputs.follows === "string" ? [inputs.follows] : []));
  const addresses = [...new Set([...(scope.follows === null ? [] : [scope.follows]), ...targets])];
  const read = await Promise.all(
    addresses.map((address) =>
      readScope(address)
        .then(readHeldScope)
        .then((held) => [address, held] as const)
        .catch(() => null)
    )
  );

  return new Map(read.flatMap((entry) => (entry === null ? [] : [entry])));
}

/// What the classification reads from the chain before the text, and the bunker's name.
async function scopeBefore(
  scope: ScopeView,
  intents: readonly IntentRequest[],
  session: Session
): Promise<{ before: ScopeBefore; bunker: string }> {
  const { vault } = session.wallet;
  const [held, book, followed] = await Promise.all([
    readHeldScope(scope),
    readBook(vault),
    followedScopes(scope, intents),
  ]);
  const before: ScopeBefore = {
    own: { scope: scope.address, vault },
    state: scopeStateOf(scope, held),
    book,
    followed,
  };

  return { before, bunker: walletLabel(session.wallet, book).name };
}

/// Whether `intents` on the followed scope add a guard to it. A guard rule there only turns the guard
/// on when the followed scope does not name the scope guard yet.
async function addsFollowedGuard(
  intents: readonly IntentRequest[],
  followed: string | null
): Promise<boolean> {
  if (intents.some(runs("scope.addGuard")) || followed === null) return true;

  const { guards } = await readScope(followed);

  return !guards.some(({ program }) => program === SCOPE_GUARD_PROGRAM);
}

/// Whether `entry` holds a label book limit that names no kind, which the registry's builder refuses.
const namesNoLabelKind = (entry: string): boolean =>
  limitsOfEntry(entry).some((limit) => limit.trim().endsWith(" in label book"));

/// Whether `intent` changes the bunker's own scope, its guard, or its book. An add can give an entry
/// another kind, which takes it out of the recipients of a limit on its old kind.
const touchesOwn = (session: Session) => (intent: IntentRequest) =>
  (changesScope(intent) && intent.inputs.scope === session.wallet.scope.address) ||
  editsBook(intent, { scope: session.wallet.scope.address, vault: session.wallet.vault });

/// What the check of a text found: the one-way change that the owner confirms, and the notes that
/// the preview shows. Both are `null` for a text that does not change the bunker's own scope.
export interface ScopeTextCheck {
  oneWay: OneWayConfirmation | null;
  notes: ScopeNotes | null;
  /// What the preview warns about in the danger tone, such as a guard that other bunkers then meet.
  dangers: string[];
}

const UNCHANGED: ScopeTextCheck = { oneWay: null, notes: null, dangers: [] };

/// Refuses `intents` when they would strand the session's bunker or lock it out through its guard,
/// and answers the one-way change that the owner must confirm, or `null`. The scope of another
/// bunker is not judged, because this bunker cannot tell what its owner means. A followed scope's
/// guard is not this bunker's to configure, so a guard on it, or a guard rule that turns it on, is
/// refused.
export async function checkScopeLockout(
  intents: readonly IntentRequest[],
  session: Session
): Promise<OneWayConfirmation | null> {
  return (await checkScopeText(intents, session)).oneWay;
}

/// `checkScopeLockout`, with the notes of the change.
export async function checkScopeText(
  intents: readonly IntentRequest[],
  session: Session
): Promise<ScopeTextCheck> {
  const own = session.wallet.scope.address;
  const guards = intents.filter(
    (intent) => runs("scope.addGuard")(intent) || setsGuardRule(intent)
  );
  if (guards.length === 0 && !intents.some(touchesOwn(session))) return UNCHANGED;

  const scope = await readScope(own);
  const guardWarnings = await guardRuleWarnings(intents, session);
  const followedGuards = guards.filter(({ inputs }) => inputs.scope === scope.follows);
  if (followedGuards.length > 0 && (await addsFollowedGuard(followedGuards, scope.follows)))
    fail({
      kind: "wallet",
      reason:
        "Your bunker follows this scope, so it cannot add a guard to it. The owner of the shared scope adds its guards.",
    });

  if (touchesOwnGuard(intents, own)) {
    const guardProblem = ownGuardProblem(
      intents,
      await readOwnGuardState(own, session.wallet.vault)
    );

    if (guardProblem !== null) fail({ kind: "wallet", reason: guardProblem });
  }

  const ofOwn = intents.filter(({ inputs }) => inputs.scope === own);
  const added = ofOwn.filter(runs("scope.widen")).flatMap(({ inputs }) => texts(inputs.entries));
  const narrows = ofOwn.filter(runs("scope.narrow"));
  const removals: Narrowing = {
    remove: narrows.flatMap(({ inputs }) => texts(inputs.remove)),
    replace: narrows.flatMap(({ inputs }) => texts(inputs.replace)),
  };
  const problem = narrows.length === 0 ? null : narrowProblem(scope, added, removals);
  if (problem !== null) fail({ kind: "wallet", reason: problem });

  const [{ before, bunker }, catalog, rent] = await Promise.all([
    scopeBefore(scope, intents, session),
    readCatalog(),
    oneEntryRent().catch(() => null),
  ]);
  const written = [...added, ...removals.replace];
  if (written.some(namesNoLabelKind)) fail({ kind: "wallet", reason: NO_LABEL_KIND });

  const unnamed = unnamedInput(ofOwn);
  if (unnamed !== null)
    fail({
      kind: "wallet",
      reason: `${unnamed} does not name the input that this restriction limits, such as a recipient, so it cannot take it. Leave it out of the list.`,
    });

  if (scope.follows !== null && changesFollowerEntries(before, intents))
    fail({
      kind: "wallet",
      reason: `This bunker follows the scope at ${scope.follows}, which decides what it can do. A change of its own rules or guards does nothing while it follows. Stop following first.`,
    });

  if (entriesAfter(before, intents) > MAX_SCOPE_ENTRIES)
    fail({ kind: "wallet", reason: TOO_MANY_ENTRIES });

  const widens = ofOwn.filter(runs("scope.widen"));
  if (widens.some(({ inputs }) => texts(inputs.entries).length > MAX_ADDED_SCOPE_ENTRIES))
    fail({ kind: "wallet", reason: TOO_MANY_ADDED });

  const outcome = classifyScopeText(before, intents, catalog);
  if (outcome?.kind === "stranding") fail({ kind: "wallet", reason: outcome.reason });

  const delays = await delaysOf(intents, before, catalog, session);
  const [delayProblem] = delays.problems;
  if (delayProblem !== undefined) fail({ kind: "wallet", reason: delayProblem });

  const notes = scopeNotes(before, intents, catalog, rent);
  const guardNotes = guardWarnings.notes;
  return {
    oneWay: outcome?.kind === "oneWay" ? { outcome, bunker } : null,
    notes:
      notes === null
        ? guardNotes.length === 0
          ? null
          : { lines: guardNotes, waiting: null, turnsGuardOn: false }
        : { ...notes, lines: [...notes.lines, ...delays.notes, ...guardNotes] },
    dangers: [...guardWarnings.dangers, ...delays.dangers],
  };
}

export const TOO_MANY_ENTRIES = "This scope holds the most entries it can. Remove one first.";
export const TOO_MANY_ADDED = "Add at most 19 entries in one change.";

/// How many entries the own scope holds after `intents`. The registry counts the entries that a
/// loosening adds on its first run too, so a delay does not hold them back here.
export function entriesAfter(before: ScopeBefore, intents: readonly IntentRequest[]): number {
  const undelayed = { ...before.state, loosenDelayHours: 0 };
  const { state } = applyText(undelayed, before.book, intents, before.own);

  return state.allows.length + state.restrictions.length;
}

/// What the guard's delays mean after `intents`, against the delays that the own scope's guard
/// holds now. A bunker that follows another scope has no delays of its own to judge.
async function delaysOf(
  intents: readonly IntentRequest[],
  before: ScopeBefore,
  catalog: Catalog,
  session: Session
): Promise<DelayFindings> {
  const after = applyText(before.state, before.book, intents, before.own).state;
  const schedule = await readGuardSchedule(session.wallet.scope.address, session.wallet.vault);
  const existing =
    schedule === null || schedule.scope !== before.own.scope
      ? []
      : await namedDelays(schedule, catalog);

  return delayFindings(intents, existing, after, catalog);
}
