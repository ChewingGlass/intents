// Staking on devnet: the validators to offer, and the vault's stake accounts.

import type { Offered } from "@intents/command/model/offered";
import { z } from "zod";

import { listRead, readAny } from "@/devnet/reads";
import { LAMPORTS_PER_SOL, rpc } from "@/devnet/rpc";
import type { StakePosition, Validator } from "@/positions";

const VALIDATORS_SHOWN = 6;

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

const StakeList = z
  .object({
    accounts: z.array(z.string()),
    validators: z.array(z.string()),
    amounts: z.array(z.string().regex(/^\d+$/)),
    statuses: z.array(z.enum(["activating", "active", "deactivating", "inactive"])),
  })
  .refine(
    (list) =>
      [list.validators, list.amounts, list.statuses].every(
        (column) => column.length === list.accounts.length
      ),
    "the stake list's outputs differ in length"
  );

/// The vault's delegated stake accounts, as the offered read that lists the kind `stake.account`
/// lists them.
export async function readStakes(offered: Offered, owner: string): Promise<StakePosition[]> {
  const read = listRead(offered, "stake.account");
  if (read === null) return [];

  const list = StakeList.parse(await readAny(read, { owner }));

  return list.accounts.map((account, at) => ({
    id: account,
    account,
    vote: list.validators[at] ?? "",
    amount: Number(list.amounts[at]) / LAMPORTS_PER_SOL,
    status: list.statuses[at] ?? "active",
  }));
}
