// A Wallet Standard wallet whose key lives in a passkey vault. It signs owner text only, so it
// claims `intents:signOwnerText` and not `solana:signMessage`: an app that expects Ed25519 would
// fail. Each call shows the texts, unlocks the seed with one passkey prompt, signs, and erases the
// seed.

import { base58 } from "@intents/client/encoding";
import { mlDsa44Sign, OWNER_ML_DSA_44 } from "@intents/owner-keys/signers/ml-dsa-44";
import { storedKeySeed } from "@intents/owner-keys/slip-0174";
import { getWallets } from "@wallet-standard/app";
import type { Wallet, WalletAccount } from "@wallet-standard/base";

import type { VaultFailure } from "@/devnet/passkey-vault/failure";
import { erase, unlock } from "@/devnet/passkey-vault/vault";

/// The feature name is a placeholder that can change when other wallets settle on one.
export const SIGN_OWNER_TEXT = "intents:signOwnerText";

const CHAIN = "solana:devnet";
const ICON: `data:image/svg+xml;base64,${string}` = `data:image/svg+xml;base64,${btoa(
  "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'/>"
)}`;

export type SignOwnerTextInput = { account: WalletAccount; message: Uint8Array };
/// `signedMessage` is the text that the owner approved, as the bytes that were signed.
export type SignOwnerTextOutput = {
  kind: number;
  signature: Uint8Array;
  signedMessage: Uint8Array;
};

export type OwnerTextRefusal = VaultFailure | { kind: "declined" } | { kind: "invalid-text" };

/// Why a sign call signed nothing.
export class OwnerTextError extends Error {
  constructor(readonly refusal: OwnerTextRefusal) {
    super(`The wallet did not sign: ${refusal.kind}`);
  }
}

export type OwnerTextWalletOptions = {
  name: string;
  /// The name of the vault that holds the encrypted seed.
  vaultName: string;
  /// The SHA-256 hash of the ML-DSA-44 public key.
  identity: Uint8Array;
  /// Shows the texts and resolves true when the owner approves them all.
  confirm: (texts: readonly string[]) => Promise<boolean>;
};

const decodeText = (message: Uint8Array): string => {
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(message);
  } catch {
    throw new OwnerTextError({ kind: "invalid-text" });
  }
};

const sameBytes = (left: Uint8Array, right: Uint8Array): boolean =>
  left.length === right.length && left.every((byte, index) => byte === right[index]);

async function signWithPasskey(
  options: OwnerTextWalletOptions,
  messages: readonly Uint8Array[]
): Promise<SignOwnerTextOutput[]> {
  const texts = messages.map(decodeText);
  if (!(await options.confirm(texts))) throw new OwnerTextError({ kind: "declined" });

  const unlocked = await unlock(options.vaultName);
  if (unlocked.kind !== "unlocked") throw new OwnerTextError(unlocked);

  try {
    const signed = mlDsa44Sign(storedKeySeed(unlocked.secret, "ML-DSA-44"), messages);
    if (!sameBytes(signed.identity, options.identity))
      throw new OwnerTextError({ kind: "wrong-passkey" });

    return signed.signed.map(({ message, signature }) => ({
      kind: signed.kind,
      signature,
      signedMessage: message,
    }));
  } finally {
    erase(unlocked.secret);
  }
}

/// Registers the wallet and returns the call that removes it.
export function registerOwnerTextWallet(options: OwnerTextWalletOptions): () => void {
  const account: WalletAccount = {
    address: base58(options.identity),
    publicKey: options.identity,
    chains: [CHAIN],
    features: [SIGN_OWNER_TEXT],
  };
  const wallet: Wallet = {
    version: "1.0.0",
    name: options.name,
    icon: ICON,
    chains: [CHAIN],
    accounts: [account],
    features: {
      "standard:connect": { version: "1.0.0", connect: async () => ({ accounts: [account] }) },
      "standard:events": { version: "1.0.0", on: () => () => {} },
      // The feature names the kind of its key, so a page knows the owner's kind before it signs.
      [SIGN_OWNER_TEXT]: {
        version: "1.0.0",
        kind: OWNER_ML_DSA_44,
        signOwnerText: (...inputs: SignOwnerTextInput[]) =>
          signWithPasskey(
            options,
            inputs.map(({ message }) => message)
          ),
      },
    },
  };

  return getWallets().register(wallet);
}
