// A token that an address holds, and how the command writes its amounts.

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
