// What `solana:signMessage` returned, as a wallet answers it, and the envelope of a Vector text that
// the wallet signed inside a Solana off-chain message.

import type { SignedForm, Verifier } from "@intents/verifier";

import { fromBase58, toBase64 } from "#/encoding";

/// What `solana:signMessage` returns: the signature, and the bytes that the wallet signed. A wallet
/// that signs for a Ledger signs a Solana off-chain message around the message. A wallet that
/// returns no `signedMessage` is read as one that signed the message as given.
export interface WalletSignature {
  signature: Uint8Array;
  signedMessage: Uint8Array;
}

/// The bytes of the off-chain message header that `form` names, as the `envelope` of a Vector submit
/// carries them: none for the raw text, else the v0 or v1 header without its content length.
export function signedFormWire(form: SignedForm): Uint8Array {
  const signers =
    form.kind === "text" ? [] : form.signers.flatMap((signer) => [...fromBase58(signer)]);

  switch (form.kind) {
    case "text":
      return new Uint8Array();
    case "offchainV0":
      return Uint8Array.from([
        0,
        ...fromBase58(form.applicationDomain),
        form.format,
        form.signers.length,
        ...signers,
      ]);
    case "offchainV1":
      return Uint8Array.from([1, form.signers.length, ...signers]);
  }
}

/// The base64 `envelope` of a Vector submit for the bytes that the Ed25519 `owner`'s wallet signed
/// for `text`, or `undefined` for the raw text. The verifier refuses any bytes that are neither the
/// text nor an off-chain message of the text that names the owner.
export function vectorEnvelope(
  verifier: Verifier,
  owner: string,
  text: string,
  signed: WalletSignature
): string | undefined {
  const { signedForm } = verifier.vectorSignedMessage(owner, text, signed.signedMessage);

  return signedForm.kind === "text" ? undefined : toBase64(signedFormWire(signedForm));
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

/// Whether `signature` is the account's Ed25519 signature over `message`.
export async function verifySignature(
  publicKey: Uint8Array,
  message: Uint8Array,
  signature: Uint8Array
): Promise<boolean> {
  const key = await crypto.subtle.importKey("raw", Uint8Array.from(publicKey), "Ed25519", false, [
    "verify",
  ]);

  return crypto.subtle.verify("Ed25519", key, Uint8Array.from(signature), Uint8Array.from(message));
}
