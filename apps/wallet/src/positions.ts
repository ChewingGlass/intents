// Where the vault's tokens can work: validators and liquid staking pools to stake with, and Kamino
// Lend reserves that pay interest. The Kamino reserves, Marinade and the Jito pool are real devnet
// accounts. The validators are the ones devnet lists when the wallet loads. Rates are examples.

import { LIQUID_RATE, roundDown } from "./tokens";

export interface Validator {
  kind: "validator";
  name: string;
  vote: string;
  commission: number;
}

/// A pool that takes SOL and pays its liquid token, which the vault holds like any other token.
export interface StakePool {
  kind: "pool";
  name: string;
  address: string;
  token: "mSOL" | "JitoSOL";
  mint: string;
  implementation: string;
}

export type StakeTarget = Validator | StakePool;

export const LIQUID_STAKE_INTERFACE = "chewing.glass/stake.liquid@1.0.0";

export const STAKE_POOLS: StakePool[] = [
  {
    kind: "pool",
    name: "Marinade",
    // biome-ignore lint/security/noSecrets: Marinade's public state account.
    address: "8szGkuLTAux9XMgZ2vtY39jVSowEcpBfFfD8hXSEqdGC",
    token: "mSOL",
    // biome-ignore lint/security/noSecrets: a public mint.
    mint: "mSoLzYCxHdYgdzU16g5QSh3i5K3z3KZK7ytfqcJm7So",
    implementation: "chewing.glass/marinade.liquid@1.0.0",
  },
  {
    kind: "pool",
    name: "Jito",
    // biome-ignore lint/security/noSecrets: Jito's public stake pool.
    address: "Jito4APyf642JPZPx3hGc6WWJ8zPKtRbRs4P815Awbb",
    token: "JitoSOL",
    // biome-ignore lint/security/noSecrets: a public mint.
    mint: "J1toso1uCk3RLmjorhTtrVwY9HJ7X8V9yYac6Y7kGCPn",
    implementation: "chewing.glass/splStakePool.liquid@1.0.0",
  },
];

export interface LendReserve {
  asset: "USDC" | "SOL";
  reserve: string;
  market: string;
  collateral: string;
  collateralMint: string;
  /** Asset per collateral token, as the reserve reports it. Both devnet reserves are at 1. */
  exchangeRate: number;
  apy: number;
}

export const KAMINO_RESERVES: LendReserve[] = [
  {
    asset: "USDC",
    // biome-ignore lint/security/noSecrets: a public devnet account.
    reserve: "HRwMj8uuoGVWCanKzKvpTWN5ZvXjtjKGxcFbn2qTPKMW",
    // biome-ignore lint/security/noSecrets: a public devnet account.
    market: "6aaNTBEmwdN19AAdTwbNrWyUo6iEyiLguxCTePEzSqoH",
    collateral: "kUSDC",
    // biome-ignore lint/security/noSecrets: a public devnet account.
    collateralMint: "6FY2rwh5wWrtSveAG9t9ANc2YsrChNasVSEpMQubJcXd",
    exchangeRate: 1,
    apy: 6.1,
  },
  {
    asset: "SOL",
    // biome-ignore lint/security/noSecrets: a public devnet account.
    reserve: "5qTRnm1VKGmNsjfcVB2ShScM2Rez3NjjfrXyh7hSYYiY",
    // biome-ignore lint/security/noSecrets: a public devnet account.
    market: "Fcv68kert8VhyqjD1Cb7bCtPocHm6sWcrKkpQ2vwnYDM",
    collateral: "kSOL",
    // biome-ignore lint/security/noSecrets: a public devnet account.
    collateralMint: "FRBsLX5yuWaNrQDoQ3VzAjT4SmZrjisNKgyzhzwuz36o",
    exchangeRate: 1,
    apy: 5.2,
  },
];

/// The Stake program on devnet refuses a smaller delegation.
export const MIN_DELEGATION = 1;

export type StakeStatus = "activating" | "active" | "deactivating";

export interface StakePosition {
  id: string;
  /** The stake account, made with a seed from the vault, so no new key signs. */
  account: string;
  validator: string;
  amount: number;
  status: StakeStatus;
}

export interface EarnPosition {
  asset: LendReserve["asset"];
  collateral: number;
}

/// The validators that devnet lists, then the liquid staking pools.
export function stakeTargets(validators: Validator[]): StakeTarget[] {
  return [...validators, ...STAKE_POOLS];
}

export function stakeTargetOf(validators: Validator[], name: string): StakeTarget | undefined {
  return stakeTargets(validators).find((target) => target.name === name);
}

export function reserveFor(asset: string): LendReserve | undefined {
  return KAMINO_RESERVES.find((reserve) => reserve.asset === asset);
}

/// The collateral a deposit asks for at least, rounded down.
export function collateralForDeposit(amount: number, asset: string): number {
  return roundDown(amount / (reserveFor(asset)?.exchangeRate ?? 1), 4);
}

/// The collateral a withdrawal burns, rounded up so it receives the whole amount, and at most what
/// the position holds.
export function collateralToRedeem(amount: number, position: EarnPosition | undefined): number {
  const needed =
    Math.ceil((amount / (reserveFor(position?.asset ?? "")?.exchangeRate ?? 1)) * 1e4) / 1e4;
  return Math.min(needed, position?.collateral ?? 0);
}

export function earnValue(position: EarnPosition): number {
  return position.collateral * (reserveFor(position.asset)?.exchangeRate ?? 1);
}

/// The liquid token a pool pays for `sol`, rounded down.
export function liquidFor(pool: StakePool, sol: number): number {
  return roundDown(sol / LIQUID_RATE[pool.token], 6);
}
