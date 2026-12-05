// The tokens that the page shows. The registry's `token.metadata` read names a token, and the chosen
// organizations' lists suggest a symbol (`devnet/token-names.ts`). Only native SOL is named here.

export interface TokenInfo {
  /// The System program stands for SOL, as the token interfaces take it.
  mint: string;
  symbol: string;
  name: string;
  decimals: number;
  /** The token's metadata JSON, whose `image` the page shows. */
  uri?: string;
  /** An image the page ships, for a token with no metadata, such as SOL. */
  image?: string;
}

/// `units` is the exact balance in base units, as a decimal integer.
export interface Holding extends TokenInfo {
  amount: number;
  units: string;
}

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
  decimals: 9,
  image: "/tokens/sol.svg",
};

export function solBalance(holdings: Holding[]): number {
  return holdings.find((holding) => holding.mint === SOL_MINT)?.amount ?? 0;
}

/// An amount as the page shows it. Large amounts, such as a coin's supply, drop their decimals.
export function formatAmount(value: number, maximumFractionDigits = 4): string {
  return value.toLocaleString("en-US", {
    maximumFractionDigits: Math.abs(value) >= 1000 ? 0 : maximumFractionDigits,
  });
}

/// Base units as a decimal, with every digit that they hold, such as `1.2867` for 1286700000 at 9.
export function unitsText(units: bigint, decimals: number): string {
  const sign = units < 0n ? "-" : "";
  const digits = (units < 0n ? -units : units).toString().padStart(decimals + 1, "0");
  const whole = digits.slice(0, digits.length - decimals);
  const fraction = digits.slice(digits.length - decimals).replace(/0+$/, "");

  return fraction === "" ? `${sign}${whole}` : `${sign}${whole}.${fraction}`;
}

/// A balance that changed between two reads of the same holdings.
export interface HoldingChange {
  mint: string;
  symbol: string;
  before: number;
  after: number;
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

    return [{ mint, symbol: token.symbol, before: was?.amount ?? 0, after: now?.amount ?? 0 }];
  });
}
