// Refuses the guard changes that would stop the bunker for ever. Once the scope names a guard, each
// text runs through the guard's two hooks, including the text that removes the guard. The hooks fail
// without the scope's config or the vault's counter, the guard counts the relay fee and the rent as
// SOL that leaves, and a delayed `scope.removeGuard` needs a schedule. A guard rule action of the
// vault creates the config and the counter in the step that turns the guard on.

import { fromBase58 } from "@intents/client/encoding";
import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import type { IntentRequest } from "@intents/command/fill/prepare";
import { useQuery } from "@tanstack/react-query";

import { utf8 } from "@/devnet/bytes";
import { readAccount } from "@/devnet/rpc";
import { type GuardConfig, parseGuardConfig } from "@/devnet/scope-guard";
import { programAddress } from "@/devnet/verifier";
import { GUARD_RULE_SETS } from "@/model/scope-state";
import { lamportsOf } from "@/model/sol-amount";
import { SOL_MINT } from "@/tokens";

/// The least SOL cap that the page lets a bunker set on its own guard. The guard counts the relay
/// fee and the rent of each text against it, so a lower cap can refuse the text that raises it.
export const MIN_OWN_SOL_CAP_LAMPORTS = 10_000_000n;
const MIN_OWN_SOL_CAP_TEXT = "0.01 SOL";

/// The guard schedule takes no delay, and the removal of the guard takes no delay or cooldown, as the
/// scope guard refuses them.
const UNDELAYABLE = "guard.schedule";
const UNTIMED = "scope.removeGuard";

/// What the chain holds for the guard of the bunker's own scope.
export interface OwnGuardState {
  scope: string;
  vault: string;
  config: string;
  /// The stored config, or `null` when the scope has none yet.
  stored: GuardConfig | null;
  counterExists: boolean;
}

const runs = (name: string) => (intent: IntentRequest) =>
  intent.interface.startsWith(`solana.org/${name}@`);

const isGuardStep = (intent: IntentRequest) => intent.interface.startsWith("solana.org/guard.");

/// Whether `intent` sets a guard rule, which creates the config and the counter of its `wallet`.
export const setsGuardRule = (intent: IntentRequest) =>
  GUARD_RULE_SETS.some((name) => runs(name)(intent));

function addGuardProblem(intents: readonly IntentRequest[], state: OwnGuardState): string | null {
  const added = intents
    .filter(runs("scope.addGuard"))
    .filter(({ inputs }) => inputs.scope === state.scope);
  const ruled = intents.filter(setsGuardRule).filter(({ inputs }) => inputs.scope === state.scope);
  const registers =
    intents
      .filter(runs("guard.register"))
      .some(({ inputs }) => inputs.scope === state.scope && inputs.wallet === state.vault) ||
    ruled.some(({ inputs }) => inputs.wallet === state.vault);
  if (ruled.length > 0 && !state.counterExists && !registers)
    return "This cap creates the guard counter of another wallet, so the guard would refuse every text of your vault. Start the counter of your vault in the same text.";

  if (added.length === 0) return null;

  if (
    added.some(
      ({ inputs }) => inputs.program !== SCOPE_GUARD_PROGRAM || inputs.config !== state.config
    )
  )
    return "Your bunker can add only the scope guard with this scope's own config to its own scope.";

  const configures = intents.some(
    (intent) => isGuardStep(intent) && intent.inputs.scope === state.scope
  );
  if (state.stored === null && !configures)
    return "Set a limit first. A guard without a config refuses every action, including its own removal.";

  if (!state.counterExists && !registers)
    return "Start the guard counter of your vault first. Without it the guard refuses every action.";

  return null;
}

/// The lamports of a SOL cap: a decimal amount as the command bar states it, or base units as text.
/// An amount in another form is `null`, which the cap check reads as too low.
function solLamports(amount: unknown): bigint | null {
  if (typeof amount === "string" && /^\d+$/.test(amount)) return BigInt(amount);

  const decimal =
    typeof amount === "object" && amount !== null && "decimal" in amount ? amount.decimal : null;
  const lamports = typeof decimal === "string" ? lamportsOf(decimal) : null;

  return lamports === null ? null : BigInt(lamports);
}

function solCapProblem(intents: readonly IntentRequest[], state: OwnGuardState): string | null {
  const own = intents.filter(({ inputs }) => inputs.scope === state.scope);
  const lowered = own
    .filter(runs("guard.limitOutflow"))
    .filter(({ inputs }) => inputs.mint === SOL_MINT)
    .some(({ inputs }) => (solLamports(inputs.amount) ?? 0n) < MIN_OWN_SOL_CAP_LAMPORTS);
  const removesSol = own
    .filter(runs("guard.removeOutflowLimit"))
    .some(({ inputs }) => inputs.mint === SOL_MINT && state.stored?.unlisted === "refuse");
  if (lowered || removesSol)
    return `Keep at least ${MIN_OWN_SOL_CAP_TEXT} of SOL allowed. The guard counts each relay fee as SOL that leaves, so a lower cap can refuse the change that raises it.`;

  return null;
}

function delayProblem(intents: readonly IntentRequest[], state: OwnGuardState): string | null {
  const timed = (seconds: unknown) => BigInt(String(seconds ?? "0")) > 0n;
  const blocked = intents
    .filter(runs("guard.delayAction"))
    .filter(({ inputs }) => inputs.scope === state.scope)
    .some(
      ({ inputs }) =>
        (inputs.action === UNDELAYABLE && timed(inputs.delaySeconds)) ||
        (inputs.action === UNTIMED && (timed(inputs.delaySeconds) || timed(inputs.cooldownSeconds)))
    );

  return blocked
    ? "Do not delay guard.schedule, and do not delay or cool down scope.removeGuard. Either can stop your bunker from ever removing the guard."
    : null;
}

/// Why `intents` would lock the bunker out through the guard of its own scope, or `null`.
export function ownGuardProblem(
  intents: readonly IntentRequest[],
  state: OwnGuardState
): string | null {
  return (
    addGuardProblem(intents, state) ?? solCapProblem(intents, state) ?? delayProblem(intents, state)
  );
}

/// Whether `intents` change the guard of `scope` or add a guard to it.
export function touchesOwnGuard(intents: readonly IntentRequest[], scope: string): boolean {
  return intents.some(
    (intent) =>
      intent.inputs.scope === scope && (isGuardStep(intent) || runs("scope.addGuard")(intent))
  );
}

/// The scope guard's config of `scope`, the PDA `["guard", scope]` that `scope_ensure_guard` takes.
export const guardConfigAddress = (scope: string): Promise<string> =>
  programAddress(SCOPE_GUARD_PROGRAM, [utf8("guard"), fromBase58(scope)]);

/// Reads the guard config of `scope` and the counter of `vault` from the chain.
export async function readOwnGuardState(scope: string, vault: string): Promise<OwnGuardState> {
  const config = await guardConfigAddress(scope);
  const counter = await programAddress(SCOPE_GUARD_PROGRAM, [
    utf8("breaker"),
    fromBase58(scope),
    fromBase58(vault),
  ]);
  const [configAccount, counterAccount] = await Promise.all([
    readAccount(config),
    readAccount(counter),
  ]);

  return {
    scope,
    vault,
    config,
    stored: configAccount === null ? null : parseGuardConfig(configAccount),
    counterExists: counterAccount !== null,
  };
}

export const ownGuardKey = (scope: string) => ["own-guard", scope] as const;

/// The scope guard of the bunker's own scope, read again after each scope change lands.
export function useOwnGuard(scope: string, vault: string) {
  return useQuery({
    queryKey: ownGuardKey(scope),
    queryFn: () => readOwnGuardState(scope, vault),
  });
}
