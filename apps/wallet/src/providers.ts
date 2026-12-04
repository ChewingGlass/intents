// The implementations that serve a generic action. The person picks one in the action's sentence,
// and the registry runs it under the action's interface. Which ones apply depends on the slots, as
// the implementations' `applies` hints do: an Orca swap needs a pool for the pair, and a Pump.fun
// swap needs a coin on its curve.

import { type Action, type ActionId, isOffered, type Slots, type WalletState } from "./data";
import { reserveFor } from "./positions";
import { poolFor, swapPartners } from "./tokens";

export type ProviderId =
  | "orca"
  | "pumpFunBuy"
  | "pumpFunSell"
  | "pumpFunLaunch"
  | "kaminoLendDeposit"
  | "kaminoLendWithdraw"
  | "metaplexCore"
  | "tokenMetadata"
  | "token2022Create"
  | "splTokenCreate";

export interface Provider {
  id: ProviderId;
  /** The generic action whose interface the implementation serves. */
  action: ActionId;
  name: string;
  implementation: string;
}

const provider = (
  id: ProviderId,
  action: ActionId,
  name: string,
  implementation: string,
  version = "1.0.0"
): Provider => ({
  id,
  action,
  name,
  implementation: `chewing.glass/${implementation}@${version}`,
});

export const PROVIDERS: Record<ProviderId, Provider> = {
  orca: provider("orca", "swap", "Orca", "orca.whirlpools.swap"),
  pumpFunBuy: provider("pumpFunBuy", "swap", "Pump.fun", "pumpFun.curve.swap.buy"),
  pumpFunSell: provider("pumpFunSell", "swap", "Pump.fun", "pumpFun.curve.swap.sell"),
  pumpFunLaunch: provider("pumpFunLaunch", "launch", "Pump.fun", "pumpFun.curve.launch"),
  kaminoLendDeposit: provider(
    "kaminoLendDeposit",
    "deposit",
    "Kamino Lend",
    "kamino.lend.vault.deposit"
  ),
  kaminoLendWithdraw: provider(
    "kaminoLendWithdraw",
    "withdraw",
    "Kamino Lend",
    "kamino.lend.vault.withdraw"
  ),
  metaplexCore: provider("metaplexCore", "mint", "Metaplex Core", "metaplex.core.mint"),
  tokenMetadata: provider("tokenMetadata", "mint", "Token Metadata", "metaplex.tokenMetadata.mint"),
  token2022Create: provider(
    "token2022Create",
    "createToken",
    "Token-2022",
    "token2022.create",
    "3.1.0"
  ),
  splTokenCreate: provider(
    "splTokenCreate",
    "createToken",
    "SPL Token",
    "splToken.create",
    "3.1.0"
  ),
};

function isCoin(wallet: WalletState, symbol: string): boolean {
  return wallet.coins.some((coin) => coin.symbol === symbol);
}

/// Every token that some venue trades for `from`: Orca's pools, and Pump.fun's curves for SOL.
export function swapTargets(from: string, wallet: WalletState): string[] {
  const curves =
    from === "SOL" ? wallet.coins.map((coin) => coin.symbol) : isCoin(wallet, from) ? ["SOL"] : [];
  return [...swapPartners(from), ...curves];
}

function swapProviders(from: string, to: string, wallet: WalletState): Provider[] {
  return [
    ...(poolFor(from, to) === undefined ? [] : [PROVIDERS.orca]),
    ...(from === "SOL" && isCoin(wallet, to) ? [PROVIDERS.pumpFunBuy] : []),
    ...(isCoin(wallet, from) && to === "SOL" ? [PROVIDERS.pumpFunSell] : []),
  ];
}

/// The providers that can run the action with the slots so far, among those the registry offers.
export function providersFor(action: Action, slots: Slots, wallet: WalletState): Provider[] {
  return candidates(action, slots, wallet).filter((provider) =>
    isOffered(wallet, provider.implementation, "implementation")
  );
}

function candidates(action: Action, slots: Slots, wallet: WalletState): Provider[] {
  switch (action.id) {
    case "swap":
      return swapProviders(slots.token, slots.toToken, wallet);
    case "deposit":
      return reserveFor(slots.token) === undefined ? [] : [PROVIDERS.kaminoLendDeposit];
    case "withdraw":
      return wallet.earn.some((position) => position.asset === slots.token)
        ? [PROVIDERS.kaminoLendWithdraw]
        : [];
    case "launch":
      return [PROVIDERS.pumpFunLaunch];
    case "mint":
      return [PROVIDERS.metaplexCore, PROVIDERS.tokenMetadata];
    case "createToken":
      return [PROVIDERS.token2022Create, PROVIDERS.splTokenCreate];
    default:
      return [];
  }
}

export function providerOf(
  action: Action,
  slots: Slots,
  wallet: WalletState
): Provider | undefined {
  return providersFor(action, slots, wallet).find((candidate) => candidate.name === slots.provider);
}

/// What the provider slot is called in each action's sentence.
const PROVIDER_LABEL: Partial<Record<Action["id"], string>> = {
  swap: "Venue",
  deposit: "Vault",
  withdraw: "Vault",
  launch: "Launchpad",
  mint: "Standard",
  createToken: "Token program",
};

export function providerLabel(action: Action): string {
  return PROVIDER_LABEL[action.id] ?? "Provider";
}
