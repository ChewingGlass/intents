// The vault's positions as the positions view shows them: its native stake accounts, and each held
// token that a read values in another asset, such as a vault's shares or a pool's liquid staking
// token. No action reads these.

export interface Validator {
  kind: "validator";
  name: string;
  vote: string;
  commission: number;
}

export type StakeStatus = "activating" | "active" | "deactivating";

export interface StakePosition {
  id: string;
  /** The stake account, made with a seed from the vault, so no new key signs. */
  account: string;
  /** The vote account that the stake delegates to. */
  vote: string;
  amount: number;
  status: StakeStatus;
}

/// A held token, valued by the read of the vault or the pool that issues it.
export interface ValuedPosition {
  /// The vault or the pool, and its label in the organization's list.
  place: string;
  label: string;
  shareMint: string;
  /// What the held token is worth now, in `asset`.
  value: number;
  asset: string;
  symbol: string;
}
