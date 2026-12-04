// What a stored vault transaction does, from the intent that its first check states (`DESIGN.md`,
// 4.7.1). The service finds that intent as the witness of a vote, so the page prepares a vote that
// can run now and reads the witness from the plan. A transaction never changes after Squads stores
// it, so the page keeps each answer it reads.

import { post } from "@sdp/intents-client/service";
import { z } from "zod";

import type { ProposalEffect } from "@/data";
import { CLUSTER, SERVICE_URL } from "@/devnet/config";
import { DevnetError } from "@/devnet/errors";
import { serviceCall } from "@/devnet/service-call";
import { tokenOfMint } from "@/tokens";

/// A vote that the multisig accepts now: an approval by a member who has not voted, or an
/// execution by a member who can execute.
export interface Vote {
  verb: "approve" | "execute";
  member: string;
}

const Prepared = z.object({
  intents: z.array(
    z.object({
      display: z.string(),
      foundWitnesses: z
        .array(
          z.object({
            interface: z.string(),
            inputs: z.record(z.string(), z.unknown()),
          })
        )
        .optional(),
    })
  ),
});

const TransferInputs = z.object({ to: z.string(), mint: z.string(), amount: z.string() });

const TRANSFER_INTERFACE = "chewing.glass/token.transfer@";

const effects = new Map<string, ProposalEffect>();

/// The display of the stored intent, which a vote's display holds after the transaction's number.
function storedDisplay(display: string): string {
  const after = display.indexOf(": ");
  return after === -1 ? display : display.slice(after + 2);
}

const UNREADABLE: ProposalEffect = {
  kind: "described",
  text: "a transaction that the service cannot read",
};

function effectOf(answer: unknown): ProposalEffect {
  const prepared = Prepared.safeParse(answer);
  if (!prepared.success) return UNREADABLE;

  const [planned] = prepared.data.intents;
  const [witness] = planned?.foundWitnesses ?? [];
  const transfer = TransferInputs.safeParse(witness?.inputs);
  const token = transfer.success ? tokenOfMint(transfer.data.mint) : undefined;

  if (
    witness?.interface.startsWith(TRANSFER_INTERFACE) &&
    transfer.success &&
    token !== undefined
  ) {
    const amount = Number(transfer.data.amount) / 10 ** token.decimals;
    return { kind: "transfer", amount, token: token.symbol, recipient: transfer.data.to };
  }

  return { kind: "described", text: storedDisplay(planned?.display ?? "a stored transaction") };
}

/// `transaction` is the stored transaction's address, which keys the kept answers.
export async function storedEffect(
  multisig: string,
  index: bigint,
  transaction: string,
  vote: Vote,
  feePayer: string
): Promise<ProposalEffect> {
  const kept = effects.get(transaction);
  if (kept !== undefined) return kept;

  const request = {
    spec: "sdp-intents@1.0",
    kind: "plan",
    cluster: CLUSTER,
    payers: { fee: feePayer },
    intents: [
      {
        interface: `chewing.glass/multisig.${vote.verb}@^1`,
        implementation: `chewing.glass/squads.v4.${vote.verb}@^1`,
        inputs: { member: vote.member, multisig, transactionIndex: index.toString() },
      },
    ],
  };

  try {
    const effect = effectOf(
      await serviceCall(() => post<unknown>(SERVICE_URL, "/v1/prepare", request))
    );
    if (effect !== UNREADABLE) effects.set(transaction, effect);
    return effect;
  } catch (error) {
    if (!(error instanceof DevnetError) || error.failure.kind !== "service") throw error;

    return error.failure.code === "needsWitness"
      ? { kind: "described", text: "a transaction proposed outside the registry" }
      : UNREADABLE;
  }
}
