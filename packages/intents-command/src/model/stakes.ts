// The stake accounts that each stake action takes, by their status. The Stake program refuses the
// other ones: it unstakes only a delegated stake, and it empties only an inactive one.

import type { StakeStatus } from "#/model/wallet";

const TAKEN_STATUSES: Partial<Record<string, readonly StakeStatus[]>> = {
  "chewing.glass/stake.deactivate": ["activating", "active"],
  "chewing.glass/stake.withdraw": ["inactive"],
};

/// `undefined` when the action takes a stake account of any status.
export function takenStakeStatuses(actionId: string): readonly StakeStatus[] | undefined {
  return TAKEN_STATUSES[actionId];
}
