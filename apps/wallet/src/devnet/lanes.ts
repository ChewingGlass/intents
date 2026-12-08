// The bunker lanes that this page's open actions hold. A text names one lane's nonce, and texts on
// different lanes land in any order. Each open action holds its own lane, so two of them never
// sign texts that cancel each other. Another tab or device can still take the same lane; then one
// text fails with `StaleNonce`, and its action plans again. A change to the vault's book moves
// every lane (`@/devnet/book-change`).

import { useEffect, useState } from "react";

import { fail } from "@/devnet/errors";

const LANES = 8;
const held = new Set<number>();

function takeLane(): number {
  const free = Array.from({ length: LANES }, (_, lane) => lane).find((lane) => !held.has(lane));
  if (free === undefined)
    return fail({ kind: "wallet", reason: "Eight actions are open. Close one to start another." });

  held.add(free);
  return free;
}

/// A lane for the component's lifetime, or `null` until it mounts.
export function useLane(): number | null {
  const [lane, setLane] = useState<number | null>(null);

  useEffect(() => {
    const taken = takeLane();
    setLane(taken);

    return () => {
      held.delete(taken);
    };
  }, []);

  return lane;
}
