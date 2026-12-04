// The key for a person with no wallet extension, such as a headless test. It is a Wallet Standard
// wallet that the page registers, so the wallet plugin lists it and reconnects it like any other.
// Its Ed25519 key cannot be exported and stays in IndexedDB. It signs with no prompt, so it shows
// nothing to an owner, and it signs no transaction, so it acts only through a bunker.

import { base58 } from "@sdp/intents-client/encoding";
import { getWallets } from "@wallet-standard/app";
import type { Wallet, WalletAccount } from "@wallet-standard/base";

import { keepKeyPair, keptKeyPair } from "@/devnet/fee-payer";

export const TEST_KEY_NAME = "Test key";

const KEY = "test-key";
const CHAIN = "solana:devnet";
const ICON: `data:image/svg+xml;base64,${string}` = `data:image/svg+xml;base64,${btoa(
  "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'/>"
)}`;

/// Whether a test key is registered. The page registers one at most once.
let registration: Promise<boolean> | null = null;

/// Registers the kept test key, so the wallet plugin can reconnect it. A browser with none registers
/// nothing until the person asks for one.
export function registerKeptTestKey(): Promise<boolean> {
  registration ??= keptKeyPair(KEY).then(async (keys) => {
    if (keys === null) return false;

    await register(keys);
    return true;
  });

  return registration;
}

/// Makes, keeps and registers the test key, unless one is registered already.
export async function enableTestKey(): Promise<void> {
  if (await registerKeptTestKey()) return;

  registration = keepKeyPair(KEY).then(async (keys) => {
    await register(keys);
    return true;
  });
  await registration;
}

async function register(keys: CryptoKeyPair): Promise<void> {
  const publicKey = new Uint8Array(await crypto.subtle.exportKey("raw", keys.publicKey));
  const account: WalletAccount = {
    address: base58(publicKey),
    publicKey,
    chains: [CHAIN],
    features: ["solana:signMessage"],
  };
  const sign = async (message: Uint8Array) =>
    new Uint8Array(await crypto.subtle.sign("Ed25519", keys.privateKey, Uint8Array.from(message)));
  const wallet: Wallet = {
    version: "1.0.0",
    name: TEST_KEY_NAME,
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
    },
  };

  getWallets().register(wallet);
}
