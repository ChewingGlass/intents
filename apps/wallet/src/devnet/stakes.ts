// Staking on devnet: the validators to offer, and the vault's stake accounts.

import { z } from "zod";
import { short } from "@/addresses";

import { LAMPORTS_PER_SOL, rpc } from "@/devnet/rpc";
import type { StakePosition, StakeStatus, Validator } from "@/positions";

const STAKE_PROGRAM = "Stake11111111111111111111111111111111111111";
/// The withdrawer's offset in a stake account: the enum tag, the rent reserve, then the staker.
const WITHDRAWER_OFFSET = 44;
const VALIDATORS_SHOWN = 6;
/// `u64::MAX`, which a stake that is not deactivating holds as its deactivation epoch.
const NOT_DEACTIVATING = (2n ** 64n - 1n).toString();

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
      name: `Validator ${short(vote.votePubkey)}`,
      vote: vote.votePubkey,
      commission: vote.commission,
    }));
}

const Delegation = z.object({
  voter: z.string(),
  stake: z.string(),
  activationEpoch: z.string(),
  deactivationEpoch: z.string(),
});
const StakeAccounts = z.array(
  z.object({
    pubkey: z.string(),
    account: z.object({
      data: z.object({
        parsed: z.object({
          info: z.object({ stake: z.object({ delegation: Delegation }).optional() }),
        }),
      }),
    }),
  })
);

function status(activation: bigint, deactivation: string, epoch: bigint): StakeStatus {
  if (deactivation !== NOT_DEACTIVATING) return "deactivating";
  return activation >= epoch ? "activating" : "active";
}

/// The stake accounts whose withdrawer is the vault. An account with no delegation is left out.
export async function stakesOf(vault: string, validators: Validator[]): Promise<StakePosition[]> {
  const [accounts, { epoch }] = await Promise.all([
    rpc(
      "getProgramAccounts",
      [
        STAKE_PROGRAM,
        {
          encoding: "jsonParsed",
          commitment: "confirmed",
          filters: [{ memcmp: { offset: WITHDRAWER_OFFSET, bytes: vault } }],
        },
      ],
      StakeAccounts
    ),
    rpc("getEpochInfo", [{ commitment: "confirmed" }], z.object({ epoch: z.number() })),
  ]);

  return accounts.flatMap(({ pubkey, account }) => {
    const delegation = account.data.parsed.info.stake?.delegation;
    if (delegation === undefined) return [];

    const named = validators.find((validator) => validator.vote === delegation.voter)?.name;

    return [
      {
        id: pubkey,
        account: pubkey,
        validator: named ?? `Validator ${short(delegation.voter)}`,
        amount: Number(delegation.stake) / LAMPORTS_PER_SOL,
        status: status(
          BigInt(delegation.activationEpoch),
          delegation.deactivationEpoch,
          BigInt(epoch)
        ),
      },
    ];
  });
}
