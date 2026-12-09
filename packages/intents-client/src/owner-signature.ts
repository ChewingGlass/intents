// The owner's signature of a bunker's text, from what a wallet's `solana:signMessage` returned.

import { type SignedForm, type Verifier, VerifyError } from "@sdp/intents-verifier";

import { base58, fromBase58 } from "#/encoding";
import type { SignedOpen } from "#/service";

/// The `owner_kind` byte of an Ed25519 owner, whose identity is its key.
export const OWNER_ED25519 = 0;

/// The bytes of the off-chain message header that `form` names, as an owner call's `envelope`
/// carries them: none for the raw text, else the v0 or v1 header without its content length.
export function signedFormWire(form: SignedForm): Uint8Array {
  switch (form.kind) {
    case "text":
      return new Uint8Array();
    case "offchainV0":
      return Uint8Array.from([
        0,
        ...fromBase58(form.applicationDomain),
        form.format,
        form.signers.length,
        ...form.signers.flatMap((signer) => [...fromBase58(signer)]),
      ]);
    case "offchainV1":
      return Uint8Array.from([
        1,
        form.signers.length,
        ...form.signers.flatMap((signer) => [...fromBase58(signer)]),
      ]);
  }
}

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

/// Where the verifier reads the owner's kind: the RPC, and the bunker that the text runs, or `null`
/// before the bunker opens, when the kind comes from the owner's key account.
export interface OwnerChain {
  rpc: string;
  bunker: string | null;
}

/// The owner's signature of `text`, read from what the wallet signed. The wallet signed the text, or
/// an off-chain message of it that names the owner, and the signature verifies over those bytes
/// with the scheme of the kind that the chain records for `owner`, which the verifier reads from
/// `chain`. The error of any other answer names what the wallet signed.
export async function ownerSignature(
  verifier: Verifier,
  wallet: string,
  owner: string,
  text: string,
  signed: WalletSignature,
  chain: OwnerChain
): Promise<SignedOpen> {
  try {
    const checked = await verifier.ownerSignature(owner, text, signed, chain.rpc, chain.bunker);

    return {
      signature: base58(checked.signature),
      signedForm: checked.signedForm,
      ownerKind: checked.ownerKind,
    };
  } catch (error) {
    if (
      !(error instanceof VerifyError) ||
      (error.code !== "signedMessage" && error.code !== "unknownOwnerKind")
    )
      throw error;

    throw new Error(`${wallet} signed ${error.message}, so the page does not send it`);
  }
}
