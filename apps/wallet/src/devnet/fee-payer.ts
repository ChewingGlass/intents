// The page's own fee payer: an Ed25519 key that the browser makes and keeps in IndexedDB. Its
// private key cannot be exported, and it holds only devnet SOL from the faucet. It pays fees and the
// rent of new accounts. It never holds the owner's funds, which sit in the bunker's vault.

import { base58 } from "@sdp/intents-client/encoding";

import { PUBLIC_DEVNET, RPC_URL } from "@/devnet/config";
import { confirm, LAMPORTS_PER_SOL, lamports, rpc } from "@/devnet/rpc";

export interface FeePayer {
  address: string;
  sign: (message: Uint8Array) => Promise<Uint8Array>;
}

const DATABASE = "bunker-wallet";
const STORE = "keys";
const KEY = "fee-payer";

function database(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DATABASE, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(STORE);
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

function stored(db: IDBDatabase): Promise<CryptoKeyPair | undefined> {
  return new Promise((resolve, reject) => {
    const request = db.transaction(STORE).objectStore(STORE).get(KEY);
    request.onsuccess = () => resolve(request.result as CryptoKeyPair | undefined);
    request.onerror = () => reject(request.error);
  });
}

function keep(db: IDBDatabase, keys: CryptoKeyPair): Promise<void> {
  return new Promise((resolve, reject) => {
    const request = db.transaction(STORE, "readwrite").objectStore(STORE).put(keys, KEY);
    request.onsuccess = () => resolve();
    request.onerror = () => reject(request.error);
  });
}

/// The kept key, or a new one. A browser that blocks IndexedDB gets a key for this page load only.
async function keyPair(): Promise<CryptoKeyPair> {
  const fresh = () =>
    crypto.subtle.generateKey("Ed25519", false, ["sign", "verify"]) as Promise<CryptoKeyPair>;

  try {
    const db = await database();
    const found = await stored(db);
    if (found !== undefined) return found;

    const keys = await fresh();
    await keep(db, keys);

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
  request: number
): Promise<boolean> {
  if ((await lamports(address)) >= minimum * LAMPORTS_PER_SOL) return true;
  if (RPC_URL === PUBLIC_DEVNET) return false;

  try {
    await confirm(await rpc<string>("requestAirdrop", [address, request * LAMPORTS_PER_SOL]));
    return true;
  } catch {
    return false;
  }
}

const FUNDS_POLL_MS = 3000;

/// Waits until `address` holds at least `minimum` SOL. `cancelled` stops the wait.
export async function waitForFunds(
  address: string,
  minimum: number,
  cancelled: () => boolean
): Promise<number> {
  for (;;) {
    const held = await lamports(address);
    if (held >= minimum * LAMPORTS_PER_SOL) return held;
    if (cancelled()) throw new Error("Setup stopped");

    await new Promise((resolve) => setTimeout(resolve, FUNDS_POLL_MS));
  }
}
