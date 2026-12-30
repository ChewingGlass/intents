// What the guard's delay means for a text before the service plans it. The service simulates each
// text through the guard's hooks, so it refuses a delayed action until its schedule is ready. The page
// reads each step's stated action from the verifier and finds it among the counter's schedules, then
// plans `guard.schedule` of that action in its place.

import type { IntentRequest } from "@intents/command/fill/prepare";

import { chainOrWallNowMs } from "@/devnet/chain-clock";
import { fail } from "@/devnet/errors";
import { readGuardSchedule } from "@/devnet/guard-schedule";
import type { Session } from "@/devnet/session";
import { guardStepsOf, resolveIntentAmounts } from "@/devnet/verifier";
import { durationWords } from "@/model/duration";
import { type GuardSchedule, MAX_SCHEDULES, type StepWait, stepWait } from "@/model/guard-schedule";

/// An action that waits for its schedule: the intents that run once the wait passes, with exact
/// versions.
export interface DelayedAction {
  intents: readonly IntentRequest[];
  delaySeconds: number;
  /// The scope whose guard counter holds the schedule.
  scope: string;
}

/// A delayed action whose wait passed, so it runs now and takes its schedule.
export interface WaitedAction {
  delaySeconds: number;
}

export type DelayCheck =
  | { kind: "none" }
  | { kind: "schedule"; action: DelayedAction }
  | { kind: "ready"; waited: WaitedAction };

const NONE: DelayCheck = { kind: "none" };

export const timeText = (unixSeconds: number): string =>
  new Date(unixSeconds * 1000).toLocaleString();

const exact = (reference: string) => !reference.split("@")[1]?.startsWith("^");

/// Where each delayed step of `intents` stands. A text whose intents do not name exact versions
/// answers none: the page cannot state their actions, and the guard's refusal then says why the text
/// cannot run.
async function delayedSteps(
  intents: readonly IntentRequest[],
  session: Session,
  schedule: GuardSchedule
): Promise<StepWait[]> {
  const named = intents.every((intent) => exact(intent.interface) && exact(intent.implementation));
  if (!named || schedule.timings.every((timing) => timing.delaySeconds === 0)) return [];

  const { vault } = session.wallet;
  const steps = await guardStepsOf({ intents, feePayer: vault, rentPayer: vault });
  const now = Math.floor(chainOrWallNowMs() / 1000);

  return steps
    .map((step) => stepWait(schedule, step, now))
    .filter((wait) => wait.kind !== "undelayed");
}

/// What the guard's delay means for `intents`. It refuses a text that cannot run or be scheduled now,
/// with the reason.
export async function delayCheck(
  intents: readonly IntentRequest[],
  session: Session,
  newKeyCount: number
): Promise<DelayCheck> {
  const schedule = await readGuardSchedule(session.wallet.scope.address, session.wallet.vault);
  if (schedule === null) return NONE;

  const delayed = await delayedSteps(intents, session, schedule);
  for (const wait of delayed) {
    if (wait.kind === "waiting")
      return fail({
        kind: "wallet",
        reason: `This action is scheduled. It is ready at ${timeText(wait.readyAt)}.`,
      });

    if (wait.kind === "stale")
      return fail({
        kind: "wallet",
        reason:
          "This action was scheduled before its wait was set or made longer, so it cannot run. Cancel it under Waiting, then schedule it again.",
      });

    if (wait.kind === "unschedulable")
      return fail({
        kind: "wallet",
        reason: `A step of this plan waits ${durationWords(wait.delaySeconds)}, and it uses the result of an earlier step, so no schedule can state it. Send that action on its own.`,
      });
  }

  const unscheduled = delayed.find((wait) => wait.kind === "unscheduled");
  if (unscheduled !== undefined)
    return {
      kind: "schedule",
      action: scheduledAction(intents, unscheduled, schedule, newKeyCount),
    };

  const [first] = delayed;
  return first?.kind === "ready"
    ? { kind: "ready", waited: { delaySeconds: first.delaySeconds } }
    : NONE;
}

function scheduledAction(
  intents: readonly IntentRequest[],
  wait: StepWait,
  schedule: GuardSchedule,
  newKeyCount: number
): DelayedAction {
  const delaySeconds = wait.kind === "unscheduled" ? wait.delaySeconds : 0;
  if (intents.length > 1)
    return fail({
      kind: "wallet",
      reason: `One step of this plan waits ${durationWords(delaySeconds)}. Schedule that action on its own, and run the other steps in their own text.`,
    });

  if (schedule.entries.length >= MAX_SCHEDULES)
    return fail({
      kind: "wallet",
      reason: "This bunker has the most waiting actions it can hold. Run or cancel one first.",
    });

  if (newKeyCount > 0)
    return fail({
      kind: "wallet",
      reason:
        "This action creates an account with a new key, and the key lives only in this page. An action that waits cannot do that.",
    });

  return { intents, delaySeconds, scope: schedule.scope };
}

/// The `guard.schedule` intent that starts the wait of `action`. It states the action itself, so the
/// registry renders the action's text in what the owner signs, and the guard stores that action. A
/// stated intent holds its amounts in base units. The system wallet signs it.
export async function scheduleIntent(
  action: DelayedAction,
  session: Session
): Promise<IntentRequest> {
  const [stated] = action.intents;
  if (stated === undefined)
    return fail({ kind: "wallet", reason: "There is no action to schedule." });

  const inputs = await resolveIntentAmounts(stated, session.wallet.vault);

  return {
    interface: "solana.org/guard.schedule@^2",
    implementation: "solana.org/intents.guard.schedule@^3",
    inputs: { wallet: session.wallet.vault, scope: action.scope, action: { ...stated, inputs } },
  };
}
