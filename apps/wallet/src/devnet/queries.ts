// The page's reads of devnet and the service, as queries. A landed action invalidates the vault's
// query, so the page reads what the action changed.

import { NOTHING_OFFERED, type Offered } from "@intents/command/model/offered";
import { useInfiniteQuery, useQueries, useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { walletHistory } from "@/devnet/history";
import { readMultisig } from "@/devnet/multisig-reading";
import { discover } from "@/devnet/offered";
import { readBook } from "@/devnet/registry-labels";
import { lamports, rentExemption } from "@/devnet/rpc";
import { serviceCall } from "@/devnet/service-call";
import { loadValidators } from "@/devnet/stakes";
import { readVault } from "@/devnet/vault";
import type { ScopeRules } from "@/model/scope-rule";

/// Only the owner's actions, which refresh the reads when they land, and incoming transfers change
/// the vault. So the page reads it again each minute, and when the person comes back to the tab.
const VAULT_REFRESH_MS = 60_000;

/// The other members change a multisig, and each of them waits for the votes of the others.
const MULTISIG_REFRESH_MS = 15_000;

export const vaultKey = (vault: string) => ["vault", vault] as const;

export const bookKey = (vault: string) => ["book", vault] as const;

export const HISTORIES_KEY = ["history"] as const;

export const historyKey = (vault: string) => [...HISTORIES_KEY, vault] as const;

export const MULTISIGS_KEY = ["multisig"] as const;

export const multisigKey = (address: string, vault: string) =>
  [...MULTISIGS_KEY, address, vault] as const;

export const OFFERED_KEY = ["offered"] as const;

/// What the registry offers under the governing scope's `rules`, once they are read. A new approval
/// shows within a minute. The ranking of publishers stays outside the query, so a pick does not read
/// the registry again.
export function useOffered(rules: ScopeRules | undefined, vault: string) {
  return useQuery({
    queryKey: [...OFFERED_KEY, vault, rules],
    queryFn: () => discover(rules ?? { allows: [], denies: [] }, vault, []),
    enabled: rules !== undefined,
    staleTime: 60_000,
  });
}

/// The rent of an account of `bytes` bytes. The cluster's rent changes rarely, so the page reads it
/// once.
export function useRentExemption(bytes: number) {
  return useQuery({
    queryKey: ["rent", bytes],
    queryFn: () => rentExemption(bytes),
    staleTime: Number.POSITIVE_INFINITY,
  });
}

/// Devnet's validators change slowly, so the page reads them once.
export function useValidators() {
  return useQuery({
    queryKey: ["validators"],
    queryFn: loadValidators,
    staleTime: Number.POSITIVE_INFINITY,
  });
}

/// The registry's reads value the positions, so the vault waits for what it offers.
export function useVault(vault: string, offered: Offered | undefined) {
  return useQuery({
    queryKey: [...vaultKey(vault), [...(offered?.definitions.keys() ?? [])]],
    queryFn: () => readVault(vault, offered ?? NOTHING_OFFERED),
    enabled: offered !== undefined,
    refetchInterval: VAULT_REFRESH_MS,
    refetchOnWindowFocus: true,
  });
}

const bookQuery = (vault: string) => ({
  queryKey: bookKey(vault),
  queryFn: () => readBook(vault),
  staleTime: VAULT_REFRESH_MS,
  refetchInterval: VAULT_REFRESH_MS,
});

export function useBook(vault: string) {
  return useQuery(bookQuery(vault));
}

/// The books of several vaults, in the order of `vaults`. A book is undefined until it reads.
export function useBooks(vaults: readonly string[]) {
  return useQueries({ queries: vaults.map(bookQuery) }).map((book) => book.data);
}

const HISTORY_PAGE = 10;

/// The vault's landed transactions, newest first, a page at a time. A landed transaction never
/// changes, so the page reads again only after an action lands and when the person comes back. The
/// titles name only what the vault's book labels, so the page names the other addresses itself.
export function useHistory(vault: string) {
  return useInfiniteQuery({
    queryKey: historyKey(vault),
    queryFn: ({ pageParam }) => serviceCall(() => walletHistory(vault, pageParam, HISTORY_PAGE)),
    initialPageParam: null as string | null,
    getNextPageParam: (page) => page.next ?? undefined,
    refetchOnWindowFocus: true,
  });
}

/// Each multisig the vault belongs to, by its address. Other members vote from their own wallets, so
/// the page reads the multisigs again on the vault's interval.
export function useMultisigs(addresses: string[], vault: string, offered: Offered | undefined) {
  return useQueries({
    queries: addresses.map((address) => ({
      queryKey: multisigKey(address, vault),
      queryFn: () => readMultisig(address, vault, offered ?? null),
      enabled: offered !== undefined,
      refetchInterval: MULTISIG_REFRESH_MS,
      refetchOnWindowFocus: "always" as const,
    })),
  });
}

/// The SOL that `vault` holds, in lamports, as the bunker switcher lists it.
export function useLamports(vault: string) {
  return useQuery({
    queryKey: ["lamports", vault],
    queryFn: () => lamports(vault),
    staleTime: VAULT_REFRESH_MS,
  });
}

/// `value` once it has held still for `ms`.
export function useDebounced<T>(value: T, ms: number): T {
  const [settled, setSettled] = useState(value);

  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), ms);
    return () => clearTimeout(timer);
  }, [value, ms]);

  return settled;
}
