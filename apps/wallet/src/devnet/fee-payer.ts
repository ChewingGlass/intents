// The page's own fee payer: an Ed25519 key that the browser makes and keeps in IndexedDB. Its
// private key cannot be exported, and it holds only devnet SOL. It pays fees and the rent of new
// accounts. It never holds the owner's funds, which sit in the bunker's vault.

import { base58 } from "@sdp/intents-client/encoding";
import { z } from "zod";

import { PUBLIC_DEVNET, RPC_URL } from "@/devnet/config";
import { confirm, LAMPORTS_PER_SOL, lamports, rpc, sleep } from "@/devnet/rpc";

export interface FeePayer {
  address: string;
  sign: (message: Uint8Array) => Promise<Uint8Array>;
}

const DATABASE = "bunker-wallet";
const STORE = "keys";
const KEY = "fee-payer";
const FUNDS_POLL_MS = 3000;

function request<T>(open: () => IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    const pending = open();
    pending.onsuccess = () => resolve(pending.result);
    pending.onerror = () => reject(pending.error);
  });
}

function database(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const opening = indexedDB.open(DATABASE, 1);
    opening.onupgradeneeded = () => opening.result.createObjectStore(STORE);
    opening.onsuccess = () => resolve(opening.result);
    opening.onerror = () => reject(opening.error);
  });
}

function fresh(): Promise<CryptoKeyPair> {
  return crypto.subtle.generateKey("Ed25519", false, ["sign", "verify"]) as Promise<CryptoKeyPair>;
}

/// The kept key, or a new one that the page keeps. A browser that blocks IndexedDB gets a key for
/// this page load only.
async function keyPair(): Promise<CryptoKeyPair> {
  try {
    const db = await database();
    const found = await request<CryptoKeyPair | undefined>(() =>
      db.transaction(STORE).objectStore(STORE).get(KEY)
    );
    if (found !== undefined) return found;

    const keys = await fresh();
    await request(() => db.transaction(STORE, "readwrite").objectStore(STORE).put(keys, KEY));

    return keys;
  } catch {
    return fresh();
  }
}

export async function loadFeePayer(): Promise<FeePayer> {
  const keys = await keyPair();
  const publicKey = new Uint8Array(await crypto.subtle.exportKey("raw", keys.publicKey));

  return {
    address: base58(publicKey),
    sign: async (message) =>
      new Uint8Array(
        await crypto.subtle.sign("Ed25519", keys.privateKey, Uint8Array.from(message))
      ),
  };
}

/// Asks the RPC's faucet for SOL when `address` holds less than `minimum`. Public devnet closed its
/// RPC faucet, so the answer is `false` there, and the person funds the address at the web faucet.
export async function tryAirdrop(
  address: string,
  minimum: number,
  amount: number
): Promise<boolean> {
  if ((await lamports(address)) >= minimum * LAMPORTS_PER_SOL) return true;
  if (RPC_URL === PUBLIC_DEVNET) return false;

  try {
    await confirm(await rpc("requestAirdrop", [address, amount * LAMPORTS_PER_SOL], z.string()));
    return true;
  } catch {
    return false;
  }
}

/// Waits until `address` holds at least `minimum` SOL. Aborting `signal` stops the wait.
export async function waitForFunds(
  address: string,
  minimum: number,
  signal: AbortSignal
): Promise<number> {
  for (;;) {
    const held = await lamports(address);
    if (held >= minimum * LAMPORTS_PER_SOL) return held;

    await sleep(FUNDS_POLL_MS, signal);
  }
}
