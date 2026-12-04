// The tokens the wallet names, and the Orca Whirlpools that trade them on devnet.

export type TokenColor = "violet" | "emerald" | "sky" | "teal" | "cyan" | "pink" | "indigo";

export interface TokenInfo {
  /// The System program stands for SOL, as the token interfaces take it.
  mint: string;
  symbol: string;
  name: string;
  decimals: number;
  color: TokenColor;
}

export interface Holding extends TokenInfo {
  amount: number;
}

export const SYSTEM_PROGRAM = "11111111111111111111111111111111";
// biome-ignore lint/security/noSecrets: a public program id.
export const TOKEN_PROGRAM = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
// biome-ignore lint/security/noSecrets: a public program id.
export const TOKEN_2022_PROGRAM = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";
// biome-ignore lint/security/noSecrets: a public program id.
export const TOKEN_METADATA_PROGRAM = "metaqbxxUerdq28cj1RbAWkYQm3ybzjb6a8bt518x1s";

/// A mint that the vault can mint more of, and the token program that owns it.
export interface MintableToken {
  mint: string;
  program: string;
}

export const SOL_MINT = SYSTEM_PROGRAM;

/// The devnet tokens the wallet names. Circle's devnet USDC is the one Kamino Lend's reserve takes.
export const TOKENS = {
  SOL: { mint: SOL_MINT, symbol: "SOL", name: "Solana", decimals: 9, color: "violet" },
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

export type KnownSymbol = keyof typeof TOKENS;

/// SOL that the vault keeps back from any action that spends SOL, for rent and fees.
export const SOL_RESERVE = 0.01;

/// A devnet Whirlpool: its two tokens by symbol, as mint A and mint B.
export interface Whirlpool {
  pair: [KnownSymbol, KnownSymbol];
  address: string;
}

/// Orca's devnet pools that the wallet offers. Each holds its price, so the page reads it live.
export const WHIRLPOOLS: Whirlpool[] = [
  // biome-ignore lint/security/noSecrets: a public devnet pool.
  { pair: ["SOL", "devUSDC"], address: "3KBZiL2g8C7tiJ32hTv5v3KM7aK9htpqTw4cTXz1HvPt" },
];

export function isKnown(symbol: string): symbol is KnownSymbol {
  return symbol in TOKENS;
}

export function balance(holdings: Holding[], symbol: string): number {
  return holdings.find((holding) => holding.symbol === symbol)?.amount ?? 0;
}

/// A token runs out of the list when it is spent to nothing. SOL always stays.
export function spend(holdings: Holding[], symbol: string, amount: number): Holding[] {
  return holdings
    .map((holding) =>
      holding.symbol === symbol ? { ...holding, amount: holding.amount - amount } : holding
    )
    .filter((holding) => holding.symbol === "SOL" || holding.amount > 1e-9);
}

/// An amount as the page shows it. Large amounts, such as a coin's supply, drop their decimals.
export function formatAmount(value: number, maximumFractionDigits = 4): string {
  return value.toLocaleString("en-US", {
    maximumFractionDigits: Math.abs(value) >= 1000 ? 0 : maximumFractionDigits,
  });
}

export function roundDown(value: number, decimals = 6): number {
  const scale = 10 ** Math.min(decimals, 6);
  return Math.floor(value * scale) / scale;
}

export function poolFor(from: string, to: string): Whirlpool | undefined {
  return WHIRLPOOLS.find(
    ({ pair: [a, b] }) => (a === from && b === to) || (a === to && b === from)
  );
}

/// The tokens that one Whirlpool trades for `from`.
export function swapPartners(from: string): KnownSymbol[] {
  return WHIRLPOOLS.flatMap(({ pair: [a, b] }) => (a === from ? [b] : b === from ? [a] : []));
}
