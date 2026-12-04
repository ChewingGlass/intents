// Staking on devnet: the validators to offer, and the vault's stake accounts.

import { short } from "@/addresses";
import { LAMPORTS_PER_SOL, rpc } from "@/devnet/rpc";
import type { StakePosition, StakeStatus, Validator } from "@/positions";

const STAKE_PROGRAM = "Stake11111111111111111111111111111111111111";
/// The withdrawer's offset in a stake account: the enum tag, the rent reserve, then the staker.
const WITHDRAWER_OFFSET = 44;
const VALIDATORS_SHOWN = 6;
/// `u64::MAX`, which a stake that is not deactivating holds as its deactivation epoch.
const NOT_DEACTIVATING = (2n ** 64n - 1n).toString();

interface VoteAccount {
  votePubkey: string;
  commission: number;
  activatedStake: number;
}

/// The validators with the most stake. Devnet names none of them, so each shows its vote account.
export async function loadValidators(): Promise<Validator[]> {
  const { current } = await rpc<{ current: VoteAccount[] }>("getVoteAccounts", [
    { commitment: "confirmed" },
  ]);

  return [...current]
    .sort((a, b) => b.activatedStake - a.activatedStake)
    .slice(0, VALIDATORS_SHOWN)
    .map((vote) => ({
      kind: "validator",
      name: `Validator ${short(vote.votePubkey)}`,
      vote: vote.votePubkey,
      commission: vote.commission,
    }));
}

interface ParsedStake {
  pubkey: string;
  account: {
    data: {
      parsed: {
        type: string;
        info: {
          stake?: {
            delegation: {
              voter: string;
              stake: string;
              activationEpoch: string;
              deactivationEpoch: string;
            };
          };
        };
      };
    };
  };
}

function status(activation: bigint, deactivation: string, epoch: bigint): StakeStatus {
  if (deactivation !== NOT_DEACTIVATING) return "deactivating";
  return activation >= epoch ? "activating" : "active";
}

/// The stake accounts whose withdrawer is the vault. An account with no delegation is left out.
export async function stakesOf(vault: string, validators: Validator[]): Promise<StakePosition[]> {
  const [accounts, { epoch }] = await Promise.all([
    rpc<ParsedStake[]>("getProgramAccounts", [
      STAKE_PROGRAM,
      {
        encoding: "jsonParsed",
        commitment: "confirmed",
        filters: [{ memcmp: { offset: WITHDRAWER_OFFSET, bytes: vault } }],
      },
    ]),
    rpc<{ epoch: number }>("getEpochInfo", [{ commitment: "confirmed" }]),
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
