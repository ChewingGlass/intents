// The fee payer of an ML-DSA-44 owner. The text verifier of that scheme supports no relay, and
// the owner's key cannot sign a transaction, so a separate Ed25519 key signs and pays each message
// that the service returns. The page keeps the key in IndexedDB, and the key cannot be exported.

import { base58, fromBase64 } from "@sdp/intents-client/encoding";
import { transactionLayout } from "@sdp/intents-client/transaction-layout";

import { fail, sendingMessage } from "@/devnet/errors";
import { keepKeyPair } from "@/devnet/kept-keys";
import type { OwnerSigner } from "@/devnet/owner";
import { confirm, lamports, sendTransaction } from "@/devnet/rpc";
import type { OwnerRoute } from "@/devnet/vector";

const PAYER_KEY = "post-quantum-payer";

export interface Payer {
  address: string;
  sign: (message: Uint8Array) => Promise<Uint8Array>;
}

/// An ML-DSA-44 owner as the service routes name it, and the payer that sends its messages.
export interface PostQuantumAccess {
  /// The 1,312-byte public key in base64, which names the owner in each route.
  publicKey: string;
  payer: Payer;
}

/// The owner as the routes name it. `access` is set for an ML-DSA-44 owner only.
export function routeOf(owner: OwnerSigner, access: PostQuantumAccess | undefined): OwnerRoute {
  return access === undefined
    ? { scheme: "ed25519", owner: owner.address }
    : { scheme: "mlDsa44", owner: access.publicKey, identity: owner.address };
}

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
    const message = fromBase64(encoded);
    const sent = await sendingMessage(encoded, async () => {
      const id = await sendTransaction(payerTransaction(message, await payer.sign(message)));
      await confirm(id);

      return id;
    });
    signatures.push(sent);
  }

  return signatures;
}
