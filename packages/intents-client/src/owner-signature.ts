// What `solana:signMessage` returned, as a wallet answers it.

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
