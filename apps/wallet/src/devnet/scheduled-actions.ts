// The actions behind the counter's schedules. The counter holds each action as its version accounts
// and its intent, and the verifier reads it back as an intent with its documents. So every device
// shows the same list, from the chain alone.

import { useQuery } from "@tanstack/react-query";

import { RPC_URL } from "@/devnet/config";
import { interfaceKeyOf, statedActionOf } from "@/devnet/verifier";
import type { GuardSchedule, ReadAction, ScheduledAction } from "@/model/guard-schedule";

const majorOf = (reference: string) => reference.split("@")[1]?.split(".")[0] ?? "1";

async function scheduledAction(action: string): Promise<ScheduledAction> {
  const { intent } = await statedActionOf(action);
  const id = intent.interface.split("@")[0] ?? intent.interface;

  return { intent, interfaceKey: await interfaceKeyOf(`${id}@^${majorOf(intent.interface)}`) };
}

/// Each stored action of `schedule` read back, by its base64. One that the verifier cannot read
/// is `unreadable`, and the others still read.
export async function readScheduledActions(
  schedule: GuardSchedule
): Promise<Map<string, ReadAction>> {
  const actions = [...new Set(schedule.entries.map(({ action }) => action))];
  const read = await Promise.all(
    actions.map(
      async (action): Promise<[string, ReadAction]> => [
        action,
        await scheduledAction(action).catch((): ReadAction => "unreadable"),
      ]
    )
  );

  return new Map(read);
}

export function useScheduledActions(schedule: GuardSchedule | null) {
  const actions = schedule?.entries.map(({ action }) => action) ?? [];

  return useQuery({
    queryKey: ["scheduled-actions", RPC_URL, actions],
    queryFn: () =>
      schedule === null ? new Map<string, ReadAction>() : readScheduledActions(schedule),
    enabled: actions.length > 0,
    staleTime: Number.POSITIVE_INFINITY,
  });
}
