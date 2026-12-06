// The vault as the wallet shows it, read from devnet. A token that a read values is a position, and a
// collectible token is a collectible. Neither is a holding.

import type { Holding } from "@sdp/intents-command/model/holdings";
import type { Offered } from "@sdp/intents-command/model/offered";

import type { Collectible } from "@/data";
import { readCollectibles } from "@/devnet/collectibles";
import { createdAccounts } from "@/devnet/created";
import { tokenBalances } from "@/devnet/holdings";
import { placesOf, valuePositions } from "@/devnet/position-reads";
import { LAMPORTS_PER_SOL, lamports } from "@/devnet/rpc";
import { readStakes } from "@/devnet/stakes";
import { tokenNames } from "@/devnet/token-names";
import type { StakePosition, ValuedPosition } from "@/positions";
import { SOL } from "@/tokens";

export interface VaultReading {
  holdings: Holding[];
  earn: ValuedPosition[];
  stakes: StakePosition[];
  liquid: ValuedPosition[];
  collectibles: Collectible[];
}

/// The reads of the registry that `offered` lists name the tokens, value the positions and name the
/// collectibles. A read of a place's token waits for nothing. The other reads wait for the balances,
/// so they go to the service in one batch.
export async function readVault(vault: string, offered: Offered): Promise<VaultReading> {
  const [held, balances, places] = await Promise.all([
    lamports(vault),
    tokenBalances(vault),
    placesOf(offered, vault),
  ]);
  const naming = tokenNames(
    offered,
    balances.map((balance) => balance.mint)
  );
  const [stakes, assets, names, positions] = await Promise.all([
    readStakes(offered, vault),
    readCollectibles(offered, vault, createdAccounts(vault)),
    naming,
    valuePositions(places, vault, balances, naming),
  ]);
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
