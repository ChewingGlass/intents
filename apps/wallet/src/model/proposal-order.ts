// The order of a multisig's open proposals on its page.

import type { Proposal } from "@/data";

/// The proposals by transaction index, the highest first. An index is a `u64` as decimal text, so
/// the comparison uses `BigInt` and stays exact past 2^53.
export function newestFirst(proposals: readonly Proposal[]): Proposal[] {
  return [...proposals].sort((left, right) => {
    const difference = BigInt(right.index) - BigInt(left.index);

    return difference > 0n ? 1 : difference < 0n ? -1 : 0;
  });
}
