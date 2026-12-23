// The key for a person with no wallet extension, such as a headless test. It is a Wallet Standard
// wallet that the page registers, so the wallet plugin lists it and reconnects it like any other.
// Its Ed25519 key cannot be exported and stays in IndexedDB. It signs with no prompt, so it shows
// nothing to an owner. It signs transactions too, because the owner pays to open a Vector account.

import { base58 } from "@intents/client/encoding";
import { address, getTransactionDecoder, getTransactionEncoder, signatureBytes } from "@solana/kit";
import { getWallets } from "@wallet-standard/app";
import type { Wallet, WalletAccount } from "@wallet-standard/base";

import { keepKeyPair, keptKeyPair } from "@/devnet/kept-keys";

const TEST_KEY_NAME = "Test key";
const EPHEMERAL_TEST_KEY_NAME = "Temporary test key";

export const isTemporaryTestKeyWallet = (name: string) => name === EPHEMERAL_TEST_KEY_NAME;

export const isTestKeyWallet = (name: string) =>
  name === TEST_KEY_NAME || name === EPHEMERAL_TEST_KEY_NAME;

const KEY = "test-key";
const CHAIN = "solana:devnet";
const ICON: `data:image/svg+xml;base64,${string}` = `data:image/svg+xml;base64,${btoa(
  "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'/>"
)}`;

/// Whether a test key is registered. The page registers one at most once.
let registration: Promise<string | null> | null = null;
let enabling: Promise<string> | null = null;

export function registerKeptTestKey(): Promise<string | null> {
  registration ??= keptKeyPair(KEY).then(async (found) => {
    if (found.kind !== "found") return null;

    await register(found.keys, TEST_KEY_NAME);
    return TEST_KEY_NAME;
  });

  return registration;
}

export function enableTestKey(): Promise<string> {
  enabling ??= registerKeptTestKey()
    .then(async (name) => {
      if (name !== null) return name;

      const key = await keepKeyPair(KEY);
      const walletName = key.kind === "persistent" ? TEST_KEY_NAME : EPHEMERAL_TEST_KEY_NAME;
      await register(key.keys, walletName);
      return walletName;
    })
    .catch((error: unknown) => {
      registration = null;
      enabling = null;
      throw error;
    });
  return enabling;
}

async function register(keys: CryptoKeyPair, name: string): Promise<void> {
  const publicKey = new Uint8Array(await crypto.subtle.exportKey("raw", keys.publicKey));
  const account: WalletAccount = {
    address: base58(publicKey),
    publicKey,
    chains: [CHAIN],
    features: ["solana:signMessage", "solana:signTransaction"],
  };
  const sign = async (message: Uint8Array) =>
    new Uint8Array(await crypto.subtle.sign("Ed25519", keys.privateKey, Uint8Array.from(message)));
  const signTransaction = async (wire: Uint8Array) => {
    const transaction = getTransactionDecoder().decode(wire);
    const signature = await sign(Uint8Array.from(transaction.messageBytes));
    const signatures = {
      ...transaction.signatures,
      [address(account.address)]: signatureBytes(signature),
    };

    return Uint8Array.from(getTransactionEncoder().encode({ ...transaction, signatures }));
  };
  const wallet: Wallet = {
    version: "1.0.0",
    name,
    icon: ICON,
    chains: [CHAIN],
    accounts: [account],
    features: {
      "standard:connect": { version: "1.0.0", connect: async () => ({ accounts: [account] }) },
      "standard:events": { version: "1.0.0", on: () => () => {} },
      "solana:signMessage": {
        version: "1.0.0",
        signMessage: (...inputs: { message: Uint8Array }[]) =>
          Promise.all(
            inputs.map(async ({ message }) => ({
              signedMessage: message,
              signature: await sign(message),
            }))
          ),
      },
      "solana:signTransaction": {
        version: "1.0.0",
        supportedTransactionVersions: ["legacy", 0, 1],
        signTransaction: (...inputs: { transaction: Uint8Array }[]) =>
          Promise.all(
            inputs.map(async ({ transaction }) => ({
              signedTransaction: await signTransaction(transaction),
            }))
          ),
      },
    },
  };

  getWallets().register(wallet);
}
