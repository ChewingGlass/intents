// The vault as the wallet shows it, read from devnet. A Kamino Lend collateral token is a position,
// not a holding.

import { short } from "@/addresses";
import { type MintName, mintNames, solBalance, tokenBalances } from "@/devnet/holdings";
import { loadValidators, stakesOf } from "@/devnet/stakes";
import {
  type EarnPosition,
  KAMINO_RESERVES,
  type StakePosition,
  type Validator,
} from "@/positions";
import { type Holding, TOKENS, type TokenInfo, tokenOfMint } from "@/tokens";

export interface VaultReading {
  holdings: Holding[];
  earn: EarnPosition[];
  stakes: StakePosition[];
  validators: Validator[];
}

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
  const stakes = await stakesOf(vault, listed);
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
  };
}
