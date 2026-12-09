import { fromBase58 } from "@sdp/intents-client/encoding";
import type { ScopeMode } from "@sdp/intents-client/service";
import { z } from "zod";

import { BUNKER_PROGRAM } from "@/data";
import { epochNonce, nextEpoch, readBunkerState } from "@/devnet/bunker-state";
import { hash, u32le, utf8 } from "@/devnet/bytes";
import { fail } from "@/devnet/errors";
import type { OwnerKind } from "@/devnet/owner";
import { landedTransaction } from "@/devnet/rpc";

interface ScopeExpectation {
  mode: ScopeMode;
  names: string[];
}

type Revocation = { kind: "cancel" } | { kind: "scope"; expected: ScopeExpectation };

export interface SubmittedRevocation {
  owner: string;
  ownerKind: OwnerKind;
  bunker: string;
  vault: string;
  nonce: string;
  ownerSignature: string;
  signature: string;
  operation: Revocation;
}

const Landed = z.object({
  slot: z.number().int().nonnegative(),
  meta: z.object({
    err: z.unknown(),
    loadedAddresses: z
      .object({ writable: z.array(z.string()), readonly: z.array(z.string()) })
      .optional(),
  }),
  transaction: z.object({
    signatures: z.array(z.string()),
    message: z.object({
      accountKeys: z.array(z.string()),
      instructions: z.array(
        z.object({
          programIdIndex: z.number().int().nonnegative(),
          accounts: z.array(z.number().int().nonnegative()),
          data: z.string(),
        })
      ),
    }),
  }),
});

function unconfirmed(signature: string, reason: string): never {
  return fail({ kind: "transaction", signature, reason });
}

/// The owner kind, the signature's `u32` length, then the signature, which end an owner call's data.
/// The kind is the owner's, because the bunker refuses a signature of another kind.
function ownerSignatureTail(kind: OwnerKind, signature: Uint8Array): Uint8Array {
  return Uint8Array.from([kind, ...u32le(signature.length), ...signature]);
}

function endsWith(data: Uint8Array, tail: Uint8Array): boolean {
  const start = data.length - tail.length;

  return start >= 0 && tail.every((byte, index) => data[start + index] === byte);
}

/// A cancel with no lane: the discriminator, `None`, the owner's envelope, then `tail`.
function cancelsEveryLane(data: Uint8Array, tail: Uint8Array): boolean {
  if (data.length < 13 || data[8] !== 0) return false;

  const envelope = new DataView(data.buffer, data.byteOffset, data.byteLength).getUint32(9, true);

  return data.length === 13 + envelope + tail.length;
}

export async function checkRevocationNonce(epoch: Uint8Array, nonce: string): Promise<void> {
  if ((await epochNonce(epoch)) !== nonce)
    return fail({
      kind: "wallet",
      reason: "The vault's epoch changed. Review the new authorization.",
    });
}

async function revocationSlot(receipt: SubmittedRevocation): Promise<number> {
  const discriminator = (await hash(utf8(`global:${receipt.operation.kind}`))).subarray(0, 8);
  const tail = ownerSignatureTail(receipt.ownerKind, fromBase58(receipt.ownerSignature));
  const landed = await landedTransaction(receipt.signature, "json", "finalized", Landed);
  if (landed.meta.err !== null)
    return unconfirmed(receipt.signature, "Devnet rejected the revocation transaction.");

  const { signatures, message } = landed.transaction;
  const loaded = landed.meta.loadedAddresses;
  const keys = [...message.accountKeys, ...(loaded?.writable ?? []), ...(loaded?.readonly ?? [])];
  const matching = message.instructions.some((instruction) => {
    const [bunker, vault] = instruction.accounts;
    if (
      keys[instruction.programIdIndex] !== BUNKER_PROGRAM ||
      bunker === undefined ||
      keys[bunker] !== receipt.bunker ||
      vault === undefined ||
      keys[vault] !== receipt.vault
    )
      return false;

    const data = fromBase58(instruction.data);
    return (
      discriminator.every((byte, index) => data[index] === byte) &&
      (receipt.operation.kind === "scope" || cancelsEveryLane(data, tail)) &&
      endsWith(data, tail)
    );
  });

  if (signatures[0] !== receipt.signature || !matching)
    return unconfirmed(
      receipt.signature,
      "The transaction does not contain the signed revocation."
    );

  return landed.slot;
}

export async function confirmRevocation(receipt: SubmittedRevocation): Promise<string> {
  const slot = await revocationSlot(receipt);
  const expected = await nextEpoch(fromBase58(receipt.nonce), fromBase58(receipt.ownerSignature));
  const state = await readBunkerState(receipt, receipt.owner, slot);

  if (!expected.every((byte, index) => state.epoch[index] === byte))
    return unconfirmed(receipt.signature, "The vault's epoch does not match the revocation.");

  if (receipt.operation.kind === "scope") {
    const { expected } = receipt.operation;
    const names = state.scope.entries.map((entry) => entry.name).sort();
    if (
      state.scope.mode !== expected.mode ||
      names.length !== expected.names.length ||
      !names.every((name, index) => name === expected.names[index])
    )
      return unconfirmed(
        receipt.signature,
        "The vault's scope does not match the approved change."
      );
  }

  return receipt.signature;
}
