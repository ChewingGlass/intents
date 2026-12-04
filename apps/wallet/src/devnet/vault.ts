// The vault as the wallet shows it, read from devnet. A Kamino Lend collateral token is a position,
// not a holding.

import { short } from "@/addresses";
import type { Collectible, Contact } from "@/data";
import { collectiblesOf } from "@/devnet/collectibles";
import { service } from "@/devnet/config";
import { curvesOf } from "@/devnet/curves";
import { type MintName, mintNames, solBalance, tokenBalances } from "@/devnet/holdings";
import { LAMPORTS_PER_SOL } from "@/devnet/rpc";
import { loadValidators, stakesOf } from "@/devnet/stakes";
import {
  type EarnPosition,
  KAMINO_RESERVES,
  type StakePosition,
  type Validator,
} from "@/positions";
import type { Coin } from "@/pump";
import { type Holding, TOKENS, type TokenInfo, tokenOfMint } from "@/tokens";

export interface VaultReading {
  holdings: Holding[];
  earn: EarnPosition[];
  stakes: StakePosition[];
  validators: Validator[];
  collectibles: Collectible[];
  coins: Coin[];
  /// The vault's label book, which names addresses in the texts the owner signs.
  book: Contact[];
}

/// A Pump.fun coin has 6 decimals.
const COIN_UNITS = 1_000_000;

let validators: Promise<Validator[]> | null = null;

/// Devnet's validators change slowly, so the page reads them once.
function knownValidators(): Promise<Validator[]> {
  validators ??= loadValidators().catch((error: unknown) => {
    validators = null;
    throw error;
  });

  return validators;
}

function tokenInfo(mint: string, decimals: number, names: Map<string, MintName>): TokenInfo {
  const named = names.get(mint);

  return (
    tokenOfMint(mint) ?? {
      mint,
      symbol: named?.symbol ?? short(mint),
      name: named?.name ?? "Token",
      decimals,
      color: "indigo",
    }
  );
}

export async function readVault(vault: string): Promise<VaultReading> {
  const [sol, balances, listed] = await Promise.all([
    solBalance(vault),
    tokenBalances(vault),
    knownValidators(),
  ]);
  const [stakes, collectibles, curves, book] = await Promise.all([
    stakesOf(vault, listed),
    collectiblesOf(vault),
    curvesOf(balances.map((balance) => balance.mint)),
    service.book(vault),
  ]);
  const collateral = new Map(KAMINO_RESERVES.map((reserve) => [reserve.collateralMint, reserve]));
  const unnamed = balances.filter(
    (balance) => !collateral.has(balance.mint) && tokenOfMint(balance.mint) === undefined
  );
  const names = await mintNames(unnamed.map((balance) => balance.mint));

  const earn = balances.flatMap((balance) => {
    const reserve = collateral.get(balance.mint);
    return reserve === undefined ? [] : [{ asset: reserve.asset, collateral: balance.amount }];
  });
  const tokens = balances
    .filter((balance) => !collateral.has(balance.mint))
    .map((balance) => ({
      ...tokenInfo(balance.mint, balance.decimals, names),
      amount: balance.amount,
    }));

  return {
    holdings: [{ ...TOKENS.SOL, amount: sol }, ...tokens],
    earn,
    stakes,
    validators: listed,
    collectibles,
    book: book.entries.map((entry) => ({
      name: entry.label,
      address: entry.address,
      kind: "person",
    })),
    coins: curves.flatMap((curve) => {
      const holding = tokens.find((token) => token.mint === curve.mint);
      if (holding === undefined) return [];

      return [
        {
          symbol: holding.symbol,
          name: holding.name,
          mint: curve.mint,
          virtualSol: Number(curve.virtualLamports) / LAMPORTS_PER_SOL,
          virtualTokens: Number(curve.virtualTokens) / COIN_UNITS,
        },
      ];
    }),
  };
}
