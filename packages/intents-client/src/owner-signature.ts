// The owner's signature of a bunker's text, from what a wallet's `solana:signMessage` returned.

import { type Verifier, VerifyError } from "@sdp/intents-verifier";

import { base58 } from "#/encoding";
import type { SignedText } from "#/service";

/// What `solana:signMessage` returns: the signature, and the bytes that the wallet signed. A wallet
/// that signs for a Ledger signs a Solana off-chain message around the message. A wallet that
/// returns no `signedMessage` is read as one that signed the message as given.
export interface WalletSignature {
  signature: Uint8Array;
  signedMessage: Uint8Array;
}

/// The first output of a `solana:signMessage` call for `message`.
export function readWalletSignature(
  wallet: string,
  answers: unknown,
  message: Uint8Array
): WalletSignature {
  const output: unknown = Array.isArray(answers) ? Object(answers[0]) : null;
  const signature: unknown = output === null ? null : Reflect.get(Object(output), "signature");
  const signed: unknown = output === null ? null : Reflect.get(Object(output), "signedMessage");

  if (!(signature instanceof Uint8Array) || signature.length !== 64) {
    throw new Error(`${wallet} returned no signature`);
  }

  return { signature, signedMessage: signed instanceof Uint8Array ? signed : message };
}

/// The owner's signature of `text`, read from what the wallet signed. The wallet signed the text, or
/// an off-chain message of it that names the owner, and the signature verifies over those bytes.
/// The error of any other answer names what the wallet signed.
export async function ownerSignature(
  verifier: Verifier,
  wallet: string,
  account: { address: string; publicKey: Uint8Array },
  text: string,
  signed: WalletSignature
): Promise<SignedText> {
  try {
    const checked = await verifier.ownerSignature(account, text, signed);

    return { signature: base58(checked.signature), signedForm: checked.signedForm };
  } catch (error) {
    if (!(error instanceof VerifyError) || error.code !== "signedMessage") throw error;

    throw new Error(`${wallet} signed ${error.message}, so the page does not send it`);
  }
}
