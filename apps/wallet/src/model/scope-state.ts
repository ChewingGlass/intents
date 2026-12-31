// The own scope that a signed text leaves, computed from the scope before it and the text's intents
// in their order, as the registry runs them (`programs/core/registry/src/instructions/update_scope.rs`).
// A loosening of an editable scope with a delay only starts, so it does not change the state. A
// later text must run it again after the wait, and a lock that this text sets then refuses it.

import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import type { IntentRequest } from "@intents/command/fill/prepare";

import type { ScopeLock, ScopeView } from "@/devnet/scope";
import { SCOPE_LOCKS } from "@/devnet/scope";
import type { ReadLimit } from "@/devnet/scope-limits";
import { bookKindOfText, bookLimitText } from "@/model/book-limit";
import { type BookEntry, RECIPIENT_KIND } from "@/model/recipients";
import { entryEffectOf, limitsOfEntry, ruleOfEntry } from "@/model/scope-rule";
import type { HeldEntry, HeldScope } from "@/model/send-limits";

export interface ScopeState extends HeldScope {
  lock: ScopeLock;
  authority: string;
  follows: string | null;
  loosenDelayHours: number;
  /// The programs of the scope's guards.
  guards: readonly string[];
}

/// The state of a scope account, with its entries read by `held`.
export const scopeStateOf = (scope: ScopeView, held: HeldScope): ScopeState => ({
  ...held,
  lock: scope.lock,
  authority: scope.authority,
  follows: scope.follows,
  loosenDelayHours: scope.loosenDelayHours,
  guards: scope.guards.map(({ program }) => program),
});

/// The bunker whose own scope a text edits, and the vault that is its authority.
export interface OwnScope {
  scope: string;
  vault: string;
}

/// A change that only a later loosening can undo.
export type Tightening =
  | { kind: "allowRemoved"; rule: string }
  | { kind: "restrictionAdded"; entry: string }
  | { kind: "guardAdded" }
  | { kind: "guardChanged" }
  | { kind: "delayRaised" };

export interface AppliedText {
  state: ScopeState;
  /// The bunker's book after the text.
  book: readonly BookEntry[];
  tightenings: readonly Tightening[];
  /// The scope that the text makes the bunker follow, or the authority that it gives control to,
  /// also when the change waits for the delay.
  follows: string | null;
  authority: string | null;
  /// The interfaces of the text that change the own scope in a way that this file does not know.
  unknown: readonly string[];
  /// Whether a loosening or a handover of the text waits for the scope's delay.
  waits: boolean;
  /// Whether an intent of the text changes the own scope, its guard or its book.
  changes: boolean;
}

/// What one intent does to the state, and how the registry treats it: a tightening, a loosening, or
/// a handover of control.
interface Step {
  state: ScopeState;
  effect: Effect;
  tightenings?: Tightening[];
}

type Effect = "tightens" | "loosens" | "handsOver";

const OPERATOR_TEXTS: readonly string[] = ["==", "<", "<=", ">", ">="];
const IN_LABEL_BOOK = 5;
/// An operator that the registry does not know, which no value passes.
export const UNKNOWN_OPERATOR = -1;

/// A limit as a text states it, such as `amount <= 5` or `to in label book as wallet`.
export function limitOfText(text: string): ReadLimit {
  const [name = "", operator = "", ...value] = text.trim().split(" ");
  const rest = `${operator} ${value.join(" ")}`;
  if (rest.startsWith("in label book")) {
    const kind = bookKindOfText(rest);

    return kind === undefined
      ? { name, operator: UNKNOWN_OPERATOR, value: rest }
      : { name, operator: IN_LABEL_BOOK, value: kind };
  }

  const code = OPERATOR_TEXTS.indexOf(operator);

  return { name, operator: code < 0 ? UNKNOWN_OPERATOR : code, value: value.join(" ") };
}

const heldOf = (entry: string): HeldEntry => ({
  rule: ruleOfEntry(entry),
  limits: limitsOfEntry(entry).map(limitOfText),
});

const texts = (value: unknown): string[] =>
  Array.isArray(value) ? value.filter((entry) => typeof entry === "string") : [];

const text = (value: unknown): string | null => (typeof value === "string" ? value : null);

/// The same inputs and operators, and the same kind of a label book limit. A text states any other
/// value in the units that people read, so that value is not compared.
const sameLimits = (held: readonly ReadLimit[], stated: readonly ReadLimit[]): boolean =>
  held.length === stated.length &&
  stated.every((limit) =>
    held.some(
      (one) =>
        one.name === limit.name &&
        one.operator === limit.operator &&
        (one.operator !== IN_LABEL_BOOK || one.value === limit.value)
    )
  );

/// Whether the removed `text` names the held restriction: by its deny, by the `entry <hash>` of its
/// stored bytes, or by its rule and limits.
function namesRestriction(text: string, held: HeldEntry): boolean {
  const { effect, body } = entryEffectOf(text);
  const [rule = "", hash] = body.split(" entry ");
  if (effect === "deny") return held.rule === body && held.limits.length === 0;
  if (hash !== undefined && !rule.includes(" where ")) return held.hash === hash;

  return held.rule === ruleOfEntry(text) && sameLimits(held.limits, heldOf(text).limits);
}

function widened(state: ScopeState, entries: readonly string[]): Step {
  const allows = entries.filter((entry) => entryEffectOf(entry).effect === "allow");
  const restrictions = entries.filter((entry) => entryEffectOf(entry).effect !== "allow");

  return {
    state: {
      ...state,
      allows: [...state.allows, ...allows.map(heldOf)],
      restrictions: [...state.restrictions, ...restrictions.map(heldOf)],
    },
    effect: entries.length === 0 || allows.length > 0 ? "loosens" : "tightens",
    tightenings: restrictions.map((entry) => ({ kind: "restrictionAdded", entry })),
  };
}

function narrowed(state: ScopeState, remove: readonly string[], replace: readonly string[]): Step {
  const removedRules = remove.filter((entry) => entryEffectOf(entry).effect === "allow");
  const removedRestrictions = remove.filter((entry) => entryEffectOf(entry).effect !== "allow");
  const replacements = replace.map(heldOf);
  const dropped = [...removedRules, ...replacements.map(({ rule }) => rule)];
  const restrictions = state.restrictions.filter(
    (held) => !removedRestrictions.some((entry) => namesRestriction(entry, held))
  );

  return {
    state: {
      ...state,
      allows: [...state.allows.filter(({ rule }) => !dropped.includes(rule)), ...replacements],
      restrictions,
    },
    effect: restrictions.length < state.restrictions.length ? "loosens" : "tightens",
    tightenings: [
      ...removedRules.map((rule) => ({ kind: "allowRemoved" as const, rule })),
      ...replace.map((entry) => ({ kind: "restrictionAdded" as const, entry })),
    ],
  };
}

const tighter = (lock: ScopeLock, than: ScopeLock): boolean =>
  SCOPE_LOCKS.indexOf(lock) > SCOPE_LOCKS.indexOf(than);

const lockOf = (value: unknown): ScopeLock | null =>
  SCOPE_LOCKS.find((lock) => lock === value) ?? null;

/// The words of each item of a list story: an action and the inputs that its restriction names.
export const itemWords = (inputs: IntentRequest["inputs"]): string[][] =>
  texts(inputs.actions).map((item) => item.split(" "));

/// The labeled addresses story, then its retired id, which still runs until its publisher removes
/// its versions.
export const SEND_TO_LABELED = ["scope.story.sendToLabeled", "scope.story.sendToContacts"];

const labeledEntries = (inputs: IntentRequest["inputs"]) =>
  itemWords(inputs).map(
    ([action, recipient]) =>
      `limit:interface:${action} where ${recipient ?? ""} ${bookLimitText(RECIPIENT_KIND)}`
  );

/// The entries that each published story adds, from its implementation's recipe.
const STORY_ENTRIES: Readonly<Record<string, (inputs: IntentRequest["inputs"]) => string[]>> = {
  "scope.story.allowPublisher": (inputs) => [`org:${String(inputs.organization)}`],
  "scope.story.allowAction": (inputs) => [`interface:${String(inputs.action)}`],
  "scope.story.allowProvider": (inputs) => [`impl:${String(inputs.provider)}`],
  "scope.story.blockAction": (inputs) => [`deny:interface:${String(inputs.action)}`],
  "scope.story.blockProvider": (inputs) => [`deny:impl:${String(inputs.provider)}`],
  ...Object.fromEntries(SEND_TO_LABELED.map((id) => [id, labeledEntries])),
  "scope.story.limitSend": (inputs) =>
    itemWords(inputs).map(
      ([action, amount, mint]) =>
        `limit:interface:${action} where ${amount ?? ""} <= ${String(inputs.amount)} and ${mint ?? ""} == ${String(inputs.mint)}`
    ),
};

/// The number of words that each item of a list story names, by the story's interface.
export const ITEM_WORDS: Readonly<Record<string, number>> = {
  ...Object.fromEntries(SEND_TO_LABELED.map((id) => [id, 2])),
  "scope.story.limitSend": 3,
};

const keeps = (state: ScopeState, effect: Effect = "tightens"): Step => ({ state, effect });

/// The allow rules become `kept`, as `AllowOnlyScopeEntries` builds them: the rules that the scope
/// lacks are added, and every other allow rule goes. Restrictions stay.
function allowedOnly(state: ScopeState, kept: readonly string[]): Step {
  const held = state.allows.map(({ rule }) => rule);
  const added = kept.filter((rule) => !held.includes(rule));
  const removed = [...new Set(held.filter((rule) => !kept.includes(rule)))];

  return {
    state: {
      ...state,
      allows: [
        ...state.allows.filter(({ rule }) => kept.includes(rule)),
        ...added.map((rule) => heldOf(rule)),
      ],
    },
    effect: added.length > 0 ? "loosens" : "tightens",
    tightenings: removed.map((rule) => ({ kind: "allowRemoved" as const, rule })),
  };
}

const lockedTo =
  (lock: ScopeLock): Handler =>
  (state) =>
    tighter(lock, state.lock) ? keeps({ ...state, lock }) : keeps(state);

type Handler = (state: ScopeState, inputs: IntentRequest["inputs"]) => Step;

/// A guard rule action sets its rule and adds the scope guard to a scope that does not name it
/// (`scope_ensure_guard`). A scope that names it keeps every byte.
const guardTurnedOn: Handler = (state) =>
  state.guards.includes(SCOPE_GUARD_PROGRAM)
    ? keeps(state)
    : {
        state: { ...state, guards: [...state.guards, SCOPE_GUARD_PROGRAM] },
        effect: "tightens",
        tightenings: [{ kind: "guardAdded" }],
      };

/// The guard actions that set a rule, and so turn the guard on.
export const GUARD_RULE_SETS = [
  "guard.limitOutflow",
  "guard.blockUnlistedTokens",
  "guard.allowUnlistedTokens",
  "guard.delayAction",
];

/// What each known change of the own scope does. A guard action that removes a rule changes only the
/// guard's config.
const HANDLERS: Readonly<Record<string, Handler>> = {
  "scope.widen": (state, inputs) => widened(state, texts(inputs.entries)),
  "scope.narrow": (state, inputs) => narrowed(state, texts(inputs.remove), texts(inputs.replace)),
  "scope.setLock": (state, inputs) => {
    const lock = lockOf(inputs.lock);

    return lock === null || !tighter(lock, state.lock) ? keeps(state) : keeps({ ...state, lock });
  },
  "scope.setAuthority": (state, inputs) =>
    keeps({ ...state, authority: text(inputs.newAuthority) ?? state.authority }, "handsOver"),
  "scope.follow": (state, inputs) => keeps({ ...state, follows: text(inputs.follows) }, "loosens"),
  "scope.addGuard": (state, inputs) => ({
    state: { ...state, guards: [...state.guards, String(inputs.program)] },
    effect: "tightens",
    tightenings: [{ kind: "guardAdded" }],
  }),
  "scope.removeGuard": (state, inputs) =>
    keeps(
      { ...state, guards: state.guards.filter((guard) => guard !== inputs.program) },
      "loosens"
    ),
  "scope.setLoosenDelay": (state, inputs) => {
    const hours = Number(inputs.hours);

    return {
      state: { ...state, loosenDelayHours: hours },
      effect: hours < state.loosenDelayHours ? "loosens" : "tightens",
      tightenings: hours > state.loosenDelayHours ? [{ kind: "delayRaised" }] : [],
    };
  },
  "scope.setMaxMessageAge": (state) => keeps(state),
  "scope.setMinimumVersionAge": (state) => keeps(state),
  "scope.cancelChange": (state) => keeps(state),
  "scope.story.onlyPublisher": (state, inputs) =>
    allowedOnly(
      state,
      texts(inputs.organizations).map((name) => `org:${name}`)
    ),
  "scope.story.onlyActions": (state, inputs) =>
    allowedOnly(
      state,
      texts(inputs.actions).map((id) => `interface:${id}`)
    ),
  "scope.story.freeze": lockedTo("frozen"),
  "scope.story.allowLessOnly": lockedTo("narrowOnly"),
  "scope.story.stopFollowing": (state) => keeps({ ...state, follows: null }, "loosens"),
  ...Object.fromEntries(GUARD_RULE_SETS.map((name) => [name, guardTurnedOn])),
  ...Object.fromEntries(
    Object.entries(STORY_ENTRIES).map(([name, entry]): [string, Handler] => [
      name,
      (state, inputs) => widened(state, entry(inputs)),
    ])
  ),
};

const GUARD_PREFIX = "guard.";
/// The guard actions that change its config. A registration, a schedule and its cancel leave the config.
const GUARD_CONFIG_EDITS = [...GUARD_RULE_SETS, "guard.removeOutflowLimit", "guard.removeDelay"];
const GUARD_OTHER = [
  "guard.register",
  "guard.schedule",
  "guard.cancelSchedule",
  "guard.cancelByVersion",
];
const SCOPE_PREFIX = "scope.";

/// The name of the intent's interface without its publisher and version, such as `scope.widen`.
const nameOf = (intent: IntentRequest): string | null => {
  const [publisher, rest = ""] = intent.interface.split("/");

  return publisher === "solana.org" ? (rest.split("@")[0] ?? null) : null;
};

/// Whether the registry applies `effect` at once under `state`. A loosening waits for the delay of an
/// editable scope, and a handover waits for any delay. A locked scope refuses a loosening, and a
/// frozen one refuses a tightening, so neither applies.
function appliesNow(effect: Effect, state: ScopeState): boolean {
  switch (effect) {
    case "tightens":
      return state.lock !== "frozen";
    case "loosens":
      return state.lock === "editable" && state.loosenDelayHours === 0;
    case "handsOver":
      return state.loosenDelayHours === 0;
    default:
      return effect satisfies never;
  }
}

/// Whether the registry records `effect` as a change that waits for the delay, rather than refusing it.
function waitsForDelay(effect: Effect, state: ScopeState): boolean {
  if (state.loosenDelayHours === 0) return false;

  return effect === "handsOver" || (effect === "loosens" && state.lock === "editable");
}

/// Whether `intent` changes the book of `own`'s vault. An add can give an entry another kind, which
/// takes it out of the recipients of a limit on its old kind.
export const editsBook = (intent: IntentRequest, own: OwnScope): boolean =>
  intent.inputs.owner === own.vault &&
  (nameOf(intent) === "labels.add" || nameOf(intent) === "labels.remove");

/// The book after `intent`. An add of a held address replaces its kind, and a missing kind is
/// `wallet`, the default of `labels.add`.
function bookAfter(book: readonly BookEntry[], intent: IntentRequest, own: OwnScope): BookEntry[] {
  const addresses = texts(intent.inputs.addresses);
  const kinds = texts(intent.inputs.kinds);
  const kept = book.filter(({ address }) => !addresses.includes(address));
  if (!editsBook(intent, own)) return [...book];
  if (nameOf(intent) === "labels.remove") return kept;

  return [...kept, ...addresses.map((address, at) => ({ address, kind: kinds[at] ?? "wallet" }))];
}

/// The own scope and book that `intents` leave. An intent on another scope changes nothing here.
export function applyText(
  before: ScopeState,
  book: readonly BookEntry[],
  intents: readonly IntentRequest[],
  own: OwnScope
): AppliedText {
  const ofOwn = intents.filter(({ inputs }) => inputs.scope === own.scope);
  const named = ofOwn.map((intent) => ({ intent, name: nameOf(intent) ?? intent.interface }));
  const known = named.flatMap(({ intent, name }) => {
    const handler = HANDLERS[name];

    return handler === undefined ? [] : [{ intent, name, handler }];
  });
  const guardEdits = named.filter(({ name }) => GUARD_CONFIG_EDITS.includes(name));
  const unknown = named
    .filter(
      ({ name }) =>
        HANDLERS[name] === undefined &&
        !GUARD_CONFIG_EDITS.includes(name) &&
        !GUARD_OTHER.includes(name)
    )
    .map(({ intent }) => intent.interface);

  const applied = known.reduce(
    (sum, { intent, handler }) => {
      const step = handler(sum.state, intent.inputs);

      return appliesNow(step.effect, sum.state)
        ? {
            state: step.state,
            tightenings: [...sum.tightenings, ...(step.tightenings ?? [])],
            waits: sum.waits,
          }
        : {
            state: sum.state,
            tightenings: sum.tightenings,
            waits: sum.waits || waitsForDelay(step.effect, sum.state),
          };
    },
    { state: before, tightenings: [] as Tightening[], waits: false }
  );
  const stated = (key: string, input: string) =>
    known
      .filter(({ name }) => name === key)
      .map(({ intent }) => text(intent.inputs[input]))
      .at(-1) ?? null;
  const bookLeft = intents.reduce<BookEntry[]>(
    (sum, intent) => bookAfter(sum, intent, own),
    [...book]
  );

  return {
    state: applied.state,
    book: bookLeft,
    tightenings: [
      ...applied.tightenings,
      ...(guardEdits.length > 0 ? [{ kind: "guardChanged" as const }] : []),
    ],
    follows: stated("scope.follow", "follows"),
    authority: stated("scope.setAuthority", "newAuthority"),
    unknown,
    waits: applied.waits,
    changes: ofOwn.length > 0 || intents.some((intent) => editsBook(intent, own)),
  };
}

/// Whether `name` is a change of a scope or of its guard, which the classification must know. A
/// registration, a schedule and its cancel change neither.
export const changesScope = (intent: IntentRequest): boolean => {
  const name = nameOf(intent);

  return (
    name !== null &&
    !GUARD_OTHER.includes(name) &&
    (name.startsWith(SCOPE_PREFIX) || name.startsWith(GUARD_PREFIX))
  );
};
