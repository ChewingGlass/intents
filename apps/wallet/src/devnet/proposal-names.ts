// What a stored vault transaction does, from the intent that its first check holds (`DESIGN.md`,
// 4.7.1). The checks run when Squads executes the transaction, so it runs this intent or fails. A
// transaction never changes after Squads stores it, so the page keeps each answer it reads.

import { z } from "zod";

import type { ProposalEffect } from "@/data";
import { service } from "@/devnet/config";
import { DevnetError } from "@/devnet/errors";
import { displayOf, type Naming } from "@/devnet/guarantees";
import { serviceCall } from "@/devnet/service-call";
import { tokenOfMint } from "@/tokens";

const TransferInputs = z.object({ to: z.string(), mint: z.string(), amount: z.string() });

const TRANSFER_INTERFACE = "chewing.glass/token.transfer@";

const OUTSIDE_REGISTRY: ProposalEffect = {
  kind: "described",
  text: "a transaction proposed outside the registry",
};

const effects = new Map<string, ProposalEffect>();

async function effectOf(multisig: string, index: bigint, wallet: Naming): Promise<ProposalEffect> {
  const stored = await serviceCall(() => service.storedIntent(multisig, index));
  const transfer = TransferInputs.safeParse(stored.inputs);
  const token = transfer.success ? tokenOfMint(transfer.data.mint) : undefined;

  if (stored.interface.startsWith(TRANSFER_INTERFACE) && transfer.success && token !== undefined) {
    const amount = Number(transfer.data.amount) / 10 ** token.decimals;
    return { kind: "transfer", amount, token: token.symbol, recipient: transfer.data.to };
  }

  return { kind: "described", text: await displayOf(stored, wallet) };
}

/// `transaction` is the stored transaction's address, which keys the kept answers.
export async function storedEffect(
  multisig: string,
  index: bigint,
  transaction: string,
  wallet: Naming
): Promise<ProposalEffect> {
  const kept = effects.get(transaction);
  if (kept !== undefined) return kept;

  try {
    const effect = await effectOf(multisig, index, wallet);
    effects.set(transaction, effect);
    return effect;
  } catch (error) {
    const unchecked =
      error instanceof DevnetError &&
      error.failure.kind === "service" &&
      error.failure.code === "needsWitness";
    if (!unchecked) throw error;

    effects.set(transaction, OUTSIDE_REGISTRY);
    return OUTSIDE_REGISTRY;
  }
}
