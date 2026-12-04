// Pump.fun coins and their bonding curves. A buy or a sell trades against the curve's virtual
// reserves at constant product, less Pump.fun's fee.

import { exampleAddress } from "./addresses";
import { roundDown, SLIPPAGE } from "./tokens";

export interface Coin {
  symbol: string;
  name: string;
  mint: string;
  virtualSol: number;
  virtualTokens: number;
}

const INITIAL_VIRTUAL_SOL = 30;
const INITIAL_VIRTUAL_TOKENS = 1_073_000_000;
const PUMP_FEE = 0.01;

/// The SOL a launch pays on top of its first buy: the mint, the curve and the metadata rent.
export const LAUNCH_RENT = 0.02;

export function newCoin(
  name: string,
  symbol: string,
  mint = exampleAddress(`pump-${symbol}`, "pump")
): Coin {
  return {
    symbol,
    name,
    mint,
    virtualSol: INITIAL_VIRTUAL_SOL,
    virtualTokens: INITIAL_VIRTUAL_TOKENS,
  };
}

export function tokensForSol(coin: Coin, sol: number): number {
  const solIn = sol * (1 - PUMP_FEE);
  return coin.virtualTokens - (coin.virtualSol * coin.virtualTokens) / (coin.virtualSol + solIn);
}

export function solForTokens(coin: Coin, tokens: number): number {
  const solOut =
    coin.virtualSol - (coin.virtualSol * coin.virtualTokens) / (coin.virtualTokens + tokens);
  return solOut * (1 - PUMP_FEE);
}

export function minTokensForSol(coin: Coin, sol: number): number {
  return roundDown(tokensForSol(coin, sol) * (1 - SLIPPAGE));
}

export function minSolForTokens(coin: Coin, tokens: number): number {
  return roundDown(solForTokens(coin, tokens) * (1 - SLIPPAGE));
}

/// The curve after the vault pays `sol` in and takes `tokens` out. A sell passes both negative.
export function traded(coin: Coin, sol: number, tokens: number): Coin {
  return { ...coin, virtualSol: coin.virtualSol + sol, virtualTokens: coin.virtualTokens - tokens };
}
