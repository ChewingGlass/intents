// What each action's interface promises, and the fixed amounts a trade signs for. The service writes
// the text that the owner signs.

import {
  type Action,
  CORE_MAX_FEE,
  coinOf,
  proposalOf,
  type Slots,
  shown,
  summary,
  type WalletState,
} from "./data";
import {
  collateralForDeposit,
  collateralToRedeem,
  liquidFor,
  reserveFor,
  stakeTargetOf,
} from "./positions";
import { minSolForTokens, minTokensForSol, newCoin } from "./pump";
import { minimumOut } from "./tokens";

/// The fixed amounts a trade signs for: what it spends at most and receives at least.
export interface Terms {
  spend: string;
  receive: string;
}

/// The least a swap receives on its venue: Orca's pool price, or the Pump.fun curve.
function swapMinimum(slots: Slots, wallet: WalletState, amount: number): number {
  const buying = coinOf(wallet, slots.toToken);
  const selling = coinOf(wallet, slots.token);
  if (buying !== undefined) return minTokensForSol(buying, amount);
  if (selling !== undefined) return minSolForTokens(selling, amount);
  return minimumOut(slots.token, slots.toToken, amount);
}

/// The terms of every action that trades one token for another, or null for the rest.
export function termsOf(action: Action, slots: Slots, wallet: WalletState): Terms | null {
  const amount = Number.parseFloat(slots.amount || "0");
  const target = stakeTargetOf(wallet.validators, slots.stakeWith);
  const reserve = reserveFor(slots.token);

  switch (action.id) {
    case "swap":
      return {
        spend: `${slots.amount} ${slots.token}`,
        receive: `${swapMinimum(slots, wallet, amount)} ${slots.toToken}`,
      };
    case "stake":
      return target?.kind === "pool"
        ? { spend: `${slots.amount} SOL`, receive: `${liquidFor(target, amount)} ${target.token}` }
        : null;
    case "deposit":
      return {
        spend: `${slots.amount} ${slots.token}`,
        receive: `${collateralForDeposit(amount, slots.token)} ${reserve?.collateral ?? ""}`,
      };
    case "withdraw": {
      const redeemed = collateralToRedeem(
        amount,
        wallet.earn.find((p) => p.asset === slots.token)
      );
      return {
        spend: `${redeemed} ${reserve?.collateral ?? ""}`,
        receive: `${slots.amount} ${slots.token}`,
      };
    }
    case "launch":
      return {
        spend: `${slots.amount} SOL`,
        receive: `${minTokensForSol(newCoin(slots.name, slots.symbol), amount)} ${slots.symbol}`,
      };
    default:
      return null;
  }
}

/// What the interface promises, which the transaction checks onchain.
export function guarantees(action: Action, slots: Slots, wallet: WalletState): string[] {
  const stored = proposalOf(wallet, slots);
  const terms = termsOf(action, slots, wallet);
  const traded =
    terms === null
      ? []
      : [
          `Your vault spends at most ${terms.spend}`,
          `Your vault receives at least ${terms.receive}`,
        ];

  switch (action.id) {
    case "swap":
    case "deposit":
    case "withdraw":
      return [...traded, "Nothing else leaves your vault"];
    case "launch":
      return [
        ...traded,
        "Your vault is the coin's creator",
        "Nothing else leaves your vault, except the coin's rent",
      ];
    case "mint":
      return [
        "Your vault owns the new collectible and holds its update authority",
        `Your vault pays the asset's rent and at most ${CORE_MAX_FEE} SOL in Core's fee`,
      ];
    case "stake":
      return terms !== null
        ? [...traded, "Nothing else leaves your vault"]
        : [
            `Your vault spends at most ${slots.amount} SOL, plus the stake account's rent`,
            `The new stake account receives at least ${slots.amount} SOL`,
            "Nothing else leaves your vault",
          ];
    case "unstake":
      return ["The stake stops earning after this epoch", "Nothing leaves your vault"];
    case "send":
      return [
        `${shown(slots.recipient, wallet)} receives at least ${slots.amount} ${slots.token}`,
        `Your vault spends at most ${slots.amount} ${slots.token}`,
        "No other token leaves your vault",
      ];
    case "propose":
      return [
        `The proposal stores exactly: transfer ${slots.amount} ${slots.token} to ${slots.recipient}`,
        "Nothing leaves the multisig until members approve and execute it",
      ];
    case "approve":
      return [
        stored === undefined
          ? "Your vote goes to this proposal only"
          : `Your vote goes to "${summary(stored.transfer)}" only`,
        "Nothing leaves the multisig on approval",
      ];
    case "execute":
      return stored === undefined
        ? []
        : [
            `${stored.transfer.recipient} receives at least ${stored.transfer.amount} ${stored.transfer.token}`,
            "Only the stored transaction runs",
          ];
    case "addMember":
      return [
        `The proposal adds ${slots.recipient} and changes nothing else`,
        "The threshold stays the same",
      ];
    case "contact":
      return ["Only your own label book changes"];
  }
}
