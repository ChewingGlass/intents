// The wallet whose guard counter a guard rule creates, and what turning a scope's guard on means for
// the scope's other wallets: the guard refuses each text of a wallet without its own counter. No
// account lists the wallets that follow a scope, so the page cannot tell whether one has followers.

import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import type { IntentRequest } from "@intents/command/fill/prepare";

import { fail } from "@/devnet/errors";
import { guardConfigAddress, setsGuardRule } from "@/devnet/guard-lockout";
import { readScope, type ScopeView } from "@/devnet/scope";
import type { Session } from "@/devnet/session";

/// The vault that `scope` governs: the session's vault for its own scope, the creator of another
/// bunker's own scope, and the session's vault for a shared scope, whose followers no account lists.
export const governedWallet = (scope: ScopeView, session: Session): string =>
  scope.address !== session.wallet.scope.address && scope.kind === "own"
    ? scope.creator
    : session.wallet.vault;

const scopeOf = (intent: IntentRequest): string | null =>
  typeof intent.inputs.scope === "string" ? intent.inputs.scope : null;

/// The scopes of the guard rules of `intents`, each read once.
async function ruledScopes(intents: readonly IntentRequest[]): Promise<Map<string, ScopeView>> {
  const addresses = [
    ...new Set(intents.filter(setsGuardRule).flatMap((intent) => scopeOf(intent) ?? [])),
  ];
  const read = await Promise.all(
    addresses.map(async (address) => [address, await readScope(address)] as const)
  );

  return new Map(read);
}

/// `intents`, with the `wallet` of each guard rule set to the vault that its scope governs.
export async function withGuardWallets(
  intents: readonly IntentRequest[],
  session: Session
): Promise<IntentRequest[]> {
  const scopes = await ruledScopes(intents);

  return intents.map((intent) => {
    const scope = scopes.get(scopeOf(intent) ?? "");
    if (!setsGuardRule(intent) || scope === undefined) return intent;

    return { ...intent, inputs: { ...intent.inputs, wallet: governedWallet(scope, session) } };
  });
}

const namesScopeGuard = (scope: ScopeView) =>
  scope.guards.some(({ program }) => program === SCOPE_GUARD_PROGRAM);

/// What turning a scope's guard on means for the scope's other wallets. No account lists the
/// followers of a scope, so the note for the bunker's own scope is neutral. A rule on another scope
/// warns in the danger tone, because that scope governs other bunkers.
export interface GuardRuleWarnings {
  dangers: string[];
  notes: string[];
}

/// Refuses each guard rule that the registry would refuse, and answers the warnings of each rule
/// that turns a scope's guard on: every other wallet of that scope then needs its own counter.
export async function guardRuleWarnings(
  intents: readonly IntentRequest[],
  session: Session
): Promise<GuardRuleWarnings> {
  const scopes = await ruledScopes(intents);
  const turnedOn = await Promise.all(
    [...scopes.values()].map(async (scope) => {
      const config = await guardConfigAddress(scope.address);
      const named = scope.guards.find(({ program }) => program === SCOPE_GUARD_PROGRAM);
      if (named !== undefined && named.config !== config)
        fail({
          kind: "wallet",
          reason:
            "This scope names the scope guard with another config, so the registry refuses this rule. Remove that guard from the scope first.",
        });

      if (scope.follows !== null)
        fail({
          kind: "wallet",
          reason: `This scope follows the scope at ${scope.follows}, whose guards decide what its wallet can do. A guard of its own does nothing while it follows. Stop following first.`,
        });

      return namesScopeGuard(scope) ? [] : [scope];
    })
  );
  const scopesTurnedOn = turnedOn.flat();
  const own = (scope: ScopeView) => scope.address === session.wallet.scope.address;

  return {
    dangers: scopesTurnedOn.filter((scope) => !own(scope)).map(otherScopeWarning),
    notes: scopesTurnedOn.some(own) ? [OWN_SCOPE_NOTE] : [],
  };
}

const OWN_SCOPE_NOTE =
  "A bunker that follows this scope then needs its own guard counter, or its texts fail. This text creates the counter of this bunker only.";

function otherScopeWarning(scope: ScopeView): string {
  const counted =
    scope.kind === "own"
      ? "This text creates the counter of the bunker whose own scope this is."
      : "This text creates the counter of this bunker, which this scope governs only if this bunker follows it.";

  return `The guard runs for every bunker that follows the scope at ${scope.address}, and each of their texts fails until it has its own guard counter. ${counted}`;
}
