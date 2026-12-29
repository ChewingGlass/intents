// What every section of the scope page reads: the bunker's own scope, the scope that governs it,
// the catalog, the entries with their limits, why the page cannot change the scope, if it cannot,
// and how a section writes its action in the page's bar.

import { useQuery } from "@tanstack/react-query";
import { createContext, useContext } from "react";

import type { Landed, WalletState } from "@/data";
import { readHeldScope } from "@/devnet/held-scope";
import type { ScopeView } from "@/devnet/scope";
import type { Catalog } from "@/model/publisher-catalog";
import type { HeldScope } from "@/model/send-limits";
import type { ScopeCommand } from "./commands";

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
  /// Writes the first offered action of `request` in the page's bar, then the first of `then` after
  /// a typed `then`, and moves the focus there.
  start: (request: readonly ScopeCommand[], then?: readonly ScopeCommand[]) => void;
}

export const ScopePageContext = createContext<ScopePageState | null>(null);

export function useScopePage(): ScopePageState {
  const state = useContext(ScopePageContext);
  if (state === null) throw new Error("A scope page section renders outside the scope page.");

  return state;
}

/// The entries of `scope` with their limits read from their interfaces.
export function useHeldEntries(scope: ScopeView): HeldScope | undefined {
  return useQuery({
    queryKey: ["scope-entries", scope.address, scope.rules, scope.restrictions],
    queryFn: () => readHeldScope(scope),
    retry: false,
  }).data;
}
