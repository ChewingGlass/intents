// The delays of the scope guard as the wallet reads them. A timing rule names an interface by its
// scope key, and the counter holds each schedule by the digest of the intent that it lets run. The
// chain holds no other record of a scheduled action, so this browser keeps the action itself
// (`devnet/guard-schedule.ts`), and the waiting list joins the two.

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

/// An action that this browser scheduled, kept so it can run once its wait passes.
export interface RememberedAction {
  digest: string;
  display: string;
  intents: readonly IntentRequest[];
  delaySeconds: number;
  /// When the schedule landed and when it ends, in Unix seconds.
  scheduledAt: number;
  expiresAt: number;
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
  | {
      kind: "known";
      slot: ScheduleSlot;
      action: RememberedAction;
      readyAt: number;
      ready: boolean;
    }
  | { kind: "unknown"; slot: ScheduleSlot; ready: UnknownReady }
  /// A remembered action whose schedule ended before it ran. Its slot is free again.
  | { kind: "expired"; action: RememberedAction };

/// The live slots of the counter, each with the action that this browser remembers for it, and the
/// remembered actions whose schedule ended. A remembered action whose slot is gone before its end ran
/// or was cancelled, so it leaves the list. Rows sort by the time that they are ready.
export function waitingRows(
  schedule: GuardSchedule,
  remembered: readonly RememberedAction[],
  nowSeconds: number
): WaitingRow[] {
  const live = liveSlots(schedule, nowSeconds);
  const slotRows = live.map((slot): WaitingRow => {
    const action = remembered.find((one) => one.digest === slot.digest);
    if (action === undefined) return { kind: "unknown", slot, ready: unknownReady(schedule, slot) };

    const readyAt = slot.at + action.delaySeconds;
    return { kind: "known", slot, action, readyAt, ready: nowSeconds >= readyAt };
  });
  const expired = remembered
    .filter((action) => action.expiresAt <= nowSeconds)
    .filter((action) => !live.some((slot) => slot.digest === action.digest))
    .map((action): WaitingRow => ({ kind: "expired", action }));

  return [...slotRows, ...expired].sort((one, other) => rowTime(one) - rowTime(other));
}

function rowTime(row: WaitingRow): number {
  switch (row.kind) {
    case "known":
      return row.readyAt;
    case "unknown":
      return row.ready.kind === "at" ? row.ready.readyAt : row.ready.first;
    case "expired":
      return row.action.expiresAt;
    default:
      return row satisfies never;
  }
}

/// The remembered actions that the waiting list still shows: the ones with a live slot, and the
/// ones whose schedule ended. A remembered action whose slot left before its end ran or was cancelled.
export function stillRemembered(
  schedule: GuardSchedule,
  remembered: readonly RememberedAction[],
  nowSeconds: number
): RememberedAction[] {
  const live = liveSlots(schedule, nowSeconds);

  return remembered.filter(
    (action) => action.expiresAt <= nowSeconds || live.some((slot) => slot.digest === action.digest)
  );
}

/// "This bunker waits 24 hours before it runs this action."
export const waitSentence = (delaySeconds: number): string =>
  `This bunker waits ${durationWords(delaySeconds)} before it runs this action.`;
