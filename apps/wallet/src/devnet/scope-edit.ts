// The actions of the scope page. Each action is one text that the owner signs, and it runs the
// scope intents together in one `execute`. A wallet joins or leaves a shared scope with a follow.

import type { IntentRequest } from "@intents/command/fill/prepare";

import { fail } from "@/devnet/errors";
import { type Planned, planIntents, run, signPlanned } from "@/devnet/intent";
import { SCOPE_LOCK_LABEL, type ScopeLock, type ScopeView } from "@/devnet/scope";
import type { DelayedEdit } from "@/devnet/scope-change";
import { narrowProblem } from "@/devnet/scope-lockout";
import type { Session } from "@/devnet/session";

/// A change of the scope, each one a registry intent that the scope's authority signs.
export type ScopeEdit =
  | DelayedEdit
  | { kind: "narrow"; remove: readonly string[] }
  | { kind: "setLock"; lock: ScopeLock }
  /** Clears the loosening that waits for the scope's delay. */
  | { kind: "cancelChange" };

/// What one signed text does to the wallet's scope.
export interface ScopeAction {
  edits: readonly ScopeEdit[];
}

/// The order that one text runs its edits in. An added rule exists before a removal can empty the
/// scope, the lock tightens after the changes that it would refuse, and the authority changes last
/// because the old authority cannot sign after it.
const EDIT_ORDER: readonly ScopeEdit["kind"][] = [
  "cancelChange",
  "widen",
  "setMaxMessageAge",
  "follow",
  "removeGuard",
  "narrow",
  "setLock",
  "setAuthority",
];

/// The inputs of the `chewing.glass/scope.*` interface that each edit runs. A widening's entries are
/// rules, each one optionally followed by ` where <input> <op> <value>` limits.
function changeOf(edit: ScopeEdit): { name: string; inputs: Record<string, unknown> } {
  switch (edit.kind) {
    case "widen":
      return { name: "scope.widen", inputs: { entries: edit.add } };
    case "narrow":
      return { name: "scope.narrow", inputs: { remove: edit.remove } };
    case "setLock":
      return { name: "scope.setLock", inputs: { lock: edit.lock } };
    case "setMaxMessageAge":
      return { name: "scope.setMaxMessageAge", inputs: { seconds: String(edit.seconds) } };
    case "cancelChange":
      return { name: "scope.cancelChange", inputs: {} };
    case "removeGuard":
      return { name: "scope.removeGuard", inputs: { program: edit.program } };
    case "follow":
      return {
        name: "scope.follow",
        inputs: edit.follows === null ? {} : { follows: edit.follows },
      };
    case "setAuthority":
      return { name: "scope.setAuthority", inputs: { newAuthority: edit.authority } };
    default:
      return edit satisfies never;
  }
}

export function intentOf(session: Session, scope: string, edit: ScopeEdit): IntentRequest {
  const { name, inputs } = changeOf(edit);

  return {
    interface: `chewing.glass/${name}@^1`,
    implementation: `chewing.glass/intents.${name}@^1`,
    inputs: { scope, authority: session.wallet.vault, ...inputs },
  };
}

/// The edits with the entries of widenings and of narrowings joined, each guard removal, and the
/// last value of each single-valued edit, in the order that `EDIT_ORDER` gives.
export function composedEdits(edits: readonly ScopeEdit[]): ScopeEdit[] {
  return EDIT_ORDER.flatMap((kind): ScopeEdit[] => {
    const same = edits.filter((edit) => edit.kind === kind);
    const last = same.at(-1);
    if (last === undefined) return [];

    switch (last.kind) {
      case "widen":
        return [
          { kind: "widen", add: same.flatMap((edit) => (edit.kind === "widen" ? edit.add : [])) },
        ];
      case "narrow":
        return [
          {
            kind: "narrow",
            remove: same.flatMap((edit) => (edit.kind === "narrow" ? edit.remove : [])),
          },
        ];
      case "removeGuard":
        return same;
      case "cancelChange":
      case "setLock":
      case "setMaxMessageAge":
      case "follow":
      case "setAuthority":
        return [last];
      default:
        return last satisfies never;
    }
  });
}

export function describeEdit(edit: ScopeEdit): string {
  switch (edit.kind) {
    case "widen":
      return `Add ${edit.add.join(", ")}.`;
    case "narrow":
      return `Remove ${edit.remove.join(", ")}.`;
    case "setLock":
      return `Set the lock to ${SCOPE_LOCK_LABEL[edit.lock]}.`;
    case "setMaxMessageAge":
      return `Allow a signed text to stay valid for ${edit.seconds} seconds at most.`;
    case "cancelChange":
      return "Cancel the change that waits for the delay.";
    case "removeGuard":
      return `Remove the guard ${edit.program}.`;
    case "follow":
      return edit.follows === null
        ? "Stop following another scope."
        : `Follow the scope ${edit.follows}.`;
    case "setAuthority":
      return `Give the scope to ${edit.authority}.`;
    default:
      return edit satisfies never;
  }
}

/// Whether the lock lets the authority run `edit`. `narrowOnly` refuses a widening, a removed guard
/// and a change of the followed scope, and `frozen` refuses every change but a new authority. The
/// lock does not judge the age here, because the registry compares it with the stored value.
export function lockPermits(lock: ScopeLock, edit: ScopeEdit): boolean {
  if (edit.kind === "cancelChange") return true;

  switch (lock) {
    case "editable":
      return true;
    case "narrowOnly":
      return edit.kind !== "widen" && edit.kind !== "removeGuard" && edit.kind !== "follow";
    case "frozen":
      return edit.kind === "setAuthority";
    default:
      return lock satisfies never;
  }
}

/// The edit when it waits for the scope's delay, or `null`. A new maximum age waits only when it is
/// higher.
export function delayedEdit(
  edit: ScopeEdit,
  { maximumAge, loosenDelayHours }: Pick<CurrentScope, "maximumAge" | "loosenDelayHours">
): DelayedEdit | null {
  if (loosenDelayHours === 0) return null;

  switch (edit.kind) {
    case "widen":
    case "removeGuard":
    case "follow":
    case "setAuthority":
      return edit;
    case "setMaxMessageAge":
      return edit.seconds > maximumAge ? edit : null;
    case "narrow":
    case "setLock":
    case "cancelChange":
      return null;
    default:
      return edit satisfies never;
  }
}

/// What the owner must know before `edit`, because no later text can undo it, or `null`.
export function editWarning(edit: ScopeEdit): string | null {
  switch (edit.kind) {
    case "setLock":
      return edit.lock === "frozen"
        ? "A frozen scope never changes again. Only its authority can still move."
        : "A lock only gets tighter. Nobody can make this scope editable again.";
    case "follow":
      return edit.follows === null
        ? null
        : "The bunker then runs only what the followed scope allows. It can stop following only if that scope allows chewing.glass/scope.follow.";
    case "setAuthority":
      return "The bunker cannot change this scope again. Only the new authority can.";
    case "widen":
    case "narrow":
    case "setMaxMessageAge":
    case "removeGuard":
    case "cancelChange":
      return null;
    default:
      return edit satisfies never;
  }
}

/// The intents of `action`, which the owner signs as one text.
export const actionIntents = (session: Session, action: ScopeAction): IntentRequest[] =>
  composedEdits(action.edits).map((edit) => intentOf(session, session.wallet.scope.address, edit));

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
    ran.signatures.at(-1) ?? fail({ kind: "wallet", reason: "The relay landed no scope change." })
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
  follows: "keep" | "stop" | "set";
  followedScope: string;
  /// The new authority, or empty to keep it.
  authority: string;
}

export const EMPTY_DRAFT: ScopeDraft = {
  add: "",
  remove: [],
  lock: "keep",
  seconds: "",
  removeGuards: [],
  follows: "keep",
  followedScope: "",
  authority: "",
};

/// Rules separated by spaces or commas, such as `org:chewing.glass`.
export function rulesOf(text: string): string[] {
  return text.split(/[\s,]+/).filter((rule) => rule !== "");
}

/// The values of the scope that a draft changes.
export type CurrentScope = Pick<
  ScopeView,
  "lock" | "maximumAge" | "loosenDelayHours" | "follows" | "rules"
> & { guards: readonly { program: string }[] };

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

/// Why the registry would refuse `edits`, or why the owner would lose the bunker, or `null`.
function editsProblem(edits: readonly ScopeEdit[], current: CurrentScope): string | null {
  const raisesAge = (edit: ScopeEdit) =>
    edit.kind === "setMaxMessageAge" && edit.seconds > current.maximumAge;
  const forbidden = edits.find(
    (edit) =>
      !lockPermits(current.lock, edit) || (current.lock === "narrowOnly" && raisesAge(edit))
  );
  if (forbidden !== undefined)
    return `The lock is ${SCOPE_LOCK_LABEL[current.lock]}, so it refuses this: ${describeEdit(forbidden)}`;

  if (edits.filter((edit) => delayedEdit(edit, current) !== null).length > 1)
    return "The scope has a delay, and one change can wait at a time. Make these changes one by one.";

  const added = edits.flatMap((edit) => (edit.kind === "widen" ? edit.add : []));

  return (
    edits
      .map((edit) =>
        edit.kind === "narrow"
          ? narrowProblem(current, added, { remove: edit.remove, replace: [] })
          : null
      )
      .find((problem) => problem !== null) ?? null
  );
}

/// The edits that `draft` states, or the reason that it is not ready. A draft with no change
/// answers no edits and no reason.
export function draftEdits(draft: ScopeDraft, current: CurrentScope): DraftedEdits {
  const add = rulesOf(draft.add);
  const seconds = draft.seconds.trim();
  const authority = draft.authority.trim();
  const follow = followEdits(draft, current.follows);
  const malformed = rulesProblem(add) ?? ageProblem(seconds) ?? follow.problem;
  if (malformed !== null) return refused(malformed);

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
    ...removedGuards.map(({ program }): ScopeEdit => ({ kind: "removeGuard", program })),
    ...follow.edits,
    ...(authority === "" ? [] : [{ kind: "setAuthority", authority } satisfies ScopeEdit]),
  ]);
  const problem = editsProblem(edits, current);

  return problem === null ? { edits, problem: null } : refused(problem);
}

/// The change of the followed scope that the draft states, if it differs from `follows`.
function followEdits(draft: ScopeDraft, follows: string | null): DraftedEdits {
  const scope = draft.followedScope.trim();
  switch (draft.follows) {
    case "keep":
      return NO_EDITS;
    case "stop":
      return follows === null
        ? NO_EDITS
        : { edits: [{ kind: "follow", follows: null }], problem: null };
    case "set":
      if (scope === "") return refused("Name the scope to follow.");

      return scope === follows
        ? NO_EDITS
        : { edits: [{ kind: "follow", follows: scope }], problem: null };
    default:
      return draft.follows satisfies never;
  }
}
