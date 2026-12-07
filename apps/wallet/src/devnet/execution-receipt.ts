import { base58, fromBase64 } from "@sdp/intents-client/encoding";
import type { BunkerApproval } from "@sdp/intents-verifier";
import { getTransactionDecoder } from "@solana/kit";
import { z } from "zod";

import { fail } from "@/devnet/errors";
import { landedTransaction } from "@/devnet/rpc";
import { approveBunkerRelay } from "@/devnet/verifier";

const WireReceipt = z.object({
  meta: z.object({ err: z.unknown() }),
  transaction: z.tuple([z.string(), z.literal("base64")]),
});

export interface ExecutionReceipt {
  signature: string;
  approval: BunkerApproval;
  feePayer: string;
  expectedMessage: Uint8Array | null;
}

export async function confirmExecution(receipt: ExecutionReceipt): Promise<void> {
  const { signature, approval, expectedMessage, feePayer } = receipt;
  const landed = await landedTransaction(signature, "base64", "confirmed", WireReceipt);
  if (landed.meta.err !== null)
    return fail({ kind: "transaction", signature, reason: "Devnet rejected the transaction." });

  const message = getTransactionDecoder().decode(fromBase64(landed.transaction[0]));
  const first = Object.values(message.signatures)[0];
  const bytes = Uint8Array.from(message.messageBytes);
  if (
    first == null ||
    base58(first) !== signature ||
    (expectedMessage !== null &&
      (bytes.length !== expectedMessage.length ||
        !expectedMessage.every((byte, index) => bytes[index] === byte)))
  )
    return fail({
      kind: "transaction",
      signature,
      reason: "Devnet returned a different transaction.",
    });

  const approved = await approveBunkerRelay(bytes, approval);
  if (approved === null || approved.feePayer !== feePayer)
    return fail({
      kind: "transaction",
      signature,
      reason: "The transaction does not match the reviewed command.",
    });
}
