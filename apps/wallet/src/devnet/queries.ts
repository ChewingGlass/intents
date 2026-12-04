// The page's reads of devnet and the service, as queries. A landed action invalidates the vault's
// query, so the page reads what the action changed.

import { useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";

import { loadValidators } from "@/devnet/stakes";
import { readVault } from "@/devnet/vault";

const VAULT_REFRESH_MS = 20_000;

export const vaultKey = (vault: string) => ["vault", vault] as const;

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

/// `value` once it has held still for `ms`.
export function useDebounced<T>(value: T, ms: number): T {
  const [settled, setSettled] = useState(value);

  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), ms);
    return () => clearTimeout(timer);
  }, [value, ms]);

  return settled;
}
