import { generateKeyPair } from "@/devnet/new-key";

const DATABASE = "bunker-wallet";
const STORE = "keys";

type StoredKey =
  | { kind: "found"; keys: CryptoKeyPair }
  | { kind: "missing" }
  | { kind: "unavailable" };
type KeptKey = { kind: "persistent" | "ephemeral"; keys: CryptoKeyPair };

function request<T>(pending: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    pending.onsuccess = () => resolve(pending.result);
    pending.onerror = () => reject(pending.error);
  });
}

function committed(transaction: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    transaction.oncomplete = () => resolve();
    transaction.onabort = () =>
      reject(transaction.error ?? new Error("The key transaction was aborted."));
  });
}

function database(): Promise<IDBDatabase> {
  const opening = indexedDB.open(DATABASE, 1);
  opening.onupgradeneeded = () => opening.result.createObjectStore(STORE);
  return request(opening);
}

function keyPair(value: unknown): CryptoKeyPair | null {
  if (
    typeof value !== "object" ||
    value === null ||
    !("privateKey" in value) ||
    !(value.privateKey instanceof CryptoKey) ||
    !("publicKey" in value) ||
    !(value.publicKey instanceof CryptoKey) ||
    value.privateKey.type !== "private" ||
    value.privateKey.extractable ||
    value.publicKey.type !== "public" ||
    value.privateKey.algorithm.name !== "Ed25519" ||
    value.publicKey.algorithm.name !== "Ed25519"
  )
    return null;

  return { privateKey: value.privateKey, publicKey: value.publicKey };
}

async function usingDatabase<T>(operation: (db: IDBDatabase) => Promise<T>): Promise<T> {
  const db = await database();
  try {
    return await operation(db);
  } finally {
    db.close();
  }
}

export async function keptKeyPair(name: string): Promise<StoredKey> {
  try {
    const found: unknown = await usingDatabase((db) =>
      request(db.transaction(STORE).objectStore(STORE).get(name))
    );
    if (found === undefined) return { kind: "missing" };

    const keys = keyPair(found);
    return keys === null ? { kind: "unavailable" } : { kind: "found", keys };
  } catch {
    return { kind: "unavailable" };
  }
}

function insertKey(
  transaction: IDBTransaction,
  name: string,
  generated: CryptoKeyPair
): Promise<CryptoKeyPair> {
  const store = transaction.objectStore(STORE);
  const lookup = store.get(name);
  return new Promise((resolve, reject) => {
    lookup.onerror = () => reject(lookup.error);
    lookup.onsuccess = () => {
      const current: unknown = lookup.result;
      if (current === undefined) {
        request(store.add(generated, name)).then(() => resolve(generated), reject);
        return;
      }

      const winner = keyPair(current);
      if (winner === null) reject(new Error("The stored test key is invalid."));
      else resolve(winner);
    };
  });
}

export async function keepKeyPair(name: string): Promise<KeptKey> {
  const found = await keptKeyPair(name);
  if (found.kind === "found") return { kind: "persistent", keys: found.keys };

  const generated = await generateKeyPair();
  if (found.kind === "unavailable") return { kind: "ephemeral", keys: generated };

  try {
    const keys = await usingDatabase(async (db) => {
      const transaction = db.transaction(STORE, "readwrite", { durability: "strict" });
      const [winner] = await Promise.all([
        insertKey(transaction, name, generated),
        committed(transaction),
      ]);
      return winner;
    });
    return { kind: "persistent", keys };
  } catch {
    return { kind: "ephemeral", keys: generated };
  }
}

type KeptValue = { kind: "found"; value: unknown } | { kind: "missing" } | { kind: "unavailable" };
type KeepOutcome = "kept" | "exists" | "unavailable";

/// Reads the value stored under `name`. The caller parses it, because the store holds any kind.
export async function keptValue(name: string): Promise<KeptValue> {
  try {
    const value: unknown = await usingDatabase((db) =>
      request(db.transaction(STORE).objectStore(STORE).get(name))
    );
    return value === undefined ? { kind: "missing" } : { kind: "found", value };
  } catch {
    return { kind: "unavailable" };
  }
}

/// Stores `value` under `name` and never replaces a value that exists.
export async function keepValue(name: string, value: unknown): Promise<KeepOutcome> {
  try {
    await usingDatabase(async (db) => {
      const transaction = db.transaction(STORE, "readwrite", { durability: "strict" });
      await Promise.all([
        request(transaction.objectStore(STORE).add(value, name)),
        committed(transaction),
      ]);
    });
    return "kept";
  } catch (error) {
    return error instanceof DOMException && error.name === "ConstraintError"
      ? "exists"
      : "unavailable";
  }
}

/// Removes the value under `name`. Returns false when storage fails.
export async function forgetValue(name: string): Promise<boolean> {
  try {
    await usingDatabase(async (db) => {
      const transaction = db.transaction(STORE, "readwrite", { durability: "strict" });
      await Promise.all([
        request(transaction.objectStore(STORE).delete(name)),
        committed(transaction),
      ]);
    });
    return true;
  } catch {
    return false;
  }
}

/// Removes the old fee payer key when storage is available. Cleanup runs again on the next session.
export async function forgetKeyPair(name: string): Promise<void> {
  await forgetValue(name);
}
