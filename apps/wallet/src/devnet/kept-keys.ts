// Keys that the browser makes and keeps in IndexedDB, such as the test key. A private key cannot be
// exported.

import { generateKeyPair } from "@/devnet/new-key";

const DATABASE = "bunker-wallet";
const STORE = "keys";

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

/// The key kept under `name`, or `null` when there is none or the browser blocks IndexedDB.
export async function keptKeyPair(name: string): Promise<CryptoKeyPair | null> {
  try {
    const db = await database();
    const found = await request<CryptoKeyPair | undefined>(() =>
      db.transaction(STORE).objectStore(STORE).get(name)
    );

    return found ?? null;
  } catch {
    return null;
  }
}

/// The kept key under `name`, or a new one that the page keeps. A browser that blocks IndexedDB
/// gets a key for this page load only.
export async function keepKeyPair(name: string): Promise<CryptoKeyPair> {
  const found = await keptKeyPair(name);
  if (found !== null) return found;

  const keys = await generateKeyPair();

  try {
    const db = await database();
    await request(() => db.transaction(STORE, "readwrite").objectStore(STORE).put(keys, name));
  } catch {
    // The key then lasts for this page load only.
  }

  return keys;
}

/// Deletes the key kept under `name`, if the browser keeps one.
export async function forgetKeyPair(name: string): Promise<void> {
  try {
    const db = await database();
    await request(() => db.transaction(STORE, "readwrite").objectStore(STORE).delete(name));
  } catch {
    // A browser that blocks IndexedDB keeps nothing.
  }
}
