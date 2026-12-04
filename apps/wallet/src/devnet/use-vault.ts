// The vault's reading, refreshed on a timer and after each action lands.

import { useCallback, useEffect, useState } from "react";

import { readVault, type VaultReading } from "@/devnet/vault";

const REFRESH_MS = 20_000;

export interface VaultView {
  reading: VaultReading | null;
  error: string | null;
  refresh: () => void;
}

export function useVault(vault: string): VaultView {
  const [reading, setReading] = useState<VaultReading | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tick, setTick] = useState(0);
  const refresh = useCallback(() => setTick((current) => current + 1), []);

  useEffect(() => {
    let live = true;
    readVault(vault).then(
      (next) => {
        if (!live) return;
        setReading(next);
        setError(null);
      },
      (failure: unknown) =>
        live && setError(failure instanceof Error ? failure.message : String(failure))
    );

    const timer = setTimeout(refresh, REFRESH_MS);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [vault, tick, refresh]);

  return { reading, error, refresh };
}
