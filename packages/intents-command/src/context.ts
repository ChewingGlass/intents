// What a command reads besides its words: the wallet, what the registry offers, where the person
// acts, and which implementations the service found to apply.

import type { PlanMember } from "#/chain";
import type { Lookups } from "#/lookups";
import type { Action } from "#/model/actions";
import type { ScopeKind } from "#/model/grammar";
import type { Holding } from "#/model/holdings";
import { type LiveContext, liveEntries } from "#/model/live";
import type { Offered } from "#/model/offered";
import { takenStakeStatuses } from "#/model/stakes";
import type { CommandWallet, Multisig } from "#/model/wallet";
import type { Probes } from "#/probes";
import type { Quotes } from "#/quotes";

/// Where the person acts: their own vault, or one multisig they belong to, by its name.
export type Scope = { kind: "wallet" } | { kind: "multisig"; name: string };

/// `Wallet` is the caller's own state, which may hold more than the command reads.
export interface CommandContext<Wallet extends CommandWallet = CommandWallet> {
  wallet: Wallet;
  offered: Offered;
  scope: Scope;
  /// The ids of the implementations that apply, by the interface's id, once the service answers.
  matches: ReadonlyMap<string, readonly string[]>;
  /// The choices that fit each optional input, by the slot's key, once the wallet tried them.
  fits: ReadonlyMap<string, readonly string[]>;
  /// The quote of each bound that the person states, once the wallet read them.
  quotes: Quotes;
  /// What the lookup reads found for the command's values, once the wallet read them.
  lookups: Lookups;
  /// What the probes of commands found, by the values that each was asked for (`probes.ts`).
  probes: Probes;
  /// The interfaces that the vault used, the most recent first, which the lists of actions rank first.
  recent: readonly string[];
  /// The intents that the plan runs before this command, whose outputs its amounts can read.
  earlier?: readonly PlanMember[];
}

/// The address that signs for a command, what it holds, and the multisig that it acts in. A nested
/// command runs in another transaction, so `earlier` is empty for it.
export interface Acting {
  scope: ScopeKind;
  address: string;
  holdings: Holding[];
  multisig: Multisig | undefined;
  earlier: readonly PlanMember[];
  /// Set when a proposal or a schedule stores the command, which then runs without its owner.
  stored?: true;
}

/// What a kept answer depends on besides the command's values: who acts, and the inputs of the
/// earlier intents, because an amount that reads one stands for its minimum.
export const actingKey = ({ address, earlier }: Acting): string =>
  JSON.stringify([address, ...earlier.map((member) => member.inputs)]);

export function scopeMultisig(context: CommandContext): Multisig | undefined {
  const { scope, wallet } = context;
  return scope.kind === "multisig"
    ? wallet.multisigs.find((m) => m.name === scope.name)
    : undefined;
}

/// A top-level command signs with the vault, which is also a multisig's member.
export function topActing(context: CommandContext): Acting {
  return {
    scope: context.scope.kind,
    address: context.wallet.vault,
    holdings: context.wallet.holdings,
    multisig: scopeMultisig(context),
    earlier: context.earlier ?? [],
  };
}

export function liveContext(context: CommandContext, acting: Acting, action: Action): LiveContext {
  return {
    wallet: context.wallet,
    multisig: acting.multisig,
    stakeStatuses: takenStakeStatuses(action.id),
  };
}

/// The holdings of an address that the wallet reads: the vault's, or a multisig vault's.
function holdingsOf(wallet: CommandWallet, address: string): Holding[] {
  if (address === wallet.vault) return wallet.holdings;

  return wallet.multisigs.find((multisig) => multisig.vault === address)?.holdings ?? [];
}

/// A nested intent signs with the holder of a live entry that its command names, such as the vault
/// of the multisig that a proposal names. Without one, it signs with the vault.
export function nestedActing(
  context: CommandContext,
  outer: Acting,
  action: Action,
  values: Readonly<Record<string, string>>
): Acting {
  const live = liveContext(context, outer, action);
  const holder = action.definition.inputs
    .flatMap((input) => {
      const value = values[input.name] ?? outer.multisig?.address;
      const entries = liveEntries(input.labelKind ?? null, live);
      return entries.filter((entry) => entry.value === value || entry.key === value);
    })
    .find((entry) => entry.holder !== undefined)?.holder;
  const address = holder ?? context.wallet.vault;

  return {
    scope: "wallet",
    address,
    holdings: holdingsOf(context.wallet, address),
    multisig: context.wallet.multisigs.find((multisig) => multisig.vault === address),
    earlier: [],
    stored: true,
  };
}
