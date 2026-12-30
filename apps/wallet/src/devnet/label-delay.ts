// The delay on new labels. "Only allow sends to labeled addresses" holds only while a new label
// cannot be added at once, because a label that is added counts for that limit at once. So the page
// suggests a delay on `solana.org/labels.add` after that limit, and names the delay once it is set.

import type { IntentRequest } from "@intents/command/fill/prepare";
import { useQuery } from "@tanstack/react-query";

import { useGuardSchedule } from "@/devnet/guard-schedule";
import { interfaceKeyOf } from "@/devnet/verifier";
import { delayOf } from "@/model/guard-schedule";
import { SEND_TO_LABELED } from "@/model/scope-state";
import { guardAction, type ScopeCommand } from "@/scope/commands";

export const LABELS_ADD_RANGE = "solana.org/labels.add@^1";

/// The delay action on `labels.add`, with every value but the delay, for the bar to write.
export const MAKE_LABELS_WAIT: readonly ScopeCommand[] = [
  guardAction("delayAction", { action: "labels.add", major: "1", organization: "solana.org" }),
];

/// Whether `intents` limit the sends of `scope` to labeled addresses.
export const limitsToLabeled = (intents: readonly IntentRequest[], scope: string): boolean =>
  intents.some(
    (intent) =>
      intent.inputs.scope === scope &&
      SEND_TO_LABELED.some((name) => intent.interface.startsWith(`solana.org/${name}@`))
  );

/// How long a new label of this bunker waits: `0` with no delay, `undefined` while it loads.
export function useLabelDelay(ownScope: string, vault: string): number | undefined {
  const schedule = useGuardSchedule(ownScope, vault);
  const key = useQuery({
    queryKey: ["interface-key", LABELS_ADD_RANGE],
    queryFn: () => interfaceKeyOf(LABELS_ADD_RANGE),
    staleTime: Number.POSITIVE_INFINITY,
  });
  if (schedule.data === undefined || key.data === undefined) return undefined;

  return schedule.data === null ? 0 : delayOf(schedule.data, key.data);
}
