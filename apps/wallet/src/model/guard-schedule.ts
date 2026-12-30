// The delays of the scope guard as the wallet reads them. A timing rule names an interface by its
// scope key. The counter holds each scheduled action itself: its version accounts, then its intent.
// The verifier reads an action back as an intent (`devnet/scheduled-actions.ts`), and the waiting
// list shows it.

import { base58, fromBase64 } from "@intents/client/encoding";
import type { IntentRequest } from "@intents/command/fill/prepare";
import type { GuardStep } from "@intents/verifier";

import type { GuardTiming } from "@/devnet/scope-guard";
import { durationWords } from "@/model/duration";

/// The most schedules that the guard's counter holds (`MAX_SCHEDULES` in the spec crate).
export const MAX_SCHEDULES = 256;

/// One schedule of the counter: the stated action in base64, and its start in Unix seconds.
export interface ScheduleEntry {
  action: string;
  at: number;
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
  /// Whether the scope names the scope guard now. The counter keeps its entries while no guard
  /// applies them, and they count again when the guard comes back.
  guarded: boolean;
  timings: readonly GuardTiming[];
  /// The schedules in the order that they were made. A schedule has no end.
  entries: readonly ScheduleEntry[];
  cooldowns: readonly CooldownStamp[];
}

/// A scheduled action as its schedule states it: the intent at exact versions with inputs in base
/// units, and the scope key of its interface, which names its delay.
export interface ScheduledAction {
  intent: IntentRequest;
  interfaceKey: string;
}

/// What the page reads of one stored action: the action, or `unreadable` when the verifier cannot
/// read it back.
export type ReadAction = ScheduledAction | "unreadable";

/// A text input that reads as an own label, which a signed text refuses (`reads_as_own_label` in the
/// spec crate): `my vault`, `my scope` or `Vault <n>`, in any case.
const OWN_LABEL_TEXT = /^(my vault|my scope|vault \d+)$/i;

/// Whether `value` holds a text that reads as an own label, at any depth of its inputs.
const holdsOwnLabelText = (value: unknown): boolean =>
  typeof value === "string"
    ? OWN_LABEL_TEXT.test(value)
    : typeof value === "object" && value !== null && Object.values(value).some(holdsOwnLabelText);

/// Whether no text can print `intent`, because an input reads as an own label. Neither its run nor
/// `guard.cancelSchedule`, which prints it, can then be signed, so only `guard.cancelByVersion`
/// removes its schedule.
export const unprintable = (intent: IntentRequest): boolean => holdsOwnLabelText(intent.inputs);

/// Where one step stands against the guard's delay.
export type StepWait =
  | { kind: "undelayed" }
  | { kind: "unscheduled"; delaySeconds: number }
  /// The schedule is older than the delay, so it cannot run. A cancel and a new schedule restart it.
  | { kind: "stale"; delaySeconds: number }
  /// The step reads an earlier step, so no schedule can state it.
  | { kind: "unschedulable"; delaySeconds: number }
  | { kind: "waiting"; delaySeconds: number; readyAt: number }
  | { kind: "ready"; delaySeconds: number; readyAt: number };

const timingOf = (schedule: GuardSchedule, interfaceKey: string): GuardTiming | undefined =>
  schedule.timings.find((timing) => timing.interfaceKey === interfaceKey);

export const delayOf = (schedule: GuardSchedule, interfaceKey: string): number =>
  timingOf(schedule, interfaceKey)?.delaySeconds ?? 0;

/// Whether `entry` was made before the delay of `interfaceKey` rose, so the guard does not count it.
const isStale = (schedule: GuardSchedule, interfaceKey: string, entry: ScheduleEntry): boolean =>
  entry.at < (timingOf(schedule, interfaceKey)?.delaySince ?? 0);

/// Where `step` stands, as the guard's before hook decides it.
export function stepWait(schedule: GuardSchedule, step: GuardStep, nowSeconds: number): StepWait {
  const delaySeconds = delayOf(schedule, step.interfaceKey);
  if (delaySeconds === 0) return { kind: "undelayed" };
  if (step.action === null) return { kind: "unschedulable", delaySeconds };

  const entry = schedule.entries.find(({ action }) => action === step.action);
  if (entry === undefined) return { kind: "unscheduled", delaySeconds };
  if (isStale(schedule, step.interfaceKey, entry)) return { kind: "stale", delaySeconds };

  const readyAt = entry.at + delaySeconds;
  return { kind: nowSeconds < readyAt ? "waiting" : "ready", delaySeconds, readyAt };
}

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

/// When an action that the page cannot read is ready: one time when every delay of the config is
/// the same, else the first and the last time that a delay of the config allows.
export type UnknownReady =
  | { kind: "at"; readyAt: number }
  | { kind: "between"; first: number; last: number };

export function unknownReady(schedule: GuardSchedule, entry: ScheduleEntry): UnknownReady {
  const delays = schedule.timings.map((timing) => timing.delaySeconds).filter((delay) => delay > 0);
  const first = entry.at + (delays.length === 0 ? 0 : Math.min(...delays));
  const last = entry.at + (delays.length === 0 ? 0 : Math.max(...delays));

  return first === last ? { kind: "at", readyAt: first } : { kind: "between", first, last };
}

/// One row of the waiting list. An action that the page has not read yet shows no row.
export type WaitingRow =
  | {
      kind: "known";
      entry: ScheduleEntry;
      action: ScheduledAction;
      readyAt: number;
      ready: boolean;
      /// Made before the delay rose, so it never runs.
      stale: boolean;
    }
  | { kind: "unreadable"; entry: ScheduleEntry; ready: UnknownReady };

function rowOf(
  schedule: GuardSchedule,
  entry: ScheduleEntry,
  read: ReadAction | undefined,
  now: number
): WaitingRow[] {
  if (read === undefined) return [];
  if (read === "unreadable")
    return [{ kind: "unreadable", entry, ready: unknownReady(schedule, entry) }];

  const readyAt = entry.at + delayOf(schedule, read.interfaceKey);
  const stale = isStale(schedule, read.interfaceKey, entry);
  return [{ kind: "known", entry, action: read, readyAt, ready: !stale && now >= readyAt, stale }];
}

/// Each schedule of the counter with the action that it states, sorted by the time that it is ready.
export function waitingRows(
  schedule: GuardSchedule,
  actions: ReadonlyMap<string, ReadAction>,
  nowSeconds: number
): WaitingRow[] {
  return schedule.entries
    .flatMap((entry) => rowOf(schedule, entry, actions.get(entry.action), nowSeconds))
    .sort((one, other) => rowTime(one) - rowTime(other));
}

function rowTime(row: WaitingRow): number {
  switch (row.kind) {
    case "known":
      return row.readyAt;
    case "unreadable":
      return row.ready.kind === "at" ? row.ready.readyAt : row.ready.first;
    default:
      return row satisfies never;
  }
}

/// The version accounts that a stored action starts with, which a cancel by version names.
export interface ActionVersions {
  interfaceVersion: string;
  implementationVersion: string;
}

export function actionVersions(entry: ScheduleEntry): ActionVersions {
  const action = fromBase64(entry.action);

  return {
    interfaceVersion: base58(action.subarray(0, 32)),
    implementationVersion: base58(action.subarray(32, 64)),
  };
}

/// "This bunker waits 24 hours before it runs this action."
export const waitSentence = (delaySeconds: number): string =>
  `This bunker waits ${durationWords(delaySeconds)} before it runs this action.`;
