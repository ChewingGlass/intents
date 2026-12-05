// The vault as the wallet shows it, read from devnet. A token that a read values is a position, and a
// collectible token is a collectible. Neither is a holding.

import type { Collectible } from "@/data";

import { readCollectibles } from "@/devnet/collectibles";
import { createdAccounts } from "@/devnet/created";
import { tokenBalances } from "@/devnet/holdings";
import { placesOf, valuePositions } from "@/devnet/position-reads";
import { LAMPORTS_PER_SOL, lamports } from "@/devnet/rpc";
import { readStakes } from "@/devnet/stakes";
import { tokenNames } from "@/devnet/token-names";
import type { Offered } from "@/model/offered";
import type { StakePosition, Validator, ValuedPosition } from "@/positions";
import { type Holding, SOL } from "@/tokens";

export interface VaultReading {
  holdings: Holding[];
  earn: ValuedPosition[];
  stakes: StakePosition[];
  liquid: ValuedPosition[];
  collectibles: Collectible[];
}

/// `validators` names the vote accounts that the vault's stakes delegate to. The reads of the
/// registry that `offered` lists name the tokens, value the positions and name the collectibles.
export async function readVault(
  vault: string,
  offered: Offered,
  validators: Validator[]
): Promise<VaultReading> {
  const [held, balances, stakes, places, assets] = await Promise.all([
    lamports(vault),
    tokenBalances(vault),
    readStakes(offered, vault, validators),
    placesOf(offered, vault),
    readCollectibles(offered, vault, createdAccounts(vault)),
  ]);
  const names = await tokenNames(
    offered,
    balances.map((balance) => balance.mint),
    vault
  );
  const positions = await valuePositions(places, vault, balances, names.info);
  const collectibleMints = names.collectibles.map((collectible) => collectible.asset);
  const notHoldings = new Set([...positions.hidden, ...collectibleMints]);

  const tokens = balances
    .filter((balance) => !notHoldings.has(balance.mint))
    .map((balance) => ({
      ...names.info(balance.mint, balance.decimals),
      amount: balance.amount,
      units: balance.units.toString(),
    }));

  const sol = { ...SOL, amount: held / LAMPORTS_PER_SOL, units: String(held) };

  return {
    holdings: [sol, ...tokens],
    earn: positions.earn,
    liquid: positions.liquid,
    stakes,
    collectibles: [...assets, ...names.collectibles],
  };
}
