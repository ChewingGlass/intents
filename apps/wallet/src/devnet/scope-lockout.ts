// Refuses the scope changes that a bunker cannot undo. A scope that no longer permits a widen, a
// restriction of the widen or the narrow, or a guard that refuses every text, stops the bunker for
// ever, because the change that repairs the scope is itself a text that the scope and its guards
// must permit.

import { permitsScopeWiden, restrictsScopeChange } from "@intents/client/own-scope";
import type { IntentRequest } from "@intents/command/fill/prepare";

import { fail } from "@/devnet/errors";
import { ownGuardProblem, readOwnGuardState, touchesOwnGuard } from "@/devnet/guard-lockout";
import { readScope, type ScopeView } from "@/devnet/scope";
import type { Session } from "@/devnet/session";
import { entryEffectOf } from "@/model/scope-rule";

/// A scope entry as a text states it: a rule, optionally followed by ` where <input> <op> <value>`.
interface Entry {
  rule: string;
  limited: boolean;
}

const LIMITS_START = " where ";

function entryOf(text: string): Entry {
  const [rule = "", ...limits] = text.split(LIMITS_START);

  return { rule: rule.trim(), limited: limits.length > 0 };
}

const entriesHeld = (scope: Pick<ScopeView, "rules">): Entry[] =>
  scope.rules.map(({ rule, limits }) => ({ rule, limited: limits.length > 0 }));

const permitsWiden = (entries: readonly Entry[]): boolean =>
  entries.some(({ rule, limited }) => !limited && permitsScopeWiden(rule));

export interface Narrowing {
  remove: readonly string[];
  /// Entries that take the place of the held entries of their rules.
  replace: readonly string[];
}

/// Why `narrowing` must not run on `scope`, or `null`. `added` holds the entries that the same text
/// adds before it. They count only without a delay, because a delay leaves them pending while the
/// narrowing applies at once.
export function narrowProblem(
  scope: Pick<ScopeView, "rules" | "loosenDelayHours">,
  added: readonly string[],
  { remove, replace }: Narrowing
): string | null {
  if (remove.length === 0 && replace.length === 0) return "Name the rules to remove.";

  const allowsAdded = added.filter((entry) => entryEffectOf(entry).effect === "allow");
  const held = [
    ...entriesHeld(scope),
    ...(scope.loosenDelayHours === 0 ? allowsAdded.map(entryOf) : []),
  ];
  const replacements = replace.map(entryOf);
  const removedAllows = remove.filter((entry) => entryEffectOf(entry).effect === "allow");
  const dropped = [
    ...removedAllows.map((rule) => rule.trim()),
    ...replacements.map(({ rule }) => rule),
  ];
  const missing = dropped.find((rule) => !held.some((entry) => entry.rule === rule));
  if (missing !== undefined) return `The scope has no rule ${missing}.`;

  const kept = [...held.filter(({ rule }) => !dropped.includes(rule)), ...replacements];

  return permitsWiden(held) && !permitsWiden(kept)
    ? "This would stop your bunker from ever changing what it allows again. Keep everything from solana.org allowed, or first allow the action that lets it allow more (interface:solana.org/scope.widen@^1)."
    : null;
}

/// Why the restrictions among `added` must not enter the bunker's own scope, or `null`.
export const restrictionProblem = (added: readonly string[]): string | null =>
  added.some(restrictsScopeChange)
    ? "This would stop your bunker from ever changing what it allows again, because it restricts the actions that change the list (solana.org/scope.widen and solana.org/scope.narrow)."
    : null;

const runs = (name: string) => (intent: IntentRequest) =>
  intent.interface.startsWith(`solana.org/${name}@`);

const texts = (value: unknown): string[] =>
  Array.isArray(value) ? value.filter((entry) => typeof entry === "string") : [];

/// The entries that `intent` adds: a widen's entries, and the deny of a block story.
function addedEntries(intent: IntentRequest): string[] {
  if (runs("scope.widen")(intent)) return texts(intent.inputs.entries);
  if (runs("scope.story.blockAction")(intent))
    return [`deny:interface:${String(intent.inputs.action)}`];
  if (runs("scope.story.blockProvider")(intent))
    return [`deny:impl:${String(intent.inputs.provider)}`];

  return [];
}

/// Refuses `intents` when one of them would lock the session's bunker out of its own scope. The
/// scope of another bunker is not judged, because this bunker cannot tell what its owner means. A
/// followed scope's guard is not this bunker's to configure, so a guard on it is refused.
export async function checkScopeLockout(
  intents: readonly IntentRequest[],
  session: Session
): Promise<void> {
  const own = session.wallet.scope.address;
  const ofOwn = intents.filter(({ inputs }) => inputs.scope === own);
  const guards = intents.filter(runs("scope.addGuard"));
  const narrows = ofOwn.filter(runs("scope.narrow"));
  const restricted = restrictionProblem(ofOwn.flatMap(addedEntries));
  if (restricted !== null) fail({ kind: "wallet", reason: restricted });

  const guardChanges = touchesOwnGuard(intents, own);
  if (guards.length === 0 && narrows.length === 0 && !guardChanges) return;

  const scope = await readScope(own);
  if (guards.some(({ inputs }) => inputs.scope === scope.follows))
    fail({
      kind: "wallet",
      reason:
        "Your bunker follows this scope, so it cannot add a guard to it. The owner of the shared list adds its guards.",
    });

  if (guardChanges) {
    const guardProblem = ownGuardProblem(
      intents,
      await readOwnGuardState(own, session.wallet.vault)
    );
    if (guardProblem !== null) fail({ kind: "wallet", reason: guardProblem });
  }

  const added = ofOwn.filter(runs("scope.widen")).flatMap(({ inputs }) => texts(inputs.entries));
  const removals: Narrowing = {
    remove: narrows.flatMap(({ inputs }) => texts(inputs.remove)),
    replace: narrows.flatMap(({ inputs }) => texts(inputs.replace)),
  };
  const problem = narrows.length === 0 ? null : narrowProblem(scope, added, removals);
  if (problem !== null) fail({ kind: "wallet", reason: problem });
}
