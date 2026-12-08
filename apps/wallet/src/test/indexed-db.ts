// An in-memory `indexedDB` with one object store. It supports the calls of `kept-keys.ts`: open,
// get, add, delete, and a transaction that completes or aborts after its requests settle.

import { vi } from "vitest";

type Handler = (() => void) | null;
type FakeRequest = { result: unknown; error: unknown; onsuccess: Handler; onerror: Handler };
type FakeTransaction = { error: unknown; oncomplete: Handler; onabort: Handler };

export type FakeIndexedDb = { records: Map<string, unknown>; failOpening: boolean };

function newRequest(): FakeRequest {
  return { result: undefined, error: null, onsuccess: null, onerror: null };
}

function transaction(database: FakeIndexedDb) {
  let pending = 0;
  const state: FakeTransaction = { error: null, oncomplete: null, onabort: null };

  const settle = () =>
    setTimeout(() => {
      if (pending > 0) return;
      if (state.error === null) state.oncomplete?.();
      else state.onabort?.();
    });

  const run = (work: () => unknown): FakeRequest => {
    const pendingRequest = newRequest();
    pending += 1;
    setTimeout(() => {
      try {
        pendingRequest.result = work();
        pendingRequest.onsuccess?.();
      } catch (error) {
        pendingRequest.error = error;
        state.error = error;
        pendingRequest.onerror?.();
      }
      pending -= 1;
      if (pending === 0) settle();
    });

    return pendingRequest;
  };

  const store = {
    get: (name: string) => run(() => structuredClone(database.records.get(name))),
    add: (value: unknown, name: string) =>
      run(() => {
        if (database.records.has(name))
          throw new DOMException("The key exists.", "ConstraintError");
        database.records.set(name, structuredClone(value));
        return name;
      }),
    delete: (name: string) => run(() => database.records.delete(name)),
  };

  return Object.assign(state, { objectStore: () => store });
}

/// Replaces the global `indexedDB`. The returned object exposes the stored values.
export function installFakeIndexedDb(): FakeIndexedDb {
  const database: FakeIndexedDb = { records: new Map(), failOpening: false };
  const connection = {
    createObjectStore: () => undefined,
    transaction: () => transaction(database),
    close: () => undefined,
  };

  vi.stubGlobal("indexedDB", {
    open: () => {
      if (database.failOpening) throw new DOMException("Storage is blocked.", "SecurityError");

      const opening = Object.assign(newRequest(), {
        result: connection,
        onupgradeneeded: null as Handler,
      });
      setTimeout(() => {
        opening.onupgradeneeded?.();
        opening.onsuccess?.();
      });

      return opening;
    },
  });

  return database;
}
