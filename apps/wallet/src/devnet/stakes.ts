// Staking on devnet: the validators to offer, and the vault's stake accounts.

import { z } from "zod";
import { offeredRead, readImplementation, runRead } from "@/devnet/reads";
import { LAMPORTS_PER_SOL, rpc } from "@/devnet/rpc";
import type { Offered } from "@/model/offered";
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
    statuses: z.array(z.enum(["activating", "active", "deactivating"])),
  })
  .refine(
    (list) =>
      [list.validators, list.amounts, list.statuses].every(
        (column) => column.length === list.accounts.length
      ),
    "the stake list's outputs differ in length"
  );

/// The vault's delegated stake accounts, as the offered `stake.list` read lists them. Its builder
/// reads every seed that its delegations take.
export async function readStakes(
  offered: Offered,
  owner: string,
  validators: Validator[]
): Promise<StakePosition[]> {
  const read = offeredRead(offered, "stake.list");
  if (read === null) return [];

  const inputs = { owner };
  const list = StakeList.parse(
    await runRead(read, await readImplementation(read, inputs, owner), inputs)
  );

  return list.accounts.map((account, at) => {
    const voter = list.validators[at] ?? "";
    const named = validators.find((validator) => validator.vote === voter)?.name;

    return {
      id: account,
      account,
      validator: named ?? `Validator ${voter}`,
      amount: Number(list.amounts[at]) / LAMPORTS_PER_SOL,
      status: list.statuses[at] ?? "active",
    };
  });
}
