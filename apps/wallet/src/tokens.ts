// The tokens that the page shows. The registry's `token.metadata` read names a token, and the chosen
// organizations' lists suggest a symbol (`devnet/token-names.ts`). Only native SOL is named here.

import { type Holding, SOL_DECIMALS, type TokenInfo } from "@intents/command/model/holdings";

export const SYSTEM_PROGRAM = "11111111111111111111111111111111";
// biome-ignore lint/security/noSecrets: a public program id.
export const TOKEN_PROGRAM = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
// biome-ignore lint/security/noSecrets: a public program id.
export const TOKEN_2022_PROGRAM = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";

export const SOL_MINT = SYSTEM_PROGRAM;

/// Native SOL. The spec takes the System program as its mint and names it SOL in every text, so it
/// has no metadata to read.
export const SOL: TokenInfo = {
  mint: SOL_MINT,
  symbol: "SOL",
  name: "Solana",
  decimals: SOL_DECIMALS,
  image: "/tokens/sol.svg",
};

export function solBalance(holdings: readonly Holding[]): Pick<Holding, "units" | "decimals"> {
  return (
    holdings.find((holding) => holding.mint === SOL_MINT) ?? { units: "0", decimals: SOL_DECIMALS }
  );
}

/// The holdings that the holdings list shows: each one but the share tokens that show as positions.
export function listedHoldings(
  holdings: readonly Holding[],
  positionTokens: ReadonlySet<string>
): Holding[] {
  return holdings.filter((holding) => !positionTokens.has(holding.mint));
}

/// A balance that changed between two reads of the same holdings.
export interface HoldingChange {
  mint: string;
  symbol: string;
  decimals: number;
  /** Base units. */
  before: bigint;
  after: bigint;
}

/// The holdings whose balance differs between `before` and `after`, in the order that `after` lists
/// them. A token that one side lacks counts as zero there.
export function holdingChanges(
  before: readonly Holding[],
  after: readonly Holding[]
): HoldingChange[] {
  const mints = [...new Set([...after, ...before].map((holding) => holding.mint))];

  return mints.flatMap((mint) => {
    const was = before.find((holding) => holding.mint === mint);
    const now = after.find((holding) => holding.mint === mint);
    const token = now ?? was;
    if (token === undefined || (was?.units ?? "0") === (now?.units ?? "0")) return [];

    return [
      {
        mint,
        symbol: token.symbol,
        decimals: token.decimals,
        before: BigInt(was?.units ?? "0"),
        after: BigInt(now?.units ?? "0"),
      },
    ];
  });
}
