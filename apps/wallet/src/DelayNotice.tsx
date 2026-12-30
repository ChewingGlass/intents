// What the guard's delay means for the text above it: a text that starts the wait of an action, or a
// text that runs an action whose wait passed. The signed text of a schedule names only the action's
// digest, so the notice names the action, which the page computed the digest from.

import { short } from "@intents/command/model/addresses";
import { RiTimerLine } from "@remixicon/react";
import { Alert } from "@solana/ui/alert";

import { timeText } from "@/devnet/delayed-plan";
import { SCHEDULE_WINDOW_SECONDS } from "@/devnet/guard-schedule";
import type { Planned } from "@/devnet/intent";
import { durationWords } from "@/model/duration";
import { waitSentence } from "@/model/guard-schedule";

/// `action` is the title of the action that runs after the wait.
export function DelayNotice(props: { planned: Planned; action: string }) {
  const { delayed, waited } = props.planned;
  if (waited !== undefined)
    return (
      <Alert.Root tone="info">
        <RiTimerLine aria-hidden />
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <Alert.Title>This action waited {durationWords(waited.delaySeconds)}</Alert.Title>
          <Alert.Description>
            Its wait is over, so it runs when you sign. It can run until{" "}
            {timeText(waited.expiresAt)}.
          </Alert.Description>
        </div>
      </Alert.Root>
    );

  if (delayed === undefined) return null;

  return (
    <Alert.Root tone="info" render={<section aria-label="This action waits" />}>
      <RiTimerLine aria-hidden />
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <Alert.Title>{waitSentence(delayed.delaySeconds)} Sign now to start the wait.</Alert.Title>
        <Alert.Description render={<div className="flex min-w-0 flex-col gap-1" />}>
          <span className="wrap-anywhere">
            Runs later: <strong className="text-strong">{props.action}</strong>
          </span>
          <span className="wrap-anywhere">
            The message names this action by its digest, {short(delayed.digest)}. Bunker computed
            the digest from the action, so the wait counts only for this exact action. After the
            wait, it runs only when you sign it. It must run within{" "}
            {durationWords(SCHEDULE_WINDOW_SECONDS)} of this schedule.
          </span>
          <span>This device remembers the action. On another device, type it again exactly.</span>
        </Alert.Description>
      </div>
    </Alert.Root>
  );
}
