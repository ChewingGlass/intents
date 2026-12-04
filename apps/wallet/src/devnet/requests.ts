// The intent that each action asks the service for, from the slots the person filled. The service
// picks the implementation where the action leaves it open, such as the token program of a send.

import {
  type Action,
  contact,
  NATIVE_STAKE_IMPLEMENTATION,
  type Slots,
  stakeOf,
  type WalletState,
} from "@/data";
import type { IntentRequest } from "@/devnet/intent";
import { stakePoolMinimum, units } from "@/devnet/quotes";
import { LIQUID_STAKE_INTERFACE, stakeTargetOf } from "@/positions";

const SOL_DECIMALS = 9;

/// Whether the action runs on devnet today with the slots chosen so far. The others show their
/// sentence and sign nothing.
export function runsOnDevnet(action: Action, slots: Slots, wallet: WalletState): boolean {
  switch (action.id) {
    case "send":
    case "unstake":
      return true;
    case "stake":
      return stakeTargetOf(wallet.validators, slots.stakeWith)?.name !== "Marinade";
    default:
      return false;
  }
}

/// Every amount goes in base units, which each interface takes whether or not it knows the mint's
/// decimals.
function baseUnits(amount: string, decimals: number): string {
  return units(amount, decimals).toString();
}

/// The caret range of an id that names an exact version, such as `x@1.0.0` as `x@^1`.
function caret(id: string): string {
  const [name, version = "1"] = id.split("@");

  return `${name}@^${version.split(".")[0]}`;
}

async function stakeIntent(
  slots: Slots,
  wallet: WalletState,
  action: Action
): Promise<IntentRequest | null> {
  const target = stakeTargetOf(wallet.validators, slots.stakeWith);
  if (target === undefined) return null;

  if (target.kind === "validator") {
    return {
      interface: action.interface,
      implementation: caret(NATIVE_STAKE_IMPLEMENTATION),
      inputs: {
        owner: wallet.vault,
        validator: target.vote,
        amount: baseUnits(slots.amount, SOL_DECIMALS),
      },
    };
  }

  const minimum = await stakePoolMinimum(target.address, units(slots.amount, SOL_DECIMALS));

  return {
    interface: LIQUID_STAKE_INTERFACE,
    implementation: caret(target.implementation),
    inputs: {
      owner: wallet.vault,
      pool: target.address,
      amount: baseUnits(slots.amount, SOL_DECIMALS),
      minOut: minimum.toString(),
    },
  };
}

/// The intent for complete slots, or `null` when the action does not run on devnet yet.
export async function intentFor(
  action: Action,
  slots: Slots,
  wallet: WalletState
): Promise<IntentRequest | null> {
  switch (action.id) {
    case "send": {
      const holding = wallet.holdings.find((candidate) => candidate.symbol === slots.token);
      if (holding === undefined) return null;

      return {
        interface: action.interface,
        inputs: {
          from: wallet.vault,
          to: contact(slots.recipient, wallet)?.address ?? slots.recipient,
          mint: holding.mint,
          amount: baseUnits(slots.amount, holding.decimals),
        },
      };
    }
    case "stake":
      return stakeIntent(slots, wallet, action);
    case "unstake": {
      const stake = stakeOf(wallet, slots);
      if (stake === undefined) return null;

      return {
        interface: action.interface,
        implementation: "chewing.glass/stakeProgram.deactivate@^1",
        inputs: { owner: wallet.vault, stakeAccount: stake.account },
      };
    }
    default:
      return null;
  }
}
