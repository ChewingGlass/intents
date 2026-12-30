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

/// Refuses each guard rule that the registry would refuse, and answers the warnings of each rule
/// that turns a scope's guard on: every other wallet of that scope then needs its own counter.
export async function guardRuleWarnings(
  intents: readonly IntentRequest[],
  session: Session
): Promise<string[]> {
  const scopes = await ruledScopes(intents);
  const warnings = await Promise.all(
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

      return namesScopeGuard(scope) ? [] : [turnOnWarning(scope, session)];
    })
  );

  return warnings.flat();
}

function turnOnWarning(scope: ScopeView, session: Session): string {
  if (scope.address === session.wallet.scope.address)
    return "If another bunker follows this bunker's scope, the guard runs for it too, and each of its texts fails until it has its own guard counter. This text creates the counter of this bunker only.";

  const counted =
    scope.kind === "own"
      ? "This text creates the counter of the bunker whose own scope this is."
      : "This text creates the counter of this bunker, which this scope governs only if this bunker follows it.";

  return `The guard runs for every bunker that follows the scope at ${scope.address}, and each of their texts fails until it has its own guard counter. ${counted}`;
}
