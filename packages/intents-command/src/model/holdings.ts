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

/// SOL counts lamports, so a SOL amount has nine decimals.
export const SOL_DECIMALS = 9;

/// A balance in base units with every digit and a comma between each three digits of the whole part.
export function balanceText(units: bigint, decimals: number): string {
  const [whole = "", fraction] = unitsText(units, decimals).split(".");
  const grouped = whole.replace(/\B(?=(\d{3})+$)/g, ",");

  return fraction === undefined ? grouped : `${grouped}.${fraction}`;
}

/// What a holding holds, as `balanceText` writes it.
export function heldText(holding: Pick<Holding, "units" | "decimals">): string {
  return balanceText(BigInt(holding.units), holding.decimals);
}

/// A balance that exists only as a number, written with every digit up to `decimals`.
export function numberBalanceText(value: number, decimals: number): string {
  const [whole = "", fraction = ""] = Math.abs(value).toFixed(decimals).split(".");
  const sign = value < 0 ? "-" : "";

  return balanceText(BigInt(`${sign}${whole}${fraction}`), decimals);
}
