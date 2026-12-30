// What the guard's delay means for a text before the service plans it. The service simulates each
// text through the guard's hooks, so it refuses a delayed action until its schedule is ready. The page
// computes the action's digest itself, then plans `guard.schedule` of that digest in its place.

import type { IntentRequest } from "@intents/command/fill/prepare";

import { chainOrWallNowMs } from "@/devnet/chain-clock";
import { fail } from "@/devnet/errors";
import { readGuardSchedule } from "@/devnet/guard-schedule";
import type { Session } from "@/devnet/session";
import { guardStepsOf, resolveIntentAmounts } from "@/devnet/verifier";
import { durationWords } from "@/model/duration";
import { type GuardSchedule, hasFreeSlot, type StepWait, stepWait } from "@/model/guard-schedule";

/// An action that waits for its schedule: the intents that run once the wait passes, with exact
/// versions, and the digest that the schedule names.
export interface DelayedAction {
  intents: readonly IntentRequest[];
  digest: string;
  delaySeconds: number;
  /// The scope whose guard counter holds the schedule.
  scope: string;
}

/// A delayed action whose wait passed, so it runs now.
export interface WaitedAction {
  digest: string;
  delaySeconds: number;
  expiresAt: number;
}

export type DelayCheck =
  | { kind: "none" }
  | { kind: "schedule"; action: DelayedAction }
  | { kind: "ready"; waited: WaitedAction };

const NONE: DelayCheck = { kind: "none" };

export const timeText = (unixSeconds: number): string =>
  new Date(unixSeconds * 1000).toLocaleString();

const exact = (reference: string) => !reference.split("@")[1]?.startsWith("^");

/// Each delayed step of `intents`, with where it stands. A text whose intents do not name exact
/// versions answers none: the page cannot compute their digests, and the guard's refusal then says
/// why the text cannot run.
async function delayedSteps(
  intents: readonly IntentRequest[],
  session: Session,
  schedule: GuardSchedule
): Promise<{ wait: StepWait; digest: string }[]> {
  const named = intents.every((intent) => exact(intent.interface) && exact(intent.implementation));
  if (!named || schedule.timings.every((timing) => timing.delaySeconds === 0)) return [];

  const { vault } = session.wallet;
  const steps = await guardStepsOf({ intents, feePayer: vault, rentPayer: vault });
  const now = Math.floor(chainOrWallNowMs() / 1000);

  return steps
    .map((step) => ({ wait: stepWait(schedule, step, now), digest: step.digest }))
    .filter(({ wait }) => wait.kind !== "undelayed");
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
  if (delayed.length === 0) return NONE;

  for (const { wait } of delayed) {
    if (wait.kind === "waiting")
      return fail({
        kind: "wallet",
        reason: `This action is scheduled. It is ready at ${timeText(wait.readyAt)}, and it can run until ${timeText(wait.expiresAt)}.`,
      });

    if (wait.kind === "stranded")
      return fail({
        kind: "wallet",
        reason:
          "This action's schedule ends before its wait does, so it can never run. Cancel it under Waiting, then schedule it again.",
      });
  }

  const unscheduled = delayed.find(({ wait }) => wait.kind === "unscheduled");
  if (unscheduled === undefined) {
    const [first] = delayed;
    const wait = first?.wait;
    return wait?.kind === "ready" && first !== undefined
      ? {
          kind: "ready",
          waited: {
            digest: first.digest,
            delaySeconds: wait.delaySeconds,
            expiresAt: wait.expiresAt,
          },
        }
      : NONE;
  }

  return { kind: "schedule", action: scheduledAction(intents, unscheduled, schedule, newKeyCount) };
}

function scheduledAction(
  intents: readonly IntentRequest[],
  { wait, digest }: { wait: StepWait; digest: string },
  schedule: GuardSchedule,
  newKeyCount: number
): DelayedAction {
  const delaySeconds = wait.kind === "unscheduled" ? wait.delaySeconds : 0;
  if (intents.length > 1)
    return fail({
      kind: "wallet",
      reason: `One step of this plan waits ${durationWords(delaySeconds)}. Schedule that action on its own, and run the other steps in their own text.`,
    });

  if (newKeyCount > 0)
    return fail({
      kind: "wallet",
      reason:
        "This action creates an account with a new key, and the key lives only in this page. An action that waits cannot do that.",
    });

  if (!hasFreeSlot(schedule, Math.floor(chainOrWallNowMs() / 1000)))
    return fail({
      kind: "wallet",
      reason: `All ${schedule.capacity} schedule slots of this bunker are in use. Cancel a waiting action, or wait until one runs or ends.`,
    });

  return { intents, digest, delaySeconds, scope: schedule.scope };
}

/// The `guard.schedule` intent that starts the wait of `action`. It states the action itself, so the
/// registry renders the action's text in what the owner signs, and the guard records the digest of
/// that stated action. A stated intent holds its amounts in base units. The system wallet signs it.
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
    implementation: "solana.org/intents.guard.schedule@^2",
    inputs: { wallet: session.wallet.vault, scope: action.scope, action: { ...stated, inputs } },
  };
}
