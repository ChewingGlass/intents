// What every section of the scope page reads: the bunker's own scope, the scope that governs it,
// the catalog, the entries with their limits, and why the page cannot change the list, if it cannot.

import { base58 } from "@intents/client/encoding";
import { useQuery } from "@tanstack/react-query";
import { createContext, useContext } from "react";

import type { Landed, WalletState } from "@/data";
import { hash } from "@/devnet/bytes";
import type { ScopeView } from "@/devnet/scope";
import { readEntryLimits } from "@/devnet/scope-limits";
import type { Catalog } from "@/model/publisher-catalog";
import type { HeldScope } from "@/model/send-limits";
import type { StoryWorld } from "@/model/story-edits";

export interface ScopePageState {
  own: ScopeView;
  /// The scope whose entries the registry checks: `own`, or the scope that it follows.
  governing: ScopeView;
  catalog: Catalog | undefined;
  /// The governing scope's entries with their limits read, `undefined` while they load.
  held: HeldScope | undefined;
  /// Why this bunker cannot change its own list, or `null` when it can.
  readOnly: string | null;
  wallet: WalletState;
  onLanded: (landed: Landed) => void;
  /// Writes `text` in the story box and moves the focus there.
  startStory: (text: string) => void;
  /// What the stories read, `undefined` until the catalog and the entries load.
  world: StoryWorld | undefined;
}

export const ScopePageContext = createContext<ScopePageState | null>(null);

export function useScopePage(): ScopePageState {
  const state = useContext(ScopePageContext);
  if (state === null) throw new Error("A scope page section renders outside the scope page.");

  return state;
}

const readEntries = (entries: ScopeView["rules"]) =>
  Promise.all(
    entries.map(async ({ rule, limits }) => ({ rule, limits: await readEntryLimits(rule, limits) }))
  );

const readRestrictions = (restrictions: ScopeView["restrictions"]) =>
  Promise.all(
    restrictions.map(async ({ rule, limits, entry }) => ({
      rule,
      limits: await readEntryLimits(rule, limits),
      hash: base58(await hash(entry)),
    }))
  );

/// The entries of `scope` with their limits read from their interfaces.
export function useHeldEntries(scope: ScopeView): HeldScope | undefined {
  return useQuery({
    queryKey: ["scope-entries", scope.address, scope.rules, scope.restrictions],
    queryFn: async () => ({
      allows: await readEntries(scope.rules),
      restrictions: await readRestrictions(scope.restrictions),
    }),
    retry: false,
  }).data;
}
