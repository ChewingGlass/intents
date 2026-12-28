// The publisher that a person picked when two allowed publishers offer the same words. The scope
// decides what a bunker can do, and this only decides which reading of a command wins. It lives in
// this browser, for each bunker.

import { persisted } from "@intents/client/persisted";
import { useSyncExternalStore } from "react";
import { z } from "zod";

const picks = (vault: string) => persisted(`intents:publisher-picks:${vault}`, z.array(z.string()));

const listeners = new Set<() => void>();
const cached = new Map<string, readonly string[]>();

/// The publishers in the order of the picks, the latest pick first.
export function savedPicks(vault: string): readonly string[] {
  const held = cached.get(vault);
  if (held !== undefined) return held;

  const read = picks(vault).read() ?? [];
  cached.set(vault, read);

  return read;
}

/// Puts `publisher` first. The publishers that it was picked over follow, so the same tie is not
/// asked again.
export function savePick(vault: string, publisher: string, over: readonly string[]): string[] {
  const tied = new Set([publisher, ...over]);
  const next = [
    publisher,
    ...savedPicks(vault).filter((one) => !tied.has(one)),
    ...over.filter((one) => one !== publisher),
  ];
  picks(vault).write(next);
  cached.set(vault, next);
  for (const listener of listeners) listener();

  return next;
}

/// The picks of `vault`, which a new pick updates.
export function usePicks(vault: string): readonly string[] {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => savedPicks(vault)
  );
}

/// Whether the person has not yet picked between the publishers of `tied`.
export const asksPick = (picked: readonly string[], tied: readonly string[]): boolean =>
  tied.length > 1 && tied.some((one) => !picked.includes(one));

/// The ranking of the command bar: the picks, then the other allowed publishers.
export const rankedPublishers = (
  picked: readonly string[],
  allowed: readonly string[]
): string[] => [...new Set([...picked.filter((one) => allowed.includes(one)), ...allowed])];
