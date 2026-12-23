import { useEffect, useState } from "react";

import { chainNowMs, refreshChainClock } from "@/devnet/chain-clock";

/// The chain's time in milliseconds, read every second while `active`. `null` when the chain's
/// time is unknown.
export function useChainNowMs(active: boolean): number | null {
  const [nowMs, setNowMs] = useState(chainNowMs);

  useEffect(() => {
    if (!active) return;

    setNowMs(chainNowMs());
    const timer = setInterval(() => {
      void refreshChainClock();
      setNowMs(chainNowMs());
    }, 1000);

    return () => clearInterval(timer);
  }, [active]);

  return nowMs;
}
