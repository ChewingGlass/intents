// A Pump.fun coin as the wallet shows it: its mint and its open curve's virtual reserves.

export interface Coin {
  symbol: string;
  name: string;
  mint: string;
  virtualSol: number;
  virtualTokens: number;
}

/// The SOL a launch pays on top of its first buy: the mint, the curve and the metadata rent.
export const LAUNCH_RENT = 0.02;
