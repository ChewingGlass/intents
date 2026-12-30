// The delays of the scope guard as the wallet reads them. A timing rule names an interface by its
// scope key, and the counter holds each schedule by the digest of the action that it lets run. The
// schedule's transaction holds the action (`devnet/scheduled-actions.ts`), and the waiting list joins
// the two.

import type { IntentRequest } from "@intents/command/fill/prepare";
import type { GuardStep } from "@intents/verifier";

import type { GuardTiming } from "@/devnet/scope-guard";
import { durationWords } from "@/model/duration";

/// One live slot of the counter. Times are Unix seconds.
export interface ScheduleSlot {
  digest: string;
  at: number;
  expiresAt: number;
}

/// The last run of a timed interface, which its cooldown counts from.
export interface CooldownStamp {
  interfaceKey: string;
  at: number;
}

/// What the guard of the governing scope holds for this bunker.
export interface GuardSchedule {
  /// The scope whose guard config and counter these are.
  scope: string;
  timings: readonly GuardTiming[];
  /// The slots that hold a schedule, expired ones included.
  slots: readonly ScheduleSlot[];
  cooldowns: readonly CooldownStamp[];
  /// The number of slots of the counter.
  capacity: number;
}

/// A scheduled action as its schedule states it: the intent at exact versions with inputs in base
/// units, and the scope key of its interface, which names its delay.
export interface ScheduledAction {
  digest: string;
  intent: IntentRequest;
  interfaceKey: string;
}

/// Where one step stands against the guard's delay.
export type StepWait =
  | { kind: "undelayed" }
  | { kind: "unscheduled"; delaySeconds: number }
  | { kind: "waiting"; delaySeconds: number; readyAt: number; expiresAt: number }
  | { kind: "ready"; delaySeconds: number; readyAt: number; expiresAt: number }
  /// The schedule ends before its delay passes, so it can never run. Only a cancel or its end frees it.
  | { kind: "stranded"; delaySeconds: number; readyAt: number; expiresAt: number };

export const delayOf = (schedule: GuardSchedule, interfaceKey: string): number =>
  schedule.timings.find((timing) => timing.interfaceKey === interfaceKey)?.delaySeconds ?? 0;

export const liveSlots = (schedule: GuardSchedule, nowSeconds: number): ScheduleSlot[] =>
  schedule.slots.filter((slot) => slot.expiresAt > nowSeconds);

/// Where `step` stands, as the guard's before hook decides it.
export function stepWait(schedule: GuardSchedule, step: GuardStep, nowSeconds: number): StepWait {
  const delaySeconds = delayOf(schedule, step.interfaceKey);
  if (delaySeconds === 0) return { kind: "undelayed" };

  const slot = liveSlots(schedule, nowSeconds).find(({ digest }) => digest === step.digest);
  if (slot === undefined) return { kind: "unscheduled", delaySeconds };

  const window = { delaySeconds, readyAt: slot.at + delaySeconds, expiresAt: slot.expiresAt };
  if (window.readyAt >= window.expiresAt) return { kind: "stranded", ...window };

  return nowSeconds < window.readyAt
    ? { kind: "waiting", ...window }
    : { kind: "ready", ...window };
}

/// Whether a new schedule finds a slot: a free one or an expired one.
export const hasFreeSlot = (schedule: GuardSchedule, nowSeconds: number): boolean =>
  liveSlots(schedule, nowSeconds).length < schedule.capacity;

/// When the cooldown of `interfaceKey` lets it run again, or `null` when it can run now.
export function cooldownEnd(
  schedule: GuardSchedule,
  interfaceKey: string,
  nowSeconds: number
): number | null {
  const cooldown =
    schedule.timings.find((timing) => timing.interfaceKey === interfaceKey)?.cooldownSeconds ?? 0;
  const stamp = schedule.cooldowns.find((one) => one.interfaceKey === interfaceKey);
  const end = stamp === undefined ? 0 : stamp.at + cooldown;

  return end > nowSeconds ? end : null;
}

/// When an action that this browser does not know is ready: one time when every delay of the
/// config is the same, else the first and the last time that a delay of the config allows.
export type UnknownReady =
  | { kind: "at"; readyAt: number }
  | { kind: "between"; first: number; last: number };

export function unknownReady(schedule: GuardSchedule, slot: ScheduleSlot): UnknownReady {
  const delays = schedule.timings.map((timing) => timing.delaySeconds).filter((delay) => delay > 0);
  const first = slot.at + (delays.length === 0 ? 0 : Math.min(...delays));
  const last = slot.at + (delays.length === 0 ? 0 : Math.max(...delays));

  return first === last ? { kind: "at", readyAt: first } : { kind: "between", first, last };
}

/// One row of the waiting list.
export type WaitingRow =
  | { kind: "known"; slot: ScheduleSlot; action: ScheduledAction; readyAt: number; ready: boolean }
  | { kind: "unknown"; slot: ScheduleSlot; ready: UnknownReady }
  /// A schedule that ended before its action ran. Its slot is free for a new schedule.
  | { kind: "expired"; slot: ScheduleSlot; action: ScheduledAction };

function rowOf(
  schedule: GuardSchedule,
  slot: ScheduleSlot,
  action: ScheduledAction | undefined,
  now: number
) {
  if (slot.expiresAt <= now)
    return action === undefined ? [] : [{ kind: "expired" as const, slot, action }];
  if (action === undefined)
    return [{ kind: "unknown" as const, slot, ready: unknownReady(schedule, slot) }];

  const readyAt = slot.at + delayOf(schedule, action.interfaceKey);
  return [{ kind: "known" as const, slot, action, readyAt, ready: now >= readyAt }];
}

/// Each slot of the counter with the action that its schedule states, sorted by the time that it is
/// ready. An ended schedule shows only when its action is known, so it can be scheduled again.
export function waitingRows(
  schedule: GuardSchedule,
  actions: ReadonlyMap<string, ScheduledAction>,
  nowSeconds: number
): WaitingRow[] {
  return schedule.slots
    .flatMap((slot): WaitingRow[] => rowOf(schedule, slot, actions.get(slot.digest), nowSeconds))
    .sort((one, other) => rowTime(one) - rowTime(other));
}

function rowTime(row: WaitingRow): number {
  switch (row.kind) {
    case "known":
      return row.readyAt;
    case "unknown":
      return row.ready.kind === "at" ? row.ready.readyAt : row.ready.first;
    case "expired":
      return row.slot.expiresAt;
    default:
      return row satisfies never;
  }
}

/// "This bunker waits 24 hours before it runs this action."
export const waitSentence = (delaySeconds: number): string =>
  `This bunker waits ${durationWords(delaySeconds)} before it runs this action.`;
