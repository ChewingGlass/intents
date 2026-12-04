// A Pump.fun coin as the wallet shows it: its mint and its open curve's virtual reserves.

export interface Coin {
  symbol: string;
  name: string;
  mint: string;
  virtualSol: number;
  virtualTokens: number;
}

/// A Pump.fun coin has 6 decimals.
export const COIN_DECIMALS = 6;

/// The SOL a launch pays on top of its first buy: the mint, the curve and the metadata rent.
export const LAUNCH_RENT = 0.02;
