// The actions of the scope page. Each action is one text that the owner signs, and it runs the
// scope intents together in one `execute`. A wallet joins or leaves a shared scope with a follow.

import type { IntentRequest } from "@intents/command/fill/prepare";

import { fail } from "@/devnet/errors";
import { type Planned, planIntents, run, signPlanned } from "@/devnet/intent";
import { SCOPE_LOCKS, type ScopeLock, type ScopeView } from "@/devnet/scope";
import type { DelayedEdit } from "@/devnet/scope-change";
import { narrowProblem } from "@/devnet/scope-lockout";
import type { Session } from "@/devnet/session";
import { durationText, type SlotTime, secondsOf, slotsOf } from "@/devnet/version-age";
import { entryEffectOf } from "@/model/scope-rule";

const allowsOf = (entries: readonly string[]): string[] =>
  entries.filter((entry) => entryEffectOf(entry).effect === "allow");

const restrictionsOf = (entries: readonly string[]): string[] =>
  entries.filter((entry) => entryEffectOf(entry).effect !== "allow");

/// An added allow entry lets the bunker do more. An added restriction lets it do less.
const addsAllow = (entries: readonly string[]): boolean => allowsOf(entries).length > 0;

/// A removed restriction lets the bunker do more. A removed allow rule lets it do less.
const removesRestriction = (removed: readonly string[]): boolean =>
  restrictionsOf(removed).length > 0;

/// The registry delays a whole update when one part of it loosens. So the restrictions that a
/// widening adds, and the allow rules that a narrowing removes, run as their own update, which
/// applies at once.
function widenings(add: readonly string[]): EditOf<"widen">[] {
  return [restrictionsOf(add), allowsOf(add)]
    .filter((part) => part.length > 0)
    .map((part) => ({ kind: "widen", add: part }));
}

function narrowings(remove: readonly string[], replace: readonly string[]): EditOf<"narrow">[] {
  const tightens = allowsOf(remove);
  const loosens = restrictionsOf(remove);

  return [
    ...(tightens.length + replace.length === 0
      ? []
      : [
          {
            kind: "narrow" as const,
            remove: tightens,
            ...(replace.length === 0 ? {} : { replace }),
          },
        ]),
    ...(loosens.length === 0 ? [] : [{ kind: "narrow" as const, remove: loosens }]),
  ];
}

/// A change of the scope, each one a registry intent that the scope's authority signs.
/// A published `solana.org/scope.story.<story>` action. It adds `entry`, as a widen of that entry does.
export type StoryEdit = {
  kind: "story";
  story: "allowPublisher" | "allowAction" | "allowProvider" | "blockAction" | "blockProvider";
  /// The organization, interface or implementation that the story names, without the rule's prefix.
  value: string;
  entry: string;
};

/// A published `solana.org/guard.<action>` action on the scope guard of the scope.
export type GuardEdit = {
  kind: "guard";
  action:
    | "limitOutflow"
    | "removeOutflowLimit"
    | "blockUnlistedTokens"
    | "allowUnlistedTokens"
    | "register";
  inputs: Readonly<Record<string, string>>;
  describe: string;
};

const STORY_INPUT: Record<StoryEdit["story"], string> = {
  allowPublisher: "organization",
  allowAction: "action",
  allowProvider: "provider",
  blockAction: "action",
  blockProvider: "provider",
};

export type ScopeEdit =
  | DelayedEdit
  | StoryEdit
  | GuardEdit
  | { kind: "addGuard"; program: string; config: string }
  | { kind: "setLock"; lock: ScopeLock }
  /** Clears the loosening that waits for the scope's delay. */
  | { kind: "cancelChange" };

/// What one signed text does to the wallet's scope: edits, or the intents of a recorded text that a
/// second signature finishes.
export type ScopeAction = { edits: readonly ScopeEdit[] } | { intents: readonly IntentRequest[] };

type EditKind = ScopeEdit["kind"];
type EditsByKind = { [E in ScopeEdit as E["kind"]]: E };
type EditOf<K extends EditKind> = EditsByKind[K];

/// What one kind of edit means. A new kind of edit needs one row, and the compiler refuses a table
/// with a missing row. The rows are in the order that one text runs its edits in: an added rule
/// exists before a removal can empty the scope, the lock tightens after the changes that it would
/// refuse, and the authority changes last because the old authority cannot sign after it.
interface EditRow<K extends EditKind> {
  /// The inputs of the `solana.org/scope.<kind>` interface that the edit runs. A widening's
  /// entries are rules, each one optionally followed by ` where <input> <op> <value>` limits.
  inputs(edit: EditOf<K>): Record<string, unknown>;
  describe(edit: EditOf<K>): string;
  /// The loosest lock that still lets the authority run the edit. The lock does not judge the age
  /// here, because the registry compares it with the stored value.
  loosestLock: ScopeLock;
  /// The edit when it waits for the scope's delay, or `null`.
  delayed(
    edit: EditOf<K>,
    scope: Pick<CurrentScope, "maximumAge" | MinimumFields | "loosenDelayHours">
  ): DelayedEdit | null;
  /// What the owner must know before the edit, because no later text can undo it, or `null`.
  warning(edit: EditOf<K>): string | null;
  /// The edits of this kind that one text holds, joined into the edits that it runs.
  compose(edits: readonly EditOf<K>[]): EditOf<K>[];
}

const lastOnly = <E>(edits: readonly E[]): E[] => edits.slice(-1);

const EDIT_ROWS: { [K in EditKind]: EditRow<K> } = {
  cancelChange: {
    inputs: () => ({}),
    describe: () => "Cancel the change that waits for the delay.",
    loosestLock: "frozen",
    delayed: () => null,
    warning: () => null,
    compose: lastOnly,
  },
  widen: {
    inputs: (edit) => ({ entries: edit.add }),
    describe: (edit) => `Add ${edit.add.join(", ")}.`,
    loosestLock: "narrowOnly",
    delayed: (edit) => (addsAllow(edit.add) ? { kind: "widen", add: allowsOf(edit.add) } : null),
    warning: () => null,
    compose: (edits) => widenings(edits.flatMap((edit) => edit.add)),
  },
  story: {
    inputs: (edit) => ({ [STORY_INPUT[edit.story]]: edit.value }),
    describe: (edit) => `Add ${edit.entry}.`,
    loosestLock: "narrowOnly",
    delayed: (edit) => (addsAllow([edit.entry]) ? { kind: "widen", add: [edit.entry] } : null),
    warning: () => null,
    compose: lastOnly,
  },
  setMaxMessageAge: {
    inputs: (edit) => ({ seconds: String(edit.seconds) }),
    describe: (edit) => `Let a signed message stay valid for at most ${edit.seconds} seconds.`,
    loosestLock: "narrowOnly",
    delayed: (edit, { maximumAge }) => (edit.seconds > maximumAge ? edit : null),
    warning: () => null,
    compose: lastOnly,
  },
  setMinimumVersionAge: {
    inputs: (edit) => ({ seconds: String(edit.seconds), builderSlots: String(edit.builderSlots) }),
    describe: (edit) =>
      edit.seconds === 0
        ? "Use a new version and a builder update as soon as they are approved."
        : `Wait ${edit.shown} before the bunker uses a new version or a builder update.`,
    loosestLock: "narrowOnly",
    delayed: (edit, scope) => (shortensMinimum(edit, scope) ? edit : null),
    warning: () => null,
    compose: lastOnly,
  },
  follow: {
    inputs: (edit) => (edit.follows === null ? {} : { follows: edit.follows }),
    describe: (edit) =>
      edit.follows === null ? "Stop following another scope." : `Follow the scope ${edit.follows}.`,
    loosestLock: "editable",
    delayed: (edit) => edit,
    warning: (edit) =>
      edit.follows === null
        ? null
        : "Your bunker can then do only what that scope allows, withdrawals included. It can stop following only if that scope allows it to (solana.org/scope.follow).",
    compose: lastOnly,
  },
  setLoosenDelay: {
    inputs: (edit) => ({ hours: String(edit.hours) }),
    describe: (edit) =>
      edit.hours === 0
        ? "Apply each change that allows more as soon as it is signed."
        : `Make each change that allows more wait ${edit.hours === 1 ? "1 hour" : `${edit.hours} hours`}.`,
    loosestLock: "narrowOnly",
    delayed: (edit, { loosenDelayHours }) => (edit.hours < loosenDelayHours ? edit : null),
    warning: () => null,
    compose: lastOnly,
  },
  removeGuard: {
    inputs: (edit) => ({ program: edit.program }),
    describe: (edit) => `Remove the guard ${edit.program}.`,
    loosestLock: "editable",
    delayed: (edit) => edit,
    warning: () => null,
    compose: (edits) => [...edits],
  },
  guard: {
    inputs: (edit) => edit.inputs,
    describe: (edit) => edit.describe,
    loosestLock: "narrowOnly",
    delayed: () => null,
    warning: () => null,
    compose: (edits) => [
      ...edits.filter((edit) => edit.action !== "register"),
      ...edits.filter((edit) => edit.action === "register"),
    ],
  },
  addGuard: {
    inputs: (edit) => ({ program: edit.program, config: edit.config }),
    describe: () => "Turn on the spending cap of this bunker.",
    loosestLock: "narrowOnly",
    delayed: () => null,
    warning: () => null,
    compose: lastOnly,
  },
  narrow: {
    inputs: (edit) => ({
      remove: edit.remove,
      ...(edit.replace === undefined || edit.replace.length === 0 ? {} : { replace: edit.replace }),
    }),
    describe: (edit) =>
      [
        ...(edit.remove.length === 0 ? [] : [`Remove ${edit.remove.join(", ")}.`]),
        ...(edit.replace === undefined || edit.replace.length === 0
          ? []
          : [`Limit ${edit.replace.join(", ")}.`]),
      ].join(" "),
    loosestLock: "narrowOnly",
    delayed: (edit) =>
      removesRestriction(edit.remove)
        ? { kind: "narrow", remove: restrictionsOf(edit.remove) }
        : null,
    warning: () => null,
    compose: (edits) =>
      narrowings(
        edits.flatMap((edit) => edit.remove),
        edits.flatMap((edit) => edit.replace ?? [])
      ),
  },
  setLock: {
    inputs: (edit) => ({ lock: edit.lock }),
    describe: (edit) =>
      edit.lock === "frozen"
        ? "Freeze this bunker's scope."
        : edit.lock === "narrowOnly"
          ? "Let this bunker's scope only allow less from now on."
          : "Let this bunker's scope change.",
    loosestLock: "narrowOnly",
    delayed: () => null,
    warning: (edit) =>
      edit.lock === "frozen"
        ? "A frozen scope never changes again. Only control of it can still move to another key."
        : "A lock only gets tighter. Nobody can let this scope allow more again.",
    compose: lastOnly,
  },
  setAuthority: {
    inputs: (edit) => ({ newAuthority: edit.authority }),
    describe: (edit) => `Give control of the scope to ${edit.authority}.`,
    loosestLock: "frozen",
    delayed: (edit) => edit,
    warning: () =>
      "This bunker cannot change its scope again. Only the key that you give control to can.",
    compose: lastOnly,
  },
};

const EDIT_KINDS = Object.keys(EDIT_ROWS) as EditKind[];

/// The row of `kind`, which takes the edits of any kind. A caller passes it the edits of `kind`.
const rowOfKind = (kind: EditKind): EditRow<EditKind> => EDIT_ROWS[kind];

const rowOf = (edit: ScopeEdit): EditRow<EditKind> => rowOfKind(edit.kind);

function intentName(edit: ScopeEdit): string {
  switch (edit.kind) {
    case "story":
      return `scope.story.${edit.story}`;
    case "guard":
      return `guard.${edit.action}`;
    default:
      return `scope.${edit.kind}`;
  }
}

export function intentOf(session: Session, scope: string, edit: ScopeEdit): IntentRequest {
  const name = intentName(edit);
  const signer =
    edit.kind === "guard" && edit.action === "register"
      ? { payer: session.wallet.vault, wallet: session.wallet.vault }
      : { authority: session.wallet.vault };

  return {
    interface: `solana.org/${name}@^1`,
    implementation: `solana.org/intents.${name}@^1`,
    inputs: { scope, ...signer, ...rowOf(edit).inputs(edit) },
  };
}

/// The entries that `edits` add: a widen's entries and a story's entry.
export const entriesAdded = (edits: readonly ScopeEdit[]): string[] =>
  edits.flatMap((edit) =>
    edit.kind === "widen" ? edit.add : edit.kind === "story" ? [edit.entry] : []
  );

/// The edits with the entries of widenings and of narrowings joined, each guard removal, and the
/// last value of each single-valued edit, in the order of the rows.
export function composedEdits(edits: readonly ScopeEdit[]): ScopeEdit[] {
  return EDIT_KINDS.flatMap((kind): ScopeEdit[] => {
    const same = edits.filter((edit) => edit.kind === kind);

    return same.length === 0 ? [] : rowOfKind(kind).compose(same);
  });
}

export const describeEdit = (edit: ScopeEdit): string => rowOf(edit).describe(edit);

/// What the owner must know before `edit`, because no later text can undo it, or `null`.
export const editWarning = (edit: ScopeEdit): string | null => rowOf(edit).warning(edit);

/// Whether the lock lets the authority run an edit of `kind`. `narrowOnly` refuses a removed guard
/// and a change of the followed scope, and `frozen` refuses every change but a new authority.
/// `editsProblem` refuses the widenings and narrowings that loosen a `narrowOnly` scope.
export const lockPermits = (lock: ScopeLock, kind: EditKind): boolean =>
  SCOPE_LOCKS.indexOf(lock) <= SCOPE_LOCKS.indexOf(EDIT_ROWS[kind].loosestLock);

/// The edit when it waits for the scope's delay, or `null`. A new maximum age waits only when it is
/// higher, and a new minimum version age only when it is lower.
export function delayedEdit(
  edit: ScopeEdit,
  scope: Pick<CurrentScope, "maximumAge" | MinimumFields | "loosenDelayHours">
): DelayedEdit | null {
  return scope.loosenDelayHours === 0 ? null : rowOf(edit).delayed(edit, scope);
}

/// The intents of `action`, which the owner signs as one text.
export const actionIntents = (session: Session, action: ScopeAction): IntentRequest[] =>
  "intents" in action
    ? [...action.intents]
    : composedEdits(action.edits).map((edit) =>
        intentOf(session, session.wallet.scope.address, edit)
      );

/// The text of `action` for the owner to review.
export async function planScopeAction(session: Session, action: ScopeAction): Promise<Planned> {
  const [first, ...rest] = actionIntents(session, action);
  if (first === undefined) return fail({ kind: "wallet", reason: "Choose a change first." });

  return planIntents([first, ...rest], session, []);
}

/// Signs the reviewed text and runs it. Answers the signature of the landed transaction.
export async function landScopeAction(session: Session, planned: Planned): Promise<string> {
  const signature = await signPlanned(planned, session);
  const ran = await run(planned, session, signature, []);

  return (
    ran.signatures.at(-1) ??
    fail({ kind: "wallet", reason: "The scope change did not go through. Try again." })
  );
}

/// What the edit form holds before the owner reviews it.
export interface ScopeDraft {
  /// Rules to add, separated by spaces or commas.
  add: string;
  remove: readonly string[];
  lock: ScopeLock | "keep";
  /// The new maximum age in seconds, or empty to keep it.
  seconds: string;
  /// The programs of the guards to remove.
  removeGuards: readonly string[];
  follow: { kind: "keep" } | { kind: "stop" } | { kind: "set"; scope: string };
  /// The new authority, or empty to keep it.
  authority: string;
  /// The new minimum version age in days and hours, or both empty to keep it.
  minimumAge: { days: string; hours: string };
  /// The address input that each added rule limits to the bunker's label book, or `null`.
  knownRecipients: string | null;
}

export const EMPTY_DRAFT: ScopeDraft = {
  add: "",
  remove: [],
  lock: "keep",
  seconds: "",
  removeGuards: [],
  follow: { kind: "keep" },
  authority: "",
  minimumAge: { days: "", hours: "" },
  knownRecipients: null,
};

/// Rules separated by spaces or commas, such as `org:solana.org`.
export function rulesOf(text: string): string[] {
  return text.split(/[\s,]+/).filter((rule) => rule !== "");
}

type MinimumFields = "minimumVersionAgeSeconds" | "minimumBuilderAgeSlots";

/// The values of the scope that a draft changes.
export type CurrentScope = Pick<
  ScopeView,
  "lock" | "maximumAge" | MinimumFields | "loosenDelayHours" | "follows" | "rules"
> & { guards: readonly { program: string }[] };

/// A lower minimum of either age lets the bunker do more, so it waits for the delay.
function shortensMinimum(
  edit: EditOf<"setMinimumVersionAge">,
  scope: Pick<CurrentScope, MinimumFields>
): boolean {
  return (
    edit.seconds < Number(scope.minimumVersionAgeSeconds) ||
    edit.builderSlots < Number(scope.minimumBuilderAgeSlots)
  );
}

interface DraftedEdits {
  edits: ScopeEdit[];
  problem: string | null;
}

const NO_EDITS: DraftedEdits = { edits: [], problem: null };
const refused = (problem: string): DraftedEdits => ({ edits: [], problem });

/// The registry accepts a maximum age between these bounds.
const SHORTEST_MAXIMUM_SECONDS = 120;
const LONGEST_MAXIMUM_SECONDS = 2_592_000;
export const AGE_BOUNDS_COPY = `From ${SHORTEST_MAXIMUM_SECONDS} seconds to ${LONGEST_MAXIMUM_SECONDS} seconds, which is 30 days.`;

const ageProblem = (seconds: string): string | null =>
  seconds === "" ||
  (/^\d{1,7}$/.test(seconds) &&
    Number(seconds) >= SHORTEST_MAXIMUM_SECONDS &&
    Number(seconds) <= LONGEST_MAXIMUM_SECONDS)
    ? null
    : `The maximum age is a whole number of seconds. ${AGE_BOUNDS_COPY}`;

const RULE_FORM = /^(org|interface|impl):\S+$/;

/// Why `rules` cannot enter a scope, or `null`.
export function rulesProblem(rules: readonly string[]): string | null {
  const malformed = rules.find((rule) => !RULE_FORM.test(rule));

  return malformed === undefined
    ? null
    : `${malformed} is not a rule. A rule starts with org:, interface: or impl:.`;
}

/// Why the registry would refuse `edits`, or `null`. The planned text's check refuses a change that
/// strands the bunker, and the owner confirms a one-way change (`scope-lockout.ts`).
export function editsProblem(edits: readonly ScopeEdit[], current: CurrentScope): string | null {
  const loosens = (edit: ScopeEdit) =>
    (edit.kind === "widen" && addsAllow(edit.add)) ||
    (edit.kind === "story" && addsAllow([edit.entry])) ||
    (edit.kind === "narrow" && removesRestriction(edit.remove)) ||
    (edit.kind === "setMaxMessageAge" && edit.seconds > current.maximumAge) ||
    (edit.kind === "setLoosenDelay" && edit.hours < current.loosenDelayHours) ||
    (edit.kind === "setMinimumVersionAge" && shortensMinimum(edit, current));
  const forbidden = edits.find(
    (edit) =>
      !lockPermits(current.lock, edit.kind) || (current.lock === "narrowOnly" && loosens(edit))
  );
  if (forbidden !== undefined)
    return current.lock === "frozen"
      ? `This bunker's scope is frozen, so it refuses this: ${describeEdit(forbidden)}`
      : `This bunker's scope can only allow less, so it refuses this: ${describeEdit(forbidden)}`;

  if (edits.filter((edit) => delayedEdit(edit, current) !== null).length > 1)
    return "The scope has a delay, and one change can wait at a time. Make these changes one by one.";

  const added = entriesAdded(edits);

  return (
    edits
      .map((edit) =>
        edit.kind === "narrow"
          ? narrowProblem(current, added, { remove: edit.remove, replace: edit.replace ?? [] })
          : null
      )
      .find((problem) => problem !== null) ?? null
  );
}

/// The edits that `draft` states, or the reason that it is not ready. A draft with no change
/// answers no edits and no reason. `slotTime` converts a new minimum version age.
export function draftEdits(
  draft: ScopeDraft,
  current: CurrentScope,
  slotTime?: SlotTime
): DraftedEdits {
  const rules = rulesOf(draft.add);
  const seconds = draft.seconds.trim();
  const authority = draft.authority.trim();
  const follow = followEdits(draft, current.follows);
  const minimum = minimumEdits(draft.minimumAge, current, slotTime);
  const malformed =
    rulesProblem(rules) ??
    knownRecipientsProblem(rules, draft.knownRecipients) ??
    ageProblem(seconds) ??
    minimum.problem ??
    follow.problem;
  if (malformed !== null) return refused(malformed);

  const add = rules.map((rule) =>
    draft.knownRecipients === null ? rule : `${rule} where ${draft.knownRecipients} in label book`
  );

  const removedGuards = current.guards.filter(({ program }) =>
    draft.removeGuards.includes(program)
  );
  const edits = composedEdits([
    ...(add.length === 0 ? [] : [{ kind: "widen", add } satisfies ScopeEdit]),
    ...(draft.remove.length === 0
      ? []
      : [{ kind: "narrow", remove: draft.remove } satisfies ScopeEdit]),
    ...(draft.lock === "keep" || draft.lock === current.lock
      ? []
      : [{ kind: "setLock", lock: draft.lock } satisfies ScopeEdit]),
    ...(seconds === "" || Number(seconds) === current.maximumAge
      ? []
      : [{ kind: "setMaxMessageAge", seconds: Number(seconds) } satisfies ScopeEdit]),
    ...minimum.edits,
    ...removedGuards.map(({ program }): ScopeEdit => ({ kind: "removeGuard", program })),
    ...follow.edits,
    ...(authority === "" ? [] : [{ kind: "setAuthority", authority } satisfies ScopeEdit]),
  ]);
  const problem = editsProblem(edits, current);

  return problem === null ? { edits, problem: null } : refused(problem);
}

const INPUT_NAME = /^[A-Za-z_]\w*$/;

/// Why `rules` cannot take a known recipients limit on `input`, or `null`. The registry also
/// refuses an input that is not one address.
function knownRecipientsProblem(rules: readonly string[], input: string | null): string | null {
  if (input === null) return null;
  if (!INPUT_NAME.test(input)) return "Name the address input to limit, such as to.";
  if (rules.length === 0) return "Add a rule to limit to known recipients.";

  return rules.some((rule) => rule.startsWith("org:"))
    ? "Known recipients only limits an input of an interface: or impl: rule, and an org: rule has no input."
    : null;
}

const WHOLE = /^\d{1,4}$/;

/// The new minimum ages that the draft states, if they differ from the current ones. A builder
/// deploy waits the same time, in slots at the cluster's measured slot time.
function minimumEdits(
  age: ScopeDraft["minimumAge"],
  current: CurrentScope,
  slotTime: SlotTime | undefined
): DraftedEdits {
  const [days, hours] = [age.days.trim(), age.hours.trim()];
  if (days === "" && hours === "") return NO_EDITS;
  if (![days, hours].every((part) => part === "" || WHOLE.test(part)))
    return refused("The minimum version age is a whole number of days and hours.");
  if (slotTime === undefined) return refused("Measuring slot time…");

  const seconds = secondsOf(Number(days || "0"), Number(hours || "0"));
  const builderSlots = slotsOf(seconds, slotTime);
  if (
    seconds === Number(current.minimumVersionAgeSeconds) &&
    builderSlots === Number(current.minimumBuilderAgeSlots)
  )
    return NO_EDITS;

  const shown = `${durationText(seconds)} (${builderSlots} slots for a builder update)`;

  return { edits: [{ kind: "setMinimumVersionAge", seconds, builderSlots, shown }], problem: null };
}

/// The change of the followed scope that the draft states, if it differs from `follows`.
function followEdits(draft: ScopeDraft, follows: string | null): DraftedEdits {
  switch (draft.follow.kind) {
    case "keep":
      return NO_EDITS;
    case "stop":
      return follows === null
        ? NO_EDITS
        : { edits: [{ kind: "follow", follows: null }], problem: null };
    case "set": {
      const scope = draft.follow.scope.trim();
      if (scope === "") return refused("Name the scope to follow.");

      return scope === follows
        ? NO_EDITS
        : { edits: [{ kind: "follow", follows: scope }], problem: null };
    }
    default:
      return draft.follow satisfies never;
  }
}
