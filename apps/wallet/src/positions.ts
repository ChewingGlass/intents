// The vault's positions as the positions view values them: the liquid staking pools and the Kamino
// Lend reserves whose tokens the vault can hold, and devnet's validators. No action reads these.

import { TOKENS } from "./tokens";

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
}

/// A pool's liquid token that the vault holds, and the SOL it is worth at the pool's current rate.
export interface LiquidStake {
  pool: StakePool;
  amount: number;
  sol: number;
}

export const STAKE_POOLS: StakePool[] = [
  {
    kind: "pool",
    name: "Marinade",
    // biome-ignore lint/security/noSecrets: Marinade's public state account.
    address: "8szGkuLTAux9XMgZ2vtY39jVSowEcpBfFfD8hXSEqdGC",
    token: "mSOL",
    mint: TOKENS.mSOL.mint,
  },
  {
    kind: "pool",
    name: "Jito",
    // biome-ignore lint/security/noSecrets: Jito's public stake pool.
    address: "Jito4APyf642JPZPx3hGc6WWJ8zPKtRbRs4P815Awbb",
    token: "JitoSOL",
    mint: TOKENS.JitoSOL.mint,
  },
];

export interface LendReserve {
  asset: "USDC" | "SOL";
  reserve: string;
  market: string;
  collateral: string;
  collateralMint: string;
  collateralDecimals: number;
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
    collateralDecimals: 6,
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
    collateralDecimals: 6,
  },
];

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
  /** The collateral the vault holds, in base units. */
  shares: bigint;
  /** What the shares redeem for at the reserve's current rate, in the asset. */
  value: number;
}

export function reserveOfCollateral(mint: string): LendReserve | undefined {
  return KAMINO_RESERVES.find((reserve) => reserve.collateralMint === mint);
}
