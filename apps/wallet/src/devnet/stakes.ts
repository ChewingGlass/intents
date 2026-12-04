// Staking on devnet: the validators to offer, and the vault's stake accounts.

import { base58, fromBase64 } from "@sdp/intents-client/encoding";
import { z } from "zod";
import { LAMPORTS_PER_SOL, type RawAccount, rpc } from "@/devnet/rpc";
import { addressWithSeed } from "@/devnet/seeds";
import type { StakePosition, StakeStatus, Validator } from "@/positions";

export const STAKE_PROGRAM = "Stake11111111111111111111111111111111111111";
const VALIDATORS_SHOWN = 6;
/// `u64::MAX`, which a stake that is not deactivating holds as its deactivation epoch.
const NOT_DEACTIVATING = 2n ** 64n - 1n;

const VoteAccounts = z.object({
  current: z.array(
    z.object({ votePubkey: z.string(), commission: z.number(), activatedStake: z.number() })
  ),
});

/// The validators with the most stake. Devnet names none of them, so each shows its vote account.
export async function loadValidators(): Promise<Validator[]> {
  const { current } = await rpc("getVoteAccounts", [{ commitment: "confirmed" }], VoteAccounts);

  return [...current]
    .sort((a, b) => b.activatedStake - a.activatedStake)
    .slice(0, VALIDATORS_SHOWN)
    .map((vote) => ({
      kind: "validator" as const,
      name: `Validator ${vote.votePubkey}`,
      vote: vote.votePubkey,
      commission: vote.commission,
    }));
}

function status(activation: bigint, deactivation: bigint, epoch: bigint): StakeStatus {
  if (deactivation !== NOT_DEACTIVATING) return "deactivating";
  return activation >= epoch ? "activating" : "active";
}

/// The stake builder's seeds, `stake:0` to `stake:27` (`programs/stake-builder`, `SEED_ROUNDS`).
const STAKE_SEEDS = 28;
/// `StakeStateV2::Stake`, then the delegation's voter, stake, activation and deactivation epochs.
const STAKE_STATE = 2;
const VOTER = 124;
const DELEGATED = 156;
const ACTIVATION_EPOCH = 164;
const DEACTIVATION_EPOCH = 172;

/// The vault's stake account addresses, at the builder's seeds from the vault.
export function stakeAddresses(vault: string): Promise<string[]> {
  const seeds = Array.from({ length: STAKE_SEEDS }, (_, index) => `stake:${index}`);

  return Promise.all(seeds.map((seed) => addressWithSeed(vault, seed, STAKE_PROGRAM)));
}

/// The delegated stake in `account`, or `null` for an address with no delegated stake account.
export function stakeAt(
  address: string,
  account: RawAccount | null,
  epoch: bigint,
  validators: Validator[]
): StakePosition | null {
  if (account === null || account.owner !== STAKE_PROGRAM) return null;

  const data = fromBase64(account.data[0]);
  if (data.length < DEACTIVATION_EPOCH + 8) return null;

  const view = new DataView(data.buffer, data.byteOffset);
  if (view.getUint32(0, true) !== STAKE_STATE) return null;

  const voter = base58(data.subarray(VOTER, VOTER + 32));
  const named = validators.find((validator) => validator.vote === voter)?.name;

  return {
    id: address,
    account: address,
    validator: named ?? `Validator ${voter}`,
    amount: Number(view.getBigUint64(DELEGATED, true)) / LAMPORTS_PER_SOL,
    status: status(
      view.getBigUint64(ACTIVATION_EPOCH, true),
      view.getBigUint64(DEACTIVATION_EPOCH, true),
      epoch
    ),
  };
}
