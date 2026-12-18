// The actions of the scope page. Each action is one text that the owner signs. An edit runs the
// scope intents together in one `execute`. A move runs the Vector `Migrate` that puts the wallet in
// its own scope or in a shared one.

import type { IntentRequest } from "@intents/command/fill/prepare";

import { fail } from "@/devnet/errors";
import { type Planned, planIntents, run, signPlanned } from "@/devnet/intent";
import { migrateIntent } from "@/devnet/rotation";
import { SCOPE_LOCK_LABEL, type ScopeLock } from "@/devnet/scope";
import type { Session } from "@/devnet/session";
import { type IdentityScope, OWN_SCOPE, scopeOf } from "@/devnet/vector";
import { chooseScope, recordWallet, rememberActiveWallet } from "@/devnet/wallet-records";

/// A change of the scope, each one a registry intent that the scope's authority signs.
export type ScopeEdit =
  | { kind: "widen"; add: readonly string[] }
  | { kind: "narrow"; remove: readonly string[] }
  | { kind: "setLock"; lock: ScopeLock }
  | { kind: "setMaxMessageAge"; seconds: number }
  | { kind: "addGuard"; guard: { program: string; config: string } }
  | { kind: "removeGuard"; program: string }
  | { kind: "follow"; follows: string | null }
  | { kind: "setAuthority"; authority: string };

/// What one signed text does to the wallet's scope.
export type ScopeAction =
  | { kind: "edit"; edits: readonly ScopeEdit[] }
  | { kind: "useOwn" }
  | { kind: "join"; scope: string };

/// The order that one text runs its edits in. An added rule exists before a removal can empty the
/// scope, the lock tightens after the changes that it would refuse, and the authority changes last
/// because the old authority cannot sign after it.
const EDIT_ORDER: readonly ScopeEdit["kind"][] = [
  "widen",
  "setMaxMessageAge",
  "follow",
  "removeGuard",
  "addGuard",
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
    case "addGuard":
      return { name: "scope.addGuard", inputs: { ...edit.guard } };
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

/// The edits with the entries of widenings and of narrowings joined, the last edit of each guard
/// program, and the last value of each single-valued edit, in the order that `EDIT_ORDER` gives.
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
      case "addGuard":
      case "removeGuard":
        return same.filter(
          (edit, at) => !same.slice(at + 1).some((later) => guardOf(later) === guardOf(edit))
        );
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

/// The guard program that a guard edit names, or `null` for another edit.
function guardOf(edit: ScopeEdit): string | null {
  switch (edit.kind) {
    case "addGuard":
      return edit.guard.program;
    case "removeGuard":
      return edit.program;
    case "widen":
    case "narrow":
    case "setLock":
    case "setMaxMessageAge":
    case "follow":
    case "setAuthority":
      return null;
    default:
      return edit satisfies never;
  }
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
    case "addGuard":
      return `Add the guard ${edit.guard.program}.`;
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

/// The intents of `action`, which the owner signs as one text.
export function actionIntents(session: Session, action: ScopeAction): IntentRequest[] {
  switch (action.kind) {
    case "edit":
      return composedEdits(action.edits).map((edit) =>
        intentOf(session, session.wallet.scope.address, edit)
      );
    case "useOwn":
      return [migrateIntent(session, session.owner.address, OWN_SCOPE)];
    case "join":
      return [
        migrateIntent(session, session.owner.address, { kind: "shared", address: action.scope }),
      ];
    default:
      return action satisfies never;
  }
}

/// The text of `action` for the owner to review. A move needs an Ed25519 owner, because the
/// `Migrate` names the owner's 32-byte key.
export async function planScopeAction(session: Session, action: ScopeAction): Promise<Planned> {
  if (action.kind !== "edit" && session.postQuantum !== undefined)
    return fail({ kind: "wallet", reason: "A move to another scope needs an Ed25519 owner." });

  const [first, ...rest] = actionIntents(session, action);
  if (first === undefined) return fail({ kind: "wallet", reason: "Choose a change first." });

  return planIntents([first, ...rest], session, []);
}

export interface Landed {
  signature: string;
  /// The session after the action. A move changes the wallet's scope.
  session: Session;
}

/// Signs the reviewed text and runs it.
export async function landScopeAction(
  session: Session,
  action: ScopeAction,
  planned: Planned
): Promise<Landed> {
  const signature = await signPlanned(planned, session);
  const ran = await run(planned, session, signature, []);
  const landed =
    ran.signatures.at(-1) ?? fail({ kind: "wallet", reason: "The relay landed no scope change." });

  switch (action.kind) {
    case "edit":
      return { signature: landed, session };
    case "useOwn":
      return { signature: landed, session: await moved(session, OWN_SCOPE) };
    case "join":
      return {
        signature: landed,
        session: await moved(session, { kind: "shared", address: action.scope }),
      };
    default:
      return action satisfies never;
  }
}

/// The session of the same wallet after a Migrate put it in `scope`. The wallet keeps its address
/// and its vault.
async function moved(session: Session, scope: IdentityScope): Promise<Session> {
  const { wallet, owner } = session;
  const next = { ...wallet, scope: await scopeOf(scope, wallet.vault), migrated: true };
  if (scope.kind === "shared") chooseScope(owner.address, scope.address);
  recordWallet(owner.address, wallet.address);
  rememberActiveWallet(owner.address, wallet.address);

  return {
    ...session,
    wallet: next,
    wallets: session.wallets.map((entry) => (entry.address === wallet.address ? next : entry)),
  };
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
  /// The guard to add, or two empty addresses to add none.
  guardProgram: string;
  guardConfig: string;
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
  guardProgram: "",
  guardConfig: "",
  follows: "keep",
  followedScope: "",
  authority: "",
};

/// Rules separated by spaces or commas, such as `org:chewing.glass`.
export function rulesOf(text: string): string[] {
  return text.split(/[\s,]+/).filter((rule) => rule !== "");
}

/// The values of the scope that a draft changes.
export interface CurrentScope {
  lock: ScopeLock;
  maximumAge: number;
  follows: string | null;
  guards: readonly { program: string }[];
}

interface DraftedEdits {
  edits: ScopeEdit[];
  problem: string | null;
}

const NO_EDITS: DraftedEdits = { edits: [], problem: null };
const refused = (problem: string): DraftedEdits => ({ edits: [], problem });

/// The registry refuses a fifth guard.
const MAX_GUARDS = 4;

/// The edits that `draft` states, or the reason that it is not ready. A draft with no change
/// answers no edits and no reason.
export function draftEdits(draft: ScopeDraft, current: CurrentScope): DraftedEdits {
  const add = rulesOf(draft.add);
  const seconds = draft.seconds.trim();
  const authority = draft.authority.trim();
  const guards = guardEdits(draft, current.guards);
  const follow = followEdits(draft, current.follows);
  if (seconds !== "" && !/^[1-9]\d{0,9}$/.test(seconds))
    return refused("The maximum age is a whole number of seconds.");

  const problem = guards.problem ?? follow.problem;
  if (problem !== null) return refused(problem);

  const edits: ScopeEdit[] = [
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
    ...guards.edits,
    ...follow.edits,
    ...(authority === "" ? [] : [{ kind: "setAuthority", authority } satisfies ScopeEdit]),
  ];

  return { edits: composedEdits(edits), problem: null };
}

/// The removal of each current guard that the draft marks, then the guard that it adds.
function guardEdits(draft: ScopeDraft, guards: readonly { program: string }[]): DraftedEdits {
  const program = draft.guardProgram.trim();
  const config = draft.guardConfig.trim();
  const removed = guards
    .map((guard) => guard.program)
    .filter((current) => draft.removeGuards.includes(current));
  const removals = removed.map((current): ScopeEdit => ({ kind: "removeGuard", program: current }));
  if (program === "" && config === "") return { edits: removals, problem: null };

  if (program === "" || config === "")
    return refused("A guard needs a program and a config address.");

  if (guards.some((guard) => guard.program === program))
    return refused("The scope already has this guard.");

  if (guards.length - removed.length >= MAX_GUARDS)
    return refused(`A scope holds at most ${MAX_GUARDS} guards.`);

  return { edits: [...removals, { kind: "addGuard", guard: { program, config } }], problem: null };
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
