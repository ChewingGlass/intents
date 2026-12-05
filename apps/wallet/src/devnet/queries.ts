// The page's reads of devnet and the service, as queries. A landed action invalidates the vault's
// query, so the page reads what the action changed.

import { useInfiniteQuery, useQueries, useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";

import type { Contact } from "@/data";
import { service } from "@/devnet/config";
import { readMultisig } from "@/devnet/multisig-reading";
import { serviceCall } from "@/devnet/service-call";
import { loadValidators } from "@/devnet/stakes";
import { readVault } from "@/devnet/vault";
import { discover, NOTHING_OFFERED, type Offered } from "@/model/offered";

/// Only the owner's actions, which refresh the reads when they land, and incoming transfers change
/// the vault. So the page reads it again each minute, and when the person comes back to the tab.
const VAULT_REFRESH_MS = 60_000;

export const vaultKey = (vault: string) => ["vault", vault] as const;

export const bookKey = (vault: string) => ["book", vault] as const;

export const historyKey = (vault: string) => ["history", vault] as const;

export const MULTISIGS_KEY = ["multisig"] as const;

export const multisigKey = (address: string) => [...MULTISIGS_KEY, address] as const;

/// What the registry offers. A new approval shows within a minute.
export function useOffered(organizations: readonly string[]) {
  return useQuery({
    queryKey: ["offered", ...organizations],
    queryFn: () => discover(organizations),
    staleTime: 60_000,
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
  const validators = useValidators();

  return useQuery({
    queryKey: [
      ...vaultKey(vault),
      validators.data?.length ?? 0,
      [...(offered?.definitions.keys() ?? [])],
    ],
    queryFn: () => readVault(vault, offered ?? NOTHING_OFFERED, validators.data ?? []),
    enabled: validators.data !== undefined && offered !== undefined,
    refetchInterval: VAULT_REFRESH_MS,
    refetchOnWindowFocus: true,
  });
}

/// The vault's label book. Only the owner's own label actions change it, so the page reads it once,
/// and again after each landed action.
export function useBook(vault: string) {
  return useQuery({
    queryKey: bookKey(vault),
    queryFn: async (): Promise<Contact[]> =>
      (await serviceCall(() => service.book(vault))).entries.map((entry) => ({
        name: entry.label,
        address: entry.address,
        kind: entry.kind,
      })),
    staleTime: Number.POSITIVE_INFINITY,
  });
}

const HISTORY_PAGE = 10;

/// The vault's landed transactions, newest first, a page at a time. A landed transaction never
/// changes, so the page reads again only after an action lands and when the person comes back.
/// `lists` are the chosen organizations' lists, whose labels name addresses in the titles.
export function useHistory(vault: string, lists: readonly string[]) {
  return useInfiniteQuery({
    queryKey: [...historyKey(vault), ...lists],
    queryFn: ({ pageParam }) =>
      serviceCall(() => service.walletHistory(vault, pageParam, HISTORY_PAGE, lists)),
    initialPageParam: null as string | null,
    getNextPageParam: (page) => page.next ?? undefined,
    refetchOnWindowFocus: true,
  });
}

/// Each multisig the vault belongs to, by its address. Other members vote from their own wallets, so
/// the page reads the multisigs again on the vault's interval.
export function useMultisigs(addresses: string[], offered: Offered | undefined, vault: string) {
  return useQueries({
    queries: addresses.map((address) => ({
      queryKey: multisigKey(address),
      queryFn: () => readMultisig(address, offered ?? null, vault),
      enabled: offered !== undefined,
      refetchInterval: VAULT_REFRESH_MS,
    })),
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
