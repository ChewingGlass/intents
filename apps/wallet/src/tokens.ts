// The tokens that the page shows. The registry's `token.metadata` read names a token, and the chosen
// organizations' lists suggest a symbol (`devnet/token-names.ts`). Only native SOL is named here.

export type TokenColor = "violet" | "emerald" | "sky" | "teal" | "cyan" | "pink" | "indigo";

export interface TokenInfo {
  /// The System program stands for SOL, as the token interfaces take it.
  mint: string;
  symbol: string;
  name: string;
  decimals: number;
  color: TokenColor;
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
  color: "violet",
  image: "/tokens/sol.svg",
};

const MINT_COLORS: TokenColor[] = ["emerald", "sky", "teal", "cyan", "pink", "indigo"];

/// A color for a token's avatar that stays the same for its mint.
export function mintColor(mint: string): TokenColor {
  const sum = [...mint].reduce((total, character) => total + character.charCodeAt(0), 0);
  return MINT_COLORS[sum % MINT_COLORS.length] ?? "indigo";
}

export function solBalance(holdings: Holding[]): number {
  return holdings.find((holding) => holding.mint === SOL_MINT)?.amount ?? 0;
}

/// An amount as the page shows it. Large amounts, such as a coin's supply, drop their decimals.
export function formatAmount(value: number, maximumFractionDigits = 4): string {
  return value.toLocaleString("en-US", {
    maximumFractionDigits: Math.abs(value) >= 1000 ? 0 : maximumFractionDigits,
  });
}
