// The vault as the wallet shows it, read from devnet. A token that a read values is a position, and a
// collectible token is a collectible. A collectible is not a holding. A position's share token stays a
// holding, so a command counts it, and the page lists it only as a position.

import type { Holding } from "@sdp/intents-command/model/holdings";
import type { Offered } from "@sdp/intents-command/model/offered";
import type { HeldPosition } from "@sdp/intents-command/model/wallet";

import type { Collectible } from "@/data";
import { readCollectibles } from "@/devnet/collectibles";
import { createdAccounts } from "@/devnet/created";
import { tokenBalances } from "@/devnet/holdings";
import { heldPositions, placesOf, valuePositions } from "@/devnet/position-reads";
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
  /// The held tokens that are positions themselves, such as a liquidity position's mint.
  positions: HeldPosition[];
  /// The share tokens that the page lists as positions and not in the holdings list.
  positionTokens: ReadonlySet<string>;
  collectibles: Collectible[];
}

/// The reads of the registry that `offered` lists name the tokens, value the positions and name the
/// collectibles. A read of a place's token waits for nothing. The other reads wait for the balances,
/// so they go to the service in one batch, with the probes of the held tokens.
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
  const shares = new Set(places.map((place) => place.shareMint));
  const [stakes, assets, names, positions, heldTokens] = await Promise.all([
    readStakes(offered, vault),
    readCollectibles(offered, vault, createdAccounts(vault)),
    naming,
    valuePositions(places, vault, balances, naming),
    heldPositions(offered, balances, shares, naming),
  ]);
  const heldMints = new Set(heldTokens.map((position) => position.mint));
  const collectibleMints = names.collectibles.map((collectible) => collectible.asset);
  const notHoldings = new Set([...collectibleMints, ...heldMints]);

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
    positions: heldTokens,
    positionTokens: positions.hidden,
    stakes,
    collectibles: [...assets, ...names.collectibles].filter(
      (collectible) => !heldMints.has(collectible.asset)
    ),
  };
}
