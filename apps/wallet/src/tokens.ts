// The devnet tokens that the holdings view names by symbol.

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
// biome-ignore lint/security/noSecrets: a public program id.
export const TOKEN_METADATA_PROGRAM = "metaqbxxUerdq28cj1RbAWkYQm3ybzjb6a8bt518x1s";

export const SOL_MINT = SYSTEM_PROGRAM;

/// The devnet tokens the wallet names. Circle's devnet USDC is the one Kamino Lend's reserve takes.
export const TOKENS = {
  SOL: {
    mint: SOL_MINT,
    symbol: "SOL",
    name: "Solana",
    decimals: 9,
    color: "violet",
    image: "/tokens/sol.svg",
  },
  USDC: {
    // biome-ignore lint/security/noSecrets: a public devnet mint.
    mint: "4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU",
    symbol: "USDC",
    name: "USD Coin",
    decimals: 6,
    color: "sky",
  },
  mSOL: {
    // biome-ignore lint/security/noSecrets: a public devnet mint.
    mint: "mSoLzYCxHdYgdzU16g5QSh3i5K3z3KZK7ytfqcJm7So",
    symbol: "mSOL",
    name: "Marinade staked SOL",
    decimals: 9,
    color: "teal",
  },
  devUSDC: {
    // biome-ignore lint/security/noSecrets: a public devnet mint.
    mint: "BRjpCHtyQLNCo8gqRUr8jtdAj5AjPYQaoqbvcZiHok1k",
    symbol: "devUSDC",
    name: "Orca devnet USDC",
    decimals: 6,
    color: "emerald",
  },
  JitoSOL: {
    // biome-ignore lint/security/noSecrets: a public devnet mint.
    mint: "J1toso1uCk3RLmjorhTtrVwY9HJ7X8V9yYac6Y7kGCPn",
    symbol: "JitoSOL",
    name: "Jito staked SOL",
    decimals: 9,
    color: "cyan",
  },
} as const satisfies Record<string, TokenInfo>;

export function tokenOfMint(mint: string): TokenInfo | undefined {
  return Object.values(TOKENS).find((token) => token.mint === mint);
}

export function balance(holdings: Holding[], symbol: string): number {
  return holdings.find((holding) => holding.symbol === symbol)?.amount ?? 0;
}

/// An amount as the page shows it. Large amounts, such as a coin's supply, drop their decimals.
export function formatAmount(value: number, maximumFractionDigits = 4): string {
  return value.toLocaleString("en-US", {
    maximumFractionDigits: Math.abs(value) >= 1000 ? 0 : maximumFractionDigits,
  });
}
