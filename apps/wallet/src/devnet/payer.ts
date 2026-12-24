// The fee payer of an ML-DSA-44 owner for a text that does not hold the owner's signature inline.
// The owner's key cannot sign a transaction, so a separate Ed25519 key signs and pays each message
// that the service returns. The page keeps the key in IndexedDB, and the key cannot be exported.

import { base58, fromBase58, fromBase64 } from "@intents/client/encoding";
import {
  signerAddresses,
  transactionLayout,
  withBlockhash,
} from "@intents/client/transaction-layout";
import { OWNER_ML_DSA_44 } from "@intents/owner-keys/signers/ml-dsa-44";

import { fail, isBlockhashNotFound, sendingMessage } from "@/devnet/errors";
import { keepKeyPair } from "@/devnet/kept-keys";
import { OWNER_ED25519, type Owner } from "@/devnet/owner";
import { confirm, lamports, latestBlockhash, sendTransaction } from "@/devnet/rpc";
import type { OwnerRoute } from "@/devnet/vector";

const PAYER_KEY = "post-quantum-payer";

export interface Payer {
  address: string;
  sign: (message: Uint8Array) => Promise<Uint8Array>;
}

/// The owner as the routes name it.
export function routeOf(owner: Owner): OwnerRoute {
  switch (owner.kind) {
    case OWNER_ED25519:
      return { scheme: "ed25519", owner: owner.address };
    case OWNER_ML_DSA_44:
      return { scheme: "mlDsa44", owner: owner.publicKey, identity: owner.address };
    default:
      return owner satisfies never;
  }
}

/// The payer of an ML-DSA-44 owner, whose key cannot sign a transaction. An Ed25519 owner has none.
export const payerOf = (owner: Owner): Payer | undefined =>
  owner.kind === OWNER_ML_DSA_44 ? owner.payer : undefined;

/// The address that pays the fee of the owner's transactions.
export const feePayerOf = (owner: Owner): string => payerOf(owner)?.address ?? owner.address;

/// The transaction of `message`, whose only signer is the payer.
export function payerTransaction(message: Uint8Array, signature: Uint8Array): Uint8Array {
  return transactionLayout(message).wire([signature]);
}

/// The key that pays for this browser's ML-DSA-44 accounts. A browser that cannot keep it refuses,
/// because SOL sent to a key that a reload loses is lost.
export async function keptPayer(): Promise<Payer> {
  const kept = await keepKeyPair(PAYER_KEY);
  if (kept.kind !== "persistent")
    return fail({ kind: "wallet", reason: "This browser cannot keep the payer key." });

  const { keys } = kept;
  const publicKey = new Uint8Array(await crypto.subtle.exportKey("raw", keys.publicKey));

  return {
    address: base58(publicKey),
    sign: async (message) =>
      new Uint8Array(
        await crypto.subtle.sign("Ed25519", keys.privateKey, Uint8Array.from(message))
      ),
  };
}

/// Refuses until the payer holds `minimum` lamports. The reason names the payer's address.
export async function requireFunds(payer: Payer, minimum: bigint): Promise<void> {
  if (BigInt(await lamports(payer.address)) >= minimum) return;

  fail({
    kind: "wallet",
    reason: `The payer of this wallet needs ${Number(minimum) / 1e9} devnet SOL. Send it to ${payer.address}, then try again.`,
  });
}

/// The payer signs each message of `messages` in order and sends it. Each one lands before the next
/// one starts, because a later message reads what an earlier one wrote. Answers each signature.
export async function landAsPayer(payer: Payer, messages: readonly string[]): Promise<string[]> {
  const signatures: string[] = [];

  for (const encoded of messages) {
    const sent = await sendingMessage(encoded, () => landOneAsPayer(payer, fromBase64(encoded)));
    signatures.push(sent);
  }

  return signatures;
}

/// The payer signs `message` and sends it. When the node does not know the blockhash, the message
/// takes a new `confirmed` blockhash of the same node, and the payer signs it once more. Only a
/// message that the payer alone signs takes a new blockhash, because the payer cannot sign for
/// another key.
async function landOneAsPayer(payer: Payer, message: Uint8Array): Promise<string> {
  const send = async (bytes: Uint8Array) => {
    const id = await sendTransaction(payerTransaction(bytes, await payer.sign(bytes)));
    await confirm(id);

    return id;
  };

  try {
    return await send(message);
  } catch (error) {
    const signers = signerAddresses(message);
    const payerAlone = signers.length === 1 && signers[0] === payer.address;
    if (!isBlockhashNotFound(error) || !payerAlone) throw error;

    return send(withBlockhash(message, fromBase58(await latestBlockhash())));
  }
}
