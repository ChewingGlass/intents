// The tokens the mock knows, and the Orca Whirlpools that trade them. Every price is an example.

import { exampleAddress } from "./addresses";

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

export const SOL_MINT = "11111111111111111111111111111111";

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

/// SOL per token for the liquid staking tokens, as their pools report it.
export const LIQUID_RATE: Record<"mSOL" | "JitoSOL", number> = { mSOL: 1.29, JitoSOL: 1.24 };

const USD_PRICE: Record<KnownSymbol, number> = {
  SOL: 140,
  USDC: 1,
  mSOL: 140 * LIQUID_RATE.mSOL,
  JitoSOL: 140 * LIQUID_RATE.JitoSOL,
};

export interface Whirlpool {
  pair: [KnownSymbol, KnownSymbol];
  address: string;
  fee: number;
}

export const WHIRLPOOLS: Whirlpool[] = (
  [
    ["SOL", "USDC", 0.0004],
    ["mSOL", "SOL", 0.0001],
    ["JitoSOL", "SOL", 0.0001],
  ] as const
).map(([a, b, fee]) => ({ pair: [a, b], address: exampleAddress(`whirlpool-${a}-${b}`), fee }));

/// The worst price a swap or a bonding-curve trade accepts, below the quote.
export const SLIPPAGE = 0.01;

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
export function formatAmount(value: number): string {
  return value.toLocaleString("en-US", { maximumFractionDigits: Math.abs(value) >= 1000 ? 0 : 4 });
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

/// What a swap receives at the pool's price after its fee, before slippage.
export function quote(from: string, to: string, amount: number): number | undefined {
  const pool = poolFor(from, to);
  if (pool === undefined || !isKnown(from) || !isKnown(to)) return undefined;
  return (amount * USD_PRICE[from] * (1 - pool.fee)) / USD_PRICE[to];
}

export function minimumOut(from: string, to: string, amount: number): number {
  const out = quote(from, to, amount) ?? 0;
  return roundDown(out * (1 - SLIPPAGE), isKnown(to) ? TOKENS[to].decimals : 6);
}
