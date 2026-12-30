// What waits for a delay: each action that the guard holds a schedule of, and the change of the scope
// that waits for the scope's loosening delay. The chain says what waits, when, and what each
// scheduled action does, so every device shows the same list.

import type { IntentRequest } from "@intents/command/fill/prepare";
import { displayTitle } from "@intents/command/model/display-words";
import { type Holding, SOL_DECIMALS } from "@intents/command/model/holdings";
import { RiErrorWarningFill } from "@remixicon/react";
import { Button } from "@solana/ui/button";
import { List } from "@solana/ui/list";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { type ReactNode, useState } from "react";
import type { Landed, WalletState } from "@/data";
import { timeText } from "@/devnet/delayed-plan";
import { useGuardSchedule } from "@/devnet/guard-schedule";
import { useScheduledActions } from "@/devnet/scheduled-actions";
import { readScope, type ScopeView, scopeKey } from "@/devnet/scope";
import {
  changeWindow,
  type PendingChange,
  pendingChangeKey,
  readinessAt,
  readPendingChange,
  waitingChangeOf,
} from "@/devnet/scope-change";
import { landScopeAction, planScopeAction } from "@/devnet/scope-edit";
import { useSession } from "@/devnet/session-context";
import { useChainNowMs } from "@/devnet/use-chain-now";
import { actionDisplay } from "@/model/action-display";
import { remainingWords } from "@/model/duration";
import {
  actionVersions,
  type ReadAction,
  type ScheduledAction,
  type ScheduleEntry,
  unprintable,
  type WaitingRow,
  waitingRows,
} from "@/model/guard-schedule";
import { namedText } from "@/names";
import { TextReview } from "@/TextReview";
import { SOL_MINT } from "@/tokens";
import type { WaitingLanding } from "@/WaitingLandedCard";

/// The text that a row's button reviews: what it signs, and the title of the landed action.
interface Review {
  key: string;
  intents: readonly IntentRequest[];
  landed: string;
  cancelsSchedule: boolean;
}

const CANCEL_SCHEDULE = "solana.org/guard.cancelSchedule";
const CANCEL_BY_VERSION = "solana.org/guard.cancelByVersion";

/// The `guard.cancelSchedule` intent that removes the schedule of `action`. The text shows the
/// action. The bunker signs it as the wallet of the schedule, and the counter returns its rent.
const cancelIntent = (vault: string, scope: string, action: IntentRequest): IntentRequest => ({
  interface: `${CANCEL_SCHEDULE}@^1`,
  implementation: "solana.org/intents.guard.cancelSchedule@^2",
  inputs: { authority: vault, scope, wallet: vault, action },
});

/// The `guard.cancelByVersion` intent that removes each schedule of the version accounts of `entry`.
/// The text names the two accounts, so it stays true for an action that the page cannot read.
const cancelByVersionIntent = (
  vault: string,
  scope: string,
  entry: ScheduleEntry
): IntentRequest => ({
  interface: `${CANCEL_BY_VERSION}@^1`,
  implementation: "solana.org/intents.guard.cancelByVersion@^1",
  inputs: { authority: vault, scope, wallet: vault, ...actionVersions(entry) },
});

const cancelChangeIntent = (vault: string, scope: string): IntentRequest => ({
  interface: "solana.org/scope.cancelChange@^1",
  implementation: "solana.org/intents.scope.cancelChange@^1",
  inputs: { authority: vault, scope },
});

/// Why this bunker cannot cancel a schedule with `definition`, or `null` when it can.
const cancelBlocked = (wallet: WalletState, definition: string): string | null =>
  wallet.offered?.definitions.has(definition) === true
    ? null
    : `This registry does not publish ${definition.replace("solana.org/", "")} yet, so this wait cannot be cancelled here.`;

/// The action in words: the display of its interface with its inputs, or its interface's id when the
/// page does not offer the interface.
function displayOf(action: ScheduledAction, wallet: WalletState): string {
  const definition = wallet.offered?.definitions.get(action.intent.interface.split("@")[0] ?? "");
  const decimalsOf = (mint: string) =>
    mint === SOL_MINT
      ? SOL_DECIMALS
      : wallet.holdings.find((holding) => holding.mint === mint)?.decimals;

  return definition === undefined
    ? action.intent.interface
    : displayTitle([actionDisplay(definition, action.intent.inputs, decimalsOf)]);
}

/// When a row's wait ends: the time left in words, and the clock time for the hover text.
const readyIn = (readyAt: number, now: number) => ({
  words: `Ready in ${remainingWords(readyAt - now)}.`,
  clock: `Ready at ${timeText(readyAt)}.`,
});

interface RowText {
  title: string;
  detail: string;
  /// The clock time of the wait's end, while the row waits.
  clock: string | null;
}

function rowText(row: WaitingRow, wallet: WalletState, now: number): RowText {
  switch (row.kind) {
    case "known": {
      const wait = readyIn(row.readyAt, now);
      if (unprintable(row.action.intent))
        return {
          title: displayOf(row.action, wallet),
          detail:
            'A text input reads as "my vault", "my scope" or "Vault <n>", so no text can show it and it cannot run. Cancel removes every waiting action of its versions.',
          clock: null,
        };

      if (row.stale)
        return {
          title: displayOf(row.action, wallet),
          detail:
            "Scheduled before its wait was set or made longer, so it cannot run. Cancel it and schedule it again.",
          clock: null,
        };

      return {
        title: displayOf(row.action, wallet),
        detail: row.ready ? "Ready. It runs when you sign it." : wait.words,
        clock: row.ready ? null : wait.clock,
      };
    }
    case "unreadable": {
      const { ready } = row;
      const when =
        ready.kind === "at"
          ? readyIn(ready.readyAt, now)
          : {
              words:
                ready.first <= now
                  ? `Ready within ${remainingWords(ready.last - now)}, by the delay of its action.`
                  : `Ready in ${remainingWords(ready.first - now)} to ${remainingWords(ready.last - now)}, by the delay of its action.`,
              clock: `Ready between ${timeText(ready.first)} and ${timeText(ready.last)}.`,
            };
      const last = ready.kind === "at" ? ready.readyAt : ready.last;
      const passed = last <= now;

      return {
        title: "A scheduled action that this wallet cannot read",
        detail: `${passed ? "Ready." : when.words} It runs only if you sign the same action again. This page cannot show it. Cancel removes every waiting action of its versions.`,
        clock: passed ? null : when.clock,
      };
    }
    default:
      return row satisfies never;
  }
}

const rowKey = (row: WaitingRow) => row.entry.action;

/// The chain's reads that the list joins: the guard's schedules and the own scope's waiting change.
function useWaitingReads() {
  const session = useSession();
  const { vault } = session.wallet;
  const ownAddress = session.wallet.scope.address;
  const schedule = useGuardSchedule(ownAddress, vault).data ?? null;
  const own = useQuery({
    queryKey: scopeKey(ownAddress),
    queryFn: () => readScope(ownAddress),
  }).data;
  const delayed = own !== undefined && own.loosenDelayHours > 0;
  const pending = useQuery({
    queryKey: pendingChangeKey(ownAddress),
    queryFn: () => readPendingChange(ownAddress),
    enabled: delayed,
  }).data;

  return { vault, schedule, own, pending: delayed ? (pending ?? null) : null };
}

export function WaitingActions(props: {
  wallet: WalletState;
  onLanded: (landed: Landed, waiting: WaitingLanding) => void;
}) {
  const { vault, schedule, own, pending } = useWaitingReads();
  const now = Math.floor(
    (useChainNowMs(schedule !== null || pending !== null) ?? Date.now()) / 1000
  );
  const [review, setReview] = useState<Review | null>(null);
  const actions = useScheduledActions(schedule).data ?? new Map<string, ReadAction>();
  const rows = schedule === null ? [] : waitingRows(schedule, actions, now);
  if (rows.length === 0 && pending === null) return null;

  const blocked = schedule === null ? null : cancelBlocked(props.wallet, CANCEL_SCHEDULE);
  const context: RowContext = {
    vault,
    scope: schedule?.scope ?? "",
    blocked,
    unreadableBlocked: cancelBlocked(props.wallet, CANCEL_BY_VERSION),
    onReview: setReview,
    displayOf: (action) => displayOf(action, props.wallet),
  };
  const reviewed = (key: string) =>
    review?.key === key ? (
      <WaitingReview
        review={review}
        holdings={props.wallet.holdings}
        onLanded={props.onLanded}
        onDone={() => setReview(null)}
      />
    ) : null;

  return (
    <section className="flex flex-col gap-xs" aria-label="Waiting">
      <h2 className="type-heading-xs text-strong">Waiting</h2>
      <List.Root aria-label="Waiting">
        {own !== undefined && pending !== null && (
          <ScopeChangeRow
            own={own}
            pending={pending}
            context={context}
            now={now}
            review={reviewed(CHANGE_KEY)}
          />
        )}
        {rows.map((row) => (
          <RowItem
            key={rowKey(row)}
            row={row}
            wallet={props.wallet}
            now={now}
            buttons={rowButtons(row, context)}
            review={reviewed(rowKey(row))}
          />
        ))}
      </List.Root>
      {blocked !== null && rows.some((row) => row.kind === "known") && (
        <p className="type-body-xs text-subtle">{blocked}</p>
      )}
      {schedule !== null && !schedule.guarded && rows.length > 0 && (
        <p className="type-body-xs text-subtle">
          No guard of this bunker's scope applies these waiting actions now. They count again if the
          guard comes back, so cancel the ones that you do not want.
        </p>
      )}
    </section>
  );
}

/// A row whose text is in review hides its buttons, so the text takes the width of the row. The review
/// has its own Sign and Cancel.
function RowItem(props: {
  row: WaitingRow;
  wallet: WalletState;
  now: number;
  buttons: ReactNode;
  review: ReactNode;
}) {
  const { title, detail, clock } = rowText(props.row, props.wallet, props.now);

  return (
    <List.Item>
      <List.Content>
        <List.Title className="wrap-anywhere">
          {props.row.kind === "unreadable" && (
            <RiErrorWarningFill aria-hidden className="mr-2xs inline size-4 text-warning" />
          )}
          {namedText(title, props.wallet)}
        </List.Title>
        <List.Description
          className="wrap-anywhere max-md:whitespace-normal"
          title={clock ?? undefined}
        >
          {detail}
        </List.Description>
        {props.review}
      </List.Content>
      {props.review === null && <List.Actions>{props.buttons}</List.Actions>}
    </List.Item>
  );
}

interface RowContext {
  vault: string;
  scope: string;
  blocked: string | null;
  unreadableBlocked: string | null;
  onReview: (review: Review) => void;
  displayOf: (action: ScheduledAction) => string;
}

function rowButtons(row: WaitingRow, context: RowContext): ReactNode {
  const key = rowKey(row);
  if (row.kind === "unreadable" || unprintable(row.action.intent)) {
    const cancel = {
      key,
      intents: [cancelByVersionIntent(context.vault, context.scope, row.entry)],
      landed: "Cancelled the waiting actions of one version",
      cancelsSchedule: true,
    };

    return (
      <Button
        size="sm"
        variant="secondary"
        disabled={context.unreadableBlocked !== null}
        title={context.unreadableBlocked ?? undefined}
        onClick={() => context.onReview(cancel)}
      >
        Cancel
      </Button>
    );
  }

  const cancel = {
    key,
    intents: [cancelIntent(context.vault, context.scope, row.action.intent)],
    landed: `Cancelled: ${context.displayOf(row.action)}`,
    cancelsSchedule: true,
  };

  return (
    <div className="flex gap-2xs">
      {row.ready && (
        <Button
          size="sm"
          onClick={() =>
            context.onReview({
              key,
              intents: [row.action.intent],
              landed: context.displayOf(row.action),
              cancelsSchedule: false,
            })
          }
        >
          Run
        </Button>
      )}
      <Button
        size="sm"
        variant="secondary"
        disabled={context.blocked !== null}
        title={context.blocked ?? undefined}
        onClick={() => context.onReview(cancel)}
      >
        Cancel
      </Button>
    </div>
  );
}

const CHANGE_KEY = "scope-change";

/// The change of the own scope that waits for its loosening delay, as a row of the same list.
function ScopeChangeRow(props: {
  own: ScopeView;
  pending: PendingChange;
  context: RowContext;
  now: number;
  review: ReactNode;
}) {
  const { own, context } = props;
  const window = changeWindow(props.pending, own.loosenDelayHours);
  const readiness = readinessAt(window, props.now);
  const waiting = waitingChangeOf(own.address, props.pending);
  const wait = readyIn(window.readyAt, props.now);
  const detail = {
    waiting: `${wait.words} It can finish until ${timeText(window.expiresAt)}.`,
    ready: `Ready. It can finish until ${timeText(window.expiresAt)}.`,
    expired: `It expired at ${timeText(window.expiresAt)}. Make the change again to start a new delay.`,
  }[readiness];
  const cancel = {
    key: CHANGE_KEY,
    intents: [cancelChangeIntent(context.vault, own.address)],
    landed: "Cancelled the waiting change",
    cancelsSchedule: false,
  };

  return (
    <List.Item>
      <List.Content>
        <List.Title className="wrap-anywhere">
          {waiting?.display ?? "A change of this bunker's scope"}
        </List.Title>
        <List.Description
          className="wrap-anywhere max-md:whitespace-normal"
          title={readiness === "waiting" ? wait.clock : undefined}
        >
          {detail} The scope's loosening delay holds it.
        </List.Description>
        {props.review}
      </List.Content>
      {props.review === null && (
        <List.Actions>
          <div className="flex gap-2xs">
            {waiting !== null && readiness === "ready" && (
              <Button
                size="sm"
                onClick={() =>
                  context.onReview({
                    key: CHANGE_KEY,
                    intents: waiting.intents,
                    landed: waiting.display,
                    cancelsSchedule: false,
                  })
                }
              >
                Finish
              </Button>
            )}
            <Button size="sm" variant="secondary" onClick={() => context.onReview(cancel)}>
              Cancel
            </Button>
          </div>
        </List.Actions>
      )}
    </List.Item>
  );
}

function WaitingReview(props: {
  review: Review;
  /// What the bunker holds before the text lands, for the landed card's balances.
  holdings: readonly Holding[];
  onLanded: (landed: Landed, waiting: WaitingLanding) => void;
  onDone: () => void;
}) {
  const session = useSession();
  const queryClient = useQueryClient();

  return (
    <TextReview
      queryKey={["waiting-review", session.wallet.address, JSON.stringify(props.review)]}
      plan={async () => ({
        planned: await planScopeAction(session, { intents: props.review.intents }),
        lead: "You sign this message.",
        landed: props.review.landed,
      })}
      land={(planned) => landScopeAction(session, planned)}
      refusedLead="This cannot run: "
      failedLead="This failed: "
      onCancel={props.onDone}
      onLanded={(landed, text) => {
        props.onLanded(landed, {
          title: props.review.landed,
          cancelsSchedule: props.review.cancelsSchedule,
          signature: landed.activity.signature ?? "",
          before: props.holdings,
          text: text.planned.text.text,
        });
        void queryClient.invalidateQueries({
          queryKey: pendingChangeKey(session.wallet.scope.address),
        });
        void queryClient.invalidateQueries({ queryKey: scopeKey(session.wallet.scope.address) });
        props.onDone();
      }}
    />
  );
}
