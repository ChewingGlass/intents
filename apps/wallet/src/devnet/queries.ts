// The page's reads of devnet and the service, as queries. A landed action invalidates the vault's
// query, so the page reads what the action changed.

import { useQueries, useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";

import { discover } from "@/devnet/discovery";
import { fail } from "@/devnet/errors";
import { readMultisig } from "@/devnet/multisig-reading";
import { loadValidators } from "@/devnet/stakes";
import { readVault } from "@/devnet/vault";

const VAULT_REFRESH_MS = 20_000;

export const vaultKey = (vault: string) => ["vault", vault] as const;

export const MULTISIGS_KEY = ["multisig"] as const;

export const multisigKey = (address: string) => [...MULTISIGS_KEY, address] as const;

/// What the registry offers. A new approval shows within a minute.
export function useOffered() {
  return useQuery({ queryKey: ["offered"], queryFn: discover, staleTime: 60_000 });
}

/// Devnet's validators change slowly, so the page reads them once.
export function useValidators() {
  return useQuery({
    queryKey: ["validators"],
    queryFn: loadValidators,
    staleTime: Number.POSITIVE_INFINITY,
  });
}

export function useVault(vault: string) {
  const validators = useValidators();

  return useQuery({
    queryKey: [...vaultKey(vault), validators.data?.length ?? 0],
    queryFn: () => readVault(vault, validators.data ?? []),
    enabled: validators.data !== undefined,
    refetchInterval: VAULT_REFRESH_MS,
  });
}

/// Each multisig the vault belongs to, by its address. Other members vote from their own wallets, so
/// the page reads the multisigs again on the vault's interval.
export function useMultisigs(addresses: string[], vault: string, feePayer: string) {
  return useQueries({
    queries: addresses.map((address) => ({
      queryKey: multisigKey(address),
      queryFn: async () =>
        (await readMultisig(address, vault, feePayer)) ??
        fail({ kind: "notOnDevnet", reason: `${address} is no longer a Squads multisig.` }),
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
